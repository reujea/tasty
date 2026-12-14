//! GTK가 메뉴를 열지 못할 때만 쓴다. 항목 ID와 실행 경로는 네이티브 메뉴와 공유한다.
use super::popup::PopupAction;
use crate::platform::native_menu::MenuItem;
use crate::theme::{Theme, theme};
use tasty_ui_widgets::{TooltipPlacement, WrappedMenuRow, hover_tooltip_toward};

pub(crate) const ID: &str = "fallback_menu";
pub(crate) struct Menu {
    items: Vec<MenuItem>,
    active: Option<usize>,
    pub size: egui::Vec2,
    pub choice: Option<u32>,
}

fn row<R>(item: &MenuItem, f: impl FnOnce(WrappedMenuRow<'_>) -> R) -> R {
    let keys: Vec<_> = item
        .shortcut
        .iter()
        .flat_map(|s| s.parts.iter().map(String::as_str))
        .collect();
    f(WrappedMenuRow {
        keys: &keys,
        label: &item.label,
        has_icon: item.icon.is_some(),
    })
}

fn axis(anchor: f32, span: f32, min: f32, max: f32) -> f32 {
    let start = if anchor + span <= max {
        anchor
    } else {
        anchor - span
    };
    start.clamp(min, (max - span).max(min))
}

fn measure(ctx: &egui::Context, th: &Theme, items: &[MenuItem], bounds: egui::Rect) -> egui::Vec2 {
    let border = th.border_width.value() * 2.;
    let margin = th.popup_content_margin().value() * 2.;
    let chrome = border + margin;
    let widest = items
        .iter()
        .filter(|i| !i.is_separator())
        .map(|i| row(i, |r| r.natural_width(ctx, th)))
        .fold(0., f32::max);
    let outer = (widest + chrome)
        .clamp(
            th.fallback_menu_min_width().value(),
            th.fallback_menu_max_width().value(),
        )
        .min(bounds.width());
    let height = |width| {
        items
            .iter()
            .map(|i| {
                if i.is_separator() {
                    2. * th.spacing_xs.value()
                } else {
                    row(i, |r| r.height(ctx, th, width))
                }
            })
            .sum::<f32>()
    };
    egui::vec2(
        (outer - border).max(1.),
        (height(outer - chrome) + margin)
            .min(bounds.height() - border)
            .max(1.),
    )
}

impl Menu {
    pub fn new(ctx: &egui::Context, items: &[MenuItem], at: egui::Pos2) -> (Self, egui::Pos2) {
        let th = theme();
        let bounds = ctx
            .screen_rect()
            .shrink(th.fallback_menu_edge_margin().value());
        let size = measure(ctx, &th, items, bounds);
        let pos = egui::pos2(
            axis(at.x, size.x, bounds.left(), bounds.right()),
            axis(at.y, size.y, bounds.top(), bounds.bottom()),
        );
        (
            Self {
                items: items.to_owned(),
                active: None,
                size,
                choice: None,
            },
            pos,
        )
    }

    fn step(&mut self, down: bool) {
        let n = self.items.len();
        let start = self
            .active
            .map_or(if down { n.saturating_sub(1) } else { 0 }, |i| i);
        self.active = (1..=n)
            .map(|d| {
                if down {
                    (start + d) % n
                } else {
                    (start + n - d) % n
                }
            })
            .find(|&i| self.items[i].enabled && !self.items[i].is_separator());
    }

    pub fn draw(&mut self, ui: &mut egui::Ui) -> PopupAction {
        let th = theme();
        let mut scroll = false;
        ui.input(|input| {
            for event in &input.events {
                if let egui::Event::Key {
                    key, pressed: true, ..
                } = event
                {
                    match key {
                        egui::Key::ArrowDown | egui::Key::ArrowUp => {
                            self.step(*key == egui::Key::ArrowDown);
                            scroll = true;
                        }
                        egui::Key::Enter => {
                            self.choice = self.active.map(|i| self.items[i].id);
                            break;
                        }
                        _ => {}
                    }
                }
            }
        });
        let moved = !scroll && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
        ui.spacing_mut().item_spacing.y = 0.;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, item) in self.items.iter().enumerate() {
                    if item.is_separator() {
                        tasty_ui_widgets::menu_separator(ui, &th);
                        continue;
                    }
                    let icon = item.icon.map(|icon| {
                        move |ui: &mut egui::Ui, rect: egui::Rect, tint: egui::Color32| {
                            egui::Image::from_bytes(
                                format!("bytes://fallback-{:?}.svg", egui::Id::new(icon.svg)),
                                icon.svg.as_bytes(),
                            )
                            .tint(tint)
                            .paint_at(ui, rect);
                        }
                    });
                    let active = self.active == Some(i);
                    let response = row(item, |r| {
                        r.show(
                            ui,
                            &th,
                            icon.as_ref()
                                .map(|p| p as tasty_ui_widgets::IconPainter<'_>),
                            active,
                            item.enabled,
                        )
                    });
                    if active && scroll {
                        response.scroll_to_me(None);
                    }
                    if moved && item.enabled && response.hovered() && !active {
                        self.active = Some(i);
                        ui.ctx().request_repaint();
                    }
                    if let Some(text) = &item.tooltip {
                        hover_tooltip_toward(ui, &th, &response, text, TooltipPlacement::Right);
                    }
                    if item.enabled && response.clicked_by(egui::PointerButton::Primary) {
                        self.choice = Some(item.id);
                    }
                }
            });
        if self.choice.is_some() {
            PopupAction::Close
        } else {
            PopupAction::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wraps_and_skips_disabled_and_separators() {
        let mut m = Menu {
            items: vec![
                MenuItem::disabled(1, "a"),
                MenuItem::new(2, "b"),
                MenuItem::separator(),
                MenuItem::new(3, "c"),
            ],
            size: egui::Vec2::ZERO,
            active: None,
            choice: None,
        };
        for (down, want) in [(false, 3), (true, 1), (true, 3), (false, 1)] {
            m.step(down);
            assert_eq!(m.active, Some(want));
        }
        m.items.truncate(1);
        m.active = None;
        m.step(true);
        assert_eq!(m.active, None);
    }
    #[test]
    fn flips_then_clamps() {
        assert_eq!(axis(40., 50., 8., 92.), 40.);
        assert_eq!(axis(90., 50., 8., 92.), 40.);
        assert_eq!(axis(40., 80., 8., 92.), 8.);
    }
}
