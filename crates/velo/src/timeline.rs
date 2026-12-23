//! The timeline's tab (docs/scenes.md §4): the sequence's blocks across its foot, under a ruler
//! that zooms, with what their macros do and the music they're laid over; above them the scenes
//! to drag in, the output, and what the block picked (or the music) is set to.

use crate::*;
use crate::{
    music::{self, State},
    performance::{head, head_h},
    theme::Theme,
    widgets,
};
use egui::{Key, Modifiers, Pos2, Rect, Response, RichText, Sense, Stroke, Ui, epaint::Mesh, pos2, vec2};
use serde_json::{Value, json};
use std::sync::Arc;
use velo_audio::parts::{Kind, Part};
use velo_core::{Layer, MACROS, REPEATS, Repeat, STEP_BARS, STEPS, Scene, Sequence, Step, TIMELINES};

/// Beats in a bar.
const BAR: f64 = 4.0;
/// The tracks' names, down the left.
const NAMES_W: f32 = 124.0;
const RULER_H: f32 = 24.0;
/// The repeated run's lane, under the ruler.
const LOOP_H: f32 = 16.0;
/// The scroll bar's own strip.
const SCROLL_H: f32 = 10.0;
/// Before bar 1, so the playhead shows whole there.
const INSET: f32 = 8.0;
/// A clip's title.
const TITLE_H: f32 = 18.0;
/// How near a clip's end takes it.
const EDGE: f32 = 5.0;
/// The tracks' panel at least, and what's left above it.
const SHORT: f32 = 190.0 + TABS_H;
/// The timelines' tabs over the tracks.
pub const TABS_H: f32 = 36.0;
const ABOVE: f32 = 180.0;
/// Points a beat is wide at most.
const CLOSEST: f32 = 160.0;

/// How the timeline is looked at.
#[derive(Default)]
pub struct View {
    /// Points a beat is wide; none, the whole of it fits.
    px: Option<f32>,
    scroll: f32,
    /// The block picked.
    pub picked: Option<usize>,
    /// What a timeline's tab asked for, done once this frame's edits are in.
    ask: Option<(&'static str, Value)>,
    /// The playhead was in sight last frame: it's followed out of it.
    followed: bool,
    /// The lanes' width last frame.
    width: f32,
}

/// What this frame's edits come to: a number or an edge being dragged is one undo step, closed
/// when it's let go.
#[derive(Default)]
pub struct Edit {
    pub dragged: bool,
    pub done: bool,
}

impl Edit {
    pub fn hear(&mut self, r: &Response) {
        self.dragged |= r.dragged() || r.changed();
        self.done |= r.drag_stopped() || r.lost_focus();
    }
}

/// A length in bars, said.
fn bars_text(bars: u32) -> String {
    if bars == 1 { tr!("1 bar").to_string() } else { tr!("{} bars", bars) }
}

/// A macro as it's called: its name, or its number.
fn macro_name(scene: &Scene, m: usize) -> String {
    let name = &scene.macros[m].name;
    if name.is_empty() { tr!("Macro {}", m + 1) } else { name.clone() }
}

/// A zone's title over the line under it: what it is, and which one.
fn zone_head(ui: &mut Ui, t: &Theme, icon: &str, title: &str, which: Option<(&str, egui::Color32)>) {
    let foot = ui.max_rect().top() + head_h(t);
    head(ui, t, |ui| {
        kit::heading(ui, t, icon, title);
        if let Some((which, color)) = which {
            ui.add(egui::Label::new(RichText::new(which).size(t.text_md + 2.0).color(color).strong()).truncate());
        }
    });
    ui.painter().hline(ui.max_rect().x_range(), foot - 0.5, Stroke::new(1.0, t.line));
}

fn part_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Intro => tr!("Intro"),
        Kind::Build => tr!("Build"),
        Kind::Drop => tr!("Drop"),
        Kind::Groove => tr!("Groove"),
        Kind::Break => tr!("Break"),
        Kind::Outro => tr!("Outro"),
    }
}

/// The scenes a timeline can lay out by itself: those the autopilot would take in turn.
fn turns(scenes: &[Arc<Scene>]) -> Vec<String> {
    scenes.iter().filter(|s| s.layer == Layer::Scene && !s.manual && !s.silence).map(|s| s.id.clone()).collect()
}

/// `scenes` on a track's parts: each kind of part begins with a scene of its own, so the drops
/// look like the drop, and a long one goes on to the others every 16 bars. Never the same twice
/// in a row, while there are others.
fn laid_out(parts: &[Part], scenes: &[String]) -> Vec<Step> {
    const TURN: usize = 16;
    let mut kinds: Vec<Kind> = Vec::new();
    let mut steps: Vec<Step> = Vec::new();
    for part in parts {
        let own = kinds.iter().position(|k| *k == part.kind).unwrap_or_else(|| {
            kinds.push(part.kind);
            kinds.len() - 1
        });
        // (what is left of a part under half a turn stays with the block before it)
        let blocks = ((part.bars + TURN / 2) / TURN).max(1);
        for b in 0..blocks {
            let bars = if b + 1 == blocks { part.bars - b * TURN } else { TURN };
            let mut at = (own + b) % scenes.len();
            if steps.last().is_some_and(|s| s.scene == scenes[at]) {
                at = (at + 1) % scenes.len();
            }
            let room = steps.len() < STEPS;
            match steps.last_mut().filter(|s| s.scene == scenes[at] && s.bars + bars as u32 <= STEP_BARS) {
                Some(last) => last.bars += bars as u32,
                None if room => steps.push(Step { scene: scenes[at].clone(), bars: bars as u32, ..Step::default() }),
                None => return steps,
            }
        }
    }
    steps
}

/// What Chat is asked for a show on a track: its parts, and what to do with them.
fn show_request(audio: &velo_core::Soundtrack, parts: &[Part]) -> String {
    let name = std::path::Path::new(&audio.path).file_stem().unwrap_or_default().to_string_lossy();
    let mut text = tr!("Make a show on “{}”, {} BPM, the music under the open timeline. Its parts:", name, audio.bpm);
    for p in parts {
        text.push_str(&format!("\n- {}", tr!("bars {}–{}: {}", p.bar + 1, p.bar + p.bars, part_name(p.kind))));
    }
    text.push_str("\n\n");
    text.push_str(tr!("Use my scenes, and make new ones where a part needs its own. Then lay them on the timeline with sequence.set, a block a part or more, keeping its music, with macros that glide over the builds. The mood: "));
    text
}

/// A timeline as it's called: its name, or its place in the show.
fn timeline_name(q: &Sequence, place: usize) -> String {
    if q.name.is_empty() { tr!("Timeline {}", place + 1) } else { q.name.clone() }
}

/// Where a click at `beat` puts the playhead: on the bar, over music on the beat.
fn bar_near(beat: f64, end: f64, q: &Sequence) -> f64 {
    let step = if q.audio.is_some() { 1.0 } else { BAR };
    ((beat / step).round() * step).min(end)
}

