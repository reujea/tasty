//! 플러그인 배너의 대상은 열 때 한 창에 결속한다.
use super::surface_popups::plugin_surface_owner_in;
use crate::adapters::ui::{BannerScope, BannerState};
use crate::app::App;
use crate::runtime::engine_access::EngineRef;
use crate::view::ui::View as _;
use tasty_plugin_protocol::{BannerCloseReason, BannerTarget};
use tasty_type_geometry::length::LogicalPx;

const DEFAULT_BANNER_MESH_HEIGHT: LogicalPx = LogicalPx(64.0);

pub(crate) fn declare_banner(
    mgr: &mut crate::plugin::PluginManager,
    call: &tasty_host_plugin::manager::PendingPluginCall,
) -> Result<(), String> {
    let p =
        serde_json::from_value::<tasty_plugin_protocol::BannerDeclareParams>(call.params.clone())
            .map_err(|e| e.to_string())?;
    mgr.declare_banner(&call.plugin_id, &p.banner_id, p.decl)
}

fn scope(target: BannerTarget) -> BannerScope {
    match target {
        BannerTarget::Surface(id) => BannerScope::Surface(id),
        BannerTarget::Tab(id) => BannerScope::Tab(id),
        BannerTarget::Pane(id) => BannerScope::Pane(id),
        BannerTarget::Workspace(id) => BannerScope::Workspace(id),
    }
}

fn owner(engine: &EngineRef<'_>, target: BannerTarget, caller: Option<&str>) -> Option<String> {
    match target {
        BannerTarget::Surface(id) => {
            let plugin = plugin_surface_owner_in(engine, id)?;
            return caller.is_none_or(|p| p == plugin).then_some(plugin);
        }
        BannerTarget::Workspace(id) => engine.node_of_workspace(id)?,
        BannerTarget::Pane(id) => engine.node_of_pane(id)?,
        BannerTarget::Tab(id) => engine.node_of_tab(id)?,
    };
    caller.map(String::from)
}

impl App {
    pub(crate) fn open_plugin_banner(
        &mut self,
        caller: Option<(&str, Option<u64>)>,
        banner_id: &str,
        target: BannerTarget,
    ) -> Result<u64, String> {
        let caller = match caller {
            Some((plugin, request))
                if self
                    .plugin_manager
                    .as_ref()
                    .is_some_and(|m| m.has_banner_input(plugin, request)) =>
            {
                Some(plugin)
            }
            None if cfg!(debug_assertions) => None,
            _ => {
                tracing::debug!(?caller, "banner requires a user action");
                return Err("banner.open: a user input or command callback is required".to_owned());
            }
        };
        let (wid, plugin) = {
            let mut matches = self.engines().windows().filter_map(|(wid, engine)| {
                self.view.views.get(&wid)?.as_main()?;
                Some((wid, owner(&engine, target, caller)?))
            });
            let first = matches
                .next()
                .ok_or_else(|| format!("banner.open: missing or unowned target {target:?}"))?;
            if matches.next().is_some() {
                return Err(format!("banner.open: ambiguous target {target:?}"));
            }
            first
        };
        let main = self
            .view
            .views
            .get_mut(&wid)
            .and_then(|w| w.as_main_mut())
            .ok_or("banner.open: window unavailable")?;
        let mgr = self
            .plugin_manager
            .as_mut()
            .ok_or("banner.open: plugin manager unavailable")?;
        let iid = mgr
            .open_banner_instance(
                &plugin,
                banner_id,
                target,
                wid.into(),
                serde_json::Value::Null,
            )
            .ok_or_else(|| {
                format!("banner.open: could not open '{plugin}/{banner_id}' on {target:?}")
            })?;
        let decl = mgr
            .banner_instances()
            .find(|(id, _)| *id == iid)
            .ok_or("banner.open: instance missing")?
            .1
            .contribute;
        main.state.banners.push_from(
            tasty_model::banner_kind::BannerOrigin::User,
            BannerState::plugin_mesh(
                scope(target),
                plugin,
                banner_id.to_owned(),
                iid,
                decl.ttl_seconds.map(|ttl| ttl.get()),
                decl.size_hint
                    .map(|s| s.height.get() as f32)
                    .unwrap_or(DEFAULT_BANNER_MESH_HEIGHT.value()),
            ),
        );
        if !main.state.banners.plugin_instances().any(|id| id == iid) {
            mgr.close_banner_instance(iid, BannerCloseReason::HostShutdown);
            return Err("banner.open: target queue is full".into());
        }
        main.mark_dirty();
        Ok(iid)
    }

    /// A hidden tab remains live. Only loss of the node or of surface ownership ends its lane.
    pub(crate) fn close_gone_plugin_banners(&mut self) {
        for (wid, view) in &mut self.view.views {
            let (Some(main), Some(engine)) = (view.as_main_mut(), self.engines.window_engine(*wid))
            else {
                continue;
            };
            if main.state.banners.retain_scopes(|scope| match *scope {
                BannerScope::View => true,
                BannerScope::Workspace(id) => engine.node_of_workspace(id).is_some(),
                BannerScope::Pane(id) => engine.node_of_pane(id).is_some(),
                BannerScope::Tab(id) => engine.node_of_tab(id).is_some(),
                BannerScope::Surface(id) => engine.has_surface(id),
            }) {
                main.mark_dirty();
            }
        }
        let Some(mgr) = self.plugin_manager.as_mut() else {
            return;
        };
        let retired = mgr.take_retired_banners();
        for (wid, id) in retired {
            self.remove_banner_from_window(wid, id);
        }
        let Some(mgr) = self.plugin_manager.as_ref() else {
            return;
        };
        let gone: Vec<_> = mgr
            .banner_instances()
            .filter_map(|(id, b)| {
                let live = self.engines().windows().any(|(wid, engine)| {
                    u64::from(wid) == b.window
                        && owner(&engine, b.target, Some(&b.plugin_id)).is_some()
                });
                (!live).then_some(id)
            })
            .collect();
        for id in gone {
            self.close_plugin_banner(id, BannerCloseReason::ScopeGone);
        }
    }

    pub(crate) fn close_plugin_banner(
        &mut self,
        instance_id: u64,
        reason: BannerCloseReason,
    ) -> bool {
        let Some(mgr) = self.plugin_manager.as_mut() else {
            return false;
        };
        let window = mgr
            .banner_instances()
            .find(|(id, _)| *id == instance_id)
            .map(|(_, b)| b.window);
        mgr.close_banner_instance(instance_id, reason);
        window.is_some_and(|wid| self.remove_banner_from_window(wid, instance_id))
    }

    fn remove_banner_from_window(&mut self, window: u64, instance_id: u64) -> bool {
        self.view
            .views
            .iter_mut()
            .find(|(wid, _)| u64::from(**wid) == window)
            .and_then(|(_, view)| view.as_main_mut())
            .is_some_and(|main| {
                main.state
                    .plugin_mesh_banner_pending_repaint
                    .remove(&instance_id);
                let removed = main.state.banners.close_by_instance(instance_id);
                if removed {
                    main.mark_dirty();
                }
                removed
            })
    }

    pub(crate) fn plugin_owns_banner(&self, plugin_id: &str, instance_id: u64) -> bool {
        self.plugin_manager.as_ref().is_some_and(|m| {
            m.banner_instances()
                .any(|(iid, b)| iid == instance_id && b.plugin_id == plugin_id)
        })
    }
}
