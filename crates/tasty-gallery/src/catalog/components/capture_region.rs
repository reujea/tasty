//! The sampler uses synthetic pictures only. Windows draws the live picker in WinForms.
use crate::catalog::{
    self,
    spec::{self, StageVariant},
};
use crate::i18n::t;
use tasty_type_appearance::theme::Theme;
use tasty_type_geometry::length::LogicalPx;
use tasty_ui_widgets::{CaptureInks, Ground, KbdKey, kbd_parts_at};

pub fn section() -> catalog::Section {
    catalog::section(
        "captureregion",
        "Capture region select",
        vec![
            catalog::spec(
                "capture-region-select",
                "Drag to choose the crop",
                Some("Click or drag below the minimum to keep the idle state."),
                interactive,
            ),
            catalog::spec(
                "capture-region-fit",
                "Fit and center the source picture",
                None,
                fit,
            ),
            catalog::spec(
                "capture-region-any-picture",
                "Selection edges on light, dark and patterned pixels",
                None,
                contrast,
            ),
        ],
    )
}

const WIDTH: LogicalPx = LogicalPx(640.);
const HEIGHT: LogicalPx = LogicalPx(300.);

fn interactive(ui: &mut egui::Ui, theme: &Theme) {
    spec::stage(ui, theme, StageVariant::Column, |ui| {
        sample(ui, theme, egui::vec2(3840., 2160.), false, false);
        sample(ui, theme, egui::vec2(3840., 2160.), true, false);
    });
}
fn fit(ui: &mut egui::Ui, theme: &Theme) {
    spec::stage(ui, theme, StageVariant::Column, |ui| {
        for size in [egui::vec2(2160., 3840.), egui::vec2(240., 135.)] {
            sample(ui, theme, size, true, false);
        }
    });
}
fn contrast(ui: &mut egui::Ui, theme: &Theme) {
    spec::stage(ui, theme, StageVariant::Solo, |ui| {
        sample(ui, theme, egui::vec2(3840., 2160.), true, true);
    });
}