/// Seconds as minutes and seconds.
fn clock_text(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The bars between two numbers on the ruler, and between two lines under it (a quarter: every
/// beat), when a bar is `px` wide.
fn grid(px: f32) -> (f64, f64) {
    let step = |least: f32| [0.25, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0, 256.0].into_iter().find(|&n| n as f32 * px >= least).unwrap_or(512.0);
    (step(64.0), step(9.0))
}

impl App {
    /// How tall the tracks' panel is, in a tab `room` tall.
    fn timeline_h(&self, room: f32) -> f32 {
        let tall = self.settings.timeline_h;
        (if tall > 0.0 { tall } else { room * 0.46 }).clamp(SHORT, (room - ABOVE).max(SHORT)).round()
    }

    /// Beats a minute: the music's under it, else the clock's.
    pub fn timeline_bpm(&self) -> f64 {
        match &self.session.project.sequence.audio {
            Some(a) => a.bpm.into(),
            None => self.live.as_ref().map_or(120.0, |l| f64::from(l.clock()[0])).max(1.0),
        }
    }

    /// The tab: the scenes, the output and what's picked, over the tracks.
    pub(super) fn timeline_ui(&mut self, ui: &mut Ui, t: &Theme) {
        let was = self.session.project.sequence.clone();
        self.timeline.picked = self.timeline.picked.filter(|&i| i < was.steps.len());
        let (mut q, picked) = (was.clone(), self.timeline.picked);
        let mut edit = Edit::default();
        let fill = egui::Frame::new().fill(t.bg_panel);
        let (wide, tall) = (ui.available_width(), self.timeline_h(ui.available_height()));
        egui::Panel::bottom("timeline").frame(fill).exact_size(tall).show(ui, |ui| kit::docked(ui, |ui| self.timeline_panel(ui, t, &was, &mut q, &mut edit)));
        // (a narrow window has the + of the scenes' track)
        if wide > 860.0 {
            egui::Panel::left("timeline scenes").frame(fill).exact_size((wide * 0.18).clamp(190.0, 270.0).round()).show(ui, |ui| kit::docked(ui, |ui| self.timeline_scenes(ui, t)));
        }
        egui::Panel::right("timeline inspector").frame(fill).exact_size(300.0).show(ui, |ui| kit::docked(ui, |ui| self.timeline_inspector(ui, t, &mut q, &mut edit)));
        egui::CentralPanel::default().frame(fill).show(ui, |ui| {
            kit::region(ui);
            let out = self.live.as_ref().and_then(|l| l.live_scene()).and_then(|id| self.session.project.scene(id)).map(|s| s.name.clone());
            zone_head(ui, t, icons::BROADCAST, tr!("On air"), out.as_deref().map(|name| (name, t.accent)));
            let tall = ui.available_height();
            self.live_air(ui, t, Some(tall));
        });
        if q != was {
            match edit.dragged {
                true => self.run_merge("sequence.set", json!(q), "sequence"),
                false => self.run("sequence.set", json!(q)),
            }
        }
        // (another block picked: what was typed for the last one is an edit of its own)
        if edit.done || self.timeline.picked != picked {
            self.session.close_merge();
        }
        if let Some((op, props)) = self.timeline.ask.take() {
            self.run(op, props);
        }
    }

    /// The show's timelines, a tab each: a click opens one, a right-click has the rest.
    fn timeline_tabs(&mut self, ui: &mut Ui, t: &Theme) {
        let all: Vec<String> = self.session.project.all_timelines().enumerate().map(|(i, q)| timeline_name(q, i)).collect();
        let open = self.session.project.timeline;
        let playing = self.settings.autopilot.on && self.sequence_leads();
        let busy = self.export.is_some() || self.sequence.take.is_some();
        kit::strip(ui, t, TABS_H, t.bg_panel, |ui| {
            ui.painter().hline(ui.clip_rect().x_range(), ui.max_rect().bottom() - 0.5, Stroke::new(1.0, t.line));
            // (a row of its own height: a scroll area doesn't center in its strip)
            let row = Rect::from_center_size(ui.max_rect().center(), vec2(ui.max_rect().width(), t.control_h));
            let mut row = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::top_down(egui::Align::Min)));
            row.add_enabled_ui(!busy, |ui| {
                kit::hscroll(ui, "timeline tabs", |ui| {
                    for (i, name) in all.iter().enumerate() {
                        let r = kit::button(ui, t, (playing && i == open).then_some(icons::PLAY), name, i == open).on_hover_text(tr!("Click to open it · right-click to rename, copy, move or delete it"));
                        if r.clicked() && i != open {
                            self.timeline.ask = Some(("sequence.open", json!({ "timeline": i })));
                        }
                        kit::context_menu(t, &r).show(|ui| {
                            let line = |icon, label| egui::Button::new(format!("{icon}  {label}"));
                            if ui.add(line(icons::PENCIL_SIMPLE, tr!("Rename…"))).clicked() {
                                self.rename = Some(crate::shell::Renaming::timeline(i, name));
                            }
                            if ui.add_enabled(i == open && all.len() < TIMELINES, line(icons::COPY, tr!("Double"))).clicked() {
                                self.timeline.ask = Some(("sequence.add", json!({ "copy": true, "name": tr!("{} copy", name) })));
                            }
                            for (icon, label, to, on) in [(icons::CARET_LEFT, tr!("Move left"), i.wrapping_sub(1), i > 0), (icons::CARET_RIGHT, tr!("Move right"), i + 1, i + 1 < all.len())] {
                                if ui.add_enabled(on, line(icon, label)).clicked() {
                                    self.timeline.ask = Some(("sequence.move", json!({ "timeline": i, "to": to })));
                                }
                            }
                            ui.separator();
                            if ui.add(line(icons::TRASH, tr!("Delete"))).clicked() {
                                self.timeline.ask = Some(("sequence.remove", json!({ "timeline": i })));
                            }
                        });
                    }
                    if ui.add_enabled_ui(all.len() < TIMELINES, |ui| kit::icon_button(ui, t, icons::PLUS, tr!("Another timeline: the next song, another act"), false)).inner.clicked() {
                        self.timeline.ask = Some(("sequence.add", json!({})));
                    }
                });
            });
        });
    }

    /// What happens after the last block.
    fn end_key(&mut self, ui: &mut Ui, t: &Theme, q: &mut Arc<Sequence>) {
        let ways = [(icons::REPEAT, tr!("Start over at the end"), (true, false)), (icons::ARROW_RIGHT, tr!("Go on to the next timeline"), (false, true)), (icons::X, tr!("Stop at the end"), (false, false))];
        let now = ways.iter().position(|w| w.2 == (q.again, !q.again && q.goes_on)).unwrap_or(0);
        let r = kit::icon_button(ui, t, if now == 2 { icons::REPEAT } else { ways[now].0 }, ways[now].1, now < 2);
        kit::menu(t, &r).show(|ui| {
            for (i, way) in ways.iter().enumerate() {
                if kit::menu_tick(ui, t, i == now, way.1).clicked() {
                    let q = Arc::make_mut(q);
                    (q.again, q.goes_on) = way.2;
                }
            }
        });
    }

    /// The scenes to drag onto the tracks.
    fn timeline_scenes(&mut self, ui: &mut Ui, t: &Theme) {
        kit::region(ui);
        zone_head(ui, t, icons::STACK, tr!("SCENES"), None);
        let scenes: Vec<_> = self.session.project.scenes.iter().enumerate().filter(|(_, s)| s.layer == Layer::Scene).map(|(i, s)| (i, s.clone())).collect();
        kit::scroll(ui, t, "timeline scenes", true, t.bg_panel, |ui| {
            ui.spacing_mut().item_spacing.y = t.gap * 2.0;
            if scenes.is_empty() {
                kit::hint(ui, t, tr!("Create a scene in Studio to start."));
            }
            for (i, s) in &scenes {
                self.launch_pad(ui, t, *i, s);
            }
        });
    }

    /// What the block picked is set to; with none, the music.
    fn timeline_inspector(&mut self, ui: &mut Ui, t: &Theme, q: &mut Arc<Sequence>, edit: &mut Edit) {
        kit::region(ui);
        let busy = self.export.is_some() || self.sequence.take.is_some();
        let picked = self.timeline.picked.and_then(|i| Some((i, q.steps.get(i)?.scene.clone())));
        let scene = picked.as_ref().and_then(|(_, id)| self.session.project.scenes.iter().find(|s| s.id == *id).cloned());
        match picked {
            Some(_) => zone_head(ui, t, icons::STACK, tr!("Block"), Some((scene.as_ref().map_or("—", |s| s.name.as_str()), t.fg_text))),
            None => zone_head(ui, t, icons::MUSIC_NOTES, tr!("MUSIC"), None),
        }
        // each block's own numbers, whatever was picked before it
        ui.push_id(picked.as_ref().map(|p| p.0), |ui| {
            kit::scroll(ui, t, "timeline inspector", true, t.bg_panel, |ui| {
                ui.spacing_mut().item_spacing = vec2(t.gap * 2.0, t.gap * 2.0);
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.add_enabled_ui(!busy, |ui| match picked {
                    Some((i, _)) => self.block_settings(ui, t, i, scene.as_deref(), q, edit),
                    None => self.music_settings(ui, t, q, edit),
                });
            });
        });
    }

    /// The tracks: their keys in a row, the ruler and the lanes.
    fn timeline_panel(&mut self, ui: &mut Ui, t: &Theme, was: &Sequence, q: &mut Arc<Sequence>, edit: &mut Edit) {
        let full = ui.max_rect();
        kit::region(ui);
        self.timeline_tabs(ui, t);
        kit::bar(ui, t, |ui| self.timeline_keys(ui, t, q));
        self.timeline_tracks(ui, t, full.with_min_y(full.top() + TABS_H + t.bar_h), was, q, edit);
        // its top edge pulls it taller
        let grip = ui.interact(Rect::from_min_size(full.min, vec2(full.width(), 5.0)), ui.scope_id().with("grip"), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeVertical);
        if let Some(p) = grip.interact_pointer_pos().filter(|_| grip.dragged()) {
            self.settings.timeline_h = full.bottom() - p.y;
        }
        if grip.double_clicked() {
            self.settings.timeline_h = 0.0;
        }
        if grip.hovered() || grip.dragged() {
            ui.painter().hline(full.x_range(), full.top() + 1.0, Stroke::new(2.0, t.accent));
        }
    }

    /// Live's part of it: play it, and write down what's played.
    pub(super) fn timeline_mini(&mut self, ui: &mut Ui, t: &Theme) {
        let (playing, taking) = (self.settings.autopilot.on && self.sequence_leads(), self.sequence.take.is_some());
        let q = self.session.project.sequence.clone();
        ui.add_enabled_ui(self.live.is_some() && self.export.is_none(), |ui| {
            self.take_key(ui, t);
            if !q.steps.is_empty() {
                self.play_key(ui, t, playing, !taking);
            }
        });
        let (text, color) = self.timeline_status(t, &q, playing);
        let (text, color) = if text.is_empty() { (tr!("Timeline").to_string(), t.fg_muted) } else { (text, color) };
        ui.add(egui::Label::new(RichText::new(text).font(t.small()).color(color)).truncate());
    }

    fn play_key(&mut self, ui: &mut Ui, t: &Theme, playing: bool, on: bool) {
        let tip = self.tip(if playing { tr!("Pause the timeline") } else { tr!("Play the timeline") }, if self.workspace == Workspace::Timeline { "stage.launch" } else { "stage.sequence" });
        if ui.add_enabled_ui(on, |ui| kit::icon_button(ui, t, if playing { icons::PAUSE } else { icons::PLAY }, &tip, playing)).inner.clicked() {
            self.command("stage.sequence");
        }
    }

    fn take_key(&mut self, ui: &mut Ui, t: &Theme) {
        let tip = if self.sequence.take.is_some() { tr!("Stop, and add what you played to the timeline") } else { tr!("Record: launch scenes and turn macros, and they become blocks") };
        let since = self.sequence.take.as_ref().map(|s| (s.bars() as f64 * BAR * 60.0 / self.timeline_bpm()) as u64);
        if kit::record_button(ui, t, since, tip).clicked() {
            self.toggle_take();
        }
    }

    /// The row of keys: the playhead's on the left with where it is, the view's and the export on
    /// the right.
    fn timeline_keys(&mut self, ui: &mut Ui, t: &Theme, q: &mut Arc<Sequence>) {
        let wide = ui.available_width() > 1000.0;
        let playing = self.settings.autopilot.on && self.sequence_leads();
        let (empty, exporting, taking) = (q.steps.is_empty(), self.export.is_some(), self.sequence.take.is_some());
        ui.add_enabled_ui(!empty && self.live.is_some() && !exporting && !taking, |ui| {
            if kit::icon_button(ui, t, icons::SKIP_BACK, tr!("Back to the start"), false).clicked() {
                self.sequence.seek(0.0);
            }
            self.play_key(ui, t, playing, true);
            if kit::icon_button(ui, t, icons::SKIP_FORWARD, tr!("Next block, on the next bar"), false).clicked() {
                self.skip_block(None);
            }
            let tip = self.tip(tr!("Hold: stay on this block until you let go"), "stage.hold");
            if kit::icon_button(ui, t, icons::PUSH_PIN, &tip, self.sequence.hold).clicked() {
                self.command("stage.hold");
            }
        });
        self.end_key(ui, t, q);
        ui.add_enabled_ui(self.live.is_some() && !exporting, |ui| self.take_key(ui, t));
        let bpm = self.timeline_bpm();
        let seconds = |bars: f64| bars * BAR * 60.0 / bpm;
        kit::vsep(ui, t);
        // where the playhead is, in bars and beats and in time, of how much there is
        let beat = self.sequence.head + 1e-6;
        let at = format!("{:03}.{}", (beat / BAR) as u32 + 1, (beat % BAR) as u32 + 1);
        ui.spacing_mut().item_spacing.x = t.pad;
        ui.label(RichText::new(at).font(Theme::mono(t.text_lg)).color(if playing || taking { t.accent } else { t.fg_text }));
        ui.label(RichText::new(format!("{} / {}", clock_text(seconds(beat / BAR)), clock_text(seconds(q.bar_of(q.steps.len()).into())))).font(Theme::mono(t.text_sm)).color(t.fg_muted));
        kit::right(ui, |ui| {
            ui.spacing_mut().item_spacing.x = t.gap;
            if exporting {
                self.export_running(ui, t);
            } else {
                self.export_key(ui, t, q);
            }
            kit::vsep(ui, t);
            if kit::icon_button(ui, t, icons::ARROWS_HORIZONTAL, tr!("Fit the whole timeline"), self.timeline.px.is_none()).clicked() {
                (self.timeline.px, self.timeline.scroll) = (None, 0.0);
            }
            if kit::icon_button(ui, t, icons::MAGNIFYING_GLASS_PLUS, tr!("Zoom in (pinch, or Ctrl and scroll)"), false).clicked() {
                self.zoom_timeline(1.5, None);
            }
            if kit::icon_button(ui, t, icons::MAGNIFYING_GLASS_MINUS, tr!("Zoom out (pinch, or Ctrl and scroll)"), false).clicked() {
                self.zoom_timeline(1.0 / 1.5, None);
            }
            kit::vsep(ui, t);
            self.block_keys(ui, t, q, exporting || taking);
            // what it's doing, in what's left of the row
            if wide {
                let (text, color) = self.timeline_status(t, q, playing);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(RichText::new(text).font(t.small()).color(color)).truncate()));
            }
        });
    }

    /// What's done to a block: cut under the playhead, doubled, taken out; with the keys too.
    fn block_keys(&mut self, ui: &mut Ui, t: &Theme, q: &mut Arc<Sequence>, busy: bool) {
        let picked = self.timeline.picked.filter(|_| !busy);
        // (not from behind a dialog, nor under a drag of the block they'd take away)
        let taken = ui.ctx().egui_wants_keyboard_input() || self.modal() || self.show_settings || ui.input(|i| i.pointer.any_down());
        // the playhead by keys
        if !busy && !taken && self.live.is_some() {
            let (home, left, right) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Home), i.count_and_consume_key(Modifiers::NONE, Key::ArrowLeft), i.count_and_consume_key(Modifiers::NONE, Key::ArrowRight)));
            if home || left != right {
                let bar = (self.sequence.head / BAR).round() + right as f64 - left as f64;
                self.sequence.seek(if home { 0.0 } else { bar.clamp(0.0, f64::from(q.bar_of(q.steps.len()))) * BAR });
            }
        }
        let pressed = |m, key| picked.is_some() && !taken && ui.input_mut(|i| i.consume_key(m, key));
        let remove = pressed(Modifiers::NONE, Key::Delete) || pressed(Modifiers::NONE, Key::Backspace);
        let double = pressed(Modifiers::COMMAND, Key::D);
        ui.add_enabled_ui(picked.is_some(), |ui| {
            if (kit::icon_button(ui, t, icons::TRASH, tr!("Remove the block picked"), false).clicked() || remove)
                && let Some(i) = picked
            {
                self.remove_block(q, i);
            }
            let room = q.steps.len() < STEPS;
            if (ui.add_enabled_ui(room, |ui| kit::icon_button(ui, t, icons::COPY, tr!("Double the block picked"), false)).inner.clicked() || double && room)
                && let Some(i) = picked.filter(|&i| i < q.steps.len())
            {
                self.double_block(q, i);
            }
        });
        let bar = (self.sequence.head / BAR).round();
        let cut = q.block_at(bar).filter(|(_, from)| bar > f64::from(*from));
        if ui.add_enabled_ui(cut.is_some() && !busy, |ui| kit::icon_button(ui, t, icons::SCISSORS, tr!("Cut the block under the playhead"), false)).inner.clicked()
            && let Some((i, from)) = cut
        {
            Arc::make_mut(q).split(i, bar as u32 - from);
        }
    }

    fn double_block(&mut self, q: &mut Arc<Sequence>, i: usize) {
        let block = q.steps[i].clone();
        Arc::make_mut(q).insert(i + 1, block);
        self.timeline.picked = Some(i + 1);
    }

    fn play_from(&mut self, q: &Sequence, i: usize) {
        self.sequence.seek(f64::from(q.bar_of(i)) * BAR);
        (self.settings.autopilot.on, self.settings.autopilot.sequence) = (true, true);
    }

    fn remove_block(&mut self, q: &mut Arc<Sequence>, i: usize) {
        Arc::make_mut(q).remove(i);
        self.timeline.picked = None;
    }

    fn timeline_status(&self, t: &Theme, q: &Sequence, playing: bool) -> (String, egui::Color32) {
        if self.sequence.take.is_some() {
            return (tr!("Recording: launch scenes and turn macros").to_string(), t.error);
        }
        if let Some(music::Music { state: State::Reading(_), .. }) = &self.music {
            return (tr!("Reading the music…").to_string(), t.warn);
        }
        let Some(at) = self.sequence.at.as_ref().filter(|a| playing && a.step < q.steps.len()) else { return (String::new(), t.fg_muted) };
        let step = &q.steps[at.step];
        let name = self.session.project.scene(&step.scene).map_or("", |s| s.name.as_str());
        let bar = (self.sequence.head / BAR) as u32 + 1 - q.bar_of(at.step).min((self.sequence.head / BAR) as u32);
        match (self.sequence.hold, step.until_drop && q.audio.is_none()) {
            (true, _) => (tr!("{} · held", name), t.warn),
            (_, true) => (tr!("{} · waiting for the drop", name), t.accent),
            _ => (tr!("{} · bar {} of {}", name, bar.min(step.bars), step.bars), t.accent),
        }
    }

    /// Zooms by `k` around `pivot` (points from the lanes' left): the playhead when it's in
    /// sight, else the middle.
    fn zoom_timeline(&mut self, k: f32, pivot: Option<f32>) {
        let (fit, width) = (self.timeline_fit(), self.timeline.width);
        let px = self.timeline.px.unwrap_or(fit);
        let head = INSET + self.sequence.head as f32 * px - self.timeline.scroll;
        let pivot = pivot.unwrap_or(if (0.0..=width).contains(&head) { head } else { width / 2.0 });
        let beat = (self.timeline.scroll + pivot - INSET) / px;
        let new = (px * k).min(CLOSEST);
        if new <= fit {
            (self.timeline.px, self.timeline.scroll) = (None, 0.0);
        } else {
            (self.timeline.px, self.timeline.scroll) = (Some(new), (beat * new + INSET - pivot).max(0.0));
        }
    }

    /// The timeline's length in beats: its blocks, what's being recorded, its music.
    fn timeline_beats(&self) -> f64 {
        let q = &self.session.project.sequence;
        let music = q.audio.as_ref().zip(self.song()).map_or(0.0, |(a, s)| a.beat(s.track.seconds()));
        f64::from(q.bar_of(q.steps.len()).max(8)).mul_add(BAR, 0.0).max(music).max(if self.sequence.take.is_some() { self.sequence.head + BAR } else { 0.0 })
    }

    /// How wide a beat is with all of it in sight.
    fn timeline_fit(&self) -> f32 {
        ((self.timeline.width - INSET - 24.0).max(100.0) / self.timeline_beats() as f32).min(CLOSEST)
    }

    /// Under the keys: the tracks' names down the left, the ruler and the lanes beside them.
    fn timeline_tracks(&mut self, ui: &mut Ui, t: &Theme, body: Rect, was: &Sequence, q: &mut Arc<Sequence>, edit: &mut Edit) {
        let line = Stroke::new(1.0, t.line);
        let split = body.left() + NAMES_W;
        let lanes = Rect::from_min_max(pos2(split + 1.0, body.top()), body.max);
        self.timeline.width = lanes.width();
        // the lanes' heights: what's left under the ruler and the run's lane, shared out
        let top = body.top() + RULER_H + LOOP_H;
        let room = body.bottom() - SCROLL_H - top;
        let music = if was.audio.is_some() || self.music.is_some() { (room * 0.3).max(40.0) } else { 30.0 };
        let macros = ((room - music) * 0.36).max(34.0);
        let edges = [top, body.bottom() - SCROLL_H - music - macros, body.bottom() - SCROLL_H - music, body.bottom() - SCROLL_H].map(f32::round);
        ui.painter().rect_filled(Rect::from_min_max(pos2(split, top), body.max), 0, t.bg_base);

        let names = [(icons::STACK, tr!("SCENES")), (icons::SLIDERS_HORIZONTAL, tr!("MACROS")), (icons::MUSIC_NOTES, tr!("MUSIC"))];
        for (k, (icon, name)) in names.into_iter().enumerate() {
            let cell = Rect::from_min_max(pos2(body.left(), edges[k]), pos2(split, edges[k + 1]));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(cell.shrink2(vec2(t.pad, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
            child.set_clip_rect(cell.intersect(ui.clip_rect()));
            child.spacing_mut().item_spacing.x = t.gap;
            let (spot, _) = child.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            kit::icon_at(child.painter(), spot.center(), icon, 14.0, t.fg_muted);
            kit::caps(&mut child, t, name);
            kit::right(&mut child, |ui| match k {
                0 => self.add_block(ui, t, q),
                2 => self.music_key(ui, t, q),
                _ => {}
            });
        }

        let run = Rect::from_min_max(pos2(body.left() + t.pad, body.top() + RULER_H), pos2(split, top));
        kit::icon_at(ui.painter(), pos2(run.left() + 7.0, run.center().y), icons::REPEAT, 11.0, t.fg_muted);
        ui.painter().text(pos2(run.left() + 14.0 + t.gap, run.center().y), egui::Align2::LEFT_CENTER, tr!("Loop"), egui::FontId::proportional(t.text_sm - 1.0), t.fg_muted);

        // pinched, or scrolled with Ctrl: zoomed around the pointer
        if let Some(p) = ui.ctx().pointer_latest_pos().filter(|p| lanes.contains(*p) && ui.rect_contains_pointer(lanes)) {
            let k = ui.input(|i| i.zoom_delta());
            if k != 1.0 {
                self.zoom_timeline(k, Some(p.x - lanes.left()));
            }
        }
        let px = self.timeline.px.unwrap_or_else(|| self.timeline_fit());
        let head = INSET + self.sequence.head as f32 * px;
        // playing, the view turns the page when the playhead leaves it
        let moving = self.sequence.rolling || self.sequence.take.is_some();
        let sight = |scroll: f32| (scroll..=scroll + lanes.width()).contains(&head);
        if moving && self.timeline.followed && !sight(self.timeline.scroll) {
            self.timeline.scroll = (head - lanes.width() * 0.08).max(0.0);
        }
        let after = if self.timeline.px.is_some() { lanes.width() * 0.3 } else { 0.0 };
        let long = (INSET + self.timeline_beats() as f32 * px + after).max(lanes.width());
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(lanes));
        child.set_clip_rect(lanes.intersect(ui.clip_rect()));
        let style = child.style_mut();
        style.always_scroll_the_only_direction = true;
        style.spacing.scroll =
            egui::style::ScrollStyle { floating: true, floating_width: SCROLL_H - 4.0, floating_allocated_width: 0.0, fade: egui::style::ScrollFadeStyle { strength: 0.0, ..style.spacing.scroll.fade }, ..style.spacing.scroll };
        let area = egui::ScrollArea::horizontal()
            .id_salt("timeline")
            .auto_shrink(false)
            .scroll_source(egui::scroll_area::ScrollSource { drag: egui::scroll_area::DragScroll::Never, ..Default::default() })
            .horizontal_scroll_offset(self.timeline.scroll);
        let out = area.show(&mut child, |ui| {
            let (all, _) = ui.allocate_exact_size(vec2(long, lanes.height()), Sense::hover());
            self.timeline_lanes(ui, t, all, px, edges, was, q, edit);
        });
        self.timeline.scroll = out.state.clamped_offset().x;
        self.timeline.followed = sight(self.timeline.scroll);

        // the lines, edge to edge
        for y in [body.top() + RULER_H, edges[0], edges[1], edges[2], edges[3]] {
            ui.painter().hline(if y == body.top() + RULER_H { split..=body.right() } else { body.x_range().min..=body.x_range().max }, y.round() - 0.5, line);
        }
        ui.painter().vline(split + 0.5, body.y_range(), line);
    }

    /// The + of the scenes' track: any scene, at the end.
    fn add_block(&mut self, ui: &mut Ui, t: &Theme, q: &mut Arc<Sequence>) {
        let scenes: Vec<_> = self.session.project.scenes.iter().filter(|s| s.layer == Layer::Scene).cloned().collect();
        let add = ui.add_enabled_ui(!scenes.is_empty() && q.steps.len() < STEPS, |ui| kit::icon_button(ui, t, icons::PLUS, tr!("Add a scene at the end"), false)).inner;
        if let Some(i) = kit::choice_menu(ui, t, &add, None, || scenes.iter().map(|s| s.name.as_str())) {
            Arc::make_mut(q).steps.push(Step { scene: scenes[i].id.clone(), bars: 8, ..Step::default() });
        }
    }

    /// The ruler and the lanes, `all` of them `px` points a beat; `edges` are where the tracks
    /// begin and end.
    #[allow(clippy::too_many_arguments)]
    fn timeline_lanes(&mut self, ui: &mut Ui, t: &Theme, all: Rect, px: f32, edges: [f32; 4], was: &Sequence, q: &mut Arc<Sequence>, edit: &mut Edit) {
        let x = |beat: f64| all.left() + INSET + (beat * f64::from(px)) as f32;
        let beat_at = |x: f32| f64::from((x - all.left() - INSET) / px).max(0.0);
        let seen = ui.clip_rect();
        let lane = |k: usize| Rect::from_x_y_ranges(all.x_range(), edges[k]..=edges[k + 1]);
        let ruler = Rect::from_x_y_ranges(all.x_range(), all.top()..=all.top() + RULER_H);
        let run = Rect::from_x_y_ranges(all.x_range(), ruler.bottom()..=edges[0]);
        let painter = ui.painter().clone();
        let bar_px = px * BAR as f32;
        let busy = self.export.is_some() || self.sequence.take.is_some();
        let starts: Vec<f64> = (0..=was.steps.len()).map(|i| f64::from(was.bar_of(i)) * BAR).collect();
        let end = *starts.last().unwrap_or(&0.0);

        // the ruler: numbers and times, a line down through the lanes at every bar there's room for
        let (numbers, lines) = grid(bar_px);
        let first = (beat_at(seen.left()) / BAR / lines).floor().max(0.0) as u64;
        for n in first.. {
            let bar = n as f64 * lines;
            let at = x(bar * BAR).round() + 0.5;
            if at > seen.right() {
                break;
            }
            let strong = bar % numbers == 0.0;
            painter.vline(at, edges[0]..=edges[3], Stroke::new(1.0, t.line.gamma_multiply(if strong { 0.9 } else { 0.4 })));
            painter.vline(at, ruler.bottom() - if strong { RULER_H } else { 5.0 }..=ruler.bottom(), Stroke::new(1.0, t.line));
            if strong {
                let name = if bar.fract() == 0.0 { format!("{}", bar as u32 + 1) } else { format!("{}.{}", bar as u32 + 1, (bar.fract() * BAR) as u32 + 1) };
                let name = painter.layout_no_wrap(name, Theme::mono(t.text_sm), t.fg_text);
                let r = Rect::from_min_size(pos2(at + 8.0, ruler.center().y - name.size().y / 2.0), name.size());
                if r.right() > seen.right() {
                    continue;
                }
                painter.galley(r.min, name, t.fg_text);
                if numbers as f32 * bar_px > 92.0 && bar.fract() == 0.0 {
                    let time = painter.layout_no_wrap(clock_text(bar * BAR * 60.0 / self.timeline_bpm()), Theme::mono(t.text_xs), t.fg_muted);
                    let at = pos2(r.right() + 6.0, ruler.center().y - time.size().y / 2.0);
                    if at.x + time.size().x <= seen.right() {
                        painter.galley(at, time, t.fg_muted);
                    }
                }
            }
        }

        self.loop_lane(ui, t, run, &starts, x, beat_at, was, q, edit, busy);

        // the clips
        let clips: Vec<Rect> = starts.windows(2).map(|s| Rect::from_x_y_ranges(x(s[0])..=x(s[1]), lane(0).shrink2(vec2(0.0, 3.0)).y_range())).collect();
        // (a click beside them lets go of the one picked: the music's settings show)
        if ui.interact(lane(0), ui.scope_id().with("clips"), Sense::click()).clicked() {
            self.timeline.picked = None;
        }
        if was.steps.is_empty() {
            painter.text(pos2(seen.left() + 2.0 * INSET + 4.0, lane(0).center().y), egui::Align2::LEFT_CENTER, tr!("Drag scenes here, or press Rec and play"), t.small(), t.fg_muted);
        }
        let carried = egui::DragAndDrop::payload::<widgets::BlockDrag>(ui.ctx()).map(|d| d.0);
        for (i, (step, &rect)) in was.steps.iter().zip(&clips).enumerate() {
            if rect.right() < seen.left() || rect.left() > seen.right() {
                continue;
            }
            let scene = self.session.project.scenes.iter().find(|s| s.id == step.scene).cloned();
            let clip = Clip {
                name: scene.as_ref().map_or("—", |s| s.name.as_str()),
                bars: step.bars,
                drop: step.until_drop && was.audio.is_none(),
                shot: self.live.as_ref().and_then(|l| l.shot(&step.scene)),
                hue: widgets::hue_of(&step.scene),
                picked: self.timeline.picked == Some(i),
                on: self.sequence.rolling && self.sequence.at.as_ref().is_some_and(|a| a.step == i),
                fade: scene.as_ref().filter(|s| i > 0 && was.steps[i - 1].scene != s.id && s.launch.transition != velo_core::Transition::Cut).map_or(0.0, |s| s.launch.duration * px),
                carried: carried == Some(i),
            };
            let r = clip.show(ui, t, rect.shrink2(vec2(0.5, 0.0)), ui.scope_id().with(("clip", i)));
            if !busy {
                self.hint(&r, tr!("Click to see and set what it does · drag to move it, its right edge to stretch it"));
            }
            if r.drag_started() && !busy {
                egui::DragAndDrop::set_payload(ui.ctx(), widgets::BlockDrag(i));
            }
            if r.clicked() || r.secondary_clicked() {
                self.timeline.picked = Some(i);
            }
            if !busy {
                self.clip_menu(t, &r, i, q);
            }
            self.macro_lines(ui, t, Rect::from_x_y_ranges(rect.x_range(), lane(1).shrink2(vec2(0.0, 7.0)).y_range()), i, scene.as_deref(), was, q, edit, busy);
        }
        // an edge between two clips stretches the one before it
        for (i, &rect) in clips.iter().enumerate().filter(|_| !busy) {
            let reach = EDGE.min(rect.width() / 3.0);
            let r = ui.interact(Rect::from_x_y_ranges(rect.right() - reach..=rect.right() + reach, rect.y_range()), ui.scope_id().with(("edge", i)), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if r.dragged()
                && let Some(p) = r.interact_pointer_pos()
            {
                let bars = (((beat_at(p.x) - starts[i]) / BAR).round() as i64).clamp(1, STEP_BARS.into()) as u32;
                Arc::make_mut(q).steps[i].bars = bars;
                painter.text(pos2(rect.right() - 8.0, rect.bottom() - 6.0), egui::Align2::RIGHT_BOTTOM, bars_text(bars), Theme::mono(t.text_sm), t.accent);
            }
            if r.hovered() || r.dragged() {
                painter.vline(rect.right(), rect.y_range(), Stroke::new(3.0, t.accent));
            }
            edit.hear(&r);
        }
        if !busy {
            self.drop_on_clips(ui, t, lane(0), &clips, x(end), q);
        }

        self.wave_lane(ui, t, lane(2), px, x(end), beat_at, was, q, edit, busy);

        // what's being written down
        if self.sequence.take.is_some() {
            let taken = Rect::from_x_y_ranges(x(end)..=x(self.sequence.head).max(x(end)), edges[0] + 3.0..=edges[1] - 3.0);
            painter.rect_filled(taken, t.radius_sm, t.error.gamma_multiply(0.3));
            painter.rect_stroke(taken, t.radius_sm, Stroke::new(1.0, t.error), egui::StrokeKind::Inside);
        }

        // the playhead, over everything; the ruler takes it
        let color = if self.sequence.take.is_some() { t.error } else { t.accent };
        let at = x(self.sequence.head);
        painter.vline(at, ruler.top()..=edges[3], Stroke::new(1.5, color));
        let grip = vec![pos2(at - 6.0, ruler.top() + 2.0), pos2(at + 6.0, ruler.top() + 2.0), pos2(at + 6.0, ruler.top() + 9.0), pos2(at, ruler.top() + 15.0), pos2(at - 6.0, ruler.top() + 9.0)];
        painter.add(egui::Shape::convex_polygon(grip, color, Stroke::NONE));
        let r = ui.interact(ruler, ui.scope_id().with("ruler"), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, tr!("Playhead")));
        if let Some(p) = r.hover_pos().filter(|_| !busy && !r.dragged()) {
            painter.vline(x(bar_near(beat_at(p.x), end, was)), ruler.top()..=edges[3], Stroke::new(1.0, color.gamma_multiply(0.4)));
        }
        if !busy
            && (r.clicked() || r.dragged() || r.drag_stopped())
            && let Some(p) = r.interact_pointer_pos()
        {
            let to = bar_near(beat_at(p.x), end, was);
            if to != self.sequence.head || r.clicked() {
                // (dragged while it plays, it lands where it's let go)
                if self.sequence.rolling && !r.clicked() && !r.drag_stopped() {
                    painter.vline(x(to), ruler.top()..=edges[3], Stroke::new(1.0, color.gamma_multiply(0.5)));
                } else {
                    self.sequence.seek(to);
                }
            }
        }
    }

    /// A clip's right-click: what its settings and the keys above do, under the pointer.
    fn clip_menu(&mut self, t: &Theme, r: &Response, i: usize, q: &mut Arc<Sequence>) {
        kit::context_menu(t, r).show(|ui| {
            let line = |icon, label| egui::Button::new(format!("{icon}  {label}"));
            if ui.add(line(icons::PLAY, tr!("Play from here"))).clicked() {
                self.play_from(q, i);
            }
            if ui.add_enabled(q.steps.len() < STEPS, line(icons::COPY, tr!("Double"))).clicked() {
                self.double_block(q, i);
            }
            let looped = q.looped(i);
            if kit::menu_tick(ui, t, looped, tr!("In the loop")).clicked() {
                Arc::make_mut(q).set_looped(i, !looped);
            }
            ui.separator();
            if ui.add(line(icons::TRASH, tr!("Remove"))).clicked() {
                self.remove_block(q, i);
            }
        });
    }

    /// The repeated run: a bar over its blocks with how many times, its settings on a click; a
    /// drag along the lane draws it anew.
    #[allow(clippy::too_many_arguments)]
    fn loop_lane(&mut self, ui: &mut Ui, t: &Theme, run: Rect, starts: &[f64], x: impl Fn(f64) -> f32, beat_at: impl Fn(f32) -> f64, was: &Sequence, q: &mut Arc<Sequence>, edit: &mut Edit, busy: bool) {
        let r = ui.interact(run, ui.scope_id().with("run"), if busy { Sense::hover() } else { Sense::drag() });
        let block = |x: f32| was.block_at(beat_at(x) / BAR).map(|b| b.0).or(was.steps.len().checked_sub(1));
        if r.dragged()
            && let (Some(a), Some(b)) = (ui.input(|i| i.pointer.press_origin()).and_then(|p| block(p.x)), r.interact_pointer_pos().and_then(|p| block(p.x)))
        {
            Arc::make_mut(q).repeat = Some(Repeat { from: a.min(b), to: a.max(b), times: was.repeat.map_or(2, |r| r.times) });
        }
        edit.hear(&r);
        if !was.steps.is_empty() && !busy {
            self.hint(&r, tr!("Drag here to repeat the blocks under it"));
        }
        let Some(repeat) = was.repeat.filter(|r| r.to + 1 < starts.len()) else { return };
        let bar = Rect::from_x_y_ranges(x(starts[repeat.from])..=x(starts[repeat.to + 1]), run.shrink2(vec2(0.0, 2.0)).y_range());
        let painter = ui.painter();
        painter.rect_filled(bar, t.radius_sm, t.accent.gamma_multiply(if r.hovered() { 0.34 } else { 0.24 }));
        for x in [bar.left() + 1.0, bar.right() - 1.0] {
            painter.vline(x, bar.y_range(), Stroke::new(2.0, t.accent));
        }
        let on = self.sequence.at.as_ref().filter(|a| self.sequence.rolling && was.looped(a.step));
        let text = on.map_or_else(|| format!("× {}", repeat.times), |a| format!("{} / {}", a.pass, repeat.times));
        painter.text(bar.intersect(ui.clip_rect()).center(), egui::Align2::CENTER_CENTER, text, Theme::mono(t.text_xs), t.accent);
        let r = ui.interact(bar, ui.scope_id().with("run settings"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        egui::Popup::from_toggle_button_response(&r).frame(kit::popover_frame(ui.ctx(), t)).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(240.0).show(|ui| {
            ui.spacing_mut().item_spacing = vec2(t.gap * 2.0, t.gap * 2.0);
            kit::label(ui, t, tr!("These blocks play"));
            let mut times = repeat.times;
            let r = kit::scrub(ui, t, tr!("TIMES"), &mut times, 2..=REPEATS, ui.available_width());
            if r.changed() {
                Arc::make_mut(q).repeat = Some(Repeat { times, ..repeat });
            }
            edit.hear(&r);
            if kit::actions(ui, t, &[(kit::Variant::Secondary, Some(icons::TRASH), tr!("Take the loop off"))])[0].clicked() {
                Arc::make_mut(q).repeat = None;
                ui.close();
            }
        });
    }

    /// A pad or a clip dragged over the clips: a line where it lands, and there once it's let go.
    fn drop_on_clips(&mut self, ui: &Ui, t: &Theme, lane: Rect, clips: &[Rect], end: f32, q: &mut Arc<Sequence>) {
        let from = egui::DragAndDrop::payload::<widgets::BlockDrag>(ui.ctx()).map(|d| d.0).filter(|&i| i < q.steps.len());
        let scene = egui::DragAndDrop::payload::<widgets::SceneDrag>(ui.ctx()).map(|d| d.0.clone());
        if from.is_none() && scene.is_none() {
            return;
        }
        let Some(p) = ui.ctx().pointer_interact_pos().filter(|p| lane.intersect(ui.clip_rect()).contains(*p)) else { return };
        let slot = clips.iter().filter(|r| r.center().x < p.x).count();
        let at = clips.get(slot).map_or(end, |r| r.left());
        ui.painter().vline(at, lane.y_range(), Stroke::new(3.0, t.accent));
        if !ui.input(|i| i.pointer.any_released()) {
            return;
        }
        egui::DragAndDrop::clear_payload(ui.ctx());
        if let Some(from) = from {
            let to = if slot > from { slot - 1 } else { slot };
            let q = Arc::make_mut(q);
            let block = q.steps.remove(from);
            q.steps.insert(to, block);
            self.timeline.picked = Some(to);
        } else if let Some(scene) = scene.filter(|id| q.steps.len() < STEPS && self.session.project.scene(id).is_some_and(|s| s.layer == Layer::Scene)) {
            Arc::make_mut(q).insert(slot, Step { scene, bars: 8, ..Step::default() });
            self.timeline.picked = Some(slot);
        }
    }

    /// Where block `i` takes its scene's macros: a line each in its cap's colour, its end a handle.
    #[allow(clippy::too_many_arguments)]
    fn macro_lines(&mut self, ui: &mut Ui, t: &Theme, lane: Rect, i: usize, scene: Option<&Scene>, was: &Sequence, q: &mut Arc<Sequence>, edit: &mut Edit, busy: bool) {
        let step = &was.steps[i];
        let Some(scene) = scene else { return };
        let Some(to) = step.macros else {
            // nothing set: a double click starts from where the knobs are
            if !busy && scene.macros.iter().any(|m| !m.targets.is_empty()) {
                let r = ui.interact(lane, ui.scope_id().with(("macros", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr!("Set the macros")));
                self.hint(&r, tr!("Click to set where its macros go, from where the knobs are now"));
                let h = kit::hover(ui, t, &r);
                if h > 0.0 {
                    let room = lane.shrink2(vec2(2.0, 0.0));
                    ui.painter().rect_filled(room, t.radius_sm, t.fg_text.gamma_multiply(0.05 * h));
                    kit::icon_at(ui.painter(), room.intersect(ui.clip_rect()).center(), icons::PLUS, 14.0, t.fg_text.gamma_multiply(h));
                }
                if r.clicked() {
                    Arc::make_mut(q).steps[i].macros = Some(scene.macros.each_ref().map(|m| m.value));
                }
            }
            return;
        };
        let left = was.left_at(i);
        let from = left.filter(|_| step.glide).unwrap_or(to);
        let y = |v: f32| egui::lerp(lane.bottom()..=lane.top(), v);
        let painter = ui.painter().clone();
        // their names, where a run of blocks that set them begins and there's room
        let named = lane.width() > 90.0 && !(i > 0 && was.steps[i - 1].scene == step.scene && was.steps[i - 1].macros.is_some());
        let (mut names, mut handles): (Vec<f32>, Vec<Pos2>) = Default::default();
        for (m, _) in scene.macros.iter().enumerate().filter(|(_, m)| !m.targets.is_empty()) {
            let color = widgets::cap_color(t, m);
            painter.line_segment([pos2(lane.left(), y(from[m])), pos2(lane.right(), y(to[m]))], Stroke::new(1.5, color));
            // one that starts elsewhere than it was left, right after a block of the same scene
            if i > 0
                && was.steps[i - 1].scene == step.scene
                && let Some(left) = left.filter(|l| l[m] != from[m])
            {
                painter.vline(lane.left(), y(left[m])..=y(from[m]), Stroke::new(1.0, color.gamma_multiply(0.6)));
            }
            if named {
                // over its line, else under it: where no other line or name crosses it
                let own = y(from[m]);
                let lines = || scene.macros.iter().zip(from).filter(|(m, _)| !m.targets.is_empty()).map(|(_, v)| y(v)).filter(|l| *l != own);
                if let Some(at) = [own - 6.0, own + 7.0].into_iter().find(|at| (lane.top()..=lane.bottom()).contains(at) && lines().all(|l| (l - at).abs() > 5.0) && names.iter().all(|n| (n - at).abs() > 9.0)) {
                    let room = lane.width() * if step.glide { 0.4 } else { 0.7 };
                    kit::fit_text(&painter, pos2(lane.left() + 5.0, at), egui::Align2::LEFT_CENTER, macro_name(scene, m), egui::FontId::proportional(t.text_xs), color, room);
                    names.push(at);
                }
            }
            if busy {
                continue;
            }
            // at the clip's end, one beside the other only where they'd be one over the other
            let place = |k: usize| {
                let x = lane.right() - 7.0 - 11.0 * k as f32;
                pos2(x, y(egui::lerp(from[m]..=to[m], ((x - lane.left()) / lane.width()).clamp(0.0, 1.0))))
            };
            let Some(spot) = (0..MACROS).map(place).take_while(|p| p.x > lane.left() + 4.0).find(|p| handles.iter().all(|h| h.distance(*p) > 9.5)) else { continue };
            handles.push(spot);
            let r = ui.interact(Rect::from_center_size(spot, vec2(12.0, 14.0)), ui.scope_id().with(("macro", i, m)), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeVertical);
            if r.dragged()
                && let (Some(p), Some(macros)) = (r.interact_pointer_pos(), &mut Arc::make_mut(q).steps[i].macros)
            {
                macros[m] = ((lane.bottom() - p.y) / lane.height()).clamp(0.0, 1.0);
            }
            edit.hear(&r);
            let hot = r.hovered() || r.dragged();
            painter.circle(spot, if hot { 5.0 } else { 3.5 }, color, Stroke::new(1.5, t.bg_base));
            r.on_hover_text(format!("{} · {:.0} %", macro_name(scene, m), to[m] * 100.0));
        }
    }

    /// The music's waveform, its loudness inside its peaks; a drag slides it under the bars.
    #[allow(clippy::too_many_arguments)]
    fn wave_lane(&mut self, ui: &mut Ui, t: &Theme, lane: Rect, px: f32, end: f32, beat_at: impl Fn(f32) -> f64, was: &Sequence, q: &mut Arc<Sequence>, edit: &mut Edit, busy: bool) {
        let seen = ui.clip_rect().intersect(lane);
        let painter = ui.painter_at(seen);
        let said = |text: &str, color| {
            painter.text(pos2(seen.left() + 2.0 * INSET + 4.0, lane.center().y), egui::Align2::LEFT_CENTER, text, t.small(), color);
        };
        let song = match (&was.audio, self.music.as_ref().map(|m| &m.state)) {
            (_, Some(State::Reading(_))) => return said(tr!("Reading the music, finding its beat…"), t.fg_muted),
            (_, Some(State::Failed(e))) => return said(e, t.error),
            (Some(_), Some(State::Ready(song))) => song.clone(),
            _ => return said(tr!("Put a track under the scenes: the timeline plays it and stays on its beat"), t.fg_muted),
        };
        let Some(audio) = &was.audio else { return };
        let (mid, tall) = (lane.center().y, lane.height() / 2.0 - 3.0);
        let peak = |x: f32| audio.second(beat_at(x)) * f64::from(song.track.rate) / music::PEAK as f64;
        // the colours past the blocks' end, where it won't be heard, faded
        let colors = [t.cat_signal.gamma_multiply(0.4), t.cat_signal];
        let mut mesh = Mesh::default();
        for column in seen.left().floor() as i32..seen.right().ceil() as i32 {
            let x = column as f32;
            let (a, b) = (peak(x), peak(x + 1.0));
            if b < 0.0 || x < lane.left() + INSET {
                continue;
            }
            let (a, b) = (a.max(0.0) as usize, (b.max(0.0) as usize).max(a.max(0.0) as usize + 1));
            let Some(peaks) = song.peaks.get(a..b.min(song.peaks.len())).filter(|p| !p.is_empty()) else { continue };
            let most = |k: usize| f32::from(peaks.iter().map(|p| p[k]).max().unwrap_or(0)) / song.loudest;
            for (k, color) in colors.into_iter().enumerate() {
                let h = (most(k) * tall).max(0.5);
                mesh.add_colored_rect(Rect::from_min_max(pos2(x, mid - h), pos2(x + 1.0, mid + h)), if x > end { color.gamma_multiply(0.35) } else { color });
            }
        }
        painter.add(egui::Shape::mesh(mesh));
        // its parts: a line where each begins, and what it is
        let parts = self.track_parts();
        let part_at = |x: f32| {
            let bar = ((audio.second(beat_at(x)) - audio.at) * f64::from(audio.bpm) / 240.0 + 1e-3).floor();
            parts.iter().position(|p| bar >= p.bar as f64 && bar < (p.bar + p.bars) as f64)
        };
        let from = seen.left().max(lane.left() + INSET).ceil();
        let (mut was_in, mut free) = (None, f32::NEG_INFINITY);
        for column in from as i32..seen.right().ceil() as i32 {
            let x = column as f32;
            let now = part_at(x);
            if now == was_in {
                continue;
            }
            was_in = now;
            let Some(part) = now.map(|i| parts[i]) else { continue };
            let color = if part.kind == Kind::Drop { t.accent } else { t.fg_text.gamma_multiply(0.75) };
            // (the first in sight may have begun out of it: its name alone, at the edge)
            if x > from {
                painter.vline(x, lane.y_range(), Stroke::new(1.0, color.gamma_multiply(0.6)));
            }
            let label = painter.layout_no_wrap(part_name(part.kind).into(), t.small(), color);
            // (no room before the last one's end: its line alone)
            if x > free {
                let at = pos2(x + 4.0, lane.bottom() - label.size().y - 2.0);
                painter.rect_filled(Rect::from_min_size(at - vec2(2.0, 0.0), label.size() + vec2(4.0, 1.0)), t.radius_sm, t.bg_base.gamma_multiply(0.8));
                free = at.x + label.size().x + 4.0;
                painter.galley(at, label, color);
            }
        }
        // (its name, over the wave)
        let name = painter.layout_no_wrap(song.track.name.clone(), t.small(), t.fg_text);
        let chip = Rect::from_min_size(pos2(seen.left() + INSET + 4.0, lane.top() + 3.0), name.size() + vec2(8.0, 2.0));
        painter.rect_filled(chip, t.radius_sm, t.bg_base.gamma_multiply(0.8));
        painter.galley(chip.min + vec2(4.0, 1.0), name, t.fg_text);
        if busy {
            return;
        }
        let r = ui.interact(lane, ui.scope_id().with("wave"), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Grab);
        self.hint(&r, tr!("Drag to slide the music under the bars, so its first beat falls on bar 1"));
        if r.clicked() {
            self.timeline.picked = None;
        }
        if r.dragged()
            && let Some(audio) = &mut Arc::make_mut(q).audio
        {
            audio.at -= f64::from(r.drag_delta().x / px) * 60.0 / f64::from(audio.bpm);
        }
        edit.hear(&r);
    }

    /// The music track's key: pick a file, or see what the one there is set to.
    fn music_key(&mut self, ui: &mut Ui, t: &Theme, q: &Sequence) {
        if q.audio.is_none() {
            let busy = self.export.is_some() || self.sequence.take.is_some() || self.reading_music();
            if ui.add_enabled_ui(!busy, |ui| kit::icon_button(ui, t, icons::PLUS, tr!("Put a track under the timeline…"), false)).inner.clicked() {
                self.pick_music();
            }
        } else if kit::icon_button(ui, t, icons::SLIDERS, tr!("The track's tempo and where it starts"), self.timeline.picked.is_none()).clicked() {
            self.timeline.picked = None;
        }
    }

    fn reading_music(&self) -> bool {
        matches!(&self.music, Some(music::Music { state: State::Reading(_), .. }))
    }

    /// The music under the blocks: its tempo and where its bar 1 is, or a file to pick.
    fn music_settings(&mut self, ui: &mut Ui, t: &Theme, q: &mut Arc<Sequence>, edit: &mut Edit) {
        let reading = self.reading_music();
        let busy = self.export.is_some() || self.sequence.take.is_some();
        let Some(audio) = q.audio.clone() else {
            kit::hint(ui, t, tr!("Put a track under the scenes: the timeline plays it and stays on its beat"));
            let add = ui.add_enabled_ui(!reading, |ui| kit::actions(ui, t, &[(kit::Variant::Secondary, Some(icons::FOLDER_OPEN), tr!("Pick a track…"))]).remove(0));
            if add.inner.clicked() {
                self.pick_music();
            }
            return;
        };
        let (mut new, mut remove) = (audio.clone(), false);
        ui.add_enabled_ui(!reading, |ui| {
            let name = std::path::Path::new(&audio.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            ui.add(egui::Label::new(RichText::new(name).color(t.fg_text)).truncate());
            let r = kit::scrub_with(ui, t, "BPM", egui::DragValue::new(&mut new.bpm).range(20.0..=300.0).speed(0.05).max_decimals(2), ui.available_width());
            edit.hear(&r);
            let r = kit::scrub_with(ui, t, tr!("BAR 1 AT"), egui::DragValue::new(&mut new.at).speed(0.005).max_decimals(3).suffix(" s"), ui.available_width());
            edit.hear(&r);
            let beat = 60.0 / f64::from(new.bpm);
            let r = kit::actions(ui, t, &[(kit::Variant::Secondary, None, tr!("A beat earlier")), (kit::Variant::Secondary, None, tr!("A beat later"))]);
            if r[0].clicked() {
                new.at -= beat;
            }
            if r[1].clicked() {
                new.at += beat;
            }
            if kit::actions(ui, t, &[(kit::Variant::Secondary, Some(icons::METRONOME), tr!("Find its beat again"))])[0].clicked() {
                self.read_music(&audio.path, true);
            }
            let r = kit::actions(ui, t, &[(kit::Variant::Secondary, Some(icons::TRASH), tr!("Remove")), (kit::Variant::Secondary, Some(icons::FOLDER_OPEN), tr!("Replace…"))]);
            remove = r[0].clicked();
            if r[1].clicked() {
                self.pick_music();
            }
        });
        if remove || new != audio {
            Arc::make_mut(q).audio = (!remove).then_some(new);
        }
        let parts = self.track_parts();
        if parts.is_empty() || busy {
            return;
        }
        kit::section(ui, t, icons::SPARKLE, tr!("SHOW FROM THE MUSIC"), false, |ui| {
            let mut found: Vec<(Kind, usize)> = Vec::new();
            for p in parts.iter() {
                match found.iter_mut().find(|f| f.0 == p.kind) {
                    Some(f) => f.1 += 1,
                    None => found.push((p.kind, 1)),
                }
            }
            kit::hint(ui, t, &found.iter().map(|(kind, n)| if *n > 1 { format!("{} × {n}", part_name(*kind)) } else { part_name(*kind).to_string() }).collect::<Vec<_>>().join(" · "));
            let scenes = turns(&self.session.project.scenes);
            let lay = ui.add_enabled_ui(!scenes.is_empty(), |ui| kit::actions(ui, t, &[(kit::Variant::Secondary, Some(icons::STACK), tr!("Lay out my scenes"))]).remove(0)).inner;
            if lay.on_hover_text(tr!("Your scenes on the track's parts, in place of the blocks there are: the same one at every drop, the others in turn")).clicked() {
                let q = Arc::make_mut(q);
                (q.steps, q.repeat) = (laid_out(&parts, &scenes), None);
                self.timeline.picked = None;
            }
            let ask = kit::actions(ui, t, &[(kit::Variant::Secondary, Some(icons::SPARKLE), tr!("Ask the AI for a show"))]).remove(0);
            if ask.on_hover_text(tr!("Opens Chat with the track's parts written down: say what it should look like, and send")).clicked() {
                self.chat.draft = show_request(&audio, &parts);
                (self.workspace, self.chat.focus) = (Workspace::Chat, true);
            }
        });
    }

    /// What a block is set to.
    fn block_settings(&mut self, ui: &mut Ui, t: &Theme, i: usize, scene: Option<&Scene>, q: &mut Arc<Sequence>, edit: &mut Edit) {
        // (taken out this frame)
        let Some(mut step) = q.steps.get(i).cloned() else { return };
        kit::label(ui, t, tr!("Length"));
        let bars = [4, 8, 16, 32];
        let at = bars.iter().position(|b| *b == step.bars).unwrap_or(usize::MAX);
        if let Some(k) = kit::segmented(ui, t, at, &[tr!("4 bars"), tr!("8 bars"), tr!("16 bars"), tr!("32 bars")]) {
            step.bars = bars[k];
        }
        let r = kit::scrub(ui, t, tr!("BARS"), &mut step.bars, 1..=STEP_BARS, ui.available_width());
        edit.hear(&r);
        // (over music there's no waiting: the drop is where the clip is put)
        if q.audio.is_none() {
            kit::setting(ui, t, tr!("Until the drop"), tr!("It stays until the music drops, however long that takes"), |ui| kit::switch(ui, t, &mut step.until_drop, tr!("Until the drop")));
        }
        if let Some(scene) = scene.filter(|s| s.macros.iter().any(|m| !m.targets.is_empty())) {
            kit::label(ui, t, tr!("Macros"));
            let now = scene.macros.each_ref().map(|m| m.value);
            let variation = |k: usize, v: &velo_core::Variation| if v.name.is_empty() { tr!("Variation {}", midi::variation_letter(k)) } else { format!("{} · {}", midi::variation_letter(k), v.name) };
            let labels: Vec<String> = [tr!("Left as they are").to_string(), tr!("Where the knobs are now").to_string()].into_iter().chain(scene.variations.iter().enumerate().map(|(k, v)| variation(k, v))).collect();
            let current = match step.macros {
                None => Some(0),
                Some(m) => scene.variations.iter().position(|v| v.macros == m).map(|k| k + 2),
            };
            let r = kit::select(ui, t, None, current.map_or(tr!("Its own"), |k| &labels[k]));
            match kit::choice_menu(ui, t, &r, current, || &labels) {
                Some(0) => step.macros = None,
                Some(1) => step.macros = Some(now),
                Some(k) => step.macros = Some(scene.variations[k - 2].macros),
                None => {}
            }
            if step.macros.is_some() {
                kit::setting(ui, t, tr!("Glide"), tr!("The macros travel there over the block instead of all at once"), |ui| kit::switch(ui, t, &mut step.glide, tr!("Glide")));
            }
            for (m, value) in step.macros.iter_mut().flatten().enumerate().filter(|(m, _)| !scene.macros[*m].targets.is_empty()) {
                let mut percent = *value * 100.0;
                let r = kit::scrub_with(ui, t, &macro_name(scene, m), egui::DragValue::new(&mut percent).range(0.0..=100.0).speed(0.5).max_decimals(0).suffix(" %"), ui.available_width());
                if r.changed() {
                    *value = percent / 100.0;
                }
                edit.hear(&r);
            }
        }
        if step != q.steps[i] {
            Arc::make_mut(q).steps[i] = step;
        }
        let mut looped = q.looped(i);
        if kit::setting(ui, t, tr!("In the loop"), tr!("The blocks in the loop play over before the timeline goes on"), |ui| kit::switch(ui, t, &mut looped, tr!("In the loop"))).changed() {
            Arc::make_mut(q).set_looped(i, looped);
        }
        let r = kit::actions(ui, t, &[(kit::Variant::Secondary, Some(icons::TRASH), tr!("Remove")), (kit::Variant::Primary, Some(icons::PLAY), tr!("Play from here"))]);
        if r[0].clicked() {
            self.remove_block(q, i);
        }
        if r[1].clicked() {
            self.play_from(q, i);
        }
    }
}

/// A block as its clip shows it.
struct Clip<'a> {
    name: &'a str,
    bars: u32,
    /// It waits for the drop.
    drop: bool,
    shot: Option<egui::TextureId>,
    hue: f32,
    picked: bool,
    /// It's the one playing.
    on: bool,
    /// How long its scene takes to come in over the one before, in points.
    fade: f32,
    /// It's being dragged elsewhere.
    carried: bool,
}

impl Clip<'_> {
    /// Its scene's colour and name over a strip of its picture, frame after frame.
    fn show(&self, ui: &mut Ui, t: &Theme, rect: Rect, id: egui::Id) -> Response {
        let r = ui.interact(rect, id, Sense::click_and_drag());
        let h = kit::hover(ui, t, &r);
        let painter = ui.painter_at(rect);
        let (light, dark) = widgets::wash(t, self.hue);
        let title = rect.with_max_y(rect.top() + TITLE_H);
        let film = rect.with_min_y(title.bottom());
        painter.rect_filled(rect, t.radius_sm, dark);
        if let Some(shot) = self.shot {
            // as many pictures as fit, each as wide as the next, cropped from the middle; the
            // ones out of sight left out
            const SHAPE: f32 = 16.0 / 9.0;
            let many = (film.width() / (film.height() * SHAPE)).round().max(1.0);
            let wide = film.width() / many;
            let shape = wide / film.height();
            let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2((shape / SHAPE).min(1.0), (SHAPE / shape).min(1.0)));
            let seen = painter.clip_rect();
            let of = |x: f32| ((x - film.left()) / wide).clamp(0.0, many);
            for k in of(seen.left()).floor() as usize..of(seen.right()).ceil() as usize {
                let x = film.left() + k as f32 * wide;
                painter.image(shot, Rect::from_min_size(pos2(x, film.top()), vec2(wide, film.height())), uv, t.picture_tint());
                if k > 0 {
                    painter.vline(x, film.y_range(), Stroke::new(1.0, t.bg_base.gamma_multiply(0.7)));
                }
            }
            painter.rect_filled(film, 0, egui::Color32::BLACK.gamma_multiply(if self.on || self.picked { 0.05 } else { 0.32 - 0.16 * h }));
        }
        // it comes in over the one before along this slope
        let fade = self.fade.min(film.width());
        if fade > 5.0 {
            let (foot, top, end) = (film.left_bottom(), film.left_top(), pos2(film.left() + fade, film.top()));
            painter.add(egui::Shape::convex_polygon(vec![foot, top, end], t.bg_base.gamma_multiply(0.72), Stroke::NONE));
            painter.line_segment([foot, end], Stroke::new(1.0, t.fg_text.gamma_multiply(0.7)));
        }
        painter.rect_filled(title, egui::CornerRadius { nw: t.radius_sm, ne: t.radius_sm, sw: 0, se: 0 }, if self.on { t.accent } else { Theme::mix(light, dark, 0.25) });
        let ink = if self.on { t.bg_base } else { egui::Color32::WHITE };
        // the name stays in sight while any of the clip is
        let inner = title.intersect(ui.clip_rect()).shrink2(vec2(6.0, 0.0));
        let length = if self.drop { tr!("until the drop").to_string() } else { bars_text(self.bars) };
        let length = painter.layout_no_wrap(length, Theme::mono(t.text_xs), ink.gamma_multiply(0.8));
        let mut room = inner.width();
        if room > length.size().x + 50.0 {
            room -= length.size().x + 8.0;
            painter.galley(pos2(inner.right() - length.size().x, inner.center().y - length.size().y / 2.0), length, ink);
        }
        // (a couple of letters and an ellipsis say nothing: its picture does)
        if room > 24.0 {
            kit::fit_text(&painter, inner.left_center(), egui::Align2::LEFT_CENTER, self.name, t.small(), ink, room);
        }
        let edge = if self.picked { Stroke::new(2.0, t.fg_text) } else { Stroke::new(1.0, if self.on { t.accent } else { Theme::mix(t.bg_base, t.fg_muted, h) }) };
        painter.rect_stroke(rect, t.radius_sm, edge, egui::StrokeKind::Inside);
        if self.carried {
            painter.rect_filled(rect, t.radius_sm, t.bg_base.gamma_multiply(0.6));
        }
        kit::focus_ring(ui, t, &r, t.radius_sm);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} · {}", self.name, bars_text(self.bars))));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::grid;
    use super::*;

    #[test]
    fn scenes_are_laid_on_a_tracks_parts() {
        let part = |bar, bars, kind| Part { bar, bars, kind };
        let parts = [part(0, 16, Kind::Intro), part(16, 40, Kind::Drop), part(56, 8, Kind::Break), part(64, 20, Kind::Drop), part(84, 4, Kind::Outro)];
        let scenes = ["a", "b", "c"].map(String::from);
        let laid = |scenes: &[String]| laid_out(&parts, scenes).iter().map(|s| (s.scene.clone(), s.bars)).collect::<Vec<_>>();
        let is = |v: &[(&str, u32)]| v.iter().map(|(s, b)| (s.to_string(), *b)).collect::<Vec<_>>();
        // the drops on b; 40 bars turn after 16 and 32
        assert_eq!(laid(&scenes), is(&[("a", 16), ("b", 16), ("c", 16), ("a", 8), ("c", 8), ("b", 20), ("a", 4)]));
        assert_eq!(laid(&scenes[..1]), is(&[("a", 64), ("a", 24)]), "one scene: blocks as long as they can be");
        // as long as the track, however it's cut
        assert_eq!(laid(&scenes[..2]).iter().map(|s| s.1).sum::<u32>(), 88);
    }

    #[test]
    fn the_rulers_numbers_and_lines_keep_their_distance_at_any_zoom() {
        assert_eq!(grid(640.0), (0.25, 0.25), "every beat");
        assert_eq!(grid(64.0), (1.0, 0.25));
        assert_eq!(grid(10.0), (8.0, 1.0));
        assert_eq!(grid(0.6), (128.0, 16.0));
        assert_eq!(grid(0.01), (512.0, 512.0));
    }
}
