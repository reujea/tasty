//! plugin webview 페이지의 우클릭 메뉴. 페이지는 OS 우클릭을 소유 plugin 에 넘기고, plugin 이
//! `webview.context_menu` 로 이 메뉴를 연다(`src/app/dispatch/plugin_webview_menu.rs`).
//! 항목은 surface ID 복사와, terminal 메뉴와 같은 "서피스 이동" · "서피스를 이곳으로 이동"이다
//! (`move_menu.rs`). 명세: docs/dev-guide/context-menu.md.
//!
//! 복사가 되면 host 토스트를 띄우지 않는다. 토스트 카드가 겹친 webview 는 토스트가 닫힐 때까지 통째로
//! 숨겨지기 때문이다(`webview_sync::hidden_under_toast`). 대신 고른 결과를 소유 plugin 에 보내 페이지
//! 안에서 알리게 한다. 클립보드 쓰기가 실패하면 그 오류는 host 토스트로 알린다. "서피스 이동"의 잘라냄
//! 알림도 같은 까닭으로 host 토스트 대신 plugin 에 보낸다.

use crate::runtime::engine_read::EngineRead;
use crate::state::PendingNativeMenu;

use super::MainView;
use super::move_menu::SurfaceMove;

const ITEM_COPY_SURFACE_ID: u32 = 1;

impl MainView {
    pub(super) fn handle_webview_native_menu(
        &mut self,
        engine: &EngineRead<'_>,
        pending: PendingNativeMenu,
    ) {
        use crate::platform::native_menu::MenuItem;
        let PendingNativeMenu::WebviewSurface {
            surface_id,
            plugin_id,
            page_x,
            page_y,
            x,
            y,
        } = pending
        else {
            return;
        };
        let mut items = vec![MenuItem::new(
            ITEM_COPY_SURFACE_ID,
            crate::i18n::t("terminal_context_menu.copy_surface_id"),
        )];
        items.push(MenuItem::separator());
        self.push_surface_move_items(&mut items);
        self.open_native_menu(engine, x, y, &items, move |this, engine, result| {
            // 메뉴가 열려 있는 동안 대상 surface 가 닫혔을 수 있다.
            if !engine.has_surface(surface_id) {
                return;
            }
            let payload = match result {
                Some(ITEM_COPY_SURFACE_ID) => {
                    let copied = match this.clipboard.set_text(&surface_id.to_string()) {
                        Ok(()) => true,
                        Err(e) => {
                            this.state.clipboard_error_toast(
                                &e,
                                crate::adapters::ui::ToastScope::Surface(surface_id),
                            );
                            false
                        }
                    };
                    selected_payload(surface_id, ITEM_NAME_COPY, Some(copied), page_x, page_y)
                }
                Some(item) => match this.choose_surface_move(surface_id, item) {
                    Some(SurfaceMove::Cut) => {
                        selected_payload(surface_id, ITEM_NAME_MOVE, None, page_x, page_y)
                    }
                    Some(SurfaceMove::Moved) => {
                        selected_payload(surface_id, ITEM_NAME_MOVE_HERE, None, page_x, page_y)
                    }
                    None => return,
                },
                None => return,
            };
            crate::shortcuts::send_app_event(
                &this.proxy,
                crate::AppEvent::WebviewMenuChosen { plugin_id, payload },
            );
        });
    }
}

/// plugin 에 보내는 항목 이름.
const ITEM_NAME_COPY: &str = "copy_surface_id";
const ITEM_NAME_MOVE: &str = "move_surface";
const ITEM_NAME_MOVE_HERE: &str = "move_surface_here";

/// 고른 결과. `copied` 는 복사 항목에만 싣는다.
fn selected_payload(
    surface_id: u32,
    item: &str,
    copied: Option<bool>,
    x: f32,
    y: f32,
) -> serde_json::Value {
    let mut v = serde_json::json!({
        "surface_id": surface_id,
        "item": item,
        "x": x,
        "y": y,
    });
    if let Some(copied) = copied {
        v["copied"] = serde_json::Value::Bool(copied);
    }
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_selection_names_the_item_and_returns_the_page_point() {
        assert_eq!(
            super::selected_payload(7, super::ITEM_NAME_COPY, Some(true), 12.0, 30.5),
            serde_json::json!({ "surface_id": 7, "item": "copy_surface_id", "copied": true, "x": 12.0, "y": 30.5 })
        );
    }

    #[test]
    fn a_move_selection_carries_no_copied_flag() {
        assert_eq!(
            super::selected_payload(7, super::ITEM_NAME_MOVE, None, 1.0, 2.0),
            serde_json::json!({ "surface_id": 7, "item": "move_surface", "x": 1.0, "y": 2.0 })
        );
        assert_eq!(super::ITEM_NAME_MOVE_HERE, "move_surface_here");
    }
}
