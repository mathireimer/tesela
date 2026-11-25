//! The app's look: colour roles, type scale and a small set of drawn line
//! icons (one stroke, one size, the text colour).
//!
//! Direction (see docs/DESIGN.md): the map is the bright spot; everything around
//! it is a quiet graphite frame so block colours read true. Amber is the
//! only accent and means "act here" (primary button, progress, selection).

use egui::{Color32, FontFamily, FontId, Pos2, Rect, Shape, Stroke, TextStyle, Vec2};

// Colour roles.
pub const BG: Color32 = Color32::from_rgb(0x23, 0x22, 0x20); // window frame
pub const SURFACE: Color32 = Color32::from_rgb(0x2D, 0x2B, 0x28); // toolbar, panel
pub const RAISED: Color32 = Color32::from_rgb(0x3A, 0x37, 0x33); // hover, selected row
pub const FIELD: Color32 = Color32::from_rgb(0x1A, 0x19, 0x17); // text fields
pub const LINE: Color32 = Color32::from_rgb(0x46, 0x43, 0x3E); // the few separators
pub const TEXT: Color32 = Color32::from_rgb(0xEC, 0xE9, 0xE3); // 13.6:1 on SURFACE
pub const TEXT_DIM: Color32 = Color32::from_rgb(0xB0, 0xAB, 0xA2); // 7.0:1 on SURFACE
pub const TEXT_OFF: Color32 = Color32::from_rgb(0x7C, 0x77, 0x6F); // disabled only
pub const ACCENT: Color32 = Color32::from_rgb(0xE8, 0xA8, 0x3E); // amber
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x1E, 0x1C, 0x19);
pub const WARN_BG: Color32 = Color32::from_rgb(0x4A, 0x3B, 0x1E);
pub const DANGER: Color32 = Color32::from_rgb(0xE5, 0x6B, 0x55);
pub const GOOD: Color32 = Color32::from_rgb(0x6F, 0xBF, 0x84); // shrank, safe to remove

// Type scale: 11 / 13 / 16 / 22, two weights (regular, strong).
pub const SMALL: f32 = 11.0;
pub const BODY: f32 = 13.0;
pub const TITLE: f32 = 16.0;
pub const DISPLAY: f32 = 22.0;

// Spacing scale.
pub const S1: f32 = 4.0;
pub const S2: f32 = 8.0;
pub const S3: f32 = 12.0;
pub const S4: f32 = 16.0;
pub const S6: f32 = 24.0;

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = SURFACE;
    v.window_fill = SURFACE;
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = RAISED;
    v.override_text_color = Some(TEXT);
    v.window_stroke = Stroke::new(1.0_f32, LINE);
    v.selection.bg_fill = Color32::from_rgb(0x6B, 0x4E, 0x1E);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    v.hyperlink_color = ACCENT;
    v.warn_fg_color = ACCENT;
    v.error_fg_color = DANGER;
    let r = egui::CornerRadius::same(5);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_DIM);
    v.widgets.inactive.weak_bg_fill = RAISED;
    v.widgets.inactive.bg_fill = RAISED;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x4A, 0x46, 0x40);
    v.widgets.hovered.bg_fill = Color32::from_rgb(0x4A, 0x46, 0x40);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x5C, 0x57, 0x50));
    v.widgets.active.weak_bg_fill = Color32::from_rgb(0x55, 0x50, 0x49);
    v.widgets.active.bg_fill = Color32::from_rgb(0x55, 0x50, 0x49);
    v.slider_trailing_fill = true;
    ctx.set_visuals(v);

    ctx.style_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::new(SMALL, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(BODY, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(BODY, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(TITLE, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = Vec2::new(S2, 6.0);
        s.spacing.button_padding = Vec2::new(10.0, 4.0);
        s.spacing.interact_size.y = 24.0;
    });
}

/// A wide primary button in the accent colour (one per screen).
pub fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.to_string()).strong().color(ON_ACCENT)).fill(ACCENT).min_size(Vec2::new(96.0, 28.0))
}

/// The primary button while it cannot act yet: plain, not a faded accent.
pub fn quiet(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.to_string()).color(TEXT_DIM)).fill(RAISED).min_size(Vec2::new(96.0, 28.0))
}

/// Primary when it can act, quiet otherwise.
pub fn action(ui: &mut egui::Ui, ok: bool, text: &str) -> egui::Response {
    ui.add_enabled(ok, if ok { primary(text) } else { quiet(text) })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Plus,
    Minus,
    Reset,
    Up,
    Down,
    Open,
    Eye,
    Trash,
    Rescan,
    Info,
    Folder,
    Clean,
    Clock,
    Close,
    Search,
}

