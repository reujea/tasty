use super::{AppEvent, DeferredEvent, MAX_EVENTS, PublicationInputs};
use std::time::{Duration, Instant};
use winit::event::{Ime, WindowEvent};
use winit::window::WindowId;

fn repaint(window_id: WindowId) -> DeferredEvent {
    DeferredEvent::App(AppEvent::EguiRepaint { window_id })
}

fn input(window: WindowId) -> DeferredEvent {
    DeferredEvent::Window {
        window,
        event: WindowEvent::Ime(Ime::Commit("a".into())),
        target: None,
    }
}

#[test]
fn repaint_burst_reserves_only_one_slot_per_window() {
    let mut queue = PublicationInputs::default();
    let first = WindowId::from(1);
    let second = WindowId::from(2);
    assert!(queue.push(repaint(first)).is_ok());
    assert!(queue.push(input(first)).is_ok());
    for _ in 0..MAX_EVENTS * 10 {
        assert!(queue.push(repaint(first)).is_ok());
        assert!(queue.push(repaint(second)).is_ok());
    }
    assert!(
        matches!(queue.pop(), Some(DeferredEvent::App(AppEvent::EguiRepaint { window_id })) if window_id == first)
    );
    assert!(matches!(
        queue.pop(),
        Some(DeferredEvent::Window {
            event: WindowEvent::Ime(_),
            ..
        })
    ));
    assert!(
        matches!(queue.pop(), Some(DeferredEvent::App(AppEvent::EguiRepaint { window_id })) if window_id == second)
    );
    assert!(queue.pop().is_none());
    assert_eq!(queue.bytes, 0);
    assert_eq!(queue.rejected, 0);
}

#[test]
fn timed_repaint_keeps_earliest_deadline_alongside_immediate_request() {
    let mut queue = PublicationInputs::default();
    let window_id = WindowId::from(1);
    let now = Instant::now();
    assert!(queue.push(repaint(window_id)).is_ok());
    for delay in [3, 1, 2] {
        assert!(
            queue
                .push(DeferredEvent::App(AppEvent::EguiRepaintAfter {
                    window_id,
                    at: now + Duration::from_secs(delay),
                }))
                .is_ok()
        );
    }
    assert!(matches!(
        queue.pop(),
        Some(DeferredEvent::App(AppEvent::EguiRepaint { .. }))
    ));
    assert!(
        matches!(queue.pop(), Some(DeferredEvent::App(AppEvent::EguiRepaintAfter { at, .. })) if at == now + Duration::from_secs(1))
    );
    assert!(queue.pop().is_none());
}

#[test]
fn only_lost_input_triggers_the_input_warning() {
    let mut queue = PublicationInputs::default();
    let window = WindowId::from(1);
    for _ in 0..MAX_EVENTS {
        assert!(queue.push(input(window)).is_ok());
    }
    assert!(queue.push(repaint(window)).is_err());
    assert!(
        queue
            .push(DeferredEvent::App(AppEvent::SessionOutputReady))
            .is_err()
    );
    assert_eq!(queue.rejected, 0);
    assert!(queue.rejected_windows.is_empty());
    assert!(queue.push(input(window)).is_err());
    assert_eq!(queue.rejected, 1);
    assert!(queue.rejected_windows.contains(&window));
}
