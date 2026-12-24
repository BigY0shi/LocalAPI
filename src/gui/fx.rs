//! Drawing helpers: animated icons, the 3D core, tilting cards, glows,
//! sparklines, switches and gradient buttons.

use super::theme::*;
use egui::epaint::{Mesh, PathShape, PathStroke};
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use std::f32::consts::{PI, TAU};

pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

pub fn glow(p: &Painter, c: Pos2, r: f32, color: Color32, strength: f32) {
    let layers = 10;
    for i in (0..layers).rev() {
        let f = (i + 1) as f32 / layers as f32;
        let a = (1.0 - f).powf(1.6) * 0.22 * strength;
        p.circle_filled(c, r * f, alpha(color, a));
    }
}

/// A four-cornered mesh with one colour per corner (tl, tr, br, bl).
pub fn quad(p: &Painter, pts: [Pos2; 4], cols: [Color32; 4]) {
    let mut m = Mesh::default();
    for i in 0..4 {
        m.colored_vertex(pts[i], cols[i]);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(Shape::mesh(m));
}

pub fn gradient_rect(p: &Painter, r: Rect, tl: Color32, tr: Color32, br: Color32, bl: Color32) {
    quad(p, [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()], [tl, tr, br, bl]);
}

pub fn soft_shadow(p: &Painter, r: Rect, radius: u8, strength: f32, lift: f32) {
    for i in 0..6 {
        let g = 2.0 + i as f32 * 3.0 + lift;
        let rr = r.translate(vec2(0.0, 4.0 + lift * 0.6)).expand(g);
        p.rect_filled(rr, radius.saturating_add((g as u8).min(20)), Color32::from_black_alpha((14.0 * strength / (1.0 + i as f32 * 0.7)) as u8));
    }
}

/// The animated background: a faint dotted grid and two drifting colour clouds.
pub fn backdrop(p: &Painter, r: Rect, t: f32) {
    p.rect_filled(r, 0, BG);
    let c1 = pos2(r.left() + r.width() * (0.72 + 0.06 * (t * 0.11).sin()), r.top() + r.height() * (0.18 + 0.05 * (t * 0.07).cos()));
    let c2 = pos2(r.left() + r.width() * (0.22 + 0.05 * (t * 0.09).cos()), r.top() + r.height() * (0.86 + 0.04 * (t * 0.13).sin()));
    glow(p, c1, r.width().max(r.height()) * 0.42, INDIGO, 0.10);
    glow(p, c2, r.width().max(r.height()) * 0.36, MINT, 0.075);
    let step = 28.0;
    let mut y = r.top() + 14.0;
    while y < r.bottom() {
        let mut x = r.left() + 14.0;
        while x < r.right() {
            p.circle_filled(pos2(x, y), 0.8, Color32::from_white_alpha(9));
            x += step;
        }
        y += step;
    }
}

/// A card that leans toward the mouse like a tilted 3D panel. Returns the inner rect.
pub fn card_3d(p: &Painter, rect: Rect, mouse: Option<Pos2>, hover: f32, accent: Color32) -> Rect {
    let c = rect.center();
    let (dx, dy) = match mouse {
        Some(m) if hover > 0.0 => (
            ((m.x - c.x) / (rect.width() * 0.5)).clamp(-1.0, 1.0) * hover,
            ((m.y - c.y) / (rect.height() * 0.5)).clamp(-1.0, 1.0) * hover,
        ),
        _ => (0.0, 0.0),
    };
    let lift = hover * 6.0;
    let r = rect.translate(vec2(0.0, -lift * 0.5));
    soft_shadow(p, r, 16, 1.0 + hover, lift);
    let k = 0.045;
    let lscale = 1.0 + dx * k; // the side nearer the mouse comes forward
    let rscale = 1.0 - dx * k;
    let tscale = 1.0 + dy * k;
    let bscale = 1.0 - dy * k;
    let cc = r.center();
    let corner = |x: f32, y: f32, vs: f32, hs: f32| pos2(cc.x + (x - cc.x) * hs, cc.y + (y - cc.y) * vs);
    let tl = corner(r.left(), r.top(), lscale, tscale);
    let tr = corner(r.right(), r.top(), rscale, tscale);
    let br = corner(r.right(), r.bottom(), rscale, bscale);
    let bl = corner(r.left(), r.bottom(), lscale, bscale);
    let top = mix(CARD_HI, accent, 0.10 + hover * 0.08);
    quad(p, [tl, tr, br, bl], [top, mix(CARD, accent, 0.05), mix(CARD, BG2, 0.4), CARD]);
    // Edge light.
    let edge = alpha(mix(LINE, accent, 0.3 + hover * 0.5), 0.9);
    p.add(Shape::closed_line(vec![tl, tr, br, bl], Stroke::new(1.0f32, edge)));
    // A moving sheen across the top edge.
    p.line_segment([tl + vec2(8.0, 0.5), tr + vec2(-8.0, 0.5)], Stroke::new(1.0f32, alpha(Color32::WHITE, 0.05 + hover * 0.08)));
    if let Some(m) = mouse.filter(|_| hover > 0.01) {
        let lp = pos2(m.x.clamp(r.left(), r.right()), m.y.clamp(r.top(), r.bottom()));
        p.circle_filled(lp, 60.0, alpha(accent, 0.04 * hover));
        p.circle_filled(lp, 30.0, alpha(accent, 0.04 * hover));
    }
    r.shrink(16.0)
}

/// A flat panel with a gradient and a hairline border.
pub fn panel(p: &Painter, r: Rect, accent: Color32) {
    soft_shadow(p, r, 14, 0.8, 0.0);
    p.rect_filled(r, 14, CARD);
    let inner = r.shrink(1.0);
    let top = Rect::from_min_size(inner.min, vec2(inner.width(), inner.height().min(70.0)));
    gradient_rect(p, top.shrink2(vec2(10.0, 0.0)), alpha(accent, 0.07), alpha(accent, 0.02), alpha(CARD, 0.0), alpha(CARD, 0.0));
    p.rect_stroke(r, 14, Stroke::new(1.0f32, LINE), StrokeKind::Inside);
}

pub fn status_dot(p: &Painter, c: Pos2, color: Color32, t: f32, pulsing: bool) {
    if pulsing {
        let ph = (t * 1.2).fract();
        p.circle_stroke(c, 4.0 + ph * 9.0, Stroke::new(1.5f32, alpha(color, (1.0 - ph) * 0.7)));
        glow(p, c, 12.0, color, 0.8);
    }
    p.circle_filled(c, 4.0, color);
}

pub fn spinner(p: &Painter, c: Pos2, r: f32, t: f32, color: Color32) {
    let start = t * 5.0;
    let len = 1.2 + 0.8 * (t * 2.0).sin();
    let pts: Vec<Pos2> = (0..=24).map(|i| {
        let a = start + len * i as f32 / 24.0 * PI;
        pos2(c.x + r * a.cos(), c.y + r * a.sin())
    }).collect();
    p.add(Shape::line(pts, Stroke::new(2.2f32, color)));
}

pub fn sparkline(p: &Painter, r: Rect, values: &[f32], color: Color32) {
    if values.len() < 2 {
        p.line_segment([pos2(r.left(), r.bottom() - 2.0), pos2(r.right(), r.bottom() - 2.0)], Stroke::new(1.0f32, alpha(color, 0.3)));
        return;
    }
    let max = values.iter().cloned().fold(1.0f32, f32::max);
    let n = values.len();
    let pts: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, v)| pos2(r.left() + r.width() * i as f32 / (n - 1) as f32, r.bottom() - (v / max) * r.height() * 0.9 - 1.0))
        .collect();
    let mut m = Mesh::default();
    for (i, pt) in pts.iter().enumerate() {
        m.colored_vertex(*pt, alpha(color, 0.22));
        m.colored_vertex(pos2(pt.x, r.bottom()), alpha(color, 0.0));
        if i > 0 {
            let b = (i as u32) * 2;
            m.add_triangle(b - 2, b - 1, b);
            m.add_triangle(b - 1, b + 1, b);
        }
    }
    p.add(Shape::mesh(m));
    p.add(Shape::line(pts.clone(), Stroke::new(1.8f32, color)));
    if let Some(last) = pts.last() {
        p.circle_filled(*last, 3.0, color);
    }
}