fn sample(ui: &mut egui::Ui, theme: &Theme, image: egui::Vec2, selected: bool, pattern: bool) {
    let inks = CaptureInks::for_theme(theme).expect("capture tokens");
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(WIDTH.value().min(ui.available_width()), HEIGHT.value()),
        egui::Sense::drag(),
    );
    let painter = ui.painter_at(rect);
    let mut band = rect;
    band.set_height(theme.capture_band_height().value());
    let mut area = rect;
    area.min.y = band.bottom();
    area = area.shrink(theme.capture_stage_inset().value());
    let scale = (area.width() / image.x)
        .min(area.height() / image.y)
        .min(1.);
    let picture = egui::Rect::from_center_size(area.center(), (image * scale).round());
    painter.rect_filled(rect, 0., theme.bg_app().to_egui());
    painter.rect_filled(band, 0., theme.bg_sidebar().to_egui());
    painter.hline(
        band.x_range(),
        band.bottom(),
        (
            theme.border_width.value(),
            theme.separator.to_egui_premultiplied(),
        ),
    );
    painter.rect_filled(
        picture.expand(theme.border_width.value()),
        0.,
        theme.border_frame().to_egui(),
    );
    painter.rect_filled(picture, 0., inks.dark.to_egui());
    let edge = theme.capture_edge_width().value();
    if !pattern {
        desktop(&painter, picture, inks.dark.to_egui());
    } else {
        let step = theme.capture_min_drag().value();
        let mut x = picture.center().x;
        while x < picture.right() {
            painter.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(x, picture.top()),
                    egui::pos2((x + step).min(picture.right()), picture.bottom()),
                ),
                0.,
                inks.light.to_egui(),
            );
            x += step * 2.;
        }
        painter.rect_filled(
            egui::Rect::from_min_max(
                picture.left_top(),
                egui::pos2(picture.left() + picture.width() / 3., picture.bottom()),
            ),
            0.,
            inks.light.to_egui(),
        );
    }
    let selection = if response.dragged() {
        ui.input(|i| i.pointer.press_origin().zip(i.pointer.interact_pos()))
            .map(|(a, b)| egui::Rect::from_two_pos(a, b).intersect(picture))
    } else {
        selected.then(|| {
            egui::Rect::from_min_size(
                picture.min + picture.size() * egui::vec2(0.24, 0.22),
                picture.size() * egui::vec2(0.44, 0.48),
            )
        })
    }
    .filter(|s| s.width().min(s.height()) >= theme.capture_min_drag().value());
    let dim = inks
        .dim
        .with_alpha((inks.opacity * 255.).round() as u8)
        .to_egui();
    if let Some(sel) = selection {
        let shade = |x: std::ops::RangeInclusive<f32>, y: std::ops::RangeInclusive<f32>| {
            painter.rect_filled(egui::Rect::from_x_y_ranges(x, y), 0., dim);
        };
        shade(picture.left()..=picture.right(), picture.top()..=sel.top());
        shade(
            picture.left()..=picture.right(),
            sel.bottom()..=picture.bottom(),
        );
        shade(picture.left()..=sel.left(), sel.top()..=sel.bottom());
        shade(sel.right()..=picture.right(), sel.top()..=sel.bottom());
        painter.rect_stroke(
            sel.expand(edge),
            0.,
            (edge, inks.light.to_egui()),
            egui::StrokeKind::Outside,
        );
        painter.rect_stroke(
            sel,
            0.,
            (edge, inks.dark.to_egui()),
            egui::StrokeKind::Outside,
        );
    } else {
        painter.rect_filled(picture, 0., dim);
    }
    let pad = theme.spacing_sm.value();
    let gap = theme.spacing_md.value();
    let y = band.center().y;
    let body = egui::FontId::proportional(theme.font_size_body.value());
    let cancel = painter.text(
        egui::pos2(band.right() - pad, y),
        egui::Align2::RIGHT_CENTER,
        t("button.cancel"),
        body.clone(),
        theme.text_secondary().to_egui(),
    );
    let right = cancel.left() - pad;
    let mut x = right
        - kbd_parts_at(ui, theme, &[KbdKey::Text("Esc")], right, y, Ground::Panel).value()
        - gap;
    let hint = if let Some(sel) = selection {
        let px = sel.size() / picture.size() * image;
        x = painter
            .text(
                egui::pos2(x, y),
                egui::Align2::RIGHT_CENTER,
                format!("{:.0} × {:.0}", px.x, px.y),
                egui::FontId::monospace(body.size),
                theme.text_primary().to_egui(),
            )
            .left()
            - gap;
        t("screenshot_region.hint_dragging")
    } else {
        t("screenshot_region.hint_idle")
    };
    let text =
        egui::Rect::from_min_max(band.min + egui::vec2(pad, 0.), egui::pos2(x, band.bottom()));
    let mut label = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    label.add(
        egui::Label::new(
            egui::RichText::new(hint)
                .font(body)
                .color(theme.text_primary().to_egui()),
        )
        .truncate(),
    );
}

// Ratios from the capture-region gallery's two sample terminal windows.
// Picture colors stay independent of the surrounding picker theme.
fn desktop(painter: &egui::Painter, picture: egui::Rect, bed: egui::Color32) {
    let theme = tasty_themes::mocha_fallback();
    let part = |r: egui::Rect, x, y, w, h| {
        egui::Rect::from_min_size(
            r.min + r.size() * egui::vec2(x, y),
            r.size() * egui::vec2(w, h),
        )
    };
    painter.rect_filled(picture, 0., theme.bg_panel().to_egui());
    let windows = if picture.height() > picture.width() {
        [(0.08, 0.04, 0.84, 0.38), (0.08, 0.54, 0.84, 0.38)]
    } else {
        [(0.06, 0.10, 0.56, 0.66), (0.48, 0.28, 0.46, 0.62)]
    };
    for (x, y, w, h) in windows {
        let win = part(picture, x, y, w, h);
        painter.rect_filled(win, 0., bed);
        painter.rect_filled(part(win, 0., 0., 1., 0.10), 0., theme.bg_app().to_egui());
        painter.rect_filled(
            part(win, 0., 0.10, 0.22, 0.90),
            0.,
            theme.bg_sidebar().to_egui(),
        );
        for (i, width) in [0.14, 0.10, 0.12].into_iter().enumerate() {
            painter.rect_filled(
                part(win, 0.04, 0.18 + i as f32 * 0.10, width, 0.04),
                0.,
                theme.text_secondary().to_egui(),
            );
        }
        for (i, width) in [0.52, 0.38, 0.60, 0.28, 0.46].into_iter().enumerate() {
            painter.rect_filled(
                part(win, 0.27, 0.20 + i as f32 * 0.10, width, 0.04),
                0.,
                theme.accent_success().to_egui(),
            );
        }
    }
}
