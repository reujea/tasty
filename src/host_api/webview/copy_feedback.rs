//! Page messages are untrusted hints. A view can only request its own copy or cut toast.
use std::{cell::Cell, rc::Rc};

pub(super) fn script() -> String {
    include_str!("copy_feedback.js").replace(
        "__NATIVE_EVENTS__",
        if cfg!(target_os = "linux") {
            "false"
        } else {
            "true"
        },
    )
}

#[derive(Clone, Default)]
pub(super) struct Feedback(Rc<Cell<Option<bool>>>);

impl Feedback {
    pub(super) fn report(&self, name: &str) -> bool {
        let cut = match name {
            "tastyCopy" => false,
            "tastyCut" => true,
            _ => return false,
        };
        self.0.replace(Some(cut)).is_none()
    }

    pub(super) fn take(&self) -> Option<bool> {
        self.0.take()
    }

    pub(super) fn clear(&self) {
        self.0.set(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_view_coalesces_feedback_and_drops_it_on_navigation() {
        let first = Feedback::default();
        let second = Feedback::default();
        assert!(!first.report("tastyCopy:payload"));
        assert_eq!(first.take(), None);
        assert!(first.report("tastyCopy"));
        assert!(!first.report("tastyCut"));
        assert_eq!(second.take(), None);
        assert_eq!(first.take(), Some(true));
        assert_eq!(first.take(), None);
        first.report("tastyCut");
        first.clear();
        assert_eq!(first.take(), None);
    }
}
