//! Live uses the program monitor and launch queue. Studio owns the edit selection.
use crate::{App, Theme, i18n, icons, kit, widgets};
use eframe::egui::{self, RichText, Ui, vec2};
use velo_core::{Launch, Layer, Quantize, Scene, Transition};

impl App {
    pub(super) fn performance_ui(&mut self, ui: &mut Ui, t: &Theme) {
        // Screenshot harness: wait for the real preview before moving the fader once.
        if let Some(l) = &mut self.live
            && l.mix_ready()
        {
            let id = egui::Id::unique("demo mix");
            if !ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
                ui.data_mut(|d| d.insert_temp(id, true));
                if std::env::var_os("VELO_CAPTURE_TO").is_some()
                    && let Ok(v) = std::env::var("VELO_DEMO_MIX")
                    && let Ok(p) = v.parse::<f32>()
                    && (0.0..1.0).contains(&p)
                {
                    l.set_mix(p);
                }
            }
        }
        let scenes = self.session.project.scenes.clone();
        let program = self.live.as_ref().and_then(|l| l.live_scene()).and_then(|id| scenes.iter().find(|s| s.id == id));
        let queued = scenes.iter().find(|s| self.live.as_ref().is_some_and(|l| l.armed(&s.id).is_some()));
        let cue = self.live.as_ref().and_then(|l| l.cue.as_ref()).and_then(|c| scenes.iter().find(|s| s.id == c.scene));
        let panel = || egui::Frame::new().fill(t.bg_panel).inner_margin(t.pad).corner_radius(t.radius_md);
        let width = ui.available_width();
        let tall = width < 690.;
        let left = if tall { width } else { (width * 0.42).min(680.) };
        let gap = ui.spacing().item_spacing.x;
        let compact = width < 870.;
        let controls = (width * 0.25).clamp(268., 370.);
        let screen = if compact { (width - gap) / 2. } else { (width - controls - 2. * gap) / 2. };
        let h = ((screen - 2. * t.pad) * 9. / 16.).clamp(if compact { 88. } else { 184. }, (ui.available_height() * 0.38).max(184.));
        let monitors = |ui: &mut Ui, app: &mut App| {
            ui.horizontal_top(|ui| {
                for second in [false, true] {
                    if second && !compact {
                        panel().show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(controls - 2. * t.pad);
                                ui.set_min_height(h + t.control_h + t.gap);
                                app.transition_controls(ui, t, cue.map(|s| s.as_ref()));
                            })
                        });
                    }
                    panel().show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(screen - 2. * t.pad);
                            let scene = if second { cue } else { program };
                            let live = app.live.as_ref();
                            let tex = if second { live.and_then(|l| l.cue.as_ref()?.image.as_ref().map(|i| i.id())) } else { live.and_then(|l| l.picture()) };
                            let color = if second { t.warn } else { t.accent };
                            ui.horizontal(|ui| {
                                ui.set_height(t.control_h);
                                kit::heading(ui, t, if second { icons::EYE } else { icons::BROADCAST }, if second { tr!("Preview") } else { tr!("On air") });
                                if let Some(s) = scene {
                                    ui.add(egui::Label::new(RichText::new(&s.name).color(color).strong()).truncate());
                                }
                                if !second && let Some(l) = live {
                                    if l.blackout {
                                        ui.colored_label(t.error, tr!("Blackout"));
                                    }
                                    if l.frozen {
                                        ui.colored_label(t.warn, tr!("Freeze"));
                                    }
                                }
                            });
                            let w = ui.available_width();
                            let (r, _) = ui.allocate_exact_size(vec2(w, h), egui::Sense::hover());
                            ui.painter().rect_filled(r, t.radius_sm, t.bg_field);
                            if let Some(tex) = tex {
                                let c = app.session.project.canvas;
                                let aspect = c.width.max(1) as f32 / c.height.max(1) as f32;
                                let size = vec2(w.min(h * aspect), h.min(w / aspect));
                                egui::Image::new((tex, size)).corner_radius(t.radius_sm).tint(t.picture_tint()).paint_at(ui, egui::Rect::from_center_size(r.center(), size));
                            } else {
                                let msg = if second && scene.is_none() {
                                    tr!("Choose another scene")
                                } else if second {
                                    tr!("Waiting for video")
                                } else {
                                    tr!("Nothing goes out yet")
                                };
                                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, msg, t.small(), t.fg_muted);
                            }
                            ui.painter().rect_stroke(r, t.radius_sm, egui::Stroke::new(1., color.gamma_multiply(0.55)), egui::StrokeKind::Inside);
                        })
                    });
                }
            });
            if compact {
                panel().show(ui, |ui| {
                    ui.set_width(width - 2. * t.pad);
                    app.transition_controls(ui, t, cue.map(|s| s.as_ref()));
                });
            }
            ui.add_space(t.gap);
        };
        let monitor = |ui: &mut Ui, app: &mut App| {
            panel().show(ui, |ui| {
                ui.set_width(left - 2. * t.pad);
                let w = ui.available_width();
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
                        if let Some(next) = cue
                            && ui.add_enabled_ui(queued.is_none() && app.live.as_ref().is_some_and(|l| l.mix == 0.), |ui| kit::button(ui, t, Some(icons::PLAY), tr!("Next scene"), false)).inner.on_hover_text(&next.name).clicked()
                        {
                            app.launch(&next.id);
                            app.pilot.next = None;
                        }
                    });
                });
                if let Some(s) = queued {
                    ui.colored_label(t.accent, tr!("Queued · {}", s.name));
                } else if app.settings.autopilot.on && app.live.as_ref().is_some_and(|l| l.mix > 0.) {
                    kit::hint(ui, t, tr!("Manual mix · Autopilot paused"));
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
                monitors(ui, self);
                monitor(ui, self);
                bank(ui, self);
            });
        } else {
            monitors(ui, self);
            let height = ui.available_height();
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

    fn transition_controls(&mut self, ui: &mut Ui, t: &Theme, cue: Option<&Scene>) {
        let Some(l) = &mut self.live else { return };
        ui.spacing_mut().item_spacing.y = t.gap + 2.;
        ui.horizontal(|ui| {
            ui.set_height(t.control_h);
            kit::heading(ui, t, icons::ARROWS_LEFT_RIGHT, tr!("Transition"));
            kit::right(ui, |ui| {
                ui.label(RichText::new(format!("{:.0}%", l.mix * 100.)).font(t.readout()).color(t.accent));
            });
        });
        ui.add_enabled_ui(l.mix == 0., |ui| {
            let styles = &Transition::ALL[1..];
            let at = styles.iter().position(|v| *v == l.mix_style).unwrap_or_default();
            let button = kit::select(ui, t, None, i18n::t(l.mix_style.label()));
            if let Some(i) = kit::choice_menu(ui, t, &button, Some(at), || styles.iter().map(|s| i18n::t(s.label()))) {
                l.mix_style = styles[i];
            }
            kit::scrub(ui, t, tr!("Duration in beats"), &mut l.mix_beats, 1..=32, ui.available_width());
            let times = [tr!("Now"), tr!("Beat"), tr!("Bar"), tr!("4 bars")];
            let at = Quantize::ALL.iter().position(|q| *q == l.mix_quantize).unwrap_or_default();
            let start = kit::select_named(ui, t, tr!("Starts on"), times[at]);
            if let Some(i) = kit::choice_menu(ui, t, &start, Some(at), || times) {
                l.mix_quantize = Quantize::ALL[i];
            }
        });
        ui.add_enabled_ui(l.mix_ready(), |ui| {
            let (labels, _) = ui.allocate_exact_size(vec2(ui.available_width(), t.text_sm + 2.), egui::Sense::hover());
            let half = labels.width() * 0.48;
            let name = l.live_scene().and_then(|id| self.session.project.scene(id)).map_or("—", |s| s.name.as_str());
            kit::fit_text(ui.painter(), labels.left_center(), egui::Align2::LEFT_CENTER, name, t.small(), t.accent, half);
            kit::fit_text(ui.painter(), labels.right_center(), egui::Align2::RIGHT_CENTER, cue.map_or("—", |s| s.name.as_str()), t.small(), t.warn, half);
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.), egui::Sense::click_and_drag());
            let track = r.shrink2(vec2(12., 0.));
            let x = track.left() + track.width() * l.mix;
            let paint = ui.painter();
            paint.rect_filled(r, t.radius_sm, t.bg_field);
            for k in 0..=20 {
                let p = track.left() + track.width() * (k as f32 / 20.);
                let h = if k % 5 == 0 { 10. } else { 5. };
                paint.vline(p, r.center().y - h..=r.center().y + h, egui::Stroke::new(1., t.fg_muted.gamma_multiply(0.55)));
            }
            paint.hline(track.left()..=x, r.center().y, egui::Stroke::new(2., t.accent));
            let grip = egui::Rect::from_center_size(egui::pos2(x, r.center().y), vec2(16., 32.));
            paint.rect_filled(grip, 4, if resp.hovered() || resp.dragged() { t.accent } else { t.fg_text });
            paint.hline(grip.shrink(3.).x_range(), r.center().y, egui::Stroke::new(2., t.bg_field));
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, tr!("Manual transition")));
            // Reaching B loads a new cue. A held pointer must never start another take.
            let lock = resp.id.with("take complete");
            if resp.drag_started() || resp.clicked() {
                ui.data_mut(|d| d.remove::<bool>(lock));
            }
            if (resp.dragged() || resp.clicked())
                && !ui.data(|d| d.get_temp::<bool>(lock).unwrap_or_default())
                && let Some(pos) = resp.interact_pointer_pos()
            {
                let amount = ((pos.x - track.left()) / track.width()).clamp(0., 1.);
                if amount == 1. {
                    ui.data_mut(|d| d.insert_temp(lock, true));
                }
                l.set_mix(amount);
                self.pilot.next = None;
            }
            resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal).on_hover_text(tr!("Drag to mix. Return left to cancel or go all the way right to finish."));
            let manual = l.mix > 0.;
            let actions = kit::actions(ui, t, &[(kit::Variant::Secondary, None, if manual { tr!("Cancel") } else { tr!("Cut") }), (kit::Variant::Primary, Some(icons::PLAY), if manual { tr!("Finish") } else { tr!("Take") })]);
            if (actions[0].clicked() || actions[1].clicked())
                && let Some(s) = cue
            {
                self.pilot.next = None;
                if manual {
                    l.set_mix(if actions[0].clicked() { 0. } else { 1. });
                } else if actions[0].clicked() {
                    l.resume(s);
                } else {
                    l.launch_with(s, Launch { transition: l.mix_style, duration: l.mix_beats as f32, quantize: l.mix_quantize });
                }
            }
        });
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
        let prepared = l.is_some_and(|l| l.cue.as_ref().is_some_and(|c| c.scene == s.id));
        let can_prepare = layer.is_none() && l.is_some_and(|l| l.live_scene() != Some(&s.id) && l.mix == 0. && l.engine.status.armed().is_none());
        let mut prepare = false;
        ui.horizontal(|ui| {
            if layer.is_none() {
                let tip = tr!("Preview {} without launching", s.name);
                let eye = ui.add_enabled_ui(can_prepare, |ui| kit::icon_button(ui, t, icons::EYE, &tip, prepared)).inner;
                prepare = eye.clicked();
            }
            ui.add(egui::Label::new(RichText::new(label).font(t.small()).color(if prepared { t.warn } else { t.fg_muted })).truncate());
        });
        if prepared {
            ui.painter().rect_stroke(r.rect, t.radius_md, egui::Stroke::new(1.5, t.warn), egui::StrokeKind::Inside);
        }
        if prepare && let Some(l) = &mut self.live {
            l.prepare(s);
        }
        if r.clicked() {
            self.launch(&s.id);
            if layer.is_none() {
                self.pilot.next = None;
            }
        }
    }
}