fn rotate(v: [f32; 3], ax: f32, ay: f32) -> [f32; 3] {
    let (sx, cx) = ax.sin_cos();
    let (sy, cy) = ay.sin_cos();
    let y = v[1] * cx - v[2] * sx;
    let z = v[1] * sx + v[2] * cx;
    let x = v[0] * cy + z * sy;
    let z2 = -v[0] * sy + z * cy;
    [x, y, z2]
}

/// The rotating 3D wireframe core (an icosahedron inside an orbit ring).
pub fn orb(p: &Painter, center: Pos2, radius: f32, t: f32, energy: f32) {
    glow(p, center, radius * 2.2, INDIGO, 0.9 + energy * 0.3);
    glow(p, center, radius * 1.2, PURPLE, 0.6);
    let phi = (1.0 + 5f32.sqrt()) / 2.0;
    let raw: [[f32; 3]; 12] = [
        [-1.0, phi, 0.0], [1.0, phi, 0.0], [-1.0, -phi, 0.0], [1.0, -phi, 0.0],
        [0.0, -1.0, phi], [0.0, 1.0, phi], [0.0, -1.0, -phi], [0.0, 1.0, -phi],
        [phi, 0.0, -1.0], [phi, 0.0, 1.0], [-phi, 0.0, -1.0], [-phi, 0.0, 1.0],
    ];
    let norm = (1.0 + phi * phi).sqrt();
    let breathe = 1.0 + 0.03 * (t * 1.7).sin() + energy * 0.04;
    let ax = t * 0.35;
    let ay = t * 0.52;
    let proj: Vec<(Pos2, f32)> = raw
        .iter()
        .map(|v| {
            let v = [v[0] / norm, v[1] / norm, v[2] / norm];
            let r = rotate(v, ax, ay);
            let persp = 2.6 / (2.6 - r[2]);
            (pos2(center.x + r[0] * radius * persp * breathe, center.y + r[1] * radius * persp * breathe), r[2])
        })
        .collect();
    // Faces (filled softly from the back to the front).
    let mut edges = vec![];
    for i in 0..12 {
        for j in (i + 1)..12 {
            let d: f32 = (0..3).map(|k| (raw[i][k] - raw[j][k]).powi(2)).sum::<f32>().sqrt();
            if (d - 2.0).abs() < 0.01 {
                edges.push((i, j));
            }
        }
    }
    edges.sort_by(|a, b| (proj[a.0].1 + proj[a.1].1).partial_cmp(&(proj[b.0].1 + proj[b.1].1)).unwrap_or(std::cmp::Ordering::Equal));
    for (i, j) in edges {
        let z = (proj[i].1 + proj[j].1) * 0.5;
        let front = (z + 1.0) * 0.5;
        let col = mix(PURPLE, CYAN, front);
        p.line_segment([proj[i].0, proj[j].0], Stroke::new(0.8 + front * 1.4, alpha(col, 0.18 + front * 0.7)));
    }
    for (pt, z) in &proj {
        let front = (z + 1.0) * 0.5;
        glow(p, *pt, 9.0 * (0.5 + front), mix(CYAN, MINT, front * 0.6), 0.5 * front);
        p.circle_filled(*pt, 1.5 + front * 2.2, alpha(Color32::WHITE, 0.4 + front * 0.6));
    }
    // Orbit rings, tilted in 3D, with travelling sparks.
    for (k, (tilt, speed, col)) in [(1.1f32, 0.9f32, CYAN), (0.55, -0.6, MINT)].iter().enumerate() {
        let n = 64;
        let mut pts = vec![];
        for i in 0..=n {
            let a = i as f32 / n as f32 * TAU;
            let v = rotate([a.cos() * 1.45, 0.0, a.sin() * 1.45], *tilt, t * 0.1 + k as f32);
            pts.push(pos2(center.x + v[0] * radius, center.y + v[1] * radius));
        }
        p.add(Shape::line(pts, Stroke::new(1.0f32, alpha(*col, 0.35))));
        let a = t * speed;
        let v = rotate([a.cos() * 1.45, 0.0, a.sin() * 1.45], *tilt, t * 0.1 + k as f32);
        let sp = pos2(center.x + v[0] * radius, center.y + v[1] * radius);
        glow(p, sp, 14.0, *col, 1.0);
        p.circle_filled(sp, 2.6, Color32::WHITE);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Overview,
    Agents,
    Endpoints,
    Mastermind,
    Logins,
    Status,
    Settings,
}

/// Small animated icons for the side bar. `act` 0..1 is how active it is.
pub fn icon(p: &Painter, r: Rect, kind: Icon, t: f32, act: f32) {
    let c = r.center();
    let s = r.width().min(r.height()) * 0.5;
    let col = mix(MUTED, Color32::WHITE, act);
    let acc = mix(alpha(BLUE, 0.7), MINT, act);
    let speed = 0.6 + act * 1.4;
    let st = Stroke::new(1.6f32, col);
    match kind {
        Icon::Overview => {
            for k in 0..2 {
                let ph = ((t * 0.5 * speed) + k as f32 * 0.5).fract();
                p.circle_stroke(c, s * (0.25 + ph * 0.75), Stroke::new(1.4f32, alpha(acc, 1.0 - ph)));
            }
            p.circle_filled(c, s * 0.28, col);
        }
        Icon::Agents => {
            p.circle_stroke(c, s * 0.9, st);
            p.circle_stroke(c, s * 0.45, Stroke::new(1.0f32, alpha(col, 0.5)));
            let a = t * 2.2 * speed;
            for i in 0..8 {
                let aa = a - i as f32 * 0.09;
                p.line_segment([c, c + vec2(aa.cos(), aa.sin()) * s * 0.88], Stroke::new(1.6f32, alpha(acc, 0.9 - i as f32 * 0.11)));
            }
            let blip = c + vec2(0.5, -0.35) * s;
            let since = ((a - (-0.6f32)).rem_euclid(TAU)) / TAU;
            p.circle_filled(blip, 2.2, alpha(Color32::WHITE, (1.0 - since).powi(2)));
        }
        Icon::Endpoints => {
            let a = c + vec2(-0.75, 0.0) * s;
            let b = c + vec2(0.7, -0.6) * s;
            let d = c + vec2(0.7, 0.6) * s;
            p.line_segment([a, b], st);
            p.line_segment([a, d], st);
            for (q, ph) in [(b, 0.0), (d, 0.5)] {
                let f = ((t * 0.8 * speed) + ph).fract();
                p.circle_filled(a + (q - a) * f, 2.0, acc);
            }
            for q in [a, b, d] {
                p.circle_filled(q, s * 0.2, col);
            }
        }
        Icon::Mastermind => {
            p.circle_filled(c, s * 0.24, col);
            for i in 0..3 {
                let ang = t * 1.4 * speed + i as f32 * TAU / 3.0;
                let v = rotate([ang.cos() * 0.85, 0.0, ang.sin() * 0.85], 1.05, 0.3);
                let z = (v[2] + 1.0) * 0.5;
                p.circle_filled(c + vec2(v[0], v[1]) * s, 1.6 + z * 2.0, mix(alpha(acc, 0.5), Color32::WHITE, z * act));
            }
        }
        Icon::Logins => {
            let lift = (t * 2.0 * speed).sin().max(0.0) * s * 0.18 * act;
            let body = Rect::from_center_size(c + vec2(0.0, s * 0.3), vec2(s * 1.3, s * 0.95));
            let pts: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let a = PI + PI * i as f32 / 16.0;
                    pos2(c.x + a.cos() * s * 0.42, body.top() - lift + a.sin() * s * 0.55)
                })
                .collect();
            p.add(Shape::line(pts, st));
            p.rect_filled(body, 3, alpha(col, 0.9));
            p.circle_filled(body.center(), 2.0, alpha(acc, 1.0));
        }
        Icon::Status => {
            for i in 0..4 {
                let h = 0.35 + 0.6 * (0.5 + 0.5 * (t * 3.0 * speed + i as f32 * 1.3).sin());
                let x = c.x - s * 0.75 + i as f32 * s * 0.5;
                let bar = Rect::from_min_max(pos2(x - 2.0, c.y + s * 0.8 - h * s * 1.6), pos2(x + 2.0, c.y + s * 0.8));
                p.rect_filled(bar, 2, mix(col, acc, i as f32 / 3.0));
            }
        }
        Icon::Settings => {
            let rot = t * 0.6 * speed;
            for i in 0..8 {
                let a = rot + i as f32 * TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * s * 0.62, c + d * s * 0.95], Stroke::new(3.0f32, col));
            }
            p.circle_stroke(c, s * 0.62, Stroke::new(2.0f32, col));
            p.circle_filled(c, s * 0.22, acc);
        }
    }
}

