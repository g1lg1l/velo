//! Live, laid out for playing a show: on the left what goes out and, under it, what's next
//! with the transition that takes it there; on the right the scenes as pads to launch; along
//! the bottom the deck (variations, macros, autopilot), where Studio has its own. Every zone
//! keeps its place whatever the project holds, and the lines between them run edge to edge.
use crate::{App, Theme, i18n, icons, kit, widgets};
use eframe::egui::{self, Rect, RichText, Stroke, Ui, pos2, vec2};
use std::sync::Arc;
use velo_core::{Launch, Layer, Quantize, Scene, Transition};

/// A zone's title row: as tall in every zone, so one line runs under all of them.
fn head_h(t: &Theme) -> f32 {
    t.control_h + 2.0 * t.gap
}

/// A line across the zone being laid out, edge to edge.
fn rule(ui: &mut Ui, t: &Theme) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, t.line));
}

/// A zone's title row, its contents centered in it with the zone's side padding.
fn head<R>(ui: &mut Ui, t: &Theme, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), head_h(t)), egui::Sense::hover());
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(t.pad, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = t.gap * 2.0;
        add(ui)
    })
    .inner
}

/// What a zone holds under its title, padded.
fn body<R>(ui: &mut Ui, t: &Theme, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .inner_margin(t.pad)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(t.gap * 2.0, t.gap * 2.0);
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// The scenes Live works with this frame: the one going out, the one launched and waiting for
/// its beat, and the one prepared as next.
struct Stage {
    scenes: Vec<Arc<Scene>>,
    program: Option<Arc<Scene>>,
    queued: Option<Arc<Scene>>,
    cue: Option<Arc<Scene>>,
}

impl App {
    fn stage(&self) -> Stage {
        let scenes = self.session.project.scenes.clone();
        let live = self.live.as_ref();
        let find = |id: &str| scenes.iter().find(|s| s.id == id).cloned();
        Stage {
            program: live.and_then(|l| l.live_scene()).and_then(find),
            queued: scenes.iter().find(|s| live.is_some_and(|l| l.armed(&s.id).is_some())).cloned(),
            cue: live.and_then(|l| l.cue.as_ref()).and_then(|c| find(&c.scene)),
            scenes,
        }
    }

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
        let stage = self.stage();
        let full = ui.max_rect();
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        // a narrow window stacks the zones and scrolls them
        if full.width() < 760.0 {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                self.live_air_head(ui, t, &stage);
                rule(ui, t);
                self.live_mix(ui, t, &stage, None);
                rule(ui, t);
                self.live_pads_head(ui, t);
                rule(ui, t);
                self.live_pads(ui, t, &stage);
            });
            return;
        }
        // the mix on the left, as wide as its monitor needs; the pads take the rest
        let split = (full.left() + (full.width() * 0.38).clamp(380.0, 620.0)).round();
        let under = full.top() + head_h(t);
        let zone = |ui: &mut Ui, rect: Rect, add: &mut dyn FnMut(&mut Ui)| {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
            child.set_clip_rect(rect.intersect(ui.clip_rect()));
            child.spacing_mut().item_spacing = vec2(0.0, 0.0);
            add(&mut child);
        };
        zone(ui, Rect::from_min_max(full.min, pos2(split, under)), &mut |ui| self.live_air_head(ui, t, &stage));
        zone(ui, Rect::from_min_max(pos2(split + 1.0, full.top()), pos2(full.right(), under)), &mut |ui| self.live_pads_head(ui, t));
        let mix = Rect::from_min_max(pos2(full.left(), under + 1.0), pos2(split, full.bottom()));
        zone(ui, mix, &mut |ui| self.live_mix(ui, t, &stage, Some(mix.height())));
        // the pads scroll, the whole zone of them: from the line under its title to the deck
        zone(ui, Rect::from_min_max(pos2(split + 1.0, under + 1.0), full.max), &mut |ui| {
            egui::ScrollArea::vertical().id_salt("pads").auto_shrink([false, false]).show(ui, |ui| self.live_pads(ui, t, &stage));
        });
        let line = Stroke::new(1.0, t.line);
        ui.painter().hline(full.x_range(), under + 0.5, line);
        ui.painter().vline(split + 0.5, full.y_range(), line);
    }

    /// The mix zone's title: what's on air, and the two keys that save a show, where a hand
    /// finds them without looking.
    fn live_air_head(&mut self, ui: &mut Ui, t: &Theme, stage: &Stage) {
        head(ui, t, |ui| {
            kit::heading(ui, t, icons::BROADCAST, tr!("On air"));
            if let Some(s) = &stage.program {
                ui.add(egui::Label::new(RichText::new(&s.name).size(t.text_md + 2.0).color(t.accent).strong()).truncate());
            }
            kit::right(ui, |ui| {
                let (frozen, blackout) = self.live.as_ref().map_or((false, false), |l| (l.frozen, l.blackout));
                ui.add_enabled_ui(self.live.is_some(), |ui| {
                    let tip = self.tip(tr!("Blackout: the output goes black, the preview keeps running"), "stage.blackout");
                    let r = kit::action(ui, t, if blackout { kit::Variant::Destructive } else { kit::Variant::Secondary }, Some(icons::POWER), tr!("Blackout")).on_hover_text(tip);
                    if !self.learnable(ui, &r, &velo_core::Target::Blackout) && r.clicked() {
                        self.command("stage.blackout");
                    }
                    let tip = self.tip(tr!("Freeze: the output holds this frame while you change things"), "stage.freeze");
                    let r = kit::button(ui, t, Some(icons::SNOWFLAKE), tr!("Freeze"), frozen).on_hover_text(tip);
                    if !self.learnable(ui, &r, &velo_core::Target::Freeze) && r.clicked() {
                        self.command("stage.freeze");
                    }
                });
            });
        });
    }

    /// A monitor: the picture at the canvas' shape in `size`, or why there's none yet.
    fn live_monitor(&self, ui: &mut Ui, t: &Theme, size: egui::Vec2, tex: Option<egui::TextureId>, edge: egui::Color32, empty: &str) -> Rect {
        let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        ui.painter().rect_filled(r, t.radius_sm, t.bg_field);
        if let Some(tex) = tex {
            let c = self.session.project.canvas;
            let aspect = c.width.max(1) as f32 / c.height.max(1) as f32;
            let fit = vec2(size.x.min(size.y * aspect), size.y.min(size.x / aspect));
            egui::Image::new((tex, fit)).corner_radius(t.radius_sm).tint(t.picture_tint()).paint_at(ui, Rect::from_center_size(r.center(), fit));
        } else {
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, empty, t.small(), t.fg_muted);
        }
        ui.painter().rect_stroke(r, t.radius_sm, Stroke::new(1.0, edge.gamma_multiply(0.55)), egui::StrokeKind::Inside);
        r
    }

    /// The mix zone under its title: the program's monitor as large as the zone allows, then
    /// what's next: its picture beside how it comes in, the bar's beats, the fader and Take.
    /// `height` is the zone's (none while it scrolls with the rest).
    fn live_mix(&mut self, ui: &mut Ui, t: &Theme, stage: &Stage, height: Option<f32>) {
        let c = self.session.project.canvas;
        let aspect = c.width.max(1) as f32 / c.height.max(1) as f32;
        let wide = ui.available_width() - 2.0 * t.pad;
        // what's next needs this much under the monitor: its title, three controls' height of
        // picture and settings, the beats, the fader with its names, the two keys
        let settings = 3.0 * t.control_h + 4.0 * t.gap;
        let next = head_h(t) + 2.0 + 2.0 * t.pad + settings + 6.0 + (t.text_sm + 2.0) + 40.0 + t.control_h + 8.0 * t.gap + 1.5 * t.pad;
        let tall = height.map_or(wide / aspect, |h| (h - next - 2.0 * t.pad).min(wide / aspect)).max(96.0);
        body(ui, t, |ui| {
            let (tex, blackout, frozen) = self.live.as_ref().map_or((None, false, false), |l| (l.picture(), l.blackout, l.frozen));
            let r = self.live_monitor(ui, t, vec2(wide, tall), tex, t.accent, tr!("Nothing goes out yet"));
            // said on the picture itself: the room sees black, or a frame that stopped
            let mut at = r.left_top() + vec2(t.gap * 2.0, t.gap * 2.0);
            for (on, text, color) in [(blackout, tr!("Blackout"), t.error), (frozen, tr!("Freeze"), t.warn)] {
                if on {
                    let galley = ui.painter().layout_no_wrap(text.to_uppercase(), Theme::mono(t.text_sm), color);
                    let chip = Rect::from_min_size(at, galley.size() + vec2(12.0, 6.0));
                    ui.painter().rect_filled(chip, t.radius_sm, t.bg_base.gamma_multiply(0.85));
                    ui.painter().galley(chip.min + vec2(6.0, 3.0), galley, color);
                    at.x = chip.right() + t.gap;
                }
            }
        });
        rule(ui, t);
        head(ui, t, |ui| {
            kit::heading(ui, t, icons::EYE, tr!("Next"));
            if let Some(s) = &stage.cue {
                ui.add(egui::Label::new(RichText::new(&s.name).size(t.text_md + 2.0).color(t.warn).strong()).truncate());
            }
            kit::right(ui, |ui| {
                let mix = self.live.as_ref().map_or(0.0, |l| l.mix);
                if let Some(s) = &stage.queued {
                    ui.label(RichText::new(tr!("Queued · {}", s.name)).font(t.small()).color(t.accent));
                } else if mix > 0.0 {
                    ui.label(RichText::new(format!("{:.0}%", mix * 100.0)).font(t.readout()).color(t.accent));
                }
            });
        });
        rule(ui, t);
        body(ui, t, |ui| {
            ui.horizontal_top(|ui| {
                let live = self.live.as_ref();
                let tex = live.and_then(|l| l.cue.as_ref()?.image.as_ref().map(|i| i.id()));
                let empty = if stage.cue.is_none() { tr!("Choose another scene") } else { tr!("Waiting for video") };
                self.live_monitor(ui, t, vec2((settings * aspect).min(wide * 0.5), settings), tex, t.warn, empty);
                ui.vertical(|ui| self.transition_settings(ui, t));
            });
            // the bar's four beats, over the fader they time
            if let Some(l) = &self.live {
                let phase = l.beats().rem_euclid(4.0) as f32;
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), egui::Sense::hover());
                let w = (r.width() - 3.0 * t.gap) / 4.0;
                for i in 0..4 {
                    let step = Rect::from_min_size(pos2(r.left() + i as f32 * (w + t.gap), r.top()), vec2(w, r.height()));
                    let lit = phase.floor() == i as f32;
                    ui.painter().rect_filled(step, 3, if lit { Theme::mix(t.accent, t.line, 0.4 * phase.fract()) } else { t.line });
                }
            }
            self.transition_fader(ui, t, stage.cue.as_deref());
        });
    }

    fn live_pads_head(&mut self, ui: &mut Ui, t: &Theme) {
        head(ui, t, |ui| {
            kit::heading(ui, t, icons::STACK, tr!("SCENES"));
            kit::right(ui, |ui| ui.label(RichText::new(tr!("Click a scene or press its number to launch it · the eye sets it as next")).font(t.small()).color(t.fg_muted)));
        });
    }

    /// The pads: every scene large enough to hit, then the layers to switch on and off.
    fn live_pads(&mut self, ui: &mut Ui, t: &Theme, stage: &Stage) {
        for layers in [false, true] {
            let cards: Vec<_> = stage.scenes.iter().enumerate().filter(|(_, s)| (s.layer != Layer::Scene) == layers).collect();
            if layers {
                if cards.is_empty() {
                    continue;
                }
                rule(ui, t);
                head(ui, t, |ui| {
                    kit::heading(ui, t, icons::STACK, tr!("Layers"));
                    kit::right(ui, |ui| ui.label(RichText::new(tr!("Click to toggle")).font(t.small()).color(t.fg_muted)));
                });
                rule(ui, t);
            }
            body(ui, t, |ui| {
                if cards.is_empty() {
                    kit::hint(ui, t, tr!("Create a scene in Studio to start."));
                }
                let cols = ((ui.available_width() / 230.0) as usize).clamp(1, 5);
                for row in cards.chunks(cols) {
                    ui.columns(cols, |cells| {
                        for (cell, &(i, s)) in cells.iter_mut().zip(row) {
                            self.launch_pad(cell, t, i, s);
                        }
                    });
                }
            });
        }
    }

    /// Live's deck, where Studio's is: the scene on air's variations and macros under the same
    /// hands, and the autopilot.
    pub(super) fn live_deck(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        let stage = self.stage();
        let dock = ui.max_rect();
        let mut splits = Vec::new();
        egui::Frame::new().inner_margin(egui::Margin::symmetric(t.pad as i8, t.gap as i8)).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = t.pad;
                const AUTOPILOT_W: f32 = 264.0;
                if let Some(s) = &stage.program {
                    ui.vertical(|ui| {
                        ui.set_width(crate::VARIATIONS_W);
                        self.variations_block(ui, &t, &s.id, &s.macros, &s.variations);
                    });
                    splits.push(Self::deck_split(ui));
                }
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - AUTOPILOT_W - 2.0 * t.pad - 1.0).max(120.0));
                    let name = stage.program.as_ref().map_or("", |s| s.name.as_str());
                    Self::deck_head(ui, &t, icons::GAUGE, tr!("MACROS"), tr!("The knobs of the scene on air"), |ui| ui.label(RichText::new(name).small().color(t.fg_muted)));
                    let assigned: Vec<_> = stage.program.iter().flat_map(|s| s.macros.iter().enumerate().filter(|(_, m)| !m.targets.is_empty()).map(move |(i, m)| (s, i, m))).collect();
                    if assigned.is_empty() {
                        kit::hint(ui, &t, tr!("Assign macros in Studio to control this scene here."));
                    }
                    // spread over the block, a knob a slot; scrolling once they don't fit
                    let slot = (ui.available_width() / assigned.len().max(1) as f32).clamp(crate::MACRO_SLOT, 180.0);
                    kit::hscroll(ui, "live macros", |ui| {
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            for (s, i, m) in assigned {
                                let drives = m.targets.iter().map(|x| x.param.as_str()).collect::<Vec<_>>().join(", ");
                                ui.allocate_ui_with_layout(vec2(slot, crate::MACROS_H + t.text_xs + 4.0), egui::Layout::top_down(egui::Align::Center), |ui| self.macro_knob(ui, &t, &s.id, i, m, &drives));
                            }
                        });
                    });
                });
                splits.push(Self::deck_split(ui));
                ui.vertical(|ui| self.autopilot_block(ui, &t, &stage));
            });
        });
        Self::deck_rules(ui, &t, dock, &splits);
    }

    /// The autopilot in the deck: on or off, what it's about to do, and the key that does it now.
    fn autopilot_block(&mut self, ui: &mut Ui, t: &Theme, stage: &Stage) {
        Self::deck_head(ui, t, icons::AIRPLANE_TILT, tr!("Autopilot"), tr!("Launches another scene by itself, each its own way"), |ui| {
            let mut auto = self.settings.autopilot.on;
            if kit::switch(ui, t, &mut auto, tr!("Autopilot")).changed() {
                self.settings.autopilot.on = auto;
            }
            self.autopilot_button(ui, t);
        });
        ui.spacing_mut().item_spacing.y = t.gap * 2.0;
        let mixing = self.live.as_ref().is_some_and(|l| l.mix > 0.0);
        let status = if let Some(s) = &stage.queued {
            Some((tr!("Queued · {}", s.name), t.accent))
        } else if !self.settings.autopilot.on {
            Some((tr!("Off: scenes change when you launch them.").to_string(), t.fg_muted))
        } else if mixing {
            Some((tr!("Manual mix · Autopilot paused").to_string(), t.warn))
        } else if self.held_by_hand() {
            Some((tr!("Manual scene · Autopilot paused").to_string(), t.warn))
        } else if let (Some(at), Some(live)) = (self.pilot.next, self.live.as_ref()) {
            let left = if self.pilot.timed { at - ui.input(|i| i.time) } else { (at - live.beats()) * 60.0 / f64::from(live.clock()[0].max(1.0)) };
            Some((tr!("Next automatic change in {} s", left.ceil().max(0.0) as u32), t.fg_text))
        } else {
            None
        };
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        if let Some((text, color)) = status {
            ui.label(RichText::new(text).font(t.small()).color(color));
        }
        if let Some(next) = &stage.cue {
            let free = stage.queued.is_none() && !mixing;
            let r = ui.add_enabled_ui(free, |ui| kit::actions(ui, t, &[(kit::Variant::Secondary, Some(icons::PLAY), tr!("Next scene"))]).remove(0)).inner;
            if r.on_hover_text(&next.name).clicked() {
                self.launch(&next.id);
                self.pilot.next = None;
            }
        }
    }

    /// How the next scene comes in when it's taken by hand: the transition, how long, on what.
    fn transition_settings(&mut self, ui: &mut Ui, t: &Theme) {
        let Some(l) = &mut self.live else { return };
        ui.spacing_mut().item_spacing.y = t.gap * 2.0;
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
    }

    /// The fader from what's on air to what's next, their names at its ends, and the two keys:
    /// Cut and Take (Cancel and Finish while the fader is on its way).
    fn transition_fader(&mut self, ui: &mut Ui, t: &Theme, cue: Option<&Scene>) {
        let Some(l) = &mut self.live else { return };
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
            // a pad to hit, not a row to read: near the picture's own shape
            height: Some((ui.available_width() * 9.0 / 16.0).clamp(96.0, 190.0)),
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
