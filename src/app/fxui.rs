//! "FxSound-like" theme: custom title bar, two selects, spectrum, effect sliders, EQ curve with bandwidth knobs,
//! and an Applications tab (per-app volume).
use super::layouts::{fx_toggle, pal, Pal};
use super::*;
use egui::{pos2, vec2, Color32 as C, Rect, RichText as T, Sense, Stroke};

fn dashed(painter: &egui::Painter, a: egui::Pos2, b: egui::Pos2, col: C) {
    painter.extend(egui::Shape::dashed_line(&[a, b], Stroke::new(1.0_f32, col), 4.0, 4.0));
}

/// Thin track + ring handle, value next to the handle. `tick` marks a reference value (e.g. 100 %).
fn fx_slider(ui: &mut egui::Ui, p: &Pal, v: &mut f32, lo: f32, hi: f32, w: f32, tick: Option<f32>, show: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::click_and_drag());
    let mut changed = false;
    if resp.dragged() || resp.clicked() {
        if let Some(pp) = resp.interact_pointer_pos() {
            let t = ((pp.x - rect.left() - 8.0) / (rect.width() - 16.0)).clamp(0.0, 1.0);
            *v = (lo + (hi - lo) * t).round();
            changed = true;
        }
    }
    let t = ((*v - lo) / (hi - lo)).clamp(0.0, 1.0);
    let (x0, x1, y) = (rect.left() + 8.0, rect.right() - 8.0, rect.center().y);
    let x = x0 + (x1 - x0) * t;
    let pt = ui.painter();
    pt.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(5.0_f32, p.panel2));
    pt.line_segment([pos2(x0, y), pos2(x, y)], Stroke::new(5.0_f32, p.accent));
    if let Some(tk) = tick {
        let tx = x0 + (x1 - x0) * ((tk - lo) / (hi - lo));
        pt.line_segment([pos2(tx, y - 6.0), pos2(tx, y + 6.0)], Stroke::new(1.0_f32, C::from_gray(110)));
    }
    pt.circle_filled(pos2(x, y), 7.0, p.accent);
    pt.circle_filled(pos2(x, y), 3.0, p.bg);
    if show {
        pt.text(pos2(x + 11.0, y), egui::Align2::LEFT_CENTER, format!("{:.0}", *v), egui::FontId::proportional(10.0), p.text);
    }
    changed
}

/// Rounded glass card (dark violet fill, thin violet border) of outer width `w`.
fn glass(ui: &mut egui::Ui, w: f32, min_h: f32, add: impl FnOnce(&mut egui::Ui)) {
    let p = pal();
    egui::Frame::none().fill(p.panel).stroke(Stroke::new(1.0_f32, p.violet.gamma_multiply(0.55))).rounding(10.0).inner_margin(12.0).show(ui, |ui| {
        ui.set_width(w - 26.0);
        ui.set_min_height((min_h - 26.0).max(0.0));
        ui.vertical(add); // the parent row's horizontal layout must not leak into the card
    });
}

