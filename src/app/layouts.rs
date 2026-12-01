//! Palette and egui style of the FxSound-style interface (the only one), plus two small helpers.
use super::*;
use egui::{Color32 as C, Stroke};

pub struct Pal {
    pub bg: C,
    pub panel: C,
    pub panel2: C,
    pub accent: C,
    pub violet: C,
    /// fill behind white text (white on it is 4.56:1)
    pub accent_bg: C,
    /// accent used for text on dark surfaces (6:1)
    pub accent_text: C,
    pub ok: C,
    pub warn: C,
    pub danger: C,
    /// switch track / dot when off (3.3:1 on the glass)
    pub off: C,
    pub text: C,
    pub dim: C,
    pub round: f32,
}

const fn rgb(r: u8, g: u8, b: u8) -> C {
    C::from_rgb(r, g, b)
}

pub fn pal() -> Pal {
    Pal { bg: rgb(17, 16, 24), panel: rgb(33, 27, 40), panel2: rgb(11, 10, 16), accent: rgb(243, 41, 128), violet: rgb(168, 73, 137), accent_bg: rgb(225, 28, 112), accent_text: rgb(255, 105, 165), ok: rgb(46, 204, 113), warn: rgb(245, 158, 11), danger: rgb(235, 40, 40), off: rgb(118, 118, 118), text: rgb(233, 229, 239), dim: rgb(138, 132, 148), round: 8.0 }
}

pub fn apply_style(ctx: &egui::Context) {
    let p = pal();
    let mut v = egui::Visuals::dark();
    {
        v.panel_fill = p.bg;
        v.window_fill = p.bg;
        v.extreme_bg_color = p.panel;
        v.faint_bg_color = p.panel;
        v.selection.bg_fill = p.accent_bg;
        let on_accent = C::WHITE;
        v.selection.stroke = Stroke::new(1.0_f32, on_accent);
        v.hyperlink_color = p.accent_text;
        v.slider_trailing_fill = true;
        let r = egui::Rounding::same(p.round);
        v.widgets.noninteractive.bg_fill = p.panel;
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.panel2);
        v.widgets.inactive.bg_fill = p.panel2;
        v.widgets.inactive.weak_bg_fill = p.panel2;
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text);
        v.widgets.hovered.bg_fill = p.panel2;
        v.widgets.hovered.weak_bg_fill = p.panel2;
        v.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, p.accent);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
        v.widgets.active.bg_fill = p.accent_bg;
        v.widgets.active.weak_bg_fill = p.accent_bg;
        v.widgets.active.fg_stroke = Stroke::new(1.5_f32, on_accent);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.rounding = r;
        }
        v.window_rounding = r;
    }
    ctx.set_visuals(v);
}

/// On/off chip for an effect level: on = a default level of 5.
pub fn fx_toggle(ui: &mut egui::Ui, v: &mut f32, name: &str) {
    let mut on = *v > 0.0;
    if ui.toggle_value(&mut on, name).changed() {
        *v = if on { 5.0 } else { 0.0 };
    }
}

impl App {
    /// "Save as" row shown while the preset is modified.
    pub(super) fn preset_save_ui(&mut self, ui: &mut egui::Ui) {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("Preset modifié. Enregistrer sous :", "Preset modified. Save as:"));
                ui.add(egui::TextEdit::singleline(&mut self.new_name).desired_width(140.0));
                if ui.button(tr("Enregistrer", "Save")).clicked() && !self.new_name.trim().is_empty() {
                    let name = self.new_name.trim().to_string();
                    match self.presets.iter().position(|p| p.0 == name) {
                        Some(i) if i < self.n_builtin => self.notice = tr("Ce nom est réservé, choisissez-en un autre", "This name is reserved, pick another").into(),
                        Some(i) => {
                            self.presets[i].1 = self.eq_gain;
                            self.eq_selected_preset = i;
                            self.dirty = false;
                        }
                        None => {
                            self.presets.push((name, self.eq_gain));
                            self.eq_selected_preset = self.presets.len() - 1;
                            self.dirty = false;
                        }
                    }
                    presets::save(&self.presets[self.n_builtin..]);
                }
                if ui.button(tr("Annuler", "Cancel")).clicked() {
                    self.eq_gain = self.presets[self.eq_selected_preset].1;
                    self.dirty = false;
                }
            });
    }
}