/// An animated on/off switch.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(42.0, 23.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let k = ui.ctx().animate_bool_with_time(resp.id, *on, 0.18);
    let down = ui.ctx().animate_bool_with_time(resp.id.with("down"), resp.is_pointer_button_down_on(), 0.08);
    let p = ui.painter();
    let track = mix(Color32::from_rgb(0x3A, 0x36, 0x45), mix(INDIGO, MINT, 0.85), k);
    p.rect_filled(rect, 12, track);
    if k > 0.0 {
        gradient_rect(p, rect.shrink(3.0), alpha(mix(INDIGO, MINT, 0.5), 0.35 * k), alpha(MINT, 0.85 * k), alpha(MINT, 0.85 * k), alpha(mix(INDIGO, MINT, 0.5), 0.35 * k));
    }
    let x = egui::lerp(rect.left() + 11.5..=rect.right() - 11.5, k);
    let knob = pos2(x, rect.center().y);
    if resp.hovered() {
        glow(ui.painter(), knob, 18.0, if *on { MINT } else { CYAN }, 0.6);
    }
    // The knob stretches while it travels and while pressed, then settles round.
    let travel = (k * (1.0 - k) * 4.0).clamp(0.0, 1.0);
    let w = 8.5 + travel * 3.0 + down * 2.0;
    let h = 8.5 - travel * 0.8 - down * 0.6;
    ui.painter().rect_filled(Rect::from_center_size(knob, vec2(w * 2.0, h * 2.0)), h as u8, mix(TEXT, ON_ACCENT, k));
    resp
}

