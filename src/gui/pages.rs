//! The pages of the native window.

use super::app::{ago, split_args, uptime, App, ChatItem, Page};
use super::fx;
use super::theme::{self, *};
use egui::{pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, Margin, Painter, Rect, RichText, Sense, Stroke, TextEdit, Ui};
use localapi::config::{ApiStyle, DriverKind, EndpointConfig, SessionMode};
use localapi::engine::Status;
use localapi::scanner::LoginState;
use std::sync::atomic::Ordering;

pub fn card_frame(accent: Color32) -> egui::Frame {
    egui::Frame::default()
        .fill(CARD)
        .stroke(Stroke::new(1.0f32, theme::mix(LINE, accent, 0.18)))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(18))
        .shadow(egui::epaint::Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(70) })
}

fn header(ui: &mut Ui, title: &str, sub: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).size(28.0).color(TEXT).strong());
    ui.label(RichText::new(sub).size(14.0).color(MUTED));
    ui.add_space(14.0);
}

fn section(ui: &mut Ui, title: &str, sub: &str) {
    ui.add_space(14.0);
    ui.label(RichText::new(title).size(18.0).color(TEXT).strong());
    if !sub.is_empty() {
        ui.label(RichText::new(sub).size(12.5).color(MUTED));
    }
    ui.add_space(8.0);
}

/// Reserve a block, paint behind it, then lay out widgets on top of it.
fn block(ui: &mut Ui, height: f32, paint: impl FnOnce(&Painter, Rect), content: impl FnOnce(&mut Ui)) {
    let w = ui.available_width();
    let rect = Rect::from_min_size(ui.cursor().min, vec2(w, height));
    paint(&ui.painter().clone(), rect);
    ui.allocate_ui_with_layout(rect.size(), Layout::top_down(Align::Min), |ui| {
        ui.set_min_size(rect.size());
        content(ui);
    });
}

fn status_color(s: Status) -> Color32 {
    match s {
        Status::Off => FAINT,
        Status::Sleeping => BLUE,
        Status::Live => GREEN,
        Status::Working => CYAN,
        Status::Trouble => RED,
    }
}

fn mono(ui: &mut Ui, s: &str, color: Color32) {
    ui.label(RichText::new(s).monospace().size(12.5).color(color));
}

/// Endpoints a key can open: (scope id, label), the Mastermind room last.
fn scope_choices(cfg: &localapi::config::Config) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = cfg.endpoints.iter().map(|e| (e.id.clone(), e.name.clone())).collect();
    v.push((localapi::config::MASTERMIND_SCOPE.into(), "Mastermind room".into()));
    v
}

fn scope_text(k: &localapi::config::ApiKey, choices: &[(String, String)]) -> String {
    if k.all_endpoints {
        return "All endpoints".into();
    }
    let names: Vec<String> = k
        .endpoints
        .iter()
        .map(|id| choices.iter().find(|(c, _)| c == id).map(|(_, n)| n.clone()).unwrap_or_else(|| id.clone()))
        .collect();
    if names.is_empty() { "Nothing yet".into() } else { names.join(", ") }
}

/// The "All endpoints" switch plus one checkbox per endpoint.
fn scope_picker(ui: &mut Ui, all: &mut bool, scope: &mut Vec<String>, choices: &[(String, String)]) {
    ui.checkbox(all, RichText::new("All endpoints (and any added later)").color(TEXT));
    if !*all {
        ui.horizontal_wrapped(|ui| {
            for (id, name) in choices {
                let mut on = scope.contains(id);
                if ui.checkbox(&mut on, name).changed() {
                    if on {
                        scope.push(id.clone());
                    } else {
                        scope.retain(|s| s != id);
                    }
                }
            }
        });
    }
}

/// A full key shown once, with Copy. `age` is seconds since it appeared (it fades in, the key
/// decodes into place and the border glows once); `copied` is seconds since Copy was pressed.
fn show_once(ui: &mut Ui, title: &str, key: &str, note: &str, age: f32, copied: Option<f32>) -> (bool, bool) {
    let (mut copy, mut close) = (false, false);
    let (op, _) = fx::pop_in(age);
    let glow = (1.0 - (age / 0.9).clamp(0.0, 1.0)).powi(2);
    let r = egui::Frame::default()
        .fill(theme::mix(CARD, MINT, 0.10 + glow * 0.10))
        .stroke(Stroke::new(1.0 + glow * 1.5, theme::mix(LINE, MINT, 0.5 + glow * 0.5)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_opacity(op);
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (c, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                fx::check(ui.painter(), c.center(), 14.0, (age - 0.1) / 0.35, MINT);
                ui.label(RichText::new(title).strong().color(MINT));
            });
            ui.horizontal(|ui| {
                let shown = fx::decode(key, (age - 0.05) / 0.45, 3.0);
                egui::Frame::default().fill(theme::SUNKEN).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| mono(ui, &shown, TEXT));
                let just = copied.is_some_and(|c| c < 1.6);
                let label = if just { RichText::new("Copied ✓").color(MINT) } else { RichText::new("Copy") };
                let b = ui.add(egui::Button::new(label).small().stroke(Stroke::new(1.0f32, if just { MINT } else { LINE })));
                copy = b.clicked();
                if let Some(c) = copied {
                    fx::burst(ui.painter(), b.rect.center(), c, MINT, 16.0);
                }
                close = ui.small_button("Done").clicked();
            });
            ui.label(RichText::new(note).small().color(MUTED));
        });
    if glow > 0.01 {
        fx::glow(ui.painter(), r.response.rect.left_center(), 40.0, MINT, glow * 0.6);
    }
    if age < 1.0 || copied.is_some_and(|c| c < 1.6) {
        ui.ctx().request_repaint();
    }
    (copy, close)
}

/// Draw a QR code (dark squares on white, with the quiet border scanners need).
fn qr_code(ui: &mut Ui, rows: &[Vec<bool>], cell: f32) {
    let n = rows.len() as f32;
    let side = (n + 8.0) * cell;
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), Color32::WHITE);
    for (y, row) in rows.iter().enumerate() {
        for (x, dark) in row.iter().enumerate() {
            if *dark {
                let min = rect.min + vec2((x as f32 + 4.0) * cell, (y as f32 + 4.0) * cell);
                p.rect_filled(Rect::from_min_size(min, vec2(cell, cell)), CornerRadius::ZERO, Color32::BLACK);
            }
        }
    }
}

enum KeyAct {
    Create,
    Save,
    Delete(String),
    Reveal(String),
    TotpStart,
    TotpConfirm,
    TotpOff,
}

