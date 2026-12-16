//! Live uses the program monitor and launch queue. Studio owns the edit selection.
use crate::{App, Theme, i18n, icons, kit, widgets};
use eframe::egui::{self, RichText, Ui, vec2};
use velo_core::{Layer, Quantize, Scene};

impl App {
    pub(super) fn performance_ui(&mut self, ui: &mut Ui, t: &Theme) {
        let scenes = self.session.project.scenes.clone();
        let program = self.live.as_ref().and_then(|l| l.live_scene()).and_then(|id| scenes.iter().find(|s| s.id == id));
        let queued = scenes.iter().find(|s| self.live.as_ref().is_some_and(|l| l.armed(&s.id).is_some()));
        let current = program.and_then(|s| scenes.iter().position(|v| v.id == s.id));
        let next = scenes.iter().cycle().skip(current.map_or(0, |i| i + 1)).take(scenes.len()).find(|s| s.layer == Layer::Scene && !s.silence && program.is_none_or(|p| s.id != p.id));
        let panel = || egui::Frame::new().fill(t.bg_panel).inner_margin(t.pad).corner_radius(t.radius_md);
        let width = ui.available_width();
        let tall = width < 690.;
        let left = if tall { width } else { (width * 0.42).min(680.) };
        let height = ui.available_height();
        let monitor = |ui: &mut Ui, app: &mut App| {
            panel().show(ui, |ui| {
                ui.set_width(left - 2. * t.pad);
                ui.horizontal(|ui| {
                    kit::heading(ui, t, icons::BROADCAST, tr!("On air"));
                    if let Some(s) = program {
                        ui.add(egui::Label::new(RichText::new(&s.name).color(t.accent).strong()).truncate());
                    }
                    kit::right(ui, |ui| {
                        if let Some(l) = &app.live {
                            if l.blackout {
                                ui.colored_label(t.error, tr!("Blackout"));
                            }
                            if l.frozen {
                                ui.colored_label(t.warn, tr!("Freeze"));
                            }
                        }
                    });
                });
                let c = app.session.project.canvas;
                let aspect = c.width.max(1) as f32 / c.height.max(1) as f32;
                let w = ui.available_width();
                let h = (w / aspect).clamp(100., (height * 0.49).max(100.));
                let (r, _) = ui.allocate_exact_size(vec2(w, h), egui::Sense::hover());
                ui.painter().rect_filled(r, t.radius_sm, t.bg_field);
                if let Some(tex) = app.live.as_ref().and_then(|l| l.picture()) {
                    let size = vec2(w.min(h * aspect), h.min(w / aspect));
                    egui::Image::new((tex, size)).corner_radius(t.radius_sm).tint(t.picture_tint()).paint_at(ui, egui::Rect::from_center_size(r.center(), size));
                } else {
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, tr!("Nothing goes out yet"), t.small(), t.fg_muted);
                }
                ui.add_space(t.gap);
                if let Some(l) = &app.live {
                    let phase = l.beats().rem_euclid(4.) as f32;
                    let (r, _) = ui.allocate_exact_size(vec2(w, 5.), egui::Sense::hover());
                    for i in 0..4 {
                        let x = r.left() + i as f32 * (w + 4.) / 4.;
                        let segment = egui::Rect::from_min_size(egui::pos2(x, r.top()), vec2((w - 12.) / 4., 5.));
                        ui.painter().rect_filled(segment, 3, if phase.floor() == i as f32 { t.accent } else { t.line });
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    app.autopilot_button(ui, t);
                    let mut auto = app.settings.autopilot.on;
                    if kit::switch(ui, t, &mut auto, tr!("Autopilot")).changed() {
                        app.settings.autopilot.on = auto;
                    }
                    ui.label(tr!("Autopilot"));
                    kit::right(ui, |ui| {
                        if let Some(next) = next
                            && ui.add_enabled_ui(queued.is_none(), |ui| kit::button(ui, t, Some(icons::PLAY), tr!("Next scene"), false)).inner.on_hover_text(&next.name).clicked()
                        {
                            app.launch(&next.id);
                            app.pilot.next = None;
                        }
                    });
                });
                if let Some(s) = queued {
                    ui.colored_label(t.accent, tr!("Queued · {}", s.name));
                } else if app.settings.autopilot.on && app.held_by_hand() {
                    kit::hint(ui, t, tr!("Manual scene · Autopilot paused"));
                } else if app.settings.autopilot.on
                    && let (Some(at), Some(live)) = (app.pilot.next, app.live.as_ref())
                {
                    let left = if app.pilot.timed { at - ui.input(|i| i.time) } else { (at - live.beats()) * 60. / f64::from(live.clock()[0].max(1.)) };
                    kit::hint(ui, t, &tr!("Next automatic change in {} s", left.ceil().max(0.) as u32));
                }
            });
            if let Some(s) = program {
                ui.add_space(t.gap);
                panel().show(ui, |ui| {
                    ui.set_width(left - 2. * t.pad);
                    kit::heading(ui, t, icons::GAUGE, tr!("MACROS"));
                    let assigned: Vec<_> = s.macros.iter().enumerate().filter(|(_, m)| !m.targets.is_empty()).collect();
                    if assigned.is_empty() {
                        kit::hint(ui, t, tr!("Assign macros in Studio to control this scene here."));
                    }
                    let cols = ((ui.available_width() / 84.) as usize).clamp(1, 4);
                    for row in assigned.chunks(cols) {
                        ui.columns(cols, |cells| {
                            for (cell, &(i, m)) in cells.iter_mut().zip(row) {
                                cell.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                                    app.macro_knob(ui, t, &s.id, i, m, &m.targets.iter().map(|x| x.param.as_str()).collect::<Vec<_>>().join(", "));
                                });
                            }
                        });
                    }
                    if !s.variations.is_empty() {
                        kit::divider(ui, t);
                        kit::heading(ui, t, icons::GRID_FOUR, tr!("VARIATIONS"));
                        ui.horizontal_wrapped(|ui| {
                            for (i, v) in s.variations.iter().enumerate() {
                                app.variation_button(ui, t, &s.id, i, v, &s.macros);
                            }
                        });
                    }
                });
            }
        };
        let bank = |ui: &mut Ui, app: &mut App| {
            let cols = ((ui.available_width() / 190.) as usize).clamp(1, 6);
            for layers in [false, true] {
                let cards: Vec<_> = scenes.iter().enumerate().filter(|(_, s)| (s.layer != Layer::Scene) == layers).collect();
                if layers && cards.is_empty() {
                    continue;
                }
                ui.horizontal_wrapped(|ui| {
                    kit::heading(ui, t, icons::STACK, if layers { tr!("Layers") } else { tr!("SCENES") });
                    ui.label(RichText::new(if layers { tr!("Click to toggle") } else { tr!("Click to launch") }).font(t.small()).color(t.fg_muted));
                });
                if cards.is_empty() {
                    kit::hint(ui, t, tr!("Create a scene in Studio to start."));
                }
                for row in cards.chunks(cols) {
                    ui.columns(cols, |cells| {
                        for (cell, &(i, s)) in cells.iter_mut().zip(row) {
                            app.launch_pad(cell, t, i, s);
                        }
                    });
                    ui.add_space(t.gap);
                }
            }
        };
        if tall {
            egui::ScrollArea::vertical().show(ui, |ui| {
                monitor(ui, self);
                bank(ui, self);
            });
        } else {
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(vec2(left, height), egui::Layout::top_down(egui::Align::Min), |ui| {
                    egui::ScrollArea::vertical().id_salt("program").show(ui, |ui| monitor(ui, self));
                });
                ui.add_space(t.pad);
                egui::ScrollArea::vertical().id_salt("bank").auto_shrink([false, false]).show(ui, |ui| {
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| bank(ui, self));
                });
            });
        }
    }

    fn launch_pad(&mut self, ui: &mut Ui, t: &Theme, i: usize, s: &Scene) {
        let l = self.live.as_ref();
        let layer = (s.layer != Layer::Scene).then(|| (s.layer == Layer::Top, l.is_some_and(|l| !l.off.contains(&s.id))));
        let state = widgets::CardState {
            layer,
            live: l.filter(|l| l.live_scene() == Some(&s.id)).map(|l| if t.disable_effects || t.motion == 0. { 0. } else { l.clock()[1] }),
            armed: l.and_then(|l| l.armed(&s.id)),
            shot: l.and_then(|l| l.shot(&s.id)),
            ..Default::default()
        };
        let r = widgets::scene_card(ui, t, i, &s.name, &s.icon, widgets::hue_of(&s.id), state).on_hover_cursor(egui::CursorIcon::PointingHand);
        let timing = match s.launch.quantize {
            Quantize::Off => tr!("Now"),
            Quantize::Beat => tr!("Beat"),
            Quantize::Bar => tr!("Bar"),
            Quantize::Bars4 => tr!("4 bars"),
        };
        let label = match layer {
            Some((_, true)) => tr!("ON").to_string(),
            Some((_, false)) => tr!("OFF").to_string(),
            None => format!("{} · {timing}", i18n::t(s.launch.transition.label())),
        };
        ui.add(egui::Label::new(RichText::new(label).font(t.small()).color(t.fg_muted)).truncate());
        if r.clicked() {
            self.launch(&s.id);
            if layer.is_none() {
                self.pilot.next = None;
            }
        }
    }
}