/// How far a press has gone in (0..1), for a quick "pushed in" look (about 80 ms).
pub fn pressed(ui: &Ui, resp: &Response) -> f32 {
    ui.ctx().animate_bool_with_time(resp.id.with("press"), resp.is_pointer_button_down_on(), 0.08)
}

/// A rectangle shrunk toward its centre by `s` (0.03 = 3 %).
pub fn squeeze(r: Rect, s: f32) -> Rect {
    Rect::from_center_size(r.center(), r.size() * (1.0 - s))
}

/// A one-off celebration for rare good moments: two rings and eight sparks that fly out and
/// fade over 0.7 s. `age` is seconds since it started.
pub fn burst(p: &Painter, c: Pos2, age: f32, color: Color32, size: f32) {
    if !(0.0..0.7).contains(&age) {
        return;
    }
    let k = ease_out(age / 0.7);
    let fade = 1.0 - k;
    p.circle_stroke(c, size * (0.4 + k * 1.1), Stroke::new(2.0f32 * fade + 0.5, alpha(color, 0.8 * fade)));
    p.circle_stroke(c, size * (0.2 + k * 0.7), Stroke::new(1.0f32, alpha(color, 0.5 * fade)));
    for i in 0..8 {
        let a = i as f32 * TAU / 8.0 + 0.3;
        let d = vec2(a.cos(), a.sin());
        let from = c + d * size * (0.5 + k * 0.6);
        let to = c + d * size * (0.6 + k * 1.2);
        p.line_segment([from, to], Stroke::new(2.0f32, alpha(if i % 2 == 0 { color } else { PURPLE }, fade)));
    }
    glow(p, c, size * 1.4, color, 0.7 * fade);
}