impl App {
    // ------------------------------------------------------------ Settings: API keys
    fn api_keys_card(&mut self, ui: &mut Ui, t: f32) {
        let cfg = self.engine.config();
        let choices = scope_choices(&cfg);
        let keys = self.engine.keys_hidden();
        let can_reveal = !cfg.admin_key_hash.is_empty() || cfg.totp_enabled;
        let mut act: Option<KeyAct> = None;
        let mut copy: Option<String> = None;
        card_frame(PURPLE).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("API keys").size(17.0).strong().color(TEXT));
                    ui.label(RichText::new("Apps send a key as a Bearer token or x-api-key. Each key opens only the endpoints you tick.").small().color(MUTED));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !self.keys.new_open && fx::primary_button(ui, "New API key", t).clicked() {
                        self.keys.new_open = true;
                        self.keys.new_open_at = Some(self.now);
                        self.keys.new_name.clear();
                        self.keys.new_all = true;
                        self.keys.new_scope.clear();
                    }
                });
            });
            ui.add_space(6.0);
            if keys.is_empty() {
                fx::pill(ui, "No keys: every endpoint is open to apps that can reach LocalAPI", AMBER);
            }
            if let Some((name, key)) = self.keys.fresh.clone() {
                ui.add_space(6.0);
                let note = if can_reveal {
                    "Copy it now. Later it shows only its first characters; the admin key or a two-step code shows it again."
                } else {
                    "Copy it now. Later it shows only its first characters; make an admin key or set up two-step codes to be able to show it again."
                };
                let age = (self.now - self.keys.fresh_at.unwrap_or(self.now)) as f32;
                let copied = self.keys.copied.as_ref().filter(|(w, _)| *w == key).map(|(_, at)| (self.now - at) as f32);
                let (c, close) = show_once(ui, &format!("\"{name}\" is ready"), &key, note, age, copied);
                if c {
                    copy = Some(key.clone());
                    self.keys.copied = Some((key.clone(), self.now));
                }
                if close {
                    self.keys.fresh = None;
                }
            }
            if self.keys.new_open {
                ui.add_space(8.0);
                // The form fades and lifts into place instead of appearing all at once.
                let (op, _) = fx::pop_in((self.now - self.keys.new_open_at.unwrap_or(0.0)) as f32);
                egui::Frame::default().fill(theme::SUNKEN).stroke(Stroke::new(1.0f32, theme::mix(LINE, MINT, 0.35 * op))).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(12)).show(ui, |ui| {
                    ui.set_opacity(op);
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Name").color(MUTED));
                        ui.add(TextEdit::singleline(&mut self.keys.new_name).hint_text("e.g. Phone, Cursor on laptop").desired_width(280.0));
                    });
                    ui.label(RichText::new("What it opens").color(MUTED));
                    scope_picker(ui, &mut self.keys.new_all, &mut self.keys.new_scope, &choices);
                    ui.horizontal(|ui| {
                        if fx::primary_button(ui, "Make key", t).clicked() {
                            act = Some(KeyAct::Create);
                        }
                        if fx::ghost_button(ui, "Cancel").clicked() {
                            self.keys.new_open = false;
                        }
                    });
                });
            }
            ui.add_space(8.0);
            for k in &keys {
                let editing = self.keys.editing.as_ref().is_some_and(|e| e.0 == k.id);
                egui::Frame::default().fill(theme::mix(CARD, PURPLE, 0.04)).stroke(Stroke::new(1.0f32, LINE)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&k.name).strong().color(TEXT));
                                if k.last_used_ms > 0 && localapi::keys::now_ms().saturating_sub(k.last_used_ms) < 10 * 60_000 {
                                    fx::pill(ui, "in use", MINT);
                                }
                            });
                            // A key shown again decodes into place over a third of a second.
                            let shown = match self.keys.revealed.get(&k.id) {
                                Some(full) => {
                                    let at = self.keys.revealed_at.get(&k.id).copied().unwrap_or(0.0);
                                    fx::decode(full, ((self.now - at) / 0.35) as f32, k.created_ms as f32 % 97.0)
                                }
                                None => k.key.clone(),
                            };
                            mono(ui, &shown, if self.keys.revealed.contains_key(&k.id) { MINT } else { CYAN });
                            ui.label(RichText::new(format!("{} · made {} · last used {}", scope_text(k, &choices), ago(k.created_ms / 1000), ago(k.last_used_ms / 1000))).small().color(MUTED));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if self.keys.confirm_delete.as_deref() == Some(&k.id) {
                                if ui.small_button(RichText::new("Yes, delete").color(RED)).clicked() {
                                    act = Some(KeyAct::Delete(k.id.clone()));
                                }
                                if ui.small_button("Keep").clicked() {
                                    self.keys.confirm_delete = None;
                                }
                            } else if ui.small_button("Delete").clicked() {
                                self.keys.confirm_delete = Some(k.id.clone());
                            }
                            if !editing && ui.small_button("Edit").clicked() {
                                self.keys.editing = Some((k.id.clone(), k.name.clone(), k.all_endpoints, k.endpoints.clone()));
                            }
                            if let Some(full) = self.keys.revealed.get(&k.id).cloned() {
                                if ui.small_button("Hide").clicked() {
                                    self.keys.revealed.remove(&k.id);
                                }
                                if ui.small_button("Copy").clicked() {
                                    copy = Some(full);
                                }
                            } else if ui.add_enabled(can_reveal, egui::Button::new("Show").small()).on_disabled_hover_text("Make an admin key or set up two-step codes to show keys again").clicked() {
                                self.keys.reveal_for = Some(k.id.clone());
                                self.keys.proof.clear();
                                self.keys.proof_error.clear();
                            }
                        });
                    });
                    if self.keys.reveal_for.as_deref() == Some(&k.id) {
                        ui.horizontal(|ui| {
                            let hint = match (!cfg.admin_key_hash.is_empty(), cfg.totp_enabled) {
                                (true, true) => "admin key or 6-digit code",
                                (true, false) => "admin key",
                                _ => "6-digit code",
                            };
                            let r = ui.add(TextEdit::singleline(&mut self.keys.proof).password(true).hint_text(hint).desired_width(260.0));
                            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if ui.small_button("Show key").clicked() || enter {
                                act = Some(KeyAct::Reveal(k.id.clone()));
                            }
                            if ui.small_button("Cancel").clicked() {
                                self.keys.reveal_for = None;
                            }
                            if !self.keys.proof_error.is_empty() {
                                ui.label(RichText::new(&self.keys.proof_error).small().color(RED));
                            }
                        });
                    }
                    if editing {
                        if let Some((_, name, all, scope)) = self.keys.editing.as_mut() {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Name").color(MUTED));
                                ui.add(TextEdit::singleline(name).desired_width(280.0));
                            });
                            scope_picker(ui, all, scope, &choices);
                        }
                        ui.horizontal(|ui| {
                            if ui.small_button("Save").clicked() {
                                act = Some(KeyAct::Save);
                            }
                            if ui.small_button("Cancel").clicked() {
                                self.keys.editing = None;
                            }
                        });
                    }
                });
                ui.add_space(6.0);
            }
        });
        if let Some(c) = copy {
            ui.ctx().copy_text(c);
            self.toast("Key copied", MINT);
        }
        if let Some(a) = act {
            self.key_act(a);
        }
    }

    fn key_act(&mut self, a: KeyAct) {
        let proof = |s: &str| {
            let s = s.trim().to_string();
            let digits = s.chars().filter(|c| !c.is_whitespace()).all(|c| c.is_ascii_digit());
            if digits && !s.is_empty() {
                localapi::engine::Proof { admin_key: String::new(), code: s }
            } else {
                localapi::engine::Proof { admin_key: s, code: String::new() }
            }
        };
        match a {
            KeyAct::Create => match self.engine.create_key(&self.keys.new_name, self.keys.new_all, &self.keys.new_scope) {
                Ok(k) => {
                    self.keys.fresh = Some((k.name.clone(), k.key.clone()));
                    self.keys.fresh_at = Some(self.now);
                    self.keys.new_open = false;
                    self.toast(format!("API key \"{}\" made", k.name), MINT);
                }
                Err(e) => self.toast(e, RED),
            },
            KeyAct::Save => {
                if let Some((id, name, all, scope)) = self.keys.editing.clone() {
                    match self.engine.update_key(&id, Some(&name), Some(all), Some(&scope)) {
                        Ok(()) => {
                            self.keys.editing = None;
                            self.toast("Key saved", MINT);
                        }
                        Err(e) => self.toast(e, RED),
                    }
                }
            }
            KeyAct::Delete(id) => {
                self.keys.confirm_delete = None;
                self.keys.revealed.remove(&id);
                match self.engine.delete_key(&id) {
                    Ok(()) => self.toast("Key deleted: apps using it are refused now", MINT),
                    Err(e) => self.toast(e, RED),
                }
            }
            KeyAct::Reveal(id) => match self.engine.reveal_key(&id, &proof(&self.keys.proof)) {
                Ok(full) => {
                    self.keys.revealed_at.insert(id.clone(), self.now);
                    self.keys.revealed.insert(id, full);
                    self.keys.reveal_for = None;
                    self.keys.proof.clear();
                    self.keys.proof_error.clear();
                }
                Err(e) => {
                    self.keys.proof.clear();
                    self.keys.proof_error = e;
                }
            },
            KeyAct::TotpStart => {
                let v = self.engine.totp_start();
                let secret = v["secret"].as_str().unwrap_or("").to_string();
                let qr = localapi::keys::qr_rows(&localapi::keys::otpauth_uri(&secret));
                self.keys.totp = Some((secret, qr));
                self.keys.totp_code.clear();
            }
            KeyAct::TotpConfirm => match self.engine.totp_confirm(&self.keys.totp_code) {
                Ok(()) => {
                    self.keys.totp = None;
                    self.keys.totp_on_at = Some(self.now);
                    self.keys.totp_code.clear();
                    self.toast("Two-step codes are on", MINT);
                }
                Err(e) => self.toast(e, RED),
            },
            KeyAct::TotpOff => match self.engine.totp_off(&proof(&self.keys.proof)) {
                Ok(()) => {
                    self.keys.totp_off_open = false;
                    self.keys.proof.clear();
                    self.keys.proof_error.clear();
                    self.toast("Two-step codes are off", MINT);
                }
                Err(e) => {
                    self.keys.proof.clear();
                    self.keys.proof_error = e;
                }
            },
        }
    }

    // ------------------------------------------------------------ Settings: admin key + two-step codes
    fn admin_key_card(&mut self, ui: &mut Ui, t: f32) {
        let cfg = self.engine.config();
        let has_admin = !cfg.admin_key_hash.is_empty();
        let mut act: Option<KeyAct> = None;
        let mut copy: Option<String> = None;
        let (mut make, mut remove) = (false, false);
        card_frame(INDIGO).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Admin key").size(17.0).strong().color(TEXT));
                fx::pill(ui, if has_admin { "Set" } else { "Not set" }, if has_admin { MINT } else { AMBER });
            });
            ui.label(RichText::new("Opens the web panel from other devices (on this PC it opens without one) and shows API keys again. It is shown once, when it's made: LocalAPI keeps only a fingerprint of it.").small().color(MUTED));
            ui.add_space(6.0);
            if let Some(k) = self.keys.fresh_admin.clone() {
                let age = (self.now - self.keys.fresh_admin_at.unwrap_or(self.now)) as f32;
                let copied = self.keys.copied.as_ref().filter(|(w, _)| *w == k).map(|(_, at)| (self.now - at) as f32);
                let (c, close) = show_once(ui, "Your new admin key", &k, "Copy it somewhere safe now: it won't be shown again. If it's lost, make a new one here.", age, copied);
                if c {
                    self.keys.copied = Some((k.clone(), self.now));
                    copy = Some(k);
                }
                if close {
                    self.keys.fresh_admin = None;
                }
                ui.add_space(6.0);
            }
            ui.horizontal(|ui| {
                if has_admin {
                    ui.label(RichText::new("Starts with").color(MUTED));
                    mono(ui, &cfg.admin_key_hint, CYAN);
                    ui.add_space(10.0);
                }
                if self.keys.confirm_admin {
                    ui.label(RichText::new("The old key stops working.").small().color(AMBER));
                    if ui.small_button("Make new key").clicked() {
                        make = true;
                    }
                    if ui.small_button("Cancel").clicked() {
                        self.keys.confirm_admin = false;
                    }
                } else if fx::ghost_button(ui, if has_admin { "Replace" } else { "Make admin key" }).clicked() {
                    if has_admin {
                        self.keys.confirm_admin = true;
                    } else {
                        make = true;
                    }
                }
                if has_admin && fx::ghost_button(ui, "Remove").clicked() {
                    remove = true;
                }
            });

            ui.add_space(14.0);
            ui.separator();
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Two-step codes").size(15.0).strong().color(TEXT));
                let pill = fx::pill(ui, if cfg.totp_enabled { "On" } else { "Off" }, if cfg.totp_enabled { MINT } else { FAINT });
                // Turning two-step codes on is rare and worth a small celebration.
                if let Some(at) = self.keys.totp_on_at.filter(|_| cfg.totp_enabled) {
                    let age = (self.now - at) as f32;
                    fx::burst(&ui.painter().clone().with_layer_id(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("burst"))), pill.rect.center(), age, MINT, 20.0);
                    fx::burst(&ui.painter().clone().with_layer_id(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("burst"))), pill.rect.center(), age - 0.15, PURPLE, 30.0);
                }
            });
            ui.label(RichText::new("Use the 6-digit codes of an authenticator app on your phone to show API keys again, instead of the admin key.").small().color(MUTED));
            ui.add_space(6.0);
            if cfg.totp_enabled {
                if self.keys.totp_off_open {
                    ui.horizontal(|ui| {
                        let hint = if has_admin { "admin key or 6-digit code" } else { "6-digit code" };
                        ui.add(TextEdit::singleline(&mut self.keys.proof).password(true).hint_text(hint).desired_width(240.0));
                        if ui.small_button("Turn off").clicked() {
                            act = Some(KeyAct::TotpOff);
                        }
                        if ui.small_button("Cancel").clicked() {
                            self.keys.totp_off_open = false;
                        }
                        if !self.keys.proof_error.is_empty() {
                            ui.label(RichText::new(&self.keys.proof_error).small().color(RED));
                        }
                    });
                } else if fx::ghost_button(ui, "Turn off two-step codes").clicked() {
                    self.keys.totp_off_open = true;
                    self.keys.reveal_for = None;
                    self.keys.proof.clear();
                    self.keys.proof_error.clear();
                }
            } else if let Some((secret, qr)) = self.keys.totp.clone() {
                ui.horizontal_top(|ui| {
                    qr_code(ui, &qr, 4.0);
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("1. Scan this with an authenticator app, or type the setup key:").color(TEXT));
                        ui.horizontal(|ui| {
                            mono(ui, &secret, CYAN);
                            if ui.small_button("Copy").clicked() {
                                copy = Some(secret.clone());
                            }
                        });
                        ui.add_space(8.0);
                        ui.label(RichText::new("2. Type the 6-digit code it shows:").color(TEXT));
                        ui.horizontal(|ui| {
                            let r = ui.add(TextEdit::singleline(&mut self.keys.totp_code).hint_text("123456").desired_width(110.0).font(egui::TextStyle::Monospace));
                            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if fx::primary_button(ui, "Turn on", t).clicked() || enter {
                                act = Some(KeyAct::TotpConfirm);
                            }
                            if fx::ghost_button(ui, "Cancel").clicked() {
                                self.engine.totp_cancel();
                                self.keys.totp = None;
                            }
                        });
                    });
                });
            } else if fx::ghost_button(ui, "Set up two-step codes").clicked() {
                act = Some(KeyAct::TotpStart);
            }
        });
        if make {
            self.keys.confirm_admin = false;
            match self.engine.generate_admin_key() {
                Ok(k) => {
                    self.keys.fresh_admin = Some(k);
                    self.keys.fresh_admin_at = Some(self.now);
                }
                Err(e) => self.toast(e, RED),
            }
        }
        if remove {
            match self.engine.remove_admin_key() {
                Ok(()) => self.toast("Admin key removed: the web panel opens on this PC only", MINT),
                Err(e) => self.toast(e, RED),
            }
        }
        if let Some(c) = copy {
            ui.ctx().copy_text(c);
            self.toast("Copied", MINT);
        }
        if let Some(a) = act {
            self.key_act(a);
        }
    }
    // ------------------------------------------------------------ Settings: HTTPS
    /// HTTPS on/off, the addresses, the certificate and "Trust on this PC". Returns whether settings changed.
    fn https_card(&mut self, ui: &mut Ui, t: f32) -> bool {
        let mut changed = false;
        let done = self.trust_job.lock().unwrap().take();
        if let Some(r) = done {
            self.trust_running = false;
            match r {
                Ok(note) => self.toast(note, MINT),
                Err(e) => self.toast(e, RED),
            }
        }
        let info = self.engine.https.lock().unwrap().clone();
        let live = self.server.as_ref().map(|s| s.tls.is_some()).unwrap_or(false);
        let accent = if live { MINT } else { AMBER };
        let mut copy: Option<String> = None;
        let mut trust: Option<String> = None;
        card_frame(accent).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("HTTPS").size(17.0).strong().color(TEXT));
                let (tag, c) = if live {
                    ("On", MINT)
                } else if self.server.is_none() {
                    ("Server stopped", FAINT)
                } else if self.edit.https {
                    ("Couldn't start, see Activity", RED)
                } else {
                    ("Off", FAINT)
                };
                ui.label(RichText::new(tag).small().color(c));
            });
            ui.label(
                RichText::new("Apps can talk to LocalAPI over an encrypted connection. Plain http:// keeps working on the same port for tools that can't use a local certificate.")
                    .small()
                    .color(MUTED),
            );
            ui.add_space(6.0);
            changed |= fx::toggle_row(ui, &mut self.edit.https, "Answer HTTPS", "Applies when you save");
            if live {
                let https = self.base_url();
                let http = self.http_url();
                egui::Grid::new("https-urls").num_columns(3).spacing([12.0, 6.0]).show(ui, |ui| {
                    for (label, u, c) in [("Encrypted", &https, MINT), ("Plain", &http, MUTED)] {
                        ui.label(RichText::new(label).small().color(MUTED));
                        egui::Frame::default().fill(theme::SUNKEN).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(12, 5)).show(ui, |ui| mono(ui, u, c));
                        if ui.small_button("Copy").clicked() {
                            copy = Some(u.to_string());
                        }
                        ui.end_row();
                    }
                });
            }
            if let Some(h) = &info {
                ui.add_space(6.0);
                if !h.names.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Certificate covers").small().color(MUTED));
                        mono(ui, &h.names.join(", "), TEXT);
                    });
                }
                if let Some(ca) = &h.ca_file {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Certificate to trust").small().color(MUTED));
                        mono(ui, ca, TEXT);
                        if ui.small_button("Copy path").clicked() {
                            copy = Some(ca.clone());
                        }
                        if ui.small_button("Open folder").clicked() {
                            if let Some(d) = std::path::Path::new(ca).parent() {
                                localapi::scanner::open_folder(d);
                            }
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let label = if self.trust_running { "Waiting for Windows…" } else { "Trust on this PC" };
                        if fx::primary_button(ui, label, t).clicked() && !self.trust_running {
                            trust = Some(ca.clone());
                        }
                        ui.label(
                            RichText::new("Windows asks you to confirm. It's made on this PC and only vouches for local and private addresses.")
                                .small()
                                .color(MUTED),
                        );
                    });
                    ui.label(
                        RichText::new("Python and Node don't read Windows' list: point SSL_CERT_FILE (Python) or NODE_EXTRA_CA_CERTS (Node) at the file above.")
                            .small()
                            .color(FAINT),
                    );
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Using your certificate").small().color(MUTED));
                        mono(ui, &h.cert_file, TEXT);
                    });
                }
            }
            ui.add_space(8.0);
            ui.label(RichText::new("Your own certificate (optional)").small().color(MUTED));
            egui::Grid::new("own-cert").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                for (label, which) in [("Certificate file", 0), ("Key file", 1)] {
                    ui.label(RichText::new(label).small().color(MUTED));
                    let v = if which == 0 { &mut self.edit.tls_cert_file } else { &mut self.edit.tls_key_file };
                    changed |= ui
                        .add(TextEdit::singleline(v).hint_text("empty: LocalAPI makes its own").desired_width(420.0).font(egui::TextStyle::Monospace))
                        .changed();
                    ui.end_row();
                }
            });
        });
        if let Some(c) = copy {
            ui.ctx().copy_text(c);
            self.toast("Copied", CYAN);
        }
        if let Some(ca) = trust {
            self.trust_running = true;
            let job = self.trust_job.clone();
            let engine = self.engine.clone();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let r = localapi::tls::trust_on_this_pc(std::path::Path::new(&ca));
                match &r {
                    Ok(n) => engine.log("info", "server", n),
                    Err(e) => engine.log("error", "server", e),
                }
                *job.lock().unwrap() = Some(r);
                ctx.request_repaint();
            });
            self.toast("Windows will ask you to confirm", CYAN);
        }
        changed
    }

    // ------------------------------------------------------------ Overview
    /// The overview's switch for sharing LocalAPI privately over Tailscale.
    fn tailscale_card(&mut self, ui: &mut Ui, t: f32) {
        let st = self.ts.lock().unwrap().clone();
        let busy = self.ts_busy.load(Ordering::SeqCst);
        let serving = st.as_ref().map(|s| s.serving).unwrap_or(false);
        let can = st.as_ref().map(|s| s.installed && s.running).unwrap_or(false);
        let lit = ui.ctx().animate_bool_with_time(egui::Id::new("ts-lit"), serving, 0.6);
        let accent = theme::mix(CYAN, MINT, lit);
        let mut switch_to: Option<bool> = None;
        let mut copy: Option<String> = None;
        let mut open_settings = false;
        block(
            ui,
            92.0,
            |p, r| {
                fx::panel(p, r, accent);
                // A small private network: three devices joined to this PC, links pulsing when shared.
                let c = pos2(r.left() + 46.0, r.center().y);
                fx::glow(p, c, 34.0, accent, 0.25 + 0.35 * lit);
                for k in 0..3 {
                    let a = t * 0.5 + k as f32 * std::f32::consts::TAU / 3.0;
                    let q = c + vec2(a.cos() * 22.0, a.sin() * 22.0);
                    p.line_segment([c, q], Stroke::new(1.5f32, alpha(accent, 0.35 + 0.5 * lit)));
                    if lit > 0.01 {
                        let f = ((t * 0.9 + k as f32 * 0.33) % 1.0) * lit;
                        p.circle_filled(c + (q - c) * f, 2.0, alpha(Color32::WHITE, 0.9 * lit));
                    }
                    p.circle_filled(q, 4.5, theme::mix(MUTED, accent, 0.4 + 0.6 * lit));
                }
                p.circle_filled(c, 7.5, accent);
                p.circle_filled(c, 3.0, Color32::WHITE);
            },
            |ui| {
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.add_space(88.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Reach LocalAPI from your other devices").size(16.5).color(TEXT));
                            ui.add_space(4.0);
                            let (txt, col) = match &st {
                                None => ("Checking…", MUTED),
                                Some(s) if !s.installed => ("Tailscale not installed", AMBER),
                                Some(s) if !s.running => ("Tailscale not connected", AMBER),
                                Some(s) if s.serving => ("Shared over Tailscale", MINT),
                                Some(_) => ("Only this PC", MUTED),
                            };
                            fx::pill(ui, txt, col);
                        });
                        ui.add_space(3.0);
                        match &st {
                            Some(s) if s.serving => {
                                let url = format!("{}/v1", s.url.clone().unwrap_or_default());
                                ui.horizontal(|ui| {
                                    let r = ui.add(egui::Label::new(RichText::new(&url).monospace().size(12.5).color(MINT)).sense(Sense::click()));
                                    if r.on_hover_text("Copy").clicked() {
                                        copy = Some(url.clone());
                                    }
                                    let key = self.engine.config().admin_key_hash.is_empty();
                                    ui.label(RichText::new(if key { "· set an admin key to open the panel from other devices" } else { "· private to your Tailscale devices" }).size(11.5).color(MUTED));
                                });
                            }
                            Some(s) => {
                                ui.label(RichText::new(&s.note).size(12.0).color(MUTED));
                            }
                            None => {
                                ui.label(RichText::new("Looking for Tailscale on this PC…").size(12.0).color(MUTED));
                            }
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(18.0);
                        if busy && st.is_some() {
                            let (r, _) = ui.allocate_exact_size(vec2(42.0, 23.0), Sense::hover());
                            fx::spinner(ui.painter(), r.center(), 9.0, t, accent);
                        } else if can {
                            let mut on = serving;
                            if fx::toggle(ui, &mut on).clicked() {
                                switch_to = Some(on);
                            }
                        } else if st.as_ref().map(|s| !s.installed).unwrap_or(false) {
                            if fx::ghost_button(ui, "Get Tailscale").clicked() {
                                localapi::scanner::open_url("https://tailscale.com/download");
                            }
                        }
                        if st.as_ref().map(|s| s.port_taken_by.is_some()).unwrap_or(false) && fx::ghost_button(ui, "Settings").clicked() {
                            open_settings = true;
                        }
                    });
                });
            },
        );
        if let Some(on) = switch_to {
            self.ts_set(on);
        }
        if let Some(u) = copy {
            ui.ctx().copy_text(u);
            self.toast("Tailscale address copied", CYAN);
        }
        if open_settings {
            self.go(Page::Settings);
        }
    }

    pub fn page_overview(&mut self, ui: &mut Ui, t: f32) {
        let backends = self.engine.backends();
        let busy = backends.iter().any(|b| b.stats.lock().unwrap().busy > 0);
        let energy = ui.ctx().animate_bool_with_time(egui::Id::new("energy"), busy, 0.5);
        let url = self.base_url();
        let running = self.server.is_some();
        let mut go_mm = false;
        let mut open_web = false;
        let mut scan = false;
        let mut copy = false;
        block(
            ui,
            250.0,
            |p, r| {
                fx::panel(p, r, INDIGO);
                fx::gradient_rect(p, r.shrink(1.0).with_max_x(r.left() + 320.0), alpha(INDIGO, 0.10), alpha(INDIGO, 0.0), alpha(PURPLE, 0.0), alpha(PURPLE, 0.10));
                fx::orb(p, pos2(r.left() + 160.0, r.center().y), 64.0, t, energy);
            },
            |ui| {
                ui.add_space(30.0);
                ui.horizontal(|ui| {
                    ui.add_space(320.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Your AI subscriptions, served as an API").size(27.0).strong().color(TEXT));
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new("Each agent on this PC gets its own OpenAI- or Anthropic-style endpoint, running in a live session that keeps its memory, skills and history.")
                                .size(14.0)
                                .color(MUTED),
                        );
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            let (r, resp) = ui.allocate_exact_size(vec2(330.0, 34.0), Sense::click());
                            let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.15);
                            let p = ui.painter();
                            p.rect_filled(r, 9, theme::mix(theme::SUNKEN, CARD_HI, h));
                            p.rect_stroke(r, 9, Stroke::new(1.0f32, theme::mix(LINE, MINT, h)), egui::StrokeKind::Inside);
                            fx::status_dot(p, pos2(r.left() + 16.0, r.center().y), if running { GREEN } else { RED }, t, running);
                            p.text(pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, format!("{url}/v1"), egui::FontId::monospace(13.0), MINT);
                            p.text(pos2(r.right() - 12.0, r.center().y), Align2::RIGHT_CENTER, "Copy", egui::FontId::proportional(12.0), theme::mix(MUTED, TEXT, h));
                            if resp.clicked() {
                                copy = true;
                            }
                            ui.add_space(8.0);
                            fx::pill(ui, if running { "Online" } else { "Offline" }, if running { GREEN } else { RED });
                        });
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if fx::primary_button(ui, "Open Mastermind", t).clicked() {
                                go_mm = true;
                            }
                            if fx::ghost_button(ui, "Open web panel").clicked() {
                                open_web = true;
                            }
                            if fx::ghost_button(ui, "Scan again").clicked() {
                                scan = true;
                            }
                        });
                    });
                });
            },
        );
        if copy {
            ui.ctx().copy_text(format!("{url}/v1"));
            self.toast("Base address copied", CYAN);
        }
        if go_mm {
            self.go(Page::Mastermind);
        }
        if open_web {
            localapi::scanner::open_url(&url);
        }
        if scan {
            self.rescan();
            self.go(Page::Agents);
        }

        // Reach it from other devices, over Tailscale.
        ui.add_space(14.0);
        self.tailscale_card(ui, t);

        // Stats.
        ui.add_space(14.0);
        let enabled = backends.iter().filter(|b| b.cfg.enabled).count();
        let live: usize = backends.iter().map(|b| b.live_sessions()).sum();
        let reqs = self.engine.total_requests.load(Ordering::Relaxed);
        let tokens: u64 = backends.iter().map(|b| { let s = b.stats.lock().unwrap(); s.tokens_in + s.tokens_out }).sum();
        let tiles = [
            ("Endpoints on", enabled as f32, backends.len().max(1) as f32, BLUE, format!("of {}", backends.len())),
            ("Live sessions", live as f32, (enabled * 2).max(1) as f32, GREEN, "kept warm".to_string()),
            ("Requests", reqs as f32, (reqs.max(10)) as f32 * 1.2, PURPLE, format!("{} tokens", tokens)),
            ("Uptime", (self.engine.uptime_secs() as f32 / 60.0).min(60.0), 60.0, MINT, uptime(self.engine.uptime_secs())),
        ];
        ui.horizontal(|ui| {
            let gap = 14.0;
            let w = (ui.available_width() - gap * 3.0) / 4.0;
            for (i, (label, val, max, col, sub)) in tiles.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(w, 108.0), Sense::hover());
                let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.2);
                let p = ui.painter();
                fx::card_3d(p, r, resp.hover_pos(), hov, *col);
                let shown = ui.ctx().animate_value_with_time(egui::Id::new(("tile", i)), *val, 0.8);
                let c = pos2(r.right() - 46.0, r.center().y);
                fx::ring(p, c, 24.0, shown / max, *col);
                fx::glow(p, c, 30.0, *col, 0.3 + hov * 0.4);
                let big = if i == 3 { uptime(self.engine.uptime_secs()) } else { format!("{}", shown.round() as i64) };
                fx::text(p, pos2(r.left() + 18.0, r.top() + 16.0), Align2::LEFT_TOP, label, 12.5, MUTED);
                fx::text(p, pos2(r.left() + 18.0, r.top() + 36.0), Align2::LEFT_TOP, &big, if i == 3 { 24.0 } else { 30.0 }, TEXT);
                fx::text(p, pos2(r.left() + 18.0, r.bottom() - 26.0), Align2::LEFT_TOP, sub, 11.5, theme::mix(MUTED, *col, 0.5));
                if i < 3 {
                    ui.add_space(gap - ui.spacing().item_spacing.x);
                }
            }
        });

        // Endpoint cards.
        section(ui, "Endpoints", "Hover a card to tilt it; click to edit its routing.");
        if backends.is_empty() {
            block(
                ui,
                150.0,
                |p, r| {
                    fx::panel(p, r, BLUE);
                    fx::icon(p, Rect::from_center_size(pos2(r.left() + 70.0, r.center().y), vec2(60.0, 60.0)), fx::Icon::Agents, t, 1.0);
                },
                |ui| {
                    ui.add_space(40.0);
                    ui.horizontal(|ui| {
                        ui.add_space(130.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new("No agents set up yet").size(18.0).color(TEXT));
                            ui.label(RichText::new("Scan this PC to find Claude Code, Codex, Gemini, Qwen, OpenCode, Copilot, Ollama or LM Studio.").color(MUTED));
                        });
                    });
                },
            );
            return;
        }
        struct C {
            id: Option<String>,
            name: String,
            sub: String,
            path: String,
            style: String,
            color: Color32,
            status: Status,
            lat: Vec<f32>,
            reqs: u64,
            idx: usize,
            enabled: bool,
            in_room: bool,
        }
        let mut cards: Vec<C> = backends
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let status = b.status();
                let s = b.stats.lock().unwrap();
                C {
                    id: Some(b.cfg.id.clone()),
                    name: b.cfg.name.clone(),
                    sub: format!("@{} · {}", b.cfg.mention, b.cfg.model),
                    path: format!("/{}{}", b.cfg.id, b.cfg.style.chat_path()),
                    style: b.cfg.style.label().into(),
                    color: parse_hex(&b.cfg.color),
                    status,
                    lat: s.latencies.iter().cloned().collect(),
                    reqs: s.requests,
                    idx: i,
                    enabled: b.cfg.enabled,
                    in_room: b.cfg.in_mastermind,
                }
            })
            .collect();
        let cfg = self.engine.config();
        if cfg.mastermind_enabled {
            cards.push(C {
                id: None,
                name: "Mastermind".into(),
                sub: format!("{} models in the room · @mention to single one out", backends.iter().filter(|b| b.cfg.enabled && b.cfg.in_mastermind).count()),
                path: format!("/mastermind{}", cfg.mastermind_style.chat_path()),
                style: cfg.mastermind_style.label().into(),
                color: PURPLE,
                status: if self.mm.live.is_some() { Status::Working } else { Status::Live },
                lat: vec![],
                reqs: 0,
                idx: usize::MAX,
                enabled: true,
                in_room: true,
            });
        }
        let cols = ((ui.available_width() + 14.0) / 320.0).floor().max(1.0) as usize;
        let w = (ui.available_width() - 14.0 * (cols as f32 - 1.0)) / cols as f32;
        let mut clicked: Option<usize> = None;
        let mut clicked_mm = false;
        let mut flips: Vec<(String, Option<bool>, Option<bool>)> = vec![];
        for row in cards.chunks(cols) {
            ui.horizontal(|ui| {
                for (j, c) in row.iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 168.0), Sense::click());
                    let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.22);
                    let painter = ui.painter().clone();
                    let p = &painter;
                    let inner = fx::card_3d(p, r, resp.hover_pos(), hov, c.color);
                    let sc = status_color(c.status);
                    // Avatar: a small spinning 3D cube in the agent's colour.
                    cube(p, pos2(inner.left() + 16.0, inner.top() + 16.0), 13.0, t * (0.6 + hov), c.color);
                    fx::text(p, pos2(inner.left() + 42.0, inner.top() + 2.0), Align2::LEFT_TOP, &c.name, 16.5, TEXT);
                    fx::text(p, pos2(inner.left() + 42.0, inner.top() + 22.0), Align2::LEFT_TOP, &c.sub, 11.5, MUTED);
                    fx::status_dot(p, pos2(inner.right() - 6.0, inner.top() + 10.0), sc, t, matches!(c.status, Status::Live | Status::Working));
                    fx::text(p, pos2(inner.right() - 18.0, inner.top() + 3.0), Align2::RIGHT_TOP, c.status.label(), 11.5, sc);
                    p.text(pos2(inner.left(), inner.top() + 50.0), Align2::LEFT_TOP, &c.path, egui::FontId::monospace(12.0), MINT);
                    fx::text(p, pos2(inner.left(), inner.top() + 70.0), Align2::LEFT_TOP, &c.style, 11.5, theme::mix(MUTED, c.color, 0.5));
                    let spark = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 34.0), pos2(inner.right() - 80.0, inner.bottom()));
                    if c.id.is_some() {
                        fx::sparkline(p, spark, &c.lat, theme::mix(c.color, MINT, 0.7));
                        fx::text(p, pos2(inner.right(), inner.bottom() - 30.0), Align2::RIGHT_TOP, &format!("{}", c.reqs), 20.0, TEXT);
                        fx::text(p, pos2(inner.right(), inner.bottom() - 8.0), Align2::RIGHT_TOP, "requests", 10.5, MUTED);
                    } else {
                        // Mastermind: orbiting members.
                        let center = pos2(spark.center().x - 40.0, spark.center().y - 4.0);
                        let n = backends.iter().filter(|b| b.cfg.enabled && b.cfg.in_mastermind).count().max(1);
                        for (k, b) in backends.iter().filter(|b| b.cfg.enabled && b.cfg.in_mastermind).enumerate() {
                            let a = t * 0.9 + k as f32 * std::f32::consts::TAU / n as f32;
                            let pt = center + vec2(a.cos() * 60.0, a.sin() * 12.0);
                            let z = (a.sin() + 1.0) * 0.5;
                            fx::glow(p, pt, 12.0, parse_hex(&b.cfg.color), 0.6);
                            p.circle_filled(pt, 3.0 + z * 2.0, parse_hex(&b.cfg.color));
                        }
                        fx::glow(p, center, 22.0, PURPLE, 0.8);
                        p.circle_filled(center, 4.0, Color32::WHITE);
                    }
                    // Quick switches: the endpoint itself, and its seat in the Mastermind room.
                    if let Some(id) = &c.id {
                        for (k, (label, val)) in [("On", c.enabled), ("Room", c.in_room)].into_iter().enumerate() {
                            let y = inner.top() + 50.0 + k as f32 * 26.0;
                            let tr = Rect::from_min_size(pos2(inner.right() - 42.0, y - 2.0), vec2(42.0, 23.0));
                            fx::text(p, pos2(tr.left() - 8.0, y + 2.0), Align2::RIGHT_TOP, label, 11.0, if val { TEXT } else { FAINT });
                            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(tr).layout(Layout::left_to_right(Align::Center)));
                            let mut v = val;
                            if k == 1 && !c.enabled {
                                child.disable();
                            }
                            let r = fx::toggle(&mut child, &mut v);
                            let r = r.on_hover_text(if k == 0 { "Switch this endpoint on or off" } else { "Include it in the Mastermind chat" });
                            if r.clicked() {
                                flips.push(if k == 0 { (id.clone(), Some(v), None) } else { (id.clone(), None, Some(v)) });
                            }
                        }
                    }
                    if resp.clicked() && flips.is_empty() {
                        if c.id.is_some() {
                            clicked = Some(c.idx);
                        } else {
                            clicked_mm = true;
                        }
                    }
                    if j + 1 < row.len() {
                        ui.add_space(14.0 - ui.spacing().item_spacing.x);
                    }
                }
            });
            ui.add_space(14.0);
        }
        for (id, en, room) in flips {
            self.switch_endpoint(&id, en, room);
        }
        if let Some(i) = clicked {
            self.selected = i;
            self.load_selected();
            self.go(Page::Endpoints);
        }
        if clicked_mm {
            self.go(Page::Mastermind);
        }
    }

    // -------------------------------------------------------------- Agents
    pub fn page_agents(&mut self, ui: &mut Ui, t: f32) {
        let scanning = self.scanning.load(Ordering::Relaxed);
        let found = self.engine.scan.lock().unwrap().clone();
        if found.is_empty() && !scanning {
            self.rescan();
        }
        let mut scan = false;
        block(
            ui,
            150.0,
            |p, r| {
                fx::panel(p, r, MINT);
                let c = pos2(r.right() - 110.0, r.center().y);
                // Big radar.
                for k in 1..=3 {
                    p.circle_stroke(c, 18.0 * k as f32, Stroke::new(1.0f32, alpha(MINT, 0.18)));
                }
                let speed = if scanning { 4.0 } else { 0.8 };
                let a = t * speed;
                for i in 0..24 {
                    let aa = a - i as f32 * 0.035;
                    p.line_segment([c, c + vec2(aa.cos(), aa.sin()) * 54.0], Stroke::new(2.0f32, alpha(MINT, 0.5 - i as f32 * 0.02)));
                }
                for (k, d) in found.iter().filter(|d| d.found).enumerate() {
                    let ang = k as f32 * 2.1 + 0.6;
                    let pt = c + vec2(ang.cos(), ang.sin()) * (22.0 + (k % 3) as f32 * 11.0);
                    fx::glow(p, pt, 10.0, parse_hex(&d.suggested.color), 0.8);
                    p.circle_filled(pt, 2.5, Color32::WHITE);
                }
            },
            |ui| {
                ui.add_space(22.0);
                ui.horizontal(|ui| {
                    ui.add_space(22.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Agents on this PC").size(27.0).strong().color(TEXT));
                        ui.label(RichText::new("LocalAPI looks for AI command-line agents and local model servers, and what each one carries: sign-in, memory files, skills and saved sessions.").color(MUTED));
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if fx::primary_button(ui, if scanning { "Scanning…" } else { "Scan this computer" }, t).clicked() {
                                scan = true;
                            }
                            let n = found.iter().filter(|d| d.found).count();
                            fx::pill(ui, &format!("{n} found"), if n > 0 { MINT } else { AMBER });
                        });
                    });
                });
            },
        );
        if scan {
            self.rescan();
        }
        ui.add_space(16.0);
        let existing: Vec<String> = self.edit.endpoints.iter().map(|e| e.id.clone()).collect();
        let mut add: Option<localapi::config::EndpointConfig> = None;
        let mut login: Option<localapi::scanner::Detected> = None;
        let mut sorted = found.clone();
        sorted.sort_by_key(|d| !d.found);
        for d in &sorted {
            let accent = if d.found { parse_hex(&d.suggested.color) } else { FAINT };
            card_frame(accent).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                    if d.found {
                        cube(ui.painter(), r.center(), 14.0, t * 0.7, accent);
                    } else {
                        ui.painter().circle_stroke(r.center(), 13.0, Stroke::new(1.0f32, FAINT));
                    }
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&d.name).size(17.0).color(if d.found { TEXT } else { MUTED }).strong());
                            fx::pill(ui, &d.vendor, accent);
                            if d.found {
                                fx::pill(ui, "Installed", MINT);
                            } else {
                                fx::pill(ui, "Not found", FAINT);
                            }
                            let lc = match d.login {
                                LoginState::LoggedIn => MINT,
                                LoginState::NotLoggedIn => AMBER,
                                _ => FAINT,
                            };
                            if d.found || d.config_dir.is_some() {
                                fx::pill(ui, d.login.label(), lc);
                            }
                        });
                        if let Some(p) = &d.path {
                            mono(ui, &p.display().to_string(), MUTED);
                        }
                        if d.found || d.config_dir.is_some() {
                            ui.horizontal(|ui| {
                                if !d.memory_files.is_empty() {
                                    fx::pill(ui, &format!("Memory: {}", d.memory_files.join(", ")), PURPLE);
                                }
                                if d.skills > 0 {
                                    fx::pill(ui, &format!("{} skills / extensions", d.skills), BLUE);
                                }
                                if d.sessions > 0 {
                                    fx::pill(ui, &format!("{} saved sessions", d.sessions), CYAN);
                                }
                                fx::pill(ui, d.suggested.driver.label(), INDIGO);
                            });
                        }
                        for n in &d.notes {
                            ui.label(RichText::new(n).small().color(AMBER));
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if d.found {
                            if existing.contains(&d.id) {
                                fx::pill(ui, "Endpoint ready", MINT);
                            } else if fx::primary_button(ui, "Add endpoint", t).clicked() {
                                add = Some(d.suggested.clone());
                            }
                            if d.login == LoginState::NotLoggedIn && fx::ghost_button(ui, "Sign in").clicked() {
                                login = Some(d.clone());
                            }
                        }
                    });
                });
            });
            ui.add_space(10.0);
        }
        if let Some(e) = add {
            let name = e.name.clone();
            self.edit.endpoints.push(e);
            self.save_settings();
            self.toast(format!("{name} now has its own endpoint"), MINT);
        }
        if let Some(d) = login {
            match localapi::scanner::launch_login(&d) {
                Ok(()) => self.toast(format!("{} sign-in opened in a new window", d.name), CYAN),
                Err(e) => self.toast(e, RED),
            }
        }
    }

    // ----------------------------------------------------------- Endpoints
    pub fn page_endpoints(&mut self, ui: &mut Ui, t: f32) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Endpoints & routing").size(28.0).color(TEXT).strong());
                ui.label(RichText::new("Each agent answers at its own address, in the API style you pick. Apps send OpenAI or Anthropic requests; LocalAPI routes them into a live session.").color(MUTED));
            });
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if self.dirty {
                if fx::primary_button(ui, "Save & apply", t).clicked() {
                    self.save_settings();
                }
                if fx::ghost_button(ui, "Discard changes").clicked() {
                    self.edit = self.engine.config();
                    self.dirty = false;
                    self.load_selected();
                }
                fx::pill(ui, "Unsaved changes", AMBER);
            } else {
                self.saved_pill(ui);
            }
        });
        ui.add_space(12.0);
        let base = self.base_url();
        let mut select: Option<usize> = None;
        let mut add_custom = false;
        let mut go_keys = false;
        ui.horizontal_top(|ui| {
            // Left: the list.
            ui.vertical(|ui| {
                ui.set_width(250.0);
                for (i, e) in self.edit.endpoints.iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(vec2(250.0, 54.0), Sense::click());
                    let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.15);
                    let sel = ui.ctx().animate_bool_with_time(egui::Id::new(("eps", i)), i == self.selected, 0.25);
                    let p = ui.painter();
                    let col = parse_hex(&e.color);
                    p.rect_filled(r, 12, theme::mix(theme::mix(CARD, CARD_HI, hov), theme::mix(CARD_HI, col, 0.12), sel));
                    p.rect_stroke(r, 12, Stroke::new(1.0f32, theme::mix(LINE, col, sel * 0.8)), egui::StrokeKind::Inside);
                    cube(p, pos2(r.left() + 24.0, r.center().y), 9.0, t * (0.3 + sel), col);
                    fx::text(p, pos2(r.left() + 44.0, r.top() + 9.0), Align2::LEFT_TOP, &e.name, 14.5, TEXT);
                    fx::text(p, pos2(r.left() + 44.0, r.top() + 29.0), Align2::LEFT_TOP, &format!("/{} · {}", e.id, if e.style == ApiStyle::OpenAI { "OpenAI" } else { "Anthropic" }), 11.5, MUTED);
                    let st = self.engine.backend(&e.id).map(|b| b.status()).unwrap_or(Status::Off);
                    fx::status_dot(p, pos2(r.right() - 16.0, r.center().y), if e.enabled { status_color(st) } else { FAINT }, t, e.enabled && st == Status::Working);
                    if resp.clicked() {
                        select = Some(i);
                    }
                    ui.add_space(4.0);
                }
                ui.add_space(6.0);
                if fx::ghost_button(ui, "+ Add a custom endpoint").clicked() {
                    add_custom = true;
                }
                ui.add_space(14.0);
                card_frame(PURPLE).show(ui, |ui| {
                    ui.set_width(214.0);
                    ui.label(RichText::new("Mastermind").strong().color(TEXT));
                    ui.label(RichText::new("All models answer; @name singles one out.").small().color(MUTED));
                    mono(ui, &format!("{base}/mastermind/v1"), MINT);
                    mono(ui, "model: \"mastermind\"", MUTED);
                });
            });
            ui.add_space(12.0);
            // Right: the editor.
            ui.vertical(|ui| {
                let idx = self.selected;
                if idx >= self.edit.endpoints.len() {
                    card_frame(BLUE).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("No endpoint selected").color(MUTED));
                        ui.label("Add one from the Agents page, or add a custom endpoint.");
                    });
                    return;
                }
                let mut changed = false;
                let mut args_changed = false;
                let mut env_changed = false;
                let mut remove = false;
                let mut test = false;
                let mut warm = false;
                let mut restart = false;
                let col = parse_hex(&self.edit.endpoints[idx].color);
                card_frame(col).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let e: &mut EndpointConfig = &mut self.edit.endpoints[idx];
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&e.name).size(21.0).strong().color(TEXT));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            changed |= fx::toggle(ui, &mut e.enabled).changed();
                            ui.label(RichText::new(if e.enabled { "On" } else { "Off" }).color(MUTED));
                        });
                    });
                    // The address to give apps.
                    let addr = format!("{base}/{}/v1", e.id);
                    ui.add_space(6.0);
                    egui::Frame::default().fill(theme::SUNKEN).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Base URL").small().color(MUTED));
                            mono(ui, &addr, MINT);
                            if ui.small_button("Copy").clicked() {
                                ui.ctx().copy_text(addr.clone());
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Chat path").small().color(MUTED));
                            mono(ui, &format!("POST /{}{}", e.id, e.style.chat_path()), TEXT);
                            ui.label(RichText::new(format!("model \"{}\"", e.model)).small().color(MUTED));
                        });
                    });
                    ui.add_space(10.0);
                    egui::Grid::new("ep-grid").num_columns(2).spacing([18.0, 10.0]).min_col_width(130.0).show(ui, |ui| {
                        ui.label(RichText::new("API style").color(MUTED));
                        ui.horizontal(|ui| {
                            for s in [ApiStyle::OpenAI, ApiStyle::Anthropic] {
                                if ui.selectable_label(e.style == s, s.label()).clicked() {
                                    e.style = s;
                                    changed = true;
                                }
                            }
                            ui.label(RichText::new("(both formats are always answered)").small().color(FAINT));
                        });
                        ui.end_row();
                        ui.label(RichText::new("Name").color(MUTED));
                        changed |= ui.add(TextEdit::singleline(&mut e.name).desired_width(280.0)).changed();
                        ui.end_row();
                        ui.label(RichText::new("Address name").color(MUTED));
                        changed |= ui.add(TextEdit::singleline(&mut e.id).desired_width(180.0)).changed();
                        ui.end_row();
                        ui.label(RichText::new("@mention").color(MUTED));
                        ui.horizontal(|ui| {
                            changed |= ui.add(TextEdit::singleline(&mut e.mention).desired_width(140.0)).changed();
                            changed |= fx::toggle(ui, &mut e.in_mastermind).changed();
                            ui.label(RichText::new("In the Mastermind room").color(MUTED));
                        });
                        ui.end_row();
                        ui.label(RichText::new("Model name").color(MUTED));
                        changed |= ui.add(TextEdit::singleline(&mut e.model).desired_width(220.0)).changed();
                        ui.end_row();
                        ui.label(RichText::new("Connection").color(MUTED));
                        egui::ComboBox::from_id_salt("driver").selected_text(e.driver.label()).width(240.0).show_ui(ui, |ui| {
                            for d in [DriverKind::ClaudeStream, DriverKind::Acp, DriverKind::OpenAiUpstream] {
                                changed |= ui.selectable_value(&mut e.driver, d, d.label()).changed();
                            }
                        });
                        ui.end_row();
                        ui.label(RichText::new(if e.driver == DriverKind::OpenAiUpstream { "Server address" } else { "Program" }).color(MUTED));
                        changed |= ui.add(TextEdit::singleline(&mut e.command).desired_width(f32::INFINITY).font(egui::TextStyle::Monospace)).changed();
                        ui.end_row();
                        if e.driver != DriverKind::OpenAiUpstream {
                            ui.label(RichText::new("Arguments").color(MUTED));
                            args_changed |= ui.add(TextEdit::singleline(&mut self.args_text).desired_width(f32::INFINITY).font(egui::TextStyle::Monospace)).changed();
                            ui.end_row();
                            ui.label(RichText::new("Session history").color(MUTED));
                            ui.horizontal(|ui| {
                                egui::ComboBox::from_id_salt("sess").selected_text(e.session_mode.label()).width(200.0).show_ui(ui, |ui| {
                                    for m in [SessionMode::New, SessionMode::ContinueLast, SessionMode::Resume] {
                                        changed |= ui.selectable_value(&mut e.session_mode, m, m.label()).changed();
                                    }
                                });
                                if e.session_mode == SessionMode::Resume {
                                    changed |= ui.add(TextEdit::singleline(&mut e.resume_id).hint_text("session id").desired_width(200.0)).changed();
                                }
                            });
                            ui.end_row();
                            ui.label(RichText::new("Work folder").color(MUTED));
                            changed |= ui.add(TextEdit::singleline(&mut e.workdir).hint_text("your home folder").desired_width(f32::INFINITY)).changed();
                            ui.end_row();
                        }
                        ui.label(RichText::new("Extra settings").color(MUTED));
                        env_changed |= ui.add(TextEdit::multiline(&mut self.env_text).hint_text("NAME=value, one per line (API_KEY for model servers)").desired_rows(2).desired_width(f32::INFINITY)).changed();
                        ui.end_row();
                        ui.label(RichText::new("API keys").color(MUTED));
                        ui.horizontal(|ui| {
                            let keys = self.engine.config().api_keys;
                            let opening: Vec<String> = keys.iter().filter(|k| k.allows(&e.id)).map(|k| k.name.clone()).collect();
                            let note = if keys.is_empty() {
                                "No API keys yet: every app on this computer can use it.".to_string()
                            } else if opening.is_empty() {
                                "No API key opens this endpoint yet.".to_string()
                            } else {
                                format!("Opened by: {}", opening.join(", "))
                            };
                            ui.label(RichText::new(note).small().color(MUTED));
                            if ui.small_button("Manage keys").clicked() {
                                go_keys = true;
                            }
                        });
                        ui.end_row();
                        ui.label(RichText::new("Limits").color(MUTED));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("time limit").small().color(MUTED));
                            changed |= ui.add(egui::DragValue::new(&mut e.timeout_secs).range(5..=7200).suffix(" s")).changed();
                            ui.label(RichText::new("live sessions").small().color(MUTED));
                            changed |= ui.add(egui::DragValue::new(&mut e.max_sessions).range(1..=32)).changed();
                        });
                        ui.end_row();
                        ui.label(RichText::new("Colour").color(MUTED));
                        ui.horizontal(|ui| {
                            for hex in localapi::config::LILAC_SWATCHES {
                                let c = parse_hex(hex);
                                let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                                ui.painter().circle_filled(r.center(), 8.0, c);
                                if e.color.eq_ignore_ascii_case(hex) {
                                    ui.painter().circle_stroke(r.center(), 10.5, Stroke::new(1.5f32, Color32::WHITE));
                                }
                                if resp.clicked() {
                                    e.color = hex.into();
                                    changed = true;
                                }
                            }
                        });
                        ui.end_row();
                    });
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if fx::ghost_button(ui, "Send a test message").clicked() {
                            test = true;
                        }
                        if fx::ghost_button(ui, "Open a session now").clicked() {
                            warm = true;
                        }
                        if fx::ghost_button(ui, "Close its sessions").clicked() {
                            restart = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(egui::Button::new(RichText::new("Remove").color(RED)).fill(alpha(RED, 0.08))).clicked() {
                                remove = true;
                            }
                        });
                    });
                    let id = e.id.clone();
                    if self.testing.lock().unwrap().contains(&id) {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                            fx::spinner(ui.painter(), r.center(), 7.0, t, CYAN);
                            ui.label(RichText::new("Waiting for the agent…").color(MUTED));
                        });
                    } else if let Some((ok, msg)) = self.tests.lock().unwrap().get(&id) {
                        ui.label(RichText::new(format!("{} {msg}", if *ok { "✔ Answered:" } else { "✖" })).color(if *ok { MINT } else { RED }));
                    }
                    if let Some(b) = self.engine.backend(&id) {
                        if let Some(sid) = b.stats.lock().unwrap().session_id.clone() {
                            ui.label(RichText::new(format!("Latest session id: {sid}")).small().color(FAINT));
                        }
                    }
                });
                if args_changed {
                    self.edit.endpoints[idx].args = split_args(&self.args_text);
                    changed = true;
                }
                if env_changed {
                    self.edit.endpoints[idx].env = self
                        .env_text
                        .lines()
                        .filter_map(|l| l.split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
                        .filter(|(k, _)| !k.is_empty())
                        .collect();
                    changed = true;
                }
                if changed {
                    self.dirty = true;
                }
                let id = self.edit.endpoints[idx].id.clone();
                if test {
                    if self.dirty {
                        self.save_settings();
                    }
                    self.test_endpoint(id.clone());
                }
                if warm {
                    match self.engine.warm(&id) {
                        Ok(()) => self.toast("Session open and waiting", MINT),
                        Err(e) => self.toast(e, RED),
                    }
                }
                if restart {
                    self.engine.restart(&id);
                    self.toast("Sessions closed", CYAN);
                }
                if remove {
                    self.edit.endpoints.remove(idx);
                    self.selected = 0;
                    self.dirty = true;
                    self.load_selected();
                }
            });
        });
        if let Some(i) = select {
            self.selected = i;
            self.load_selected();
        }
        if add_custom {
            let n = self.edit.endpoints.len() + 1;
            self.edit.endpoints.push(EndpointConfig { id: format!("custom-{n}"), name: format!("Custom agent {n}"), mention: format!("custom{n}"), ..Default::default() });
            self.selected = self.edit.endpoints.len() - 1;
            self.dirty = true;
            self.load_selected();
        }
        if go_keys {
            self.go(Page::Settings);
        }
    }

    // ---------------------------------------------------------- Mastermind
    pub fn page_mastermind(&mut self, ui: &mut Ui, t: f32) {
        let ws_now = self.engine.workspace(&self.mm.ws);
        let sharing = ws_now.sharing_allowed();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Mastermind").size(28.0).color(TEXT).strong());
                ui.label(RichText::new("Every model in the room answers. @mention one to single it out; models can answer each other.").color(MUTED));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.selectable_label(self.mm.show_audit, "Audit trail").clicked() {
                    self.mm.show_audit = !self.mm.show_audit;
                }
                if fx::ghost_button(ui, "New chat").clicked() {
                    self.mm.items.clear();
                    self.mm.history.clear();
                }
                let mut ids = self.engine.workspace_ids();
                if !ids.contains(&self.mm.ws) {
                    ids.insert(0, self.mm.ws.clone());
                }
                let add = ui.add(TextEdit::singleline(&mut self.mm.new_ws).hint_text("new workspace").desired_width(120.0));
                if add.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.mm.new_ws.trim().is_empty() {
                    self.mm.ws = localapi::config::slug(&self.mm.new_ws);
                    self.mm.new_ws.clear();
                    self.mm.items.clear();
                    self.mm.history.clear();
                }
                egui::ComboBox::from_id_salt("ws").selected_text(format!("Workspace: {}", self.mm.ws)).show_ui(ui, |ui| {
                    for id in ids {
                        if ui.selectable_label(self.mm.ws == id, &id).clicked() && self.mm.ws != id {
                            self.mm.ws = id.clone();
                            self.mm.items.clear();
                            self.mm.history.clear();
                        }
                    }
                });
            });
        });
        ui.add_space(10.0);

        // Consent banner.
        let mut consent = sharing;
        let accent = if sharing { MINT } else { AMBER };
        card_frame(accent).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if fx::toggle(ui, &mut consent).changed() {
                    self.engine.set_consent(&self.mm.ws, consent, "you (this computer)");
                    self.toast(if consent { "Models may now see each other's messages here" } else { "Sharing stopped for this workspace" }, accent);
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(if sharing { "Models in this workspace can see and answer each other" } else { "Models in this workspace answer on their own. Switch on to let them see and answer each other" }).color(TEXT));
                    ui.label(
                        RichText::new("Every model-to-model message passes the local risk gate first (secrets and e-mails masked, injections and destructive commands blocked), is sealed in an envelope, gets a receipt and is written to the audit trail.")
                            .small()
                            .color(MUTED),
                    );
                });
            });
        });
        ui.add_space(8.0);
        // Who's in the room: click a model to switch it in or out of the Mastermind chat.
        let mut room_flip: Option<(String, bool)> = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("In the room:").small().color(MUTED));
            for b in self.engine.backends().into_iter().filter(|b| b.cfg.enabled) {
                let col = parse_hex(&b.cfg.color);
                let on = b.cfg.in_mastermind;
                let k = ui.ctx().animate_bool_with_time(egui::Id::new(("room", &b.cfg.id)), on, 0.3);
                let font = egui::FontId::proportional(12.5);
                let galley = ui.painter().layout_no_wrap(b.cfg.name.clone(), font, theme::mix(FAINT, TEXT, k));
                let size = vec2(galley.size().x + 40.0, 28.0);
                let (rect, r) = ui.allocate_exact_size(size, Sense::click());
                let hov = ui.ctx().animate_bool_with_time(r.id, r.hovered(), 0.15);
                let p = ui.painter();
                p.rect_filled(rect, 14, alpha(col, 0.03 + 0.16 * k + 0.05 * hov));
                p.rect_stroke(rect, 14, Stroke::new(1.0f32, alpha(col, 0.18 + 0.5 * k + 0.2 * hov)), egui::StrokeKind::Inside);
                let dot = pos2(rect.left() + 15.0, rect.center().y);
                p.circle_stroke(dot, 5.0, Stroke::new(1.5f32, theme::mix(FAINT, col, k)));
                p.circle_filled(dot, 3.2 * k, col);
                if k > 0.5 {
                    fx::glow(p, dot, 9.0, col, 0.35 * k);
                }
                p.galley(pos2(rect.left() + 28.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
                let r = r.on_hover_text(if on { "In the room. Click to leave it out." } else { "Left out. Click to bring it into the room." });
                if r.clicked() {
                    room_flip = Some((b.cfg.id.clone(), !on));
                }
            }
            let off: Vec<String> = self.engine.backends().into_iter().filter(|b| !b.cfg.enabled).map(|b| b.cfg.name.clone()).collect();
            if !off.is_empty() {
                ui.label(RichText::new(format!("Endpoints switched off: {}", off.join(", "))).small().color(FAINT));
            }
        });
        if let Some((id, v)) = room_flip {
            self.switch_endpoint(&id, None, Some(v));
        }
        ui.add_space(8.0);

        let screen_h = ui.ctx().screen_rect().height();
        let chat_h = (screen_h - 360.0).max(260.0);
        let audit_w = if self.mm.show_audit { 300.0 } else { 0.0 };
        let mut review: Option<String> = None;
        ui.horizontal_top(|ui| {
            let chat_w = ui.available_width() - audit_w - if audit_w > 0.0 { 14.0 + ui.spacing().item_spacing.x } else { 0.0 };
            ui.vertical(|ui| {
                ui.set_width(chat_w);
                egui::Frame::default()
                    .fill(alpha(theme::SUNKEN, 0.85))
                    .corner_radius(CornerRadius::same(14))
                    .stroke(Stroke::new(1.0f32, LINE))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(chat_w - 28.0);
                        egui::ScrollArea::vertical().id_salt("mm-chat").max_height(chat_h).min_scrolled_height(chat_h).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                            if self.mm.items.is_empty() && self.mm.live.is_none() {
                                empty_room(ui, t, &self.engine);
                            }
                            let now = self.now;
                            for it in &self.mm.items {
                                if let Some(env) = draw_item(ui, it, now, t) {
                                    review = Some(env);
                                }
                            }
                            if let Some(live) = &self.mm.live {
                                let l = live.lock().unwrap();
                                if l.slots.is_empty() {
                                    ui.horizontal(|ui| {
                                        let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                                        fx::spinner(ui.painter(), r.center(), 8.0, t, CYAN);
                                        ui.label(RichText::new("Opening sessions…").color(MUTED));
                                    });
                                }
                                for s in l.slots.iter().filter(|s| !s.finished || true) {
                                    let b = self.engine.backend(&s.backend);
                                    let (name, col) = b.map(|b| (b.cfg.name.clone(), parse_hex(&b.cfg.color))).unwrap_or((s.backend.clone(), INDIGO));
                                    live_bubble(ui, &name, col, &s.kind, &s.to, &s.text, s.finished, t);
                                }
                            }
                        });
                    });
                ui.add_space(10.0);
                // Mention chips.
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Ask:").small().color(MUTED));
                    for b in self.engine.backends().into_iter().filter(|b| b.cfg.enabled && b.cfg.in_mastermind) {
                        let col = parse_hex(&b.cfg.color);
                        let txt = format!("@{}", b.cfg.mention);
                        let resp = ui.add(egui::Button::new(RichText::new(&txt).color(theme::mix(col, TEXT, 0.6)).size(12.5)).fill(alpha(col, 0.10)).stroke(Stroke::new(1.0f32, alpha(col, 0.4))).corner_radius(CornerRadius::same(12)));
                        if resp.clicked() {
                            if !self.mm.input.is_empty() && !self.mm.input.ends_with(' ') {
                                self.mm.input.push(' ');
                            }
                            self.mm.input.push_str(&txt);
                            self.mm.input.push(' ');
                        }
                    }
                    if ui.add(egui::Button::new(RichText::new("@all").size(12.5).color(TEXT)).fill(alpha(PURPLE, 0.12)).corner_radius(CornerRadius::same(12))).clicked() {
                        self.mm.input.push_str("@all ");
                    }
                });
                ui.add_space(6.0);
                let busy = self.mm.live.is_some();
                ui.horizontal(|ui| {
                    let edit = ui.add(
                        TextEdit::multiline(&mut self.mm.input)
                            .hint_text("Message the room… (Enter to send, Shift+Enter for a new line)")
                            .desired_rows(2)
                            .desired_width(chat_w - 120.0),
                    );
                    let enter = edit.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                    if enter {
                        let trimmed = self.mm.input.trim_end_matches('\n').to_string();
                        self.mm.input = trimmed;
                    }
                    if (fx::primary_button(ui, if busy { "Thinking…" } else { "Send" }, t).clicked() || enter) && !busy {
                        self.send_mastermind();
                    }
                });
            });
            if audit_w > 0.0 {
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    ui.set_width(audit_w);
                    audit_panel(ui, &ws_now, chat_h + 90.0);
                });
            }
        });
        if let Some(env) = review {
            self.request_review(env);
        }
    }

    // -------------------------------------------------------------- Logins
    pub fn page_logins(&mut self, ui: &mut Ui, t: f32) {
        header(ui, "Logins", "LocalAPI uses each agent's own sign-in, so it runs on your subscription. Your passwords and tokens never pass through LocalAPI.");
        let found = self.engine.scan.lock().unwrap().clone();
        if found.is_empty() {
            self.rescan();
        }
        let mut login = None;
        let mut open = None;
        let list: Vec<_> = found.iter().filter(|d| d.found || d.config_dir.is_some()).cloned().collect();
        if list.is_empty() {
            card_frame(AMBER).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label("No agents with a sign-in were found yet. Install one, then scan again on the Agents page.");
            });
        }
        let cols = 2;
        for row in list.chunks(cols) {
            ui.horizontal_top(|ui| {
                let w = (ui.available_width() - 14.0) / cols as f32;
                for d in row {
                    let ok = d.login == LoginState::LoggedIn || d.login == LoginState::NotNeeded;
                    let col = if ok { MINT } else if d.login == LoginState::NotLoggedIn { AMBER } else { FAINT };
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        card_frame(col).show(ui, |ui| {
                            ui.set_width(w - 36.0);
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                                fx::glow(ui.painter(), r.center(), 30.0, col, 0.5);
                                fx::icon(ui.painter(), r.shrink(8.0), fx::Icon::Logins, t, if ok { 1.0 } else { 0.25 });
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&d.name).size(17.0).strong().color(TEXT));
                                    ui.horizontal(|ui| {
                                        fx::pill(ui, d.login.label(), col);
                                        fx::pill(ui, &d.vendor, parse_hex(&d.suggested.color));
                                    });
                                });
                            });
                            if let Some(c) = &d.config_dir {
                                mono(ui, &c.display().to_string(), MUTED);
                            }
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if d.found && d.vendor != "Local" {
                                    let label = if d.login == LoginState::LoggedIn { "Switch account" } else { "Sign in" };
                                    if fx::ghost_button(ui, label).clicked() {
                                        login = Some(d.clone());
                                    }
                                }
                                if let Some(c) = &d.config_dir {
                                    if fx::ghost_button(ui, "Open its folder").clicked() {
                                        open = Some(c.clone());
                                    }
                                }
                            });
                        });
                    });
                    ui.add_space(14.0 - ui.spacing().item_spacing.x);
                }
            });
            ui.add_space(14.0);
        }
        if let Some(d) = login {
            match localapi::scanner::launch_login(&d) {
                Ok(()) => self.toast(format!("{} opened in a new window: finish signing in there", d.name), CYAN),
                Err(e) => self.toast(e, RED),
            }
        }
        if let Some(p) = open {
            localapi::scanner::open_folder(&p);
        }
    }

    // -------------------------------------------------------------- Status
    pub fn page_status(&mut self, ui: &mut Ui, t: f32) {
        header(ui, "Status", "Live health of every endpoint, refreshed as requests come in.");
        let backends = self.engine.backends();
        let mut restart = None;
        let mut test = None;
        let mut flip: Option<(String, bool)> = None;
        for b in &backends {
            let s = b.stats.lock().unwrap().clone();
            let st = b.status();
            let col = parse_hex(&b.cfg.color);
            card_frame(status_color(st)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                    fx::status_dot(ui.painter(), r.center(), status_color(st), t, matches!(st, Status::Live | Status::Working));
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&b.cfg.name).size(16.5).strong().color(TEXT));
                            fx::pill(ui, st.label(), status_color(st));
                            if self.testing.lock().unwrap().contains(&b.cfg.id) {
                                let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                                fx::spinner(ui.painter(), r.center(), 6.0, t, CYAN);
                            }
                        });
                        let avg = if s.latencies.is_empty() { 0.0 } else { s.latencies.iter().sum::<f32>() / s.latencies.len() as f32 };
                        ui.label(
                            RichText::new(format!(
                                "{} live session(s) · {} requests · {} errors · average {:.1}s · last used {}",
                                b.live_sessions(),
                                s.requests,
                                s.errors,
                                avg / 1000.0,
                                ago(s.last_used)
                            ))
                            .color(MUTED),
                        );
                        if let Some(e) = &s.last_error {
                            ui.label(RichText::new(e).small().color(RED));
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut on = b.cfg.enabled;
                        if fx::toggle(ui, &mut on).on_hover_text("Switch this endpoint on or off").clicked() {
                            flip = Some((b.cfg.id.clone(), on));
                        }
                        ui.label(RichText::new(if b.cfg.enabled { "On" } else { "Off" }).small().color(if b.cfg.enabled { TEXT } else { FAINT }));
                        ui.add_space(10.0);
                        if fx::ghost_button(ui, "Restart").clicked() {
                            restart = Some(b.cfg.id.clone());
                        }
                        if fx::ghost_button(ui, "Test").clicked() {
                            test = Some(b.cfg.id.clone());
                        }
                        let (r, _) = ui.allocate_exact_size(vec2(220.0, 44.0), Sense::hover());
                        let vals: Vec<f32> = s.latencies.iter().cloned().collect();
                        fx::sparkline(ui.painter(), r, &vals, col);
                    });
                });
            });
            ui.add_space(10.0);
        }
        if backends.is_empty() {
            ui.label(RichText::new("No endpoints yet.").color(MUTED));
        }
        if let Some((id, on)) = flip {
            self.switch_endpoint(&id, Some(on), None);
        }
        if let Some(id) = restart {
            self.engine.restart(&id);
            self.toast("Sessions closed; the next message starts fresh", CYAN);
        }
        if let Some(id) = test {
            self.test_endpoint(id);
        }

        section(ui, "Activity log", "");
        ui.add(TextEdit::singleline(&mut self.log_filter).hint_text("Filter…").desired_width(260.0));
        ui.add_space(6.0);
        let logs = self.engine.logs();
        let filter = self.log_filter.to_ascii_lowercase();
        egui::Frame::default().fill(theme::SUNKEN).corner_radius(CornerRadius::same(12)).stroke(Stroke::new(1.0f32, LINE)).inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let now = localapi::now_millis();
            let mut shown = 0;
            for l in logs.iter().rev() {
                if !filter.is_empty() && !l.text.to_ascii_lowercase().contains(&filter) && !l.source.contains(&filter) {
                    continue;
                }
                shown += 1;
                if shown > 120 {
                    break;
                }
                let col = match l.level.as_str() {
                    "error" => RED,
                    "warn" => AMBER,
                    _ => GREEN,
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{:>7}", ago_ms(now, l.time_ms))).monospace().size(11.5).color(FAINT));
                    fx::pill(ui, &l.source, col);
                    ui.label(RichText::new(&l.text).monospace().size(12.0).color(if l.level == "error" { RED } else { TEXT }));
                });
            }
            if shown == 0 {
                ui.label(RichText::new("Nothing yet.").color(MUTED));
            }
        });
    }

    // ------------------------------------------------------------ Settings
    pub fn page_settings(&mut self, ui: &mut Ui, t: f32) {
        header(ui, "Settings", "Where LocalAPI listens, who may use it, and how to reach it from other devices.");
        if self.dirty {
            ui.horizontal(|ui| {
                if fx::primary_button(ui, "Save & apply", t).clicked() {
                    self.save_settings();
                }
                if fx::ghost_button(ui, "Discard changes").clicked() {
                    self.edit = self.engine.config();
                    self.dirty = false;
                }
            });
            ui.add_space(10.0);
        }
        let mut changed = false;
        let running = self.server.is_some();
        let url = self.base_url();
        let mut start = false;
        let mut stop = false;
        card_frame(if running { GREEN } else { RED }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                fx::status_dot(ui.painter(), r.center(), if running { GREEN } else { RED }, t, running);
                ui.label(RichText::new(if running { format!("Serving at {url}") } else { "The API server is stopped".into() }).size(16.0).color(TEXT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if running {
                        if fx::ghost_button(ui, "Stop").clicked() {
                            stop = true;
                        }
                        if fx::ghost_button(ui, "Restart").clicked() {
                            stop = true;
                            start = true;
                        }
                        if fx::ghost_button(ui, "Open web panel").clicked() {
                            localapi::scanner::open_url(&url);
                        }
                    } else if fx::primary_button(ui, "Start", t).clicked() {
                        start = true;
                    }
                });
            });
            if let Some(e) = &self.server_error {
                ui.label(RichText::new(e).color(RED));
            }
            ui.add_space(8.0);
            let mut remote = self.edit.host == "0.0.0.0";
            if fx::toggle_row(ui, &mut remote, "Let other devices reach LocalAPI", "For Tailscale or your home network. Set an API key and an admin key first.") {
                self.edit.host = if remote { "0.0.0.0".into() } else { "127.0.0.1".into() };
                changed = true;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("Port").color(MUTED));
                changed |= ui.add(egui::DragValue::new(&mut self.edit.port).range(1024..=65535)).changed();
                ui.add_space(20.0);
                changed |= fx::toggle(ui, &mut self.edit.start_server_on_launch).changed();
                ui.label(RichText::new("Start the server when LocalAPI opens").color(MUTED));
            });
        });
        if stop {
            self.stop_server();
        }
        if start {
            self.start_server();
        }
        ui.add_space(12.0);

        self.window_card(ui);
        ui.add_space(12.0);

        changed |= self.https_card(ui, t);
        ui.add_space(12.0);

        self.api_keys_card(ui, t);
        ui.add_space(12.0);
        self.admin_key_card(ui, t);
        ui.add_space(12.0);

        self.tailscale_card(ui, t);
        ui.add_space(8.0);
        card_frame(MINT).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Tailscale details").size(15.0).strong().color(TEXT));
            ui.label(RichText::new("LocalAPI stays on this computer only; Tailscale shares it privately with your own devices on its own port, so anything else you already share over Tailscale is left as it is.").small().color(MUTED));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Tailscale port").color(MUTED));
                changed |= ui.add(egui::DragValue::new(&mut self.edit.tailscale_https_port).range(1..=65535)).changed();
                ui.label(RichText::new("(switch sharing off and on again after changing it)").small().color(FAINT));
            });
            let cmd = format!("tailscale {}", localapi::tailscale::serve_args(self.edit.port, self.edit.tailscale_https_port, true).join(" "));
            ui.horizontal(|ui| {
                ui.label(RichText::new("Same as running").small().color(MUTED));
                egui::Frame::default().fill(theme::SUNKEN).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| mono(ui, &cmd, CYAN));
                if ui.small_button("Copy").clicked() {
                    ui.ctx().copy_text(cmd.clone());
                }
            });
            ui.label(RichText::new("Requests that arrive through Tailscale count as other devices: the control panel needs the admin key, and apps need the API key if you set one.").small().color(MUTED));
        });
        ui.add_space(12.0);

        card_frame(INDIGO).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Mastermind").size(17.0).strong().color(TEXT));
            changed |= fx::toggle_row(ui, &mut self.edit.mastermind_enabled, "Mastermind endpoint", "/mastermind/v1 and model \"mastermind\" on /v1");
            changed |= fx::toggle_row(ui, &mut self.edit.mastermind_shared_context, "Share the last round with every model", "Only in workspaces where you allowed sharing");
            changed |= fx::toggle_row(ui, &mut self.edit.mastermind_receipts_in_text, "End API answers with their receipts", "So apps never spend silently");
            ui.horizontal(|ui| {
                ui.label(RichText::new("Shown style").color(MUTED));
                for s in [ApiStyle::OpenAI, ApiStyle::Anthropic] {
                    if ui.selectable_label(self.edit.mastermind_style == s, s.label()).clicked() {
                        self.edit.mastermind_style = s;
                        changed = true;
                    }
                }
            });
        });
        ui.add_space(12.0);

        card_frame(BLUE).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("About").size(17.0).strong().color(TEXT));
            ui.label(RichText::new(format!("LocalAPI {} for Windows · a Mac app is planned for version 2", env!("CARGO_PKG_VERSION"))).color(MUTED));
            let path = localapi::config::Config::path();
            ui.horizontal(|ui| {
                ui.label(RichText::new("Settings file").small().color(MUTED));
                mono(ui, &path.display().to_string(), TEXT);
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Audit trail").small().color(MUTED));
                mono(ui, &path.with_file_name("audit.jsonl").display().to_string(), TEXT);
                if let Some(dir) = path.parent() {
                    if ui.small_button("Open folder").clicked() {
                        let _ = std::fs::create_dir_all(dir);
                        localapi::scanner::open_folder(dir);
                    }
                }
            });
            if !self.persist {
                ui.label(RichText::new("Preview mode: changes are not saved.").small().color(AMBER));
            }
        });
        if changed {
            self.dirty = true;
        }
    }

    /// Settings → the system tray and starting with Windows. These apply right away.
    fn window_card(&mut self, ui: &mut Ui) {
        let mut close = self.edit.close_to_tray;
        let mut minimize = self.edit.minimize_to_tray;
        let mut startup = self.startup_on;
        let mut in_tray = self.startup_tray;
        let (mut set_close, mut set_min, mut set_start) = (false, false, false);
        card_frame(PURPLE).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Window and startup").size(15.0).strong().color(TEXT));
                if self.has_tray || self.screenshot.is_some() {
                    fx::pill(ui, "Tray icon by the clock", MINT);
                }
            });
            ui.label(RichText::new("LocalAPI can keep serving your apps with its window out of the way. Its tray icon opens the window with a click; right-click it for the web panel or to quit.").small().color(MUTED));
            ui.add_space(6.0);
            set_close = fx::toggle_row(ui, &mut close, "Keep running in the tray when I close the window", "The server and live sessions stay up; quit from the tray icon.");
            set_min = fx::toggle_row(ui, &mut minimize, "Minimize to the tray", "Minimizing hides LocalAPI from the taskbar; click the tray icon to bring it back.");
            ui.add_space(4.0);
            set_start = fx::toggle_row(ui, &mut startup, "Start LocalAPI when I sign in to Windows", "Just for your Windows account; no administrator rights needed.");
            if startup {
                ui.indent("startup-tray", |ui| {
                    if fx::toggle_row(ui, &mut in_tray, "Start tucked away in the tray", "It starts serving without opening its window.") {
                        set_start = true;
                    }
                });
            }
            if let Some(e) = &self.startup_error {
                ui.label(RichText::new(e).small().color(RED));
            }
            if !self.has_tray && self.screenshot.is_none() {
                ui.label(RichText::new("The tray icon couldn't be added on this computer, so closing and minimizing behave as usual.").small().color(AMBER));
            }
        });
        if set_close {
            self.set_tray_option(Some(close), None);
        }
        if set_min {
            self.set_tray_option(None, Some(minimize));
        }
        if set_start {
            // Turning it on starts in the tray by default when the tray is there.
            let tray = if startup && !self.startup_on { self.has_tray || self.screenshot.is_some() } else { in_tray };
            self.set_startup(startup, tray);
        }
    }
}

