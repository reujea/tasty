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
        events.0.borrow_mut().owner = Some(Instant::now() - WINDOW * 2);
        events.observed(false);
        assert_eq!(events.take(), None);
        events.clear();
        events.changed();
        assert_eq!(events.take(), None);
    }
}