/// Draw `icon` inside `r` with a 1.6 pt line in `c`.
pub fn paint_icon(p: &egui::Painter, r: Rect, icon: Icon, c: Color32) {
    let s = Stroke::new(1.6_f32, c);
    let k = r.width().min(r.height()) / 18.0;
    let o = r.center() - Vec2::splat(9.0 * k);
    let pt = |x: f32, y: f32| Pos2::new(o.x + x * k, o.y + y * k);
    let line = |a: (f32, f32), b: (f32, f32)| {
        p.line_segment([pt(a.0, a.1), pt(b.0, b.1)], s);
    };
    let arc = |cx: f32, cy: f32, rad: f32, from: f32, to: f32| {
        let n = 24;
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| {
                let a = from + (to - from) * i as f32 / n as f32;
                pt(cx + rad * a.cos(), cy + rad * a.sin())
            })
            .collect();
        p.add(Shape::line(pts, s));
    };
    use std::f32::consts::PI;
    match icon {
        Icon::Plus => {
            line((4.0, 9.0), (14.0, 9.0));
            line((9.0, 4.0), (9.0, 14.0));
        }
        Icon::Minus => {
            line((4.0, 9.0), (14.0, 9.0));
        }
        Icon::Reset => {
            arc(9.0, 9.5, 5.5, -PI * 0.9, PI * 0.75);
            line((3.6, 8.3), (3.4, 4.6));
            line((3.6, 8.3), (7.1, 7.6));
        }
        Icon::Rescan => {
            // A circle with a clear gap, the arrowhead on its open end.
            arc(9.0, 9.5, 6.0, -PI * 0.15, PI * 1.35);
            line((14.8, 7.8), (15.6, 3.6));
            line((14.8, 7.8), (11.0, 6.4));
        }
        Icon::Up => {
            line((4.5, 11.5), (9.0, 6.5));
            line((9.0, 6.5), (13.5, 11.5));
        }
        Icon::Down => {
            line((4.5, 6.5), (9.0, 11.5));
            line((9.0, 11.5), (13.5, 6.5));
        }
        Icon::Open => {
            p.add(Shape::line(vec![pt(8.0, 4.0), pt(3.5, 4.0), pt(3.5, 14.5), pt(14.0, 14.5), pt(14.0, 10.0)], s));
            line((8.5, 9.5), (15.0, 3.0));
            line((10.5, 3.0), (15.0, 3.0));
            line((15.0, 3.0), (15.0, 7.5));
        }
        Icon::Eye => {
            arc(9.0, 13.5, 8.0, -PI * 0.83, -PI * 0.17);
            arc(9.0, 4.5, 8.0, PI * 0.17, PI * 0.83);
            p.circle_stroke(pt(9.0, 9.0), 2.2 * k, s);
        }
        Icon::Trash => {
            line((3.0, 4.5), (15.0, 4.5));
            p.add(Shape::line(vec![pt(7.0, 4.5), pt(7.0, 2.8), pt(11.0, 2.8), pt(11.0, 4.5)], s));
            p.add(Shape::line(vec![pt(4.5, 4.5), pt(5.5, 15.5), pt(12.5, 15.5), pt(13.5, 4.5)], s));
            line((7.6, 7.5), (7.9, 12.8));
            line((10.4, 7.5), (10.1, 12.8));
        }
        Icon::Info => {
            p.circle_stroke(pt(9.0, 9.0), 7.0 * k, s);
            line((9.0, 8.0), (9.0, 13.0));
            p.circle_filled(pt(9.0, 5.4), 1.0 * k, c);
        }
        Icon::Clean => {
            // A broom: handle and fanned bristles.
            line((15.0, 2.5), (9.5, 9.0));
            p.add(Shape::closed_line(vec![pt(9.5, 8.0), pt(12.0, 10.5), pt(9.0, 15.5), pt(3.0, 13.5), pt(6.0, 9.0)], s));
            line((6.4, 14.4), (8.6, 11.0));
            line((4.6, 12.0), (7.0, 10.6));
        }
        Icon::Clock => {
            p.circle_stroke(pt(9.0, 9.0), 7.0 * k, s);
            line((9.0, 5.0), (9.0, 9.0));
            line((9.0, 9.0), (12.0, 11.0));
        }
        Icon::Close => {
            line((5.0, 5.0), (13.0, 13.0));
            line((13.0, 5.0), (5.0, 13.0));
        }
        Icon::Search => {
            p.circle_stroke(pt(7.5, 7.5), 4.6 * k, s);
            line((11.0, 11.0), (15.0, 15.0));
        }
        Icon::Folder => {
            p.add(Shape::closed_line(vec![pt(2.5, 4.5), pt(7.0, 4.5), pt(8.5, 6.0), pt(15.5, 6.0), pt(15.5, 14.0), pt(2.5, 14.0)], s));
        }
    }
}
