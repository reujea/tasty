//! 방문 기록에서 불러온 로컬 문서에 현재 허용 상태를 다시 적용한다.

use objc2::MainThreadMarker;
use objc2_foundation::NSString;

use super::PlatformWebView;

impl PlatformWebView {
    /// WebKit can restore a previously allowed page without requesting its resources again.
    /// Hide the document before caching it, then reload the same history entry through the
    /// current gate. A fresh navigation and a same-document fragment change do neither.
    pub(super) fn reload_restored_html(&self) {
        use objc2_web_kit::{WKContentWorld, WKUserScript, WKUserScriptInjectionTime};
        let mtm = MainThreadMarker::new().expect("WebKit runs on the main thread");
        let source = NSString::from_str(
            r#"
            window.addEventListener("pagehide", event => {
                if (event.isTrusted && event.persisted && document.documentElement) {
                    document.documentElement.style.setProperty("display", "none", "important");
                }
            }, true);
            window.addEventListener("pageshow", event => {
                if (event.isTrusted && event.persisted) window.location.reload();
            }, true);
        "#,
        );
        // SAFETY: WebKit retains the script on the main thread in the isolated client world.
        #[allow(clippy::multiple_unsafe_ops_per_block)]
        unsafe {
            let script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                mtm.alloc(),
                &source,
                WKUserScriptInjectionTime::AtDocumentStart,
                true,
                &WKContentWorld::defaultClientWorld(mtm),
            );
            self.webview
                .configuration()
                .userContentController()
                .addUserScript(&script);
        }
    }
}
