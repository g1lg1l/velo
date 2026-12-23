//! The layers' panel (docs/scenes.md §6): what goes out as a stack, the uppermost on top, the
//! scene on air in its place among them. A layer is dragged over or under it, faded, blended,
//! switched off; a scene dropped here from the list becomes one.

use crate::*;
use crate::{timeline::Edit, widgets::SceneDrag};
use egui::{Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use velo_core::{Layer, LayerBlend};

/// A row's height, and its picture's.
const ROW: f32 = 58.0;
const PICTURE: egui::Vec2 = vec2(72.0, 40.5);

impl App {
    /// The panel, while it's open: it stays over whichever view is up.
    pub fn layers_ui(&mut self, ctx: &egui::Context) {
        if !self.layers_open {
            return;
        }
        let t = self.theme.clone();
        let scenes: Vec<Arc<Scene>> = self.session.project.scenes.clone();
        let of = |layer: Layer| scenes.iter().filter(move |s| s.layer == layer);
        // uppermost first; None is the scene on air
        let stack: Vec<Option<&Arc<Scene>>> = of(Layer::Top).rev().map(Some).chain([None]).chain(of(Layer::Bottom).map(Some)).collect();
        let on_air = self.live.as_ref().and_then(|l| l.live_scene()).and_then(|id| scenes.iter().find(|s| s.id == id));
        let at = self.center_rect.map_or(pos2(260.0, 80.0), |r| r.left_top() + vec2(t.pad, t.pad));
        let frame = kit::window_frame(ctx, &t).fill(t.bg_panel);
        let tall = (ctx.content_rect().height() - 4.0 * t.bar_h).max(2.0 * ROW);
        let (mut close, mut edit) = (false, Edit::default());
        egui::Window::new("layers").title_bar(false).frame(frame).default_pos(at).resizable(false).constrain(true).show(ctx, |ui| {
            ui.set_width(340.0);
            kit::bar(ui, &t, |ui| {
                kit::heading(ui, &t, icons::STACK, tr!("LAYERS"));
                kit::right(ui, |ui| {
                    close = kit::icon_button(ui, &t, icons::X, &self.tip(tr!("Done"), "stage.layers"), false).clicked();
                    let plus = kit::icon_button(ui, &t, icons::PLUS, tr!("Add a layer"), false);
                    kit::menu(&t, &plus).show(|ui| self.add_layer(ui, &t, &scenes, on_air));
                });
            });
            egui::ScrollArea::vertical().max_height(tall).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut rows = Vec::with_capacity(stack.len());
                for (i, scene) in stack.iter().enumerate() {
                    if i > 0 {
                        kit::menu_line(ui, &t);
                    }
                    rows.push(match scene {
                        Some(scene) => self.layer_row(ui, &t, scene, &mut edit),
                        None => self.program_row(ui, &t, on_air, i > 0 && i + 1 == stack.len()),
                    });
                }
                self.layer_drop(ui, &t, &stack, &rows);
            });
            if stack.len() == 1 {
                kit::menu_footer(ui, &t, tr!("Drag a scene here, over or under the one on air: it stays there whichever goes out."));
            }
        });
        if edit.done {
            self.session.close_merge();
        }
        self.layers_open &= !close;
    }

    /// The scenes that aren't layers yet, and an empty one.
    fn add_layer(&mut self, ui: &mut Ui, t: &Theme, scenes: &[Arc<Scene>], on_air: Option<&Arc<Scene>>) {
        if ui.button(format!("{}  {}", icons::PLUS, tr!("Empty layer"))).clicked() {
            self.run("scene.add", json!({ "name": tr!("Layer") }));
            self.run("scene.set_layer", json!({ "layer": "Top" }));
        }
        let free: Vec<_> = scenes.iter().filter(|s| s.layer == Layer::Scene && on_air.is_none_or(|on| on.id != s.id)).collect();
        if free.is_empty() {
            return;
        }
        kit::menu_line(ui, t);
        kit::unmenu(ui);
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for s in free {
                if ui.button(&s.name).clicked() {
                    self.run("scene.set_layer", json!({ "scene": s.id, "layer": "Top" }));
                    ui.close();
                }
            }
        });
    }

    /// The scene on air, where the layers go over and under it.
    /// (`last`: at the panel's foot, its tint rounded as its corners.)
    fn program_row(&self, ui: &mut Ui, t: &Theme, on_air: Option<&Arc<Scene>>, last: bool) -> Rect {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
        let foot = if last { t.radius_md.saturating_sub(1) } else { 0 };
        ui.painter().rect_filled(r, egui::CornerRadius { sw: foot, se: foot, ..Default::default() }, t.accent.gamma_multiply(0.08));
        self.layer_picture(ui, t, r, on_air.map(|s| s.id.as_str()), true);
        let x = r.left() + t.pad + PICTURE.x + t.pad;
        let name = on_air.map_or(tr!("No scene on air"), |s| &s.name);
        ui.painter().text(pos2(x, r.center().y - 9.0), egui::Align2::LEFT_CENTER, name, t.body(), t.fg_text);
        ui.painter().text(pos2(x, r.center().y + 10.0), egui::Align2::LEFT_CENTER, tr!("The scene on air"), t.small(), t.accent);
        r
    }

    fn layer_picture(&self, ui: &Ui, t: &Theme, row: Rect, scene: Option<&str>, on: bool) -> Rect {
        let r = Rect::from_center_size(pos2(row.left() + t.pad + PICTURE.x / 2.0, row.center().y), PICTURE);
        ui.painter().rect_filled(r, t.radius_sm, t.bg_field);
        if let Some(shot) = scene.and_then(|id| self.live.as_ref()?.shot(id)) {
            let tint = t.picture_tint().gamma_multiply(if on { 1.0 } else { 0.35 });
            egui::Image::new((shot, r.size())).corner_radius(t.radius_sm).tint(tint).paint_at(ui, r);
        }
        ui.painter().rect_stroke(r, t.radius_sm, Stroke::new(1.0, t.line), StrokeKind::Inside);
        r
    }

    /// A layer: its picture and name to drag it by, how much of it shows, how it goes with what
    /// is under it, and its eye.
    fn layer_row(&mut self, ui: &mut Ui, t: &Theme, scene: &Scene, edit: &mut Edit) -> Rect {
        let on = self.live.as_ref().is_none_or(|l| !l.off.contains(&scene.id));
        let (r, drag) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
        let drag = drag.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text(tr!("Drag it over or under the others · click to edit it"));
        let picked = self.session.active_scene.as_deref() == Some(&scene.id);
        if picked || drag.hovered() {
            ui.painter().rect_filled(r, 0, if picked { t.bg_control } else { t.bg_card });
        }
        if drag.drag_started() {
            egui::DragAndDrop::set_payload(ui.ctx(), SceneDrag(scene.id.clone()));
        }
        if drag.clicked() && !picked {
            self.run("scene.select", json!({ "scene": scene.id }));
        }
        self.layer_picture(ui, t, r, Some(&scene.id), on);
        let ink = if on { t.fg_text } else { t.fg_muted };
        let (left, right) = (r.left() + 2.0 * t.pad + PICTURE.x, r.right() - t.pad);
        // the first line: its name, how it blends, its eye
        let line = Rect::from_min_max(pos2(left, r.top() + 5.0), pos2(right, r.top() + 5.0 + t.control_h));
        // (a child of its own: the row has its room already)
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(line).layout(egui::Layout::right_to_left(egui::Align::Center)));
        {
            let ui = &mut child;
            if kit::icon_button(ui, t, if on { icons::EYE } else { icons::EYE_SLASH }, if on { tr!("Turn off") } else { tr!("Turn on") }, false).clicked() {
                self.launch(&scene.id);
            }
            let blends = [(LayerBlend::Over, tr!("Over")), (LayerBlend::Add, tr!("Add")), (LayerBlend::Screen, tr!("Screen")), (LayerBlend::Multiply, tr!("Multiply"))];
            let now = blends.iter().find(|b| b.0 == scene.blend).map_or("", |b| b.1);
            let how = kit::button(ui, t, None, now, false).on_hover_text(tr!("How it goes with what is under it"));
            kit::menu(t, &how).show(|ui| {
                for (blend, label) in blends {
                    if kit::menu_tick(ui, t, scene.blend == blend, label).clicked() {
                        self.run("scene.set_layer", json!({ "scene": scene.id, "blend": blend }));
                    }
                }
            });
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(RichText::new(&scene.name).font(t.body()).color(ink)).truncate().selectable(false)));
        }
        // the second: its opacity
        let was = scene.opacity.unwrap_or(1.0);
        let track = Rect::from_min_max(pos2(left, line.bottom() + 2.0), pos2(right - 44.0, r.bottom() - 6.0));
        let fader = ui.interact(track, ui.scope_id().with(("opacity", &scene.id)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        fader.widget_info(|| egui::WidgetInfo::slider(true, f64::from(was), tr!("Opacity of {}", scene.name)));
        let target = Target::Layer(scene.id.clone());
        kit::context_menu(t, &fader).show(|ui| self.learn_items(ui, &target));
        if !self.learnable(ui, &fader, &target)
            && (fader.dragged() || fader.clicked())
            && let Some(p) = fader.interact_pointer_pos()
        {
            let now = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0);
            if now != was {
                self.run_merge("scene.set_layer", json!({ "scene": scene.id, "opacity": now }), "layer opacity");
            }
        }
        if fader.double_clicked() {
            self.run_merge("scene.set_layer", json!({ "scene": scene.id, "opacity": 1.0 }), "layer opacity");
        }
        edit.hear(&fader);
        let (y, x) = (track.center().y, track.left() + track.width() * was);
        ui.painter().hline(track.x_range(), y, Stroke::new(3.0, t.line));
        ui.painter().hline(track.left()..=x, y, Stroke::new(3.0, if on { t.accent } else { t.fg_muted }));
        ui.painter().circle_filled(pos2(x, y), if fader.hovered() || fader.dragged() { 6.0 } else { 4.5 }, ink);
        ui.painter().text(pos2(right, y), egui::Align2::RIGHT_CENTER, format!("{:.0} %", was * 100.0), Theme::mono(t.text_sm), t.fg_muted);
        r
    }

    /// A layer dragged to another place in the stack, or a scene from the list dropped in it.
    fn layer_drop(&mut self, ui: &Ui, t: &Theme, stack: &[Option<&Arc<Scene>>], rows: &[Rect]) {
        let Some(drag) = egui::DragAndDrop::payload::<SceneDrag>(ui.ctx()) else { return };
        let from = stack.iter().position(|s| s.is_some_and(|s| s.id == drag.0));
        // (one that comes from outside goes where it is let go, as if from past the end)
        let mut ids: Vec<Option<&str>> = stack.iter().map(|s| s.map(|s| s.id.as_str())).collect();
        if !ui.ctx().pointer_interact_pos().is_some_and(|p| ui.clip_rect().contains(p)) {
            return;
        }
        let Some(to) = widgets::drop_place(ui, t, from.unwrap_or(usize::MAX), rows, false) else { return };
        if let Some(from) = from {
            ids.remove(from);
        }
        ids.insert(to.min(ids.len()), Some(&drag.0));
        let program = ids.iter().position(Option::is_none).unwrap_or(0);
        let [top, bottom] = [&ids[..program], &ids[program..]].map(|part| part.iter().flatten().map(|id| id.to_string()).collect::<Vec<_>>());
        self.run("scene.stack", json!({ "top": top, "bottom": bottom }));
    }
}