/// A tick that draws itself in over `k` 0..1 (for "done" moments).
pub fn check(p: &Painter, c: Pos2, size: f32, k: f32, color: Color32) {
    let a = c + vec2(-0.45, 0.02) * size;
    let b = c + vec2(-0.12, 0.34) * size;
    let d = c + vec2(0.48, -0.32) * size;
    let k = ease_out(k);
    let st = Stroke::new(2.2f32, color);
    let first = (k / 0.4).min(1.0);
    p.line_segment([a, a + (b - a) * first], st);
    if k > 0.4 {
        let second = (k - 0.4) / 0.6;
        p.line_segment([b, b + (d - b) * second], st);
    }
}

/// Text that "decodes" from random characters into itself as `k` goes 0..1 (left to right).
pub fn decode(text: &str, k: f32, seed: f32) -> String {
    const GLYPHS: &[u8] = b"0123456789abcdef";
    let n = text.chars().count();
    let shown = (ease_out(k) * n as f32).round() as usize;
    text.chars()
        .enumerate()
        .map(|(i, c)| {
            if i < shown || c == '-' || c == '…' {
                c
            } else {
                let h = ((i as f32 * 12.9898 + seed * 78.233).sin() * 43758.547).fract().abs();
                GLYPHS[(h * 16.0) as usize % 16] as char
            }
        })
        .collect()
}

/// How a surface that just appeared should look at `age` seconds: (opacity, scale) settling
/// over 0.28 s from 0 % / 96 % with a slight overshoot.
pub fn pop_in(age: f32) -> (f32, f32) {
    let t = (age / 0.28).clamp(0.0, 1.0);
    let back = 1.0 + 2.2 * (t - 1.0).powi(3) + 1.2 * (t - 1.0).powi(2);
    (ease_out(t), 0.96 + 0.04 * back)
}

