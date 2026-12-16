//! 호스트가 승인한 배너의 소유 창·플러그인을 기록하고 열기·닫기 메시지를 보낸다.
//! 콘텐츠는 egui-mesh로 받으며 셸·위치·닫기 시점은 호스트가 관리한다.

use serde_json::json;

use crate::protocol;

use super::{BannerRoute, PendingRequestKind, PluginManager};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InputOwner {
    Surface(u32),
    Popup(u64),
    Banner(u64),
}

#[derive(Default)]
pub(super) struct BannerInputs {
    // Keep only outstanding input callbacks. A plugin which does not answer
    // must not retain an unbounded number of old interactions.
    pressed: std::collections::HashMap<String, [Option<InputOwner>; 3]>,
    active: std::collections::HashMap<String, std::collections::VecDeque<u64>>,
}

impl PluginManager {
    // Widget clicks can complete in a later frame than their initial press.
    // Only a release on the same input owner completes that interaction.
    pub(super) fn note_mesh_input(
        &self,
        plugin: &str,
        id: u64,
        owner: InputOwner,
        raw: &tasty_plugin_protocol::RawInputWire,
    ) {
        use tasty_plugin_protocol::{PointerButtonWire as Button, RawInputEventWire as Event};
        let mut activated = raw.is_user_activation();
        for event in &raw.events {
            if let Event::PointerButton {
                button, pressed, ..
            } = event
            {
                let index = match button {
                    Button::Primary => 0,
                    Button::Secondary => 1,
                    Button::Middle => 2,
                };
                let mut inputs = self.banner_inputs.borrow_mut();
                if *pressed {
                    inputs.pressed.entry(plugin.to_owned()).or_default()[index] = Some(owner);
                } else if let Some(buttons) = inputs.pressed.get_mut(plugin) {
                    activated |= buttons[index].take() == Some(owner);
                }
            }
        }
        if activated {
            self.note_banner_input(plugin, id);
        }
    }

    pub(super) fn note_banner_input(&self, plugin: &str, id: u64) {
        let mut inputs = self.banner_inputs.borrow_mut();
        let active = inputs.active.entry(plugin.to_owned()).or_default();
        if active.len() >= 128 {
            active.pop_front();
        }
        active.push_back(id);
    }

    pub(super) fn finish_banner_input(&mut self, plugin: &str, id: u64) {
        if let Some(active) = self.banner_inputs.get_mut().active.get_mut(plugin) {
            active.retain(|request| *request != id);
        }
    }

    pub fn has_banner_input(&self, plugin: &str, request: Option<u64>) -> bool {
        request.is_some_and(|id| {
            self.banner_inputs
                .borrow()
                .active
                .get(plugin)
                .is_some_and(|active| active.contains(&id))
        })
    }

    pub fn declare_banner(
        &mut self,
        plugin_id: &str,
        banner_id: &str,
        decl: tasty_plugin_protocol::BannerDecl,
    ) -> Result<(), String> {
        self.check_ui_declaration_owner(plugin_id)?;
        if !tasty_plugin_manifest::is_valid_banner_id(banner_id) {
            return Err(format!("invalid banner id '{banner_id}'"));
        }
        self.banner_decls
            .insert((plugin_id.into(), banner_id.into()), decl);
        Ok(())
    }

    pub(super) fn forget_banners(&mut self, plugin_id: &str) {
        self.banner_inputs.get_mut().active.remove(plugin_id);
        self.banner_inputs.get_mut().pressed.remove(plugin_id);
        self.banner_decls.retain(|(owner, _), _| owner != plugin_id);
        self.banner_routes.retain(|id, inst| {
            if inst.plugin_id != plugin_id {
                return true;
            }
            self.retired_banners.push((inst.window, *id));
            false
        });
        self.banner_mesh_frames
            .retain(|_, frame| frame.plugin_id != plugin_id);
        self.invalidated_banners
            .retain(|id| self.banner_routes.contains_key(id));
    }

    /// Removed process-owned instances, drained once by the owner of the UI.
    pub fn take_retired_banners(&mut self) -> Vec<(u64, u64)> {
        std::mem::take(&mut self.retired_banners)
    }

    pub fn banner_decl(
        &self,
        plugin: &str,
        banner: &str,
        target: tasty_plugin_protocol::BannerTarget,
    ) -> Option<tasty_plugin_protocol::BannerDecl> {
        self.banner_decls
            .get(&(plugin.into(), banner.into()))
            .copied()
            .filter(|d| d.scope_kind == target.scope_kind())
    }

    /// 창에서 이미 수락한 인스턴스만 전송한다. 전송 실패 때는 주소를 등록하지 않는다.
    pub fn send_banner_open(
        &mut self,
        plugin: &str,
        banner: &str,
        target: tasty_plugin_protocol::BannerTarget,
        window: u64,
        instance_id: u64,
    ) -> bool {
        if self.banner_routes.contains_key(&instance_id)
            || self.banner_decl(plugin, banner, target).is_none()
        {
            return false;
        }
        let sent = self.send_owned_surface_request(
            plugin,
            protocol::METHOD_BANNER_OPEN,
            json!({
                "banner_id":banner,"instance_id":instance_id,"target":target,"context":null
            }),
            PendingRequestKind::Other,
        );
        if matches!(sent, super::RemotePublication::NeverSent) {
            return false;
        }
        self.banner_routes.insert(
            instance_id,
            BannerRoute {
                plugin_id: plugin.into(),
                window,
            },
        );
        true
    }

    pub fn banner_window(&self, id: u64) -> Option<u64> {
        self.banner_routes.get(&id).map(|r| r.window)
    }
    pub fn owns_banner(&self, plugin: &str, id: u64) -> bool {
        self.banner_routes
            .get(&id)
            .is_some_and(|r| r.plugin_id == plugin)
    }

    /// banner 인스턴스를 닫는다. plugin 에 `banner.closed` fire-and-forget IPC 를 보내고
    /// 호스트 측 인스턴스와 mesh frame 메타를 함께 제거. 닫는 이유는
    /// [`BannerCloseReason`](tasty_plugin_protocol::BannerCloseReason) 그대로 전달.
    pub fn close_banner_instance(
        &mut self,
        instance_id: u64,
        reason: tasty_plugin_protocol::BannerCloseReason,
    ) {
        let Some(inst) = self.banner_routes.remove(&instance_id) else {
            return;
        };
        self.invalidated_banners.retain(|&id| id != instance_id);
        // 닫은 banner의 프레임과 호스트 공유 매핑도 해제해 plugin 종료까지 쌓이지 않게 한다.
        if let Some(f) = self.banner_mesh_frames.remove(&instance_id) {
            self.release_plugin_buffer(&f.plugin_id, f.buffer_id);
        }
        // plugin process 가 살아있을 때만 알린다. 종료 중이면 다음 spawn 에서 새 인스턴스로 시작.
        if self.processes.contains_key(&inst.plugin_id) {
            self.send_surface_request(
                &inst.plugin_id,
                protocol::METHOD_BANNER_CLOSED,
                json!({
                    "instance_id": instance_id,
                    "reason": reason,
                }),
                PendingRequestKind::Other,
            );
        }
    }
}