fn ago_ms(now: u128, t: u128) -> String {
    let s = (now.saturating_sub(t) / 1000) as u64;
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m", s / 60)
    } else {
        format!("{}h", s / 3600)
    }
}

/// A small rotating 3D cube.
pub fn cube(p: &Painter, c: egui::Pos2, s: f32, t: f32, color: Color32) {
    let verts: [[f32; 3]; 8] = [
        [-1.0, -1.0, -1.0], [1.0, -1.0, -1.0], [1.0, 1.0, -1.0], [-1.0, 1.0, -1.0],
        [-1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [1.0, 1.0, 1.0], [-1.0, 1.0, 1.0],
    ];
    let (sa, ca) = (t * 0.9).sin_cos();
    let (sb, cb) = (0.6f32).sin_cos();
    let proj: Vec<(egui::Pos2, f32)> = verts
        .iter()
        .map(|v| {
            let x = v[0] * ca + v[2] * sa;
            let z = -v[0] * sa + v[2] * ca;
            let y = v[1] * cb - z * sb;
            let z2 = v[1] * sb + z * cb;
            let k = 4.0 / (4.0 - z2);
            (pos2(c.x + x * s * 0.58 * k, c.y + y * s * 0.58 * k), z2)
        })
        .collect();
    fx::glow(p, c, s * 1.8, color, 0.55);
    let faces = [[0, 1, 2, 3], [4, 5, 6, 7], [0, 1, 5, 4], [2, 3, 7, 6], [1, 2, 6, 5], [0, 3, 7, 4]];
    let mut order: Vec<(usize, f32)> = faces.iter().enumerate().map(|(i, f)| (i, f.iter().map(|&k| proj[k].1).sum::<f32>())).collect();
    order.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    for (i, z) in order {
        let f = faces[i];
        let shade = ((z / 4.0) + 1.0) * 0.5;
        let pts: Vec<egui::Pos2> = f.iter().map(|&k| proj[k].0).collect();
        p.add(egui::Shape::convex_polygon(pts.clone(), alpha(theme::mix(color, Color32::BLACK, 0.55 - shade * 0.45), 0.85), Stroke::NONE));
        p.add(egui::Shape::closed_line(pts, Stroke::new(1.0f32, alpha(theme::mix(color, Color32::WHITE, 0.4), 0.35 + shade * 0.5))));
    }
}

fn empty_room(ui: &mut Ui, t: f32, engine: &localapi::engine::Engine) {
    let room: Vec<_> = engine.backends().into_iter().filter(|b| b.cfg.enabled && b.cfg.in_mastermind).collect();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 220.0), Sense::hover());
    let p = ui.painter();
    let c = pos2(r.center().x, r.top() + 90.0);
    fx::glow(p, c, 80.0, PURPLE, 0.7);
    p.circle_filled(c, 5.0, Color32::WHITE);
    let n = room.len().max(1);
    for (k, b) in room.iter().enumerate() {
        let a = t * 0.7 + k as f32 * std::f32::consts::TAU / n as f32;
        let pt = c + vec2(a.cos() * 120.0, a.sin() * 34.0);
        let z = (a.sin() + 1.0) * 0.5;
        let col = parse_hex(&b.cfg.color);
        p.line_segment([c, pt], Stroke::new(1.0f32, alpha(col, 0.15 + z * 0.2)));
        cube(p, pt, 8.0 + z * 5.0, t + k as f32, col);
        p.text(pt + vec2(0.0, 22.0), Align2::CENTER_TOP, format!("@{}", b.cfg.mention), egui::FontId::proportional(11.0 + z * 2.0), alpha(TEXT, 0.5 + z * 0.5));
    }
    let msg = if room.is_empty() { "No models in the room yet: switch some on under Endpoints." } else { "The room is listening. Say hello, or @mention one model." };
    p.text(pos2(r.center().x, r.bottom() - 30.0), Align2::CENTER_CENTER, msg, egui::FontId::proportional(14.0), MUTED);
}

