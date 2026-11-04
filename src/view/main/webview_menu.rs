//! plugin webview 페이지의 우클릭 메뉴. 페이지는 OS 우클릭을 소유 plugin 에 넘기고, plugin 이
//! `webview.context_menu` 로 이 메뉴를 연다(`src/app/dispatch/plugin_webview_menu.rs`).
//! 항목은 surface ID 복사 하나다. 명세: docs/dev-guide/context-menu.md.

use crate::runtime::engine_read::EngineRead;

use super::MainView;

const ITEM_COPY_SURFACE_ID: u32 = 1;

impl MainView {
    pub(super) fn handle_webview_native_menu(
        &mut self,
        engine: &EngineRead<'_>,
        surface_id: u32,
        x: f32,
        y: f32,
    ) {
        use crate::platform::native_menu::MenuItem;
        let items = [MenuItem::new(
            ITEM_COPY_SURFACE_ID,
            crate::i18n::t("terminal_context_menu.copy_surface_id"),
        )];
        self.open_native_menu(engine, x, y, &items, move |this, engine, result| {
            // 메뉴가 열려 있는 동안 대상 surface 가 닫혔을 수 있다.
            if !engine.has_surface(surface_id) {
                return;
            }
            if result == Some(ITEM_COPY_SURFACE_ID) {
                this.copy_text(
                    &surface_id.to_string(),
                    false,
                    "toast.copied",
                    Vec::new(),
                    crate::adapters::ui::ToastScope::Surface(surface_id),
                );
            }
        });
    }
}
