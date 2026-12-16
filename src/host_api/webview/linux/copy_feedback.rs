//! A DOM event alone can be cancelled, and an owner change alone may be another app.
//! Correlate both on the GTK thread without reading the clipboard or changing its formats.
use gtk::glib::{SignalHandlerId, prelude::ObjectExt};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

const WINDOW: Duration = Duration::from_millis(250);

#[derive(Default)]
struct Signals {
    pending: Option<bool>,
    owner: Option<Instant>,
    event: Option<(Instant, bool)>,
}

#[derive(Clone, Default)]
pub(super) struct Evidence(Rc<RefCell<Signals>>, Option<Rc<dyn Fn()>>);

impl Signals {
    fn correlate(&mut self) -> bool {
        let (Some(owner), Some((event, cut))) = (self.owner, self.event) else {
            return false;
        };
        if owner.max(event).duration_since(owner.min(event)) <= WINDOW {
            self.pending = Some(cut);
            self.owner = None;
            self.event = None;
            return true;
        }
        false
    }
}

impl Evidence {
    pub(super) fn with_wake(wake: impl Fn() + 'static) -> Self {
        Self(Rc::default(), Some(Rc::new(wake)))
    }
    fn notify(&self, mut state: std::cell::RefMut<'_, Signals>) {
        if state.correlate()
            && let Some(wake) = &self.1
        {
            drop(state);
            wake();
        }
    }
    fn changed(&self) {
        let mut state = self.0.borrow_mut();
        state.owner = Some(Instant::now());
        self.notify(state);
    }

    pub(super) fn observed(&self, cut: bool) {
        let mut state = self.0.borrow_mut();
        state.event = Some((Instant::now(), cut));
        self.notify(state);
    }
    pub(super) fn clear(&self) {
        *self.0.borrow_mut() = Signals::default();
    }
    pub(super) fn take(&self) -> Option<bool> {
        self.0.borrow_mut().pending.take()
    }
}

pub(super) struct Watch(gtk::Clipboard, Option<SignalHandlerId>);
impl Watch {
    pub(super) fn install(evidence: Evidence) -> Self {
        let clipboard = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
        let handler = clipboard.connect_local("owner-change", false, move |_| {
            evidence.changed();
            None
        });
        Self(clipboard, Some(handler))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(handler) = self.1.take() {
            self.0.disconnect(handler);
        }
    }
}

pub(super) fn install_page_feedback(
    webview: &webkit2gtk::WebView,
    feedback: &super::super::copy_feedback::Feedback,
    wake: impl Fn() + Copy + 'static,
) {
    use webkit2gtk::{
        UserContentInjectedFrames, UserContentManagerExt, UserScript, UserScriptInjectionTime,
        WebViewExt,
    };
    let Some(manager) = WebViewExt::user_content_manager(webview) else {
        return;
    };
    for name in ["tastyCopy", "tastyCut"] {
        let queued = feedback.clone();
        manager.connect_script_message_received(Some(name), move |_, _| {
            if queued.report(name) {
                wake();
            }
        });
        if !manager.register_script_message_handler(name) {
            tracing::warn!("WebView: could not register {name}");
            return;
        }
    }
    manager.add_script(&UserScript::new(
        &super::super::copy_feedback::script(),
        UserContentInjectedFrames::AllFrames,
        UserScriptInjectionTime::Start,
        &[],
        &[],
    ));
    let queued = feedback.clone();
    webview.connect_load_changed(move |_, event| {
        if event == webkit2gtk::LoadEvent::Committed {
            queued.clear();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requires_both_signals_in_either_order_and_reports_once() {
        let events = Evidence::default();
        events.observed(true);
        assert_eq!(events.take(), None);
        events.changed();
        assert_eq!(events.take(), Some(true));
        assert_eq!(events.take(), None);
        events.changed();
        assert_eq!(events.take(), None);
        events.observed(false);
        assert_eq!(events.take(), Some(false));
    }
    #[test]
    fn an_old_or_retired_event_cannot_trigger_a_later_toast() {
        let events = Evidence::default();
        events.0.borrow_mut().owner = Some(tasty_utils::test_wait::ago(WINDOW * 2));
        events.observed(false);
        assert_eq!(events.take(), None);
        events.clear();
        events.changed();
        assert_eq!(events.take(), None);
    }
}