/// A labelled switch row.
pub fn toggle_row(ui: &mut Ui, on: &mut bool, label: &str, hint: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        changed = toggle(ui, on).changed();
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(label).color(TEXT));
            if !hint.is_empty() {
                ui.label(egui::RichText::new(hint).small().color(MUTED));
            }
        });
    });
    changed
}

/// A glowing gradient button.
pub fn primary_button(ui: &mut Ui, text: &str, t: f32) -> Response {
    let font = FontId::proportional(14.5);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), ON_ACCENT);
    let size = vec2(galley.size().x + 36.0, 36.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.15);
    let down = pressed(ui, &resp);
    let p = ui.painter();
    let r = squeeze(rect.translate(vec2(0.0, -h * 1.5 * (1.0 - down))), 0.03 * down);
    if h > 0.0 {
        glow(p, r.center(), r.width() * 0.7, mix(PURPLE, MINT, 0.5), 0.5 * h * (1.0 - 0.5 * down));
    }
    p.rect_filled(r, 10, BLUE);
    let shift = ((t * 0.5).sin() * 0.5 + 0.5) * 0.4;
    // Lilac on the left fading to mint on the right; the blend drifts slowly.
    let right = mix(mix(INDIGO, PURPLE, 0.6), MINT, 0.75 + shift * 0.4);
    gradient_rect(p, r.shrink2(vec2(6.0, 0.0)), mix(BLUE, INDIGO, shift), right, right, mix(BLUE, INDIGO, shift));
    p.rect_filled(Rect::from_min_size(r.min, vec2(8.0, r.height())), egui::CornerRadius { nw: 10, sw: 10, ne: 0, se: 0 }, mix(BLUE, INDIGO, shift));
    p.rect_filled(Rect::from_min_size(pos2(r.right() - 8.0, r.top()), vec2(8.0, r.height())), egui::CornerRadius { nw: 0, sw: 0, ne: 10, se: 10 }, right);
    p.line_segment([r.left_top() + vec2(10.0, 1.0), r.right_top() + vec2(-10.0, 1.0)], Stroke::new(1.0f32, alpha(Color32::WHITE, 0.25 + 0.2 * h)));
    p.galley(pos2(r.center().x - galley.size().x / 2.0, r.center().y - galley.size().y / 2.0), galley, ON_ACCENT);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A quiet outlined button.
pub fn ghost_button(ui: &mut Ui, text: &str) -> Response {
    let font = FontId::proportional(13.5);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, TEXT);
    let size = vec2(galley.size().x + 26.0, 32.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let down = pressed(ui, &resp);
    let p = ui.painter();
    let rect = squeeze(rect, 0.04 * down);
    p.rect_filled(rect, 9, mix(mix(CARD_HI, Color32::from_rgb(0x34, 0x2F, 0x44), h), theme_press(), down * 0.6));
    p.rect_stroke(rect, 9, Stroke::new(1.0f32, mix(mix(LINE, INDIGO, h), MINT, down)), StrokeKind::Inside);
    p.galley(pos2(rect.center().x - galley.size().x / 2.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn theme_press() -> Color32 {
    mix(CARD_HI, MINT, 0.12)
}

/// A small rounded label.
pub fn pill(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let font = FontId::proportional(11.5);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, color);
    let size = vec2(galley.size().x + 16.0, 20.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, 10, alpha(color, 0.13));
    ui.painter().rect_stroke(rect, 10, Stroke::new(1.0f32, alpha(color, 0.35)), StrokeKind::Inside);
    ui.painter().galley(pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0), galley, color);
    resp
}

pub fn text(p: &Painter, pos: Pos2, align: Align2, s: &str, size: f32, color: Color32) -> Rect {
    p.text(pos, align, s, FontId::proportional(size), color)
}

/// A dashed progress arc used for count-ups and gauges.
pub fn ring(p: &Painter, c: Pos2, r: f32, frac: f32, color: Color32) {
    p.circle_stroke(c, r, Stroke::new(3.0f32, alpha(color, 0.12)));
    let n = 48;
    let end = frac.clamp(0.0, 1.0) * TAU;
    let pts: Vec<Pos2> = (0..=n).map(|i| {
        let a = -PI / 2.0 + end * i as f32 / n as f32;
        pos2(c.x + r * a.cos(), c.y + r * a.sin())
    }).collect();
    if frac > 0.0 {
        p.add(PathShape::line(pts, PathStroke::new(3.0f32, color)));
    }
}

#[allow(dead_code)]
pub fn v2(x: f32, y: f32) -> Vec2 {
    vec2(x, y)
}
