//! Colours and the dark look: the lilac palette. Charcoal background (#171717), #1F1F1F
//! surfaces, #EDEDED text, and pastel purples of different depths for ready, buttons and hairlines.
//! A pastel mint is the second accent (running, online, addresses, switches on, success).
//! Warnings and errors keep a soft amber and rose so problems still stand out.

use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Visuals};

pub const BG: Color32 = Color32::from_rgb(0x17, 0x17, 0x17);
pub const BG2: Color32 = Color32::from_rgb(0x1B, 0x1B, 0x1B);
pub const PANEL: Color32 = Color32::from_rgb(0x1F, 0x1F, 0x1F);
pub const CARD: Color32 = Color32::from_rgb(0x1F, 0x1F, 0x1F);
pub const CARD_HI: Color32 = Color32::from_rgb(0x28, 0x26, 0x2F);
/// Hairline: the deepest purple.
pub const LINE: Color32 = Color32::from_rgb(0x3D, 0x35, 0x52);
pub const TEXT: Color32 = Color32::from_rgb(0xED, 0xED, 0xED);
pub const MUTED: Color32 = Color32::from_rgb(0x9D, 0x99, 0xA9);
pub const FAINT: Color32 = Color32::from_rgb(0x62, 0x5D, 0x6E);
pub const BLUE: Color32 = Color32::from_rgb(0xB5, 0xA3, 0xF2);
/// Ready: the middle purple.
pub const INDIGO: Color32 = Color32::from_rgb(0xA5, 0x92, 0xE8);
/// Live: the lightest purple.
pub const PURPLE: Color32 = Color32::from_rgb(0xCD, 0xBB, 0xFF);
pub const CYAN: Color32 = Color32::from_rgb(0xDE, 0xD3, 0xFF);
/// "Running / OK / online": the pastel mint.
pub const GREEN: Color32 = MINT;
/// The second accent, about a third of the colour on screen: running and online states,
/// addresses you copy, switches that are on, the selected page, success.
pub const MINT: Color32 = Color32::from_rgb(0xA8, 0xDC, 0xC9);
pub const AMBER: Color32 = Color32::from_rgb(0xF2, 0xD2, 0x9B);
pub const RED: Color32 = Color32::from_rgb(0xF2, 0xA7, 0xB5);
/// Dark sunken fill for code, URLs and inputs.
pub const SUNKEN: Color32 = Color32::from_rgb(0x13, 0x13, 0x13);
/// Text on the lilac primary button.
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x17, 0x17, 0x17);

pub fn alpha(c: Color32, a: f32) -> Color32 {
    let [r, g, b, _] = c.to_array();
    Color32::from_rgba_unmultiplied(r, g, b, (a.clamp(0.0, 1.0) * 255.0) as u8)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let [ar, ag, ab, aa] = a.to_array();
    let [br, bg, bb, ba] = b.to_array();
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgba_premultiplied(l(ar, br), l(ag, bg), l(ab, bb), l(aa, ba))
}

pub fn parse_hex(s: &str) -> Color32 {
    let h = s.trim().trim_start_matches('#');
    if h.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (u8::from_str_radix(&h[0..2], 16), u8::from_str_radix(&h[2..4], 16), u8::from_str_radix(&h[4..6], 16)) {
            return Color32::from_rgb(r, g, b);
        }
    }
    INDIGO
}

pub fn apply(ctx: &egui::Context) {
    let mut v = Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = SUNKEN;
    v.faint_bg_color = CARD;
    v.code_bg_color = SUNKEN;
    v.hyperlink_color = CYAN;
    v.selection.bg_fill = alpha(INDIGO, 0.40);
    v.selection.stroke = Stroke::new(1.0f32, TEXT);
    v.window_stroke = Stroke::new(1.0f32, LINE);
    v.window_corner_radius = CornerRadius::same(14);
    v.menu_corner_radius = CornerRadius::same(10);
    let r = CornerRadius::same(9);
    v.widgets.noninteractive.bg_fill = CARD;
    v.widgets.noninteractive.weak_bg_fill = CARD;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0f32, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0f32, MUTED);
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.inactive.bg_fill = CARD_HI;
    v.widgets.inactive.weak_bg_fill = CARD_HI;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0f32, LINE);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0f32, TEXT);
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.bg_fill = Color32::from_rgb(0x30, 0x2C, 0x3C);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x30, 0x2C, 0x3C);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0f32, alpha(INDIGO, 0.8));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0f32, TEXT);
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.bg_fill = Color32::from_rgb(0x3D, 0x35, 0x52);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(0x3D, 0x35, 0x52);
    v.widgets.active.bg_stroke = Stroke::new(1.0f32, PURPLE);
    v.widgets.active.fg_stroke = Stroke::new(1.0f32, TEXT);
    v.widgets.active.corner_radius = r;
    v.widgets.open = v.widgets.active;
    ctx.set_visuals(v);

    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(10.0, 8.0);
        s.spacing.button_padding = egui::vec2(14.0, 7.0);
        s.spacing.interact_size.y = 30.0;
        s.text_styles = [
            (TextStyle::Heading, FontId::new(26.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
        ]
        .into();
    });
}