/// One chat entry. Returns an envelope id when its review button was pressed.
fn draw_item(ui: &mut Ui, it: &ChatItem, now: f64, t: f32) -> Option<String> {
    let mut review = None;
    let born = match it {
        ChatItem::User { born, .. } | ChatItem::Notice { born, .. } | ChatItem::Model { born, .. } => *born,
    };
    let k = fx::ease_out(((now - born) / 0.45) as f32);
    ui.scope(|ui| {
        ui.set_opacity(k);
        ui.add_space((1.0 - k) * 14.0);
        match it {
            ChatItem::User { text, .. } => {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    egui::Frame::default()
                        .fill(alpha(BLUE, 0.20))
                        .stroke(Stroke::new(1.0f32, alpha(BLUE, 0.45)))
                        .corner_radius(CornerRadius { nw: 14, ne: 14, sw: 14, se: 4 })
                        .inner_margin(Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.set_max_width(520.0);
                            ui.label(RichText::new(text).color(TEXT));
                        });
                });
            }
            ChatItem::Notice { text, .. } => {
                egui::Frame::default().fill(alpha(AMBER, 0.08)).stroke(Stroke::new(1.0f32, alpha(AMBER, 0.35))).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("⚠ {text}")).color(AMBER).size(13.0));
                });
            }
            ChatItem::Model { id: _, name, color, kind, to, text, ok, envelope, receipt, cross, gate, checks, verdict, reviewing, .. } => {
                ui.horizontal_top(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                    fx::glow(ui.painter(), r.center(), 22.0, *color, 0.6);
                    ui.painter().circle_filled(r.center(), 14.0, theme::mix(*color, BG, 0.78));
                    ui.painter().circle_stroke(r.center(), 14.0, Stroke::new(1.0f32, alpha(*color, 0.6)));
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, name.chars().next().unwrap_or('?').to_string(), egui::FontId::proportional(14.0), *color);
                    egui::Frame::default()
                        .fill(theme::mix(CARD, *color, 0.06))
                        .stroke(Stroke::new(1.0f32, alpha(*color, 0.35)))
                        .corner_radius(CornerRadius { nw: 4, ne: 14, sw: 14, se: 14 })
                        .inner_margin(Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.set_max_width(640.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(name).strong().color(*color));
                                if kind == "reply" {
                                    ui.label(RichText::new(format!("to @{to}")).color(MUTED));
                                    fx::pill(ui, "model-to-model", PURPLE);
                                }
                            });
                            ui.label(RichText::new(text).color(if *ok { TEXT } else { RED }));
                            if *ok {
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    let gc = match gate.as_str() {
                                        "Allowed" => MINT,
                                        "Redacted" => AMBER,
                                        _ => RED,
                                    };
                                    let gr = fx::pill(ui, &format!("Gate: {gate}"), gc);
                                    if !checks.is_empty() {
                                        gr.on_hover_text(checks.join("\n"));
                                    }
                                    if let Some(e) = envelope {
                                        fx::pill(ui, e, INDIGO).on_hover_text("Sealed envelope (localapi.envelope 1.0). The author cannot grade it.");
                                    }
                                    if *cross {
                                        fx::pill(ui, "cross-model", CYAN);
                                    }
                                    if let Some(v) = verdict {
                                        fx::pill(ui, v, if v.contains("pass") { MINT } else if v.contains("not done") { RED } else { AMBER });
                                    } else if *reviewing {
                                        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                                        fx::spinner(ui.painter(), r.center(), 6.0, t, CYAN);
                                        ui.label(RichText::new("Another model is reviewing…").small().color(MUTED));
                                    } else if envelope.is_some() && ui.small_button("Ask another model to review").clicked() {
                                        review = envelope.clone();
                                    }
                                });
                                if let Some(rc) = receipt {
                                    ui.label(RichText::new(format!("Receipt  {rc}")).size(11.0).color(FAINT));
                                }
                            }
                        });
                });
            }
        }
        ui.add_space(10.0);
    });
    review
}

