//! Per-view, notification-only WKScriptMessage handlers.
use super::*;
use objc2_web_kit::{WKUserScript, WKUserScriptInjectionTime};

pub(super) fn install(view: &WKWebView, delegate: &NavDelegate, mtm: MainThreadMarker) {
    let source = NSString::from_str(&super::super::copy_feedback::script());
    // SAFETY: the controller belongs to this view and is configured on the main thread.
    let config = unsafe { view.configuration() };
    // SAFETY: the configuration retains this controller.
    let controller = unsafe { config.userContentController() };
    for name in ["tastyCopy", "tastyCut"] {
        let name = NSString::from_str(name);
        // SAFETY: each name is registered once on the view's private controller.
        unsafe {
            controller.addScriptMessageHandler_name(ProtocolObject::from_ref(delegate), &name)
        };
    }
    // SAFETY: the script is initialized once on the main thread, before first load.
    let script = unsafe {
        WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
            mtm.alloc(),
            &source,
            WKUserScriptInjectionTime::AtDocumentStart,
            false,
        )
    };
    // SAFETY: the controller retains the script for future documents.
    unsafe { controller.addUserScript(&script) };
}

impl super::PlatformWebView {
    pub(crate) fn take_copy_feedback(&self) -> Option<bool> {
        self._nav_delegate.ivars().page_feedback.take()
    }
}
