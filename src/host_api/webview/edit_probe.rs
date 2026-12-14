//! The native key queue owns the press. A renderer can only answer its own pending query.
use super::WebViewEditAction;
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Run,
    Pass,
    Discard,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Probe {
    pub(crate) action: WebViewEditAction,
    document: Rc<Cell<u64>>,
    version: u64,
    deadline: Instant,
    started: Rc<Cell<bool>>,
    answer: Rc<Cell<Option<Decision>>>,
}

impl Probe {
    pub(crate) fn new(action: WebViewEditAction, document: Rc<Cell<u64>>) -> Self {
        Self {
            action,
            version: document.get(),
            document,
            deadline: Instant::now() + LIMIT,
            started: Rc::default(),
            answer: Rc::default(),
        }
    }

    pub(crate) fn source(&self) -> String {
        use WebViewEditAction::*;
        let name = match self.action {
            Copy => "copy",
            Cut => "cut",
            Paste => "paste",
            SelectAll => "selectAll",
            Undo => "undo",
            Redo => "redo",
        };
        include_str!("edit_probe.js").replace("__ACTION__", name)
    }

    pub(crate) fn reply(&self, status: &str) {
        if self.decision().is_some() {
            return;
        }
        // A script-disabled document still receives the native command once.
        self.answer.set(Some(match status {
            "pass" => Decision::Pass,
            "stale" => Decision::Discard,
            _ => Decision::Run,
        }));
    }

    pub(crate) fn decision(&self) -> Option<Decision> {
        if self.document.get() != self.version {
            return Some(Decision::Discard);
        }
        if Instant::now() >= self.deadline {
            return Some(Decision::Pass);
        }
        self.answer.get()
    }

    pub(crate) fn waiting(&self, submit: impl FnOnce(Self)) -> bool {
        if self.decision().is_none() && !self.started.replace(true) {
            submit(self.clone());
        }
        self.decision().is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replies_are_single_use_and_scoped_to_the_document() {
        let document = Rc::new(Cell::new(1));
        let probe = Probe::new(WebViewEditAction::Copy, document.clone());
        assert!(probe.source().contains("const op = \"copy\""));
        assert!(probe.waiting(|_| {}));
        assert!(probe.waiting(|_| panic!("second submission")));
        probe.reply("pass");
        probe.reply("run");
        assert_eq!(probe.decision(), Some(Decision::Pass));
        document.set(2);
        assert_eq!(probe.decision(), Some(Decision::Discard));
    }

    #[test]
    fn late_results_cannot_issue_commands_and_unknown_executes_once() {
        let mut slow = Probe::new(WebViewEditAction::Cut, Rc::default());
        slow.deadline = Instant::now();
        slow.reply("run");
        assert_eq!(slow.decision(), Some(Decision::Pass));
        let disabled = Probe::new(WebViewEditAction::Paste, Rc::default());
        assert!(!disabled.waiting(|p| p.reply("unknown")));
        assert_eq!(disabled.decision(), Some(Decision::Run));
    }
}