#[allow(clippy::too_many_arguments)]
fn live_bubble(ui: &mut Ui, name: &str, color: Color32, kind: &str, to: &str, text: &str, finished: bool, t: f32) {
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
        let pulse = 0.5 + 0.5 * (t * 3.0).sin();
        fx::glow(ui.painter(), r.center(), 22.0 + pulse * 6.0, color, 0.8);
        ui.painter().circle_filled(r.center(), 14.0, theme::mix(color, BG, 0.35));
        if !finished {
            fx::spinner(ui.painter(), r.center(), 17.0, t, color);
        }
        egui::Frame::default()
            .fill(theme::mix(CARD, color, 0.04))
            .stroke(Stroke::new(1.0f32, alpha(color, 0.25 + pulse * 0.2)))
            .corner_radius(CornerRadius { nw: 4, ne: 14, sw: 14, se: 14 })
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_max_width(640.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(name).strong().color(color));
                    if kind == "reply" {
                        ui.label(RichText::new(format!("to @{to}")).color(MUTED));
                    }
                });
                if text.is_empty() {
                    // Typing dots.
                    let (r, _) = ui.allocate_exact_size(vec2(44.0, 16.0), Sense::hover());
                    for i in 0..3 {
                        let a = (t * 4.0 - i as f32 * 0.6).sin() * 0.5 + 0.5;
                        ui.painter().circle_filled(pos2(r.left() + 8.0 + i as f32 * 13.0, r.center().y - a * 4.0), 3.5, alpha(color, 0.4 + a * 0.6));
                    }
                } else {
                    ui.label(RichText::new(text).color(TEXT));
                }
            });
    });
    ui.add_space(10.0);
}