/// On/off switch.
fn fx_switch(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let p = pal();
    let (rect, mut resp) = ui.allocate_exact_size(vec2(32.0, 18.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let pt = ui.painter();
    pt.rect_filled(rect, 9.0, if *on { p.accent } else { C::from_gray(58) });
    let x = if *on { rect.right() - 9.0 } else { rect.left() + 9.0 };
    pt.circle_filled(pos2(x, rect.center().y), 6.5, if *on { C::WHITE } else { C::from_gray(150) });
    resp
}

/// Small dark value box.
fn pill(ui: &mut egui::Ui, text: String) {
    egui::Frame::none().fill(pal().panel2).rounding(6.0).inner_margin(egui::Margin::symmetric(8.0, 3.0)).show(ui, |ui| {
        ui.label(T::new(text).size(11.0));
    });
}

/// "Voice" (priority for ducking) or "Normal". Returns true when changed.
fn role_combo(ui: &mut egui::Ui, id: &str, prio: &mut bool) -> bool {
    let mut ch = false;
    egui::ComboBox::from_id_source(id).width(60.0).selected_text(T::new(if *prio { tr("Voix", "Voice") } else { "Normal" }).size(11.0)).show_ui(ui, |ui| {
        if ui.selectable_label(*prio, tr("Voix", "Voice")).on_hover_text(tr("Application prioritaire pour le ducking", "Priority app for ducking")).clicked() {
            *prio = true;
            ch = true;
        }
        if ui.selectable_label(!*prio, "Normal").clicked() {
            *prio = false;
            ch = true;
        }
    });
    ch
}

/// Shortens a long device name so a select never grows wider than `width` (about 7 px per character at size 14).
fn clip(text: &str, width: f32) -> String {
    let max = ((width - 28.0) / 7.0).max(8.0) as usize;
    if text.chars().count() <= max { text.to_string() } else { format!("{}…", text.chars().take(max - 1).collect::<String>()) }
}

/// Fixed-width (74 px), left-aligned, clipped text cell so the sliders next to it line up.
fn name_cell(ui: &mut egui::Ui, text: &str, color: C) {
    let (r, _) = ui.allocate_exact_size(vec2(74.0, 18.0), Sense::hover());
    ui.painter().with_clip_rect(r).text(r.left_center(), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(12.0), color);
}

fn icon_button(ui: &mut egui::Ui, size: f32, draw: impl FnOnce(&egui::Painter, Rect, C), color: C, hover: C) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    draw(ui.painter(), rect.shrink(size * 0.22), if resp.hovered() { hover } else { color });
    resp
}

/// Speaker with sound waves, or with a red slash when muted.
fn draw_speaker(pt: &egui::Painter, r: Rect, c: C, muted: bool) {
    let cy = r.center().y;
    pt.rect_filled(Rect::from_min_max(pos2(r.left(), cy - r.height() * 0.18), pos2(r.left() + r.width() * 0.22, cy + r.height() * 0.18)), 0.0, c);
    pt.add(egui::Shape::convex_polygon(vec![pos2(r.left() + r.width() * 0.22, cy - r.height() * 0.18), pos2(r.left() + r.width() * 0.55, cy - r.height() * 0.45), pos2(r.left() + r.width() * 0.55, cy + r.height() * 0.45), pos2(r.left() + r.width() * 0.22, cy + r.height() * 0.18)], c, Stroke::NONE));
    if muted {
        pt.line_segment([pos2(r.left() - 1.0, r.top()), pos2(r.right() + 1.0, r.bottom())], Stroke::new(2.5_f32, C::from_rgb(235, 40, 40)));
    } else {
        for k in [0.35_f32, 0.55] {
            let arc: Vec<_> = (0..=8).map(|i| {
                let a = (-50.0 + 100.0 * i as f32 / 8.0).to_radians();
                pos2(r.left() + r.width() * 0.55, cy) + vec2(a.cos(), a.sin()) * r.width() * k
            }).collect();
            pt.add(egui::Shape::line(arc, Stroke::new(1.6_f32, c)));
        }
    }
}

/// Power symbol (open ring + vertical bar).
fn draw_power(pt: &egui::Painter, r: Rect, c: C) {
    let (ce, rad) = (r.center() + vec2(0.0, 1.0), r.width() * 0.5);
    let arc: Vec<_> = (0..=22).map(|k| {
        let a = (-140.0 + 280.0 * k as f32 / 22.0).to_radians();
        ce + vec2(a.sin(), -a.cos()) * rad
    }).collect();
    pt.add(egui::Shape::line(arc, Stroke::new(2.0_f32, c)));
    pt.line_segment([pos2(ce.x, ce.y - rad - 1.0), pos2(ce.x, ce.y - 1.0)], Stroke::new(2.0_f32, c));
}

impl App {
    pub(super) fn fx_top_bar(&mut self, ctx: &egui::Context) {
        let p = pal();
        egui::TopBottomPanel::top("fxtop").exact_height(46.0).show_separator_line(false).frame(egui::Frame::none().fill(p.bg).inner_margin(egui::Margin::symmetric(16.0, 8.0))).show(ctx, |ui| {
            // whole bar drags the (undecorated) window; widgets added afterwards sit on top of it
            let drag = ui.interact(ui.max_rect(), ui.id().with("fxdrag"), Sense::click_and_drag());
            if drag.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            ui.horizontal(|ui| {
                // logo: 5 bars
                let (r, _) = ui.allocate_exact_size(vec2(26.0, 24.0), Sense::hover());
                for (i, h) in [0.4, 0.7, 1.0, 0.6, 0.85].iter().enumerate() {
                    let x = r.left() + 2.0 + i as f32 * 5.0;
                    ui.painter().rect_filled(Rect::from_min_max(pos2(x, r.bottom() - 20.0 * h), pos2(x + 3.0, r.bottom())), 1.0, C::WHITE);
                }
                ui.label(T::new("SysSound").size(22.0).strong().color(C::WHITE));
                ui.add_space(8.0);

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, 30.0, |pt, r, c| {
                        pt.line_segment([pos2(r.left(), r.top()), pos2(r.right(), r.bottom())], Stroke::new(2.0_f32, c));
                        pt.line_segment([pos2(r.right(), r.top()), pos2(r.left(), r.bottom())], Stroke::new(2.0_f32, c));
                    }, p.accent, C::WHITE).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if icon_button(ui, 30.0, |pt, r, c| {
                        pt.line_segment([pos2(r.left(), r.center().y), pos2(r.right(), r.center().y)], Stroke::new(2.0_f32, c));
                    }, C::from_gray(200), C::WHITE).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                    ui.add_space(6.0);
                    let muted = self.mute_all;
                    if icon_button(ui, 30.0, |pt, r, c| {
                        draw_speaker(pt, r, c, muted);
                    }, if muted { p.accent } else { C::from_gray(200) }, C::WHITE).on_hover_text(tr("Couper / rétablir tout le son", "Mute / restore all sound")).clicked() {
                        tray_mute();
                    }
                    ui.add_space(6.0);
                    let on = self.engine_on;
                    if icon_button(ui, 30.0, |pt, r, c| {
                        draw_power(pt, r, c);
                    }, if on { p.accent } else { C::from_gray(120) }, C::WHITE).on_hover_text(tr("Activer / désactiver SysSound", "Turn SysSound on / off")).clicked() {
                        tray_toggle();
                        self.engine_on = ENGINE_ON.load(std::sync::atomic::Ordering::SeqCst);
                    }
                });
            });
        });
    }

    pub(super) fn layout_fx(&mut self, ui: &mut egui::Ui) {
        egui::Frame::none().show(ui, |ui| {
            match self.page {
                1 => {
                    let (w, h) = (ui.available_width(), ui.available_height().clamp(300.0, 900.0));
                    glass(ui, w, h, |ui| self.fx_apps(ui));
                }
                // SYSSOUND_PAGE=2 (screenshots only): preview of the hover mini window inside the main window
                2 => {
                    let (mut c, mut o) = (false, false);
                    egui::Frame::none().fill(pal().bg).stroke(Stroke::new(1.0_f32, pal().accent.gamma_multiply(0.55))).inner_margin(12.0).show(ui, |ui| {
                        ui.set_width(306.0);
                        self.flyout_ui(ui, &mut c, &mut o);
                    });
                }
                // SYSSOUND_PAGE=3 (checks): measures the mini window content height inside a box of height SYSSOUND_H
                3 => {
                    let h: f32 = std::env::var("SYSSOUND_H").ok().and_then(|v| v.parse().ok()).unwrap_or(400.0);
                    let (mut c, mut o) = (false, false);
                    ui.allocate_ui(vec2(330.0, h), |ui| {
                        ui.set_max_size(vec2(330.0, h));
                        let top = ui.min_rect().top();
                        self.flyout_ui(ui, &mut c, &mut o);
                        let _ = std::fs::write("shots/h.txt", format!("{}", ui.min_rect().bottom() - top));
                    });
                }
                _ => self.fx_main(ui),
            }
        });
    }

    fn fx_main(&mut self, ui: &mut egui::Ui) {
        let gap = 12.0;
        let total = ui.available_width();
        let wl = ((total - gap) * 0.56).floor();
        let h = ui.available_height().clamp(300.0, 900.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            glass(ui, wl, h, |ui| self.fx_sound(ui));
            glass(ui, total - gap - wl, h, |ui| self.fx_apps(ui));
        });
    }

    fn preset_combo(&mut self, ui: &mut egui::Ui, id: &str, width: f32) {
        let cur = self.presets[self.eq_selected_preset].0.clone();
        egui::ComboBox::from_id_source(id).width(width).selected_text(T::new(if self.dirty { format!("{cur} *") } else { cur }).size(13.0)).show_ui(ui, |ui| {
            for (i, pr) in self.presets.iter().enumerate() {
                if ui.selectable_label(i == self.eq_selected_preset, &pr.0).clicked() {
                    self.eq_selected_preset = i;
                    self.eq_gain = pr.1;
                    self.dirty = false;
                }
            }
        });
    }

    /// Left column of the sidebar: navigation + service status.
    pub(super) fn fx_side(&mut self, ctx: &egui::Context) {
        let p = pal();
        let frame = egui::Frame::none().fill(p.bg).inner_margin(egui::Margin { left: 12.0, right: 6.0, top: 4.0, bottom: 6.0 });
        egui::SidePanel::left("fxside").exact_width(160.0).resizable(false).show_separator_line(false).frame(frame).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let items = [(tr("Son", "Sound"), Panel::Dashboard, 0u8), (tr("Applications", "Applications"), Panel::Dashboard, 1), (tr("Paramètres", "Settings"), Panel::Settings, 0), (tr("À propos", "About"), Panel::About, 0)];
            for (name, pn, pg) in items {
                let sel = self.panel == pn && (pn != Panel::Dashboard || self.page == pg);
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
                if sel {
                    ui.painter().rect_filled(r, 8.0, p.accent);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, 8.0, p.panel);
                }
                ui.painter().text(pos2(r.left() + 14.0, r.center().y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(14.0), if sel { C::WHITE } else { C::from_gray(190) });
                if resp.clicked() {
                    self.panel = pn;
                    if pn == Panel::Dashboard {
                        self.page = pg;
                    }
                }
            }
            let on = self.engine_on && self.active();
            let newer = update::NEW.lock().ok().and_then(|n| n.clone());
            ui.add_space((ui.available_height() - 66.0 - if newer.is_some() { 48.0 } else { 0.0 }).max(0.0));
            if let Some(v) = newer {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                ui.painter().rect_filled(r, 8.0, if resp.hovered() { p.accent } else { p.accent.gamma_multiply(0.75) });
                ui.painter().text(r.center() - vec2(0.0, 7.0), egui::Align2::CENTER_CENTER, tr("Mise à jour disponible", "Update available"), egui::FontId::proportional(12.0), C::WHITE);
                ui.painter().text(r.center() + vec2(0.0, 8.0), egui::Align2::CENTER_CENTER, format!("{} -> {v}", update::CURRENT), egui::FontId::proportional(11.0), C::WHITE);
                if resp.on_hover_text(tr("Ouvrir la page de téléchargement", "Open the download page")).clicked() {
                    sys::open_url(update::RELEASES_URL);
                }
                ui.add_space(8.0);
            }
            let w = ui.available_width();
            glass(ui, w, 0.0, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.0, if on { C::from_rgb(46, 204, 113) } else { C::from_gray(110) });
                    ui.label(T::new(if on { tr("Service actif", "Service on") } else { tr("Service inactif", "Service off") }).size(12.0));
                });
                ui.label(T::new(tr("Optimisation audio en temps réel", "Real-time audio optimization")).size(10.0).color(p.dim));
            });
        });
    }

    /// Bottom bar: preset, output device, reset.
    pub(super) fn fx_bottom(&mut self, ctx: &egui::Context) {
        let p = pal();
        let frame = egui::Frame::none().fill(p.bg).inner_margin(egui::Margin::symmetric(12.0, 6.0));
        egui::TopBottomPanel::bottom("fxbottom").exact_height(84.0).show_separator_line(false).frame(frame).show(ctx, |ui| {
            let w = ui.available_width();
            glass(ui, w, 0.0, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = 28.0;
                    ui.vertical(|ui| {
                        ui.label(T::new(tr("Préconfigurations", "Presets")).strong());
                        self.preset_combo(ui, "fxpreset_b", 200.0);
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.label(T::new(tr("Périphérique de sortie", "Output device")).strong());
                        self.device_combo(ui, "fxdev_b", 280.0);
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.label(T::new(tr("Rétablir les réglages", "Reset settings")).strong());
                        if ui.add(egui::Button::new(T::new(tr("Rétablir", "Reset")).color(p.accent))).on_hover_text(tr("Remet les effets, l'équilibre et l'égaliseur du preset à zéro", "Resets effects, balance and the preset's equalizer")).clicked() {
                            self.fx = [0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
                            self.eq_q = [crate::engine::Q_DEFAULT; EQ_BANDS];
                            self.eq_gain = self.presets[self.eq_selected_preset].1;
                            self.balance = 0.0;
                            self.mono = false;
                            self.dirty = false;
                        }
                    });
                });
            });
        });
    }

    /// "Son" card: selects, spectrum, effects, equalizer, balance and mono.
    fn fx_sound(&mut self, ui: &mut egui::Ui) {
        let p = pal();
        ui.label(T::new(tr("Son", "Sound")).size(18.0).strong());
        ui.label(T::new(tr("Personnalisez votre expérience audio", "Customize your audio experience")).size(11.0).color(p.dim));
        ui.add_space(6.0);
        let w = (ui.available_width() - 8.0) / 2.0 - 20.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = 28.0;
            self.preset_combo(ui, "fxpreset", w);
            self.device_combo(ui, "fxdev", w);
        });
        if self.dirty {
            ui.add_space(4.0);
            self.preset_save_ui(ui);
        }
        ui.add_space(8.0);

        // spectrum
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
        ui.painter().rect_filled(rect, p.round, p.panel2);
        if self.spec.iter().cloned().fold(0.0, f32::max) > 0.03 {
            let bw = (rect.width() - 20.0) / self.spec.len() as f32;
            for (i, v) in self.spec.iter().enumerate() {
                let h = v * (rect.height() - 14.0);
                let x = rect.left() + 10.0 + i as f32 * bw;
                ui.painter().rect_filled(Rect::from_min_max(pos2(x + 1.5, rect.bottom() - 6.0 - h), pos2(x + bw - 1.5, rect.bottom() - 6.0)), 1.5, p.accent);
            }
        } else {
            dashed(ui.painter(), pos2(rect.left() + 14.0, rect.center().y), pos2(rect.right() - 14.0, rect.center().y), p.accent.gamma_multiply(0.6));
            if !self.active() {
                ui.painter().text(rect.center() + vec2(0.0, 14.0), egui::Align2::CENTER_CENTER, tr("Moteur inactif : aucun périphérique virtuel (voir Réglages)", "Engine inactive: no virtual device (see Settings)"), egui::FontId::proportional(11.0), p.dim);
            }
        }
        ui.add_space(8.0);

        let active = self.active();
        let mut start = None;
        let eq_h = (ui.available_height() - 52.0).clamp(262.0, 400.0);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(186.0);
                let rows = [
                    (tr("Clarté", "Clarity"), 2usize),
                    (tr("Ambiance", "Ambience"), 5),
                    (tr("Son surround", "Surround sound"), 1),
                    (tr("Boost dynamique", "Dynamic boost"), 3),
                    (tr("Amplification des basses", "Bass boost"), 0),
                ];
                for (label, k) in rows {
                    ui.horizontal(|ui| {
                        ui.label(T::new(label).size(12.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let testing = self.fx_test.as_ref().is_some_and(|t| t.0 == k);
                            if ui.add_enabled(active, egui::Button::new(if testing { "…" } else { "▶" }).small().frame(false)).on_hover_text(format!("{} {}", tr("Test A/B :", "A/B test:"), crate::engine::test_name(k))).clicked() {
                                start = Some(k);
                            }
                        });
                    });
                    fx_slider(ui, &p, &mut self.fx[k], 0.0, 10.0, 186.0, None, true);
                    ui.add_space(4.0);
                }
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.label(T::new(tr("Limiteur", "Limiter")).size(12.0));
                    let mut on = self.fx[4] > 0.0;
                    if fx_switch(ui, &mut on).changed() {
                        self.fx[4] = if on { 1.0 } else { 0.0 };
                    }
                    let testing = self.fx_test.as_ref().is_some_and(|t| t.0 == 4);
                    if ui.add_enabled(active, egui::Button::new(if testing { "…" } else { "▶" }).small().frame(false)).clicked() {
                        start = Some(4);
                    }
                });
            });
            ui.add_space(8.0);
            self.fx_eq(ui, &p, eq_h);
        });
        if let Some(k) = start {
            match crate::engine::test_stream(k) {
                Ok(s) => self.fx_test = Some((k, std::time::Instant::now(), s)),
                Err(e) => self.notice = e,
            }
        }
        // balance + mono
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(T::new(tr("Équilibre", "Balance")).size(12.0));
            let sw = (ui.available_width() - 230.0).max(100.0);
            fx_slider(ui, &p, &mut self.balance, -10.0, 10.0, sw, Some(0.0), false);
            let b = self.balance;
            pill(ui, if b < 0.0 { format!("{} {:.0}", tr("G", "L"), -b) } else if b > 0.0 { format!("{} {:.0}", tr("D", "R"), b) } else { "0".to_string() });
            ui.label(T::new("Mono").size(12.0).color(p.dim));
            fx_switch(ui, &mut self.mono).on_hover_text(tr("Mélange gauche et droite (utile avec une seule oreille valide)", "Mix left and right (useful with one working ear)"));
        });
    }

    /// EQ curve: drag a point = gain, drag a ring = bandwidth (Q).
    fn fx_eq(&mut self, ui: &mut egui::Ui, p: &Pal, h: f32) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        ui.painter().rect_filled(rect, p.round, p.panel2);
        let n = EQ_BANDS;
        let colw = rect.width() / n as f32;
        let (top, bot) = (rect.top() + 28.0, rect.bottom() - 86.0);
        let (mid, half) = ((top + bot) / 2.0, (bot - top) / 2.0);
        let freqs = if colw < 44.0 { ["62", "121", "225", "416", "770", "1.4k", "2.7k", "4.9k", "9.1k", "14k"] } else { ["62 Hz", "121 Hz", "225 Hz", "416 Hz", "770 Hz", "1.43 kHz", "2.65 kHz", "4.9 kHz", "9.06 kHz", "13.9 kHz"] };
        let mut pts = vec![];
        for i in 0..n {
            let cx = rect.left() + colw * (i as f32 + 0.5);
            let y0 = mid - self.eq_gain[i] / 12.0 * half;
            let r = ui.interact(Rect::from_center_size(pos2(cx, y0), vec2(26.0, 26.0)), ui.id().with(("fxpt", i)), Sense::drag());
            if r.dragged() {
                if let Some(pp) = r.interact_pointer_pos() {
                    self.eq_gain[i] = ((mid - pp.y) / half * 12.0).clamp(-12.0, 12.0).round();
                    self.dirty = true;
                }
            }
            pts.push(pos2(cx, mid - self.eq_gain[i] / 12.0 * half));
        }
        let pt = ui.painter();
        // dashed guides
        for q in &pts {
            dashed(pt, pos2(q.x, top - 14.0), pos2(q.x, bot + 14.0), C::from_gray(60));
        }
        // filled area under the curve, fading downwards
        let mut mesh = egui::epaint::Mesh::default();
        let (c_top, c_bot) = (C::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 80), C::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 0));
        let floor = bot + 14.0;
        for w in pts.windows(2) {
            let base = mesh.vertices.len() as u32;
            for (pos, color) in [(w[0], c_top), (w[1], c_top), (pos2(w[1].x, floor), c_bot), (pos2(w[0].x, floor), c_bot)] {
                mesh.vertices.push(egui::epaint::Vertex { pos, uv: egui::epaint::WHITE_UV, color });
            }
            mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        pt.add(egui::Shape::mesh(mesh));
        pt.add(egui::Shape::line(pts.clone(), Stroke::new(2.0_f32, p.violet)));
        for (i, q) in pts.iter().enumerate() {
            pt.circle_filled(*q, 6.5, p.accent);
            pt.circle_filled(*q, 3.0, C::BLACK);
            let g = self.eq_gain[i];
            pt.text(*q - vec2(0.0, 15.0), egui::Align2::CENTER_CENTER, if g == 0.0 { "0".to_string() } else { format!("{g:+.0}") }, egui::FontId::proportional(10.0), p.text);
            pt.text(pos2(q.x, bot + 28.0), egui::Align2::CENTER_CENTER, freqs[i], egui::FontId::proportional(10.0), p.text);
        }
        // bandwidth knobs
        let (lo, hi) = (0.3f32.ln(), 6.0f32.ln());
        for i in 0..n {
            let c = pos2(rect.left() + colw * (i as f32 + 0.5), rect.bottom() - 34.0);
            let r = ui.interact(Rect::from_center_size(c, vec2(34.0, 34.0)), ui.id().with(("fxq", i)), Sense::drag());
            if r.dragged() {
                self.eq_q[i] = (self.eq_q[i] * (1.0 - r.drag_delta().y * 0.012)).clamp(0.3, 6.0);
                self.dirty = true;
            }
            r.on_hover_text(format!("{} {:.1}", tr("Largeur de bande (Q)", "Bandwidth (Q)"), self.eq_q[i]));
            let t = ((self.eq_q[i].ln() - lo) / (hi - lo)).clamp(0.0, 1.0);
            let at = |deg: f32| {
                let a = deg.to_radians();
                c + vec2(a.sin(), -a.cos()) * 14.0
            };
            let pt = ui.painter();
            let ring: Vec<_> = (0..=24).map(|k| at(-135.0 + 270.0 * k as f32 / 24.0)).collect();
            pt.add(egui::Shape::line(ring, Stroke::new(3.0_f32, C::from_gray(55))));
            let lit: Vec<_> = (0..=((24.0 * t) as i32).max(1)).map(|k| at(-135.0 + 270.0 * k as f32 / 24.0)).collect();
            pt.add(egui::Shape::line(lit, Stroke::new(3.0_f32, p.accent)));
            pt.circle_filled(at(-135.0 + 270.0 * t), 3.5, p.accent);
        }
    }

    /// Content of the hover mini window: same look as the main window (logo, black selects, ring sliders, accent chips).
    pub(super) fn flyout_ui(&mut self, ui: &mut egui::Ui, changed: &mut bool, open_main: &mut bool) {
        let p = pal();
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        ui.spacing_mut().interact_size.y = 30.0;
        // header: logo, name, mute and power icons
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(22.0, 20.0), Sense::hover());
            for (i, h) in [0.4, 0.7, 1.0, 0.6, 0.85].iter().enumerate() {
                let x = r.left() + 1.0 + i as f32 * 4.0;
                ui.painter().rect_filled(Rect::from_min_max(pos2(x, r.bottom() - 17.0 * h), pos2(x + 2.5, r.bottom())), 1.0, C::WHITE);
            }
            ui.label(T::new("SysSound").size(18.0).strong().color(C::WHITE));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let on = self.engine_on;
                if icon_button(ui, 26.0, |pt, r, c| draw_power(pt, r, c), if on { p.accent } else { C::from_gray(120) }, C::WHITE).on_hover_text(tr("Activer / désactiver SysSound", "Turn SysSound on / off")).clicked() {
                    tray_toggle();
                    // update() stores self.engine_on back into ENGINE_ON at its end: sync first or the toggle is undone
                    self.engine_on = ENGINE_ON.load(std::sync::atomic::Ordering::SeqCst);
                }
                let muted = self.mute_all;
                if icon_button(ui, 26.0, |pt, r, c| draw_speaker(pt, r, c, muted), if muted { p.accent } else { C::from_gray(200) }, C::WHITE).on_hover_text(tr("Couper / rétablir tout le son", "Mute / restore all sound")).clicked() {
                    tray_mute();
                }
            });
        });
        // mini spectrum
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
        ui.painter().rect_filled(rect, p.round, p.panel);
        if self.spec.iter().cloned().fold(0.0, f32::max) > 0.03 {
            let bw = (rect.width() - 16.0) / self.spec.len() as f32;
            for (i, v) in self.spec.iter().enumerate() {
                let h = v * (rect.height() - 10.0);
                let x = rect.left() + 8.0 + i as f32 * bw;
                ui.painter().rect_filled(Rect::from_min_max(pos2(x + 1.0, rect.bottom() - 5.0 - h), pos2(x + bw - 1.0, rect.bottom() - 5.0)), 1.0, p.accent);
            }
        } else {
            dashed(ui.painter(), pos2(rect.left() + 10.0, rect.center().y), pos2(rect.right() - 10.0, rect.center().y), p.accent.gamma_multiply(0.6));
        }
        // preset | output selects
        let w = ui.available_width() - 2.0;
        let cur = self.presets[self.eq_selected_preset].0.clone();
        egui::ComboBox::from_id_source("flypreset").width(w).selected_text(T::new(if self.dirty { format!("{cur} *") } else { cur }).size(13.0)).show_ui(ui, |ui| {
            for (i, pr) in self.presets.iter().enumerate() {
                if ui.selectable_label(i == self.eq_selected_preset, &pr.0).clicked() {
                    self.eq_selected_preset = i;
                    self.eq_gain = pr.1;
                    self.dirty = false;
                }
            }
        });
        self.device_combo(ui, "flydev", w);
        // volumes
        egui::Frame::none().fill(p.panel).rounding(p.round).inner_margin(egui::Margin::symmetric(12.0, 10.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                name_cell(ui, tr("Maître", "Master"), p.text);
                let mut m = self.master_volume * 100.0;
                if fx_slider(ui, &p, &mut m, 0.0, 100.0, 118.0, None, false) {
                    self.master_volume = m / 100.0;
                    sys::set_master(self.master_volume);
                }
                ui.label(T::new(format!("{:.0}%", m)).size(11.0).color(p.dim));
            });
            let (engine_ok, flyout_max) = (self.engine.is_some() && self.virt.is_some() && self.engine_on, 150.0);
            egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                for app in self.apps.iter_mut() {
                    ui.horizontal(|ui| {
                        name_cell(ui, &app.name, if app.muted { p.dim } else { p.text });
                        *changed |= fx_slider(ui, &p, &mut app.volume, 0.0, if engine_ok && app.on_engine { flyout_max } else { 100.0 }, 118.0, Some(100.0), false);
                        ui.label(T::new(format!("{:.0}%", app.volume)).size(11.0).color(if app.volume > 100.0 { p.accent } else { p.dim }));
                        let muted = app.muted;
                        if icon_button(ui, 22.0, |pt, r, c| draw_speaker(pt, r, c, muted), if muted { p.accent } else { C::from_gray(200) }, C::WHITE).on_hover_text(tr("Couper / rétablir cette application", "Mute / unmute this app")).clicked() {
                            app.muted = !app.muted;
                            *changed = true;
                        }
                    });
                }
            });
        });
        // effects
        // plain horizontal (not wrapped): a wrapped row takes all the free height, which made the window grow forever
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            fx_toggle(ui, &mut self.fx[0], "Bass");
            fx_toggle(ui, &mut self.fx[1], "Surround");
            fx_toggle(ui, &mut self.fx[2], "Clarity");
            fx_toggle(ui, &mut self.fx[3], tr("Dynamique", "Dynamic"));
            fx_toggle(ui, &mut self.fx[5], tr("Ambiance", "Ambience"));
        });
        if ui.add_sized([ui.available_width(), 30.0], egui::Button::new(T::new(tr("Ouvrir la fenêtre complète", "Open full window")).size(13.0).color(p.accent))).clicked() {
            *open_main = true;
        }
        if ui.add_sized([ui.available_width(), 26.0], egui::Button::new(T::new(tr("Relancer SysSound", "Restart SysSound")).size(12.0).color(p.dim))).clicked() {
            super::tray_restart();
        }
    }

    /// Output device select (same behaviour as the classic top bar).
    pub(super) fn device_combo(&mut self, ui: &mut egui::Ui, id: &str, width: f32) {
        let sel = self.devices.iter().find(|d| Some(&d.id) == self.pinned.as_ref()).map(|d| d.name.clone()).unwrap_or_else(|| tr("Aucun appareil", "No device").into());
        egui::ComboBox::from_id_source(id).width(width).selected_text(T::new(clip(&sel, width)).size(14.0)).show_ui(ui, |ui| {
            for d in &self.devices {
                if ui.selectable_label(Some(&d.id) == self.pinned.as_ref(), &d.name).clicked() {
                    self.pinned = Some(d.id.clone());
                    if !self.active() {
                        sys::set_default(&d.id);
                    }
                    self.last_refresh = std::time::Instant::now() - std::time::Duration::from_secs(5);
                }
            }
        });
    }

    // ---- Applications card (also the full "Applications" page) ----
    fn fx_apps(&mut self, ui: &mut egui::Ui) {
        let p = pal();
        let mut changed = false;
        ui.label(T::new(tr("Applications actives", "Active applications")).size(18.0).strong());
        ui.label(T::new(tr("Contrôlez le volume par application", "Control the volume of each app")).size(11.0).color(p.dim));
        ui.add_space(6.0);
        if !self.active() {
            ui.label(T::new(tr("Boost au-dessus de 100 % indisponible : aucun périphérique virtuel.", "Boost above 100% unavailable: no virtual device.")).size(11.0).color(C::from_rgb(245, 158, 11)));
            if ui.small_button(tr("Obtenir VB-Cable (site officiel)", "Get VB-Cable (official site)")).clicked() {
                sys::open_url("https://vb-audio.com/Cable/");
            }
            ui.add_space(6.0);
        }
        let mut prio_set: Vec<(String, bool)> = vec![];
        // auto ducking
        egui::Frame::none().fill(p.panel2).stroke(Stroke::new(1.0_f32, p.violet.gamma_multiply(0.45))).rounding(10.0).inner_margin(10.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(T::new(tr("Ducking automatique", "Auto ducking")).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    fx_switch(ui, &mut self.duck_on);
                });
            });
            ui.label(T::new(tr("Une application « Voix » (Discord, Teams…) qui parle fait baisser les autres, puis elles reviennent.", "A “Voice” app (Discord, Teams…) that talks lowers the others, then they come back.")).size(11.0).color(p.dim));
            ui.horizontal(|ui| {
                ui.label(T::new(tr("Niveau", "Level")).size(12.0).color(p.dim));
                let mut lv = self.duck_level * 100.0;
                let sw = (ui.available_width() - 60.0).max(60.0);
                if fx_slider(ui, &p, &mut lv, 10.0, 90.0, sw, None, false) {
                    self.duck_level = lv / 100.0;
                }
                pill(ui, format!("{:.0}%", self.duck_level * 100.0));
            });
        });
        ui.add_space(8.0);
        // master volume
        ui.horizontal(|ui| {
            ui.add_sized([96.0, 20.0], egui::Label::new(T::new(tr("Volume maître", "Master volume")).strong()));
            let mut m = self.master_volume * 100.0;
            let sw = (ui.available_width() - 56.0).max(60.0);
            if fx_slider(ui, &p, &mut m, 0.0, 100.0, sw, None, false) {
                self.master_volume = m / 100.0;
                sys::set_master(self.master_volume);
            }
            ui.label(T::new(format!("{:.0}%", self.master_volume * 100.0)).size(11.0).color(p.dim));
        });
        ui.add_space(4.0);
        let boost_ok = self.engine.is_some() && self.virt.is_some() && self.engine_on;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().interact_size.y = 24.0;
            let sl_w = (ui.available_width() - 24.0 - 78.0 - 40.0 - 36.0 - 70.0 - 5.0 * ui.spacing().item_spacing.x - 14.0).max(50.0);
            if self.apps.is_empty() {
                ui.label(T::new(tr("Aucune application ne joue de son pour l'instant.", "No application is playing sound right now.")).color(p.dim));
            }
            // voice apps that run but have no audio session yet: shown as detected, with their role
            let idle: Vec<String> = self.idle_voice.clone();
            for name in idle {
                let mut prio = self.duck_prio.get(&name).copied().unwrap_or(true);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 12.0, C::from_gray(60));
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, name.chars().next().unwrap_or('?').to_uppercase().to_string(), egui::FontId::proportional(12.0), C::from_gray(170));
                    ui.vertical(|ui| {
                        ui.set_width(78.0 + sl_w);
                        ui.add(egui::Label::new(T::new(&name).strong().color(p.dim)).truncate());
                        ui.label(T::new(tr("détecté, en attente de son", "detected, waiting for sound")).size(10.0).color(p.dim));
                    });
                    if role_combo(ui, &format!("role_{name}"), &mut prio) {
                        prio_set.push((name.clone(), prio));
                    }
                });
                ui.add_space(4.0);
            }
            ui.label(T::new(tr("Une application n'apparaît ici qu'une fois qu'elle a émis un son.", "An app only shows up here once it has played a sound.")).size(10.0).color(p.dim));
            ui.add_space(4.0);
            let prio_flags: Vec<bool> = self.apps.iter().map(|a| self.duck_prio.get(&a.name).copied().unwrap_or_else(|| {
                let n = a.name.to_lowercase();
                ["discord", "teams", "zoom", "skype", "slack", "webex", "telegram", "whatsapp"].iter().any(|k| n.contains(k))
            })).collect();
            for (app, mut prio) in self.apps.iter_mut().zip(prio_flags) {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 12.0, p.accent);
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, app.name.chars().next().unwrap_or('?').to_uppercase().to_string(), egui::FontId::proportional(12.0), C::WHITE);
                    ui.vertical(|ui| {
                        ui.set_width(78.0);
                        ui.add(egui::Label::new(T::new(&app.name).size(12.0).strong().color(if app.muted { p.dim } else { p.text })).truncate());
                        let (mr, _) = ui.allocate_exact_size(vec2(70.0, 3.0), Sense::hover());
                        ui.painter().rect_filled(mr, 1.5, p.panel2);
                        ui.painter().rect_filled(Rect::from_min_size(mr.min, vec2(70.0 * app.peak.clamp(0.0, 1.0), 3.0)), 1.5, p.accent);
                    });
                    let max = if boost_ok && app.on_engine { 150.0 } else { 100.0 };
                    changed |= fx_slider(ui, &p, &mut app.volume, 0.0, max, sl_w, Some(100.0), false);
                    ui.add_sized([40.0, 18.0], egui::Label::new(T::new(format!("{:.0}%", app.volume)).size(11.0).color(if app.volume > 100.0 { p.accent } else { p.dim })));
                    let mut on = !app.muted;
                    if fx_switch(ui, &mut on).on_hover_text(tr("Son activé / muet", "Sound on / muted")).changed() {
                        app.muted = !on;
                        changed = true;
                    }
                    if role_combo(ui, &format!("role_{}", app.name), &mut prio) {
                        prio_set.push((app.name.clone(), prio));
                    }
                });
                ui.add_space(4.0);
            }
        });
        for (n, v) in prio_set {
            self.duck_prio.insert(n, v);
            changed = true;
        }
        if changed {
            self.apply_volumes();
        }
    }
}