fn audit_panel(ui: &mut Ui, ws: &localapi::room::Workspace, h: f32) {
    card_frame(INDIGO).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Audit trail").size(16.0).strong().color(TEXT));
        let est: f64 = ws.receipts.iter().map(|r| r.est_cost_usd).sum::<f64>().max(0.0);
        let toks: u64 = ws.receipts.iter().map(|r| r.input_tokens + r.output_tokens).sum();
        let cross = ws.receipts.iter().filter(|r| r.cross_model).count();
        ui.label(RichText::new(format!("{} calls · {} cross-model · {} tokens", ws.receipts.len(), cross, toks)).small().color(MUTED));
        ui.label(RichText::new(format!("~${est:.4} at API prices · $0.00 billed (subscription)")).small().color(MINT));
        ui.add_space(6.0);
        egui::ScrollArea::vertical().id_salt("audit").max_height(h - 90.0).auto_shrink([false, false]).show(ui, |ui| {
            if ws.audit.is_empty() {
                ui.label(RichText::new("Nothing recorded in this workspace yet.").small().color(MUTED));
            }
            let now = localapi::now_millis();
            for a in ws.audit.iter().rev().take(80) {
                let col = match a.kind.as_str() {
                    "blocked" | "verdict-refused" => RED,
                    "withheld" => AMBER,
                    "transmitted" | "verdict" => MINT,
                    "consent" => PURPLE,
                    "intent" => CYAN,
                    _ => BLUE,
                };
                ui.horizontal(|ui| {
                    fx::pill(ui, &a.kind, col);
                    ui.label(RichText::new(format!("{} to {}", a.from, a.to)).small().color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(ago_ms(now, a.t as u128)).small().color(FAINT));
                    });
                });
                if !a.detail.is_empty() {
                    ui.label(RichText::new(&a.detail).size(10.5).color(MUTED));
                }
                ui.add_space(4.0);
            }
        });
    });
}
