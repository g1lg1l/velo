//! The timeline as a movie (docs/scenes.md §4): played through once from its start, in real time,
//! into a recording that begins and ends with it.

use crate::{App, ffmpeg, icons, kit, shell::Tone, theme::Theme};
use eframe::egui::{self, RichText, Ui, vec2};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use velo_core::{Launch, Quantize, Sequence, Transition};
use velo_engine::record::{Framing, Spec};

/// How long the first scene may take to be built and out.
const PATIENCE: Duration = Duration::from_secs(30);

enum Phase {
    /// The first block's scene on its way out, since.
    Scene(Instant),
    /// Playing, until the first beat.
    Beat,
    /// Being recorded.
    On,
}

pub struct Export {
    path: PathBuf,
    phase: Phase,
    /// How long it comes to, in seconds.
    seconds: f64,
}

impl App {
    /// How long the timeline plays, its run repeated, in seconds.
    fn export_seconds(&self, q: &Sequence) -> f64 {
        f64::from(q.played_bars()) * 4.0 * 60.0 / self.timeline_bpm()
    }

    /// The Export key, and what it's about to make.
    pub(crate) fn export_key(&mut self, ui: &mut Ui, t: &Theme, q: &Sequence) {
        let ready = !q.steps.is_empty() && self.live.is_some() && self.sequence.take.is_none();
        let r = ui.add_enabled_ui(ready, |ui| kit::button(ui, t, Some(icons::EXPORT), tr!("Export"), false)).inner.on_hover_text(tr!("The timeline as a movie (MP4)"));
        egui::Popup::from_toggle_button_response(&r).frame(kit::popover_frame(ui.ctx(), t)).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(300.0).show(|ui| {
            ui.spacing_mut().item_spacing = vec2(t.gap * 2.0, t.gap * 2.0);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            let c = self.session.project.canvas;
            let framing = &mut self.settings.record_framing;
            let at = Framing::ALL.iter().position(|f| f == framing).unwrap_or(0);
            kit::label(ui, t, tr!("Framing"));
            if let Some(k) = kit::segmented(ui, t, at, &[tr!("Whole"), "9:16", "1:1", "4:5"]) {
                *framing = Framing::ALL[k];
            }
            let [_, _, w, h] = framing.crop([c.width, c.height]);
            let s = self.export_seconds(q).round() as u64;
            ui.label(RichText::new(format!("{w} × {h} · {} fps · {}:{:02}", c.fps.max(1), s / 60, s % 60)).font(Theme::mono(t.text_sm)).color(t.fg_text));
            let sound = if q.audio.is_some() { tr!("With the timeline's music.") } else { tr!("With what Velo hears while it plays.") };
            ui.label(RichText::new(format!("{sound} {}", tr!("It plays through once from the start, on the output too, and takes as long as it lasts."))).font(t.small()).color(t.fg_muted));
            if kit::actions(ui, t, &[(kit::Variant::Primary, Some(icons::EXPORT), tr!("Export the movie"))])[0].clicked() {
                self.start_export();
                ui.close();
            }
        });
    }

    /// How far along the export is, and the key that ends it there.
    pub(crate) fn export_running(&mut self, ui: &mut Ui, t: &Theme) {
        let Some(e) = &self.export else { return };
        let done = self.recording.as_ref().map_or(0.0, |(_, since)| since.elapsed().as_secs_f64()) / e.seconds.max(1.0);
        if kit::button(ui, t, Some(icons::X), tr!("Stop"), false).on_hover_text(tr!("Ends the movie here: what was recorded is kept")).clicked() {
            return self.end_export();
        }
        let text = tr!("Exporting {} %", format!("{:>3}", (done.min(1.0) * 100.0) as u32));
        ui.label(RichText::new(text).font(Theme::mono(t.text_sm)).color(t.error));
        let (bar, _) = ui.allocate_exact_size(vec2(90.0, 4.0), egui::Sense::hover());
        ui.painter().rect_filled(bar, 2, t.line);
        ui.painter().rect_filled(bar.with_max_x(bar.left() + bar.width() * done.min(1.0) as f32), 2, t.error);
    }

    pub(crate) fn start_export(&mut self) {
        if self.replay.is_some() || self.recording.is_some() {
            return self.say(Tone::Error, tr!("Stop the recording or the replay first: one or the other runs"));
        }
        if ffmpeg::find().is_none() {
            return self.offer_ffmpeg(|app| app.start_export());
        }
        let Some(q) = self.sequence_now() else { return self.say(Tone::Action, tr!("Still reading the music…")) };
        if self.live.as_ref().is_some_and(|l| l.blackout || l.frozen) {
            return self.say(Tone::Error, tr!("The output is black or frozen, and so would the movie be: turn that off first"));
        }
        let Some(path) = self.capture_path("mp4") else { return self.say(Tone::Error, tr!("No folder to record into")) };
        let first = q.steps.iter().filter_map(|s| self.session.project.scene(&s.scene)).find(|s| s.layer == velo_core::Layer::Scene);
        let (Some(first), Some(live)) = (first, &mut self.live) else { return };
        live.launch_with(first, Launch { transition: Transition::Cut, quantize: Quantize::Off, ..first.launch });
        self.settings.autopilot.on = false;
        self.sequence.hold = false;
        self.sequence.seek(0.0);
        self.export = Some(Export { path, phase: Phase::Scene(Instant::now()), seconds: self.export_seconds(&q) });
    }

    /// The export's frame, after the timeline's: the recording starts with its first beat.
    pub(crate) fn export_step(&mut self) {
        let Some(e) = &self.export else { return };
        let playing = self.settings.autopilot.on && self.sequence_leads();
        match e.phase {
            Phase::Scene(since) => {
                // (without music it starts on the next bar: not one about to come, the encoder isn't on yet)
                let early = self.song().is_some() || self.live.as_ref().is_some_and(|l| l.beats().rem_euclid(4.0) < 1.5);
                let out = early && self.live.as_ref().is_some_and(|l| l.live_scene().is_some() && l.live_scene() == l.launched_scene());
                if out {
                    (self.settings.autopilot.on, self.settings.autopilot.sequence) = (true, true);
                    self.export_phase(Phase::Beat);
                } else if since.elapsed() > PATIENCE {
                    self.export = None;
                    self.say(Tone::Error, tr!("The first scene didn't come out: nothing was exported"));
                }
            }
            Phase::Beat if !playing => self.end_export(),
            Phase::Beat => {
                if self.sequence.coming() {
                    self.record_export();
                }
            }
            // (Record stops it too)
            Phase::On if !playing || self.recording.is_none() => self.end_export(),
            Phase::On => {}
        }
    }

    fn export_phase(&mut self, phase: Phase) {
        if let Some(e) = &mut self.export {
            e.phase = phase;
        }
    }

    fn record_export(&mut self) {
        let music = self.song().is_some();
        // (a frame before it: the first beat's attack is in)
        let frame = Duration::from_secs_f64(1.0 / f64::from(self.session.project.canvas.fps.max(1)));
        let from = Instant::now() + self.until_start().saturating_sub(frame);
        let (Some(e), Some(live), Some(ffmpeg)) = (&self.export, &mut self.live, ffmpeg::find()) else { return self.end_export() };
        let c = self.session.project.canvas;
        // the timeline's own music is always in; what's heard, as for any recording
        let audio = (music || !self.settings.record_mute).then(|| live.heard());
        live.record(Some(Spec { path: e.path.clone(), size: [c.width, c.height], fps: c.fps.max(1), audio, ffmpeg, framing: self.settings.record_framing, replay: None, from: Some(from) }));
        self.recording = Some((e.path.clone(), from));
        self.export_phase(Phase::On);
    }

    /// Over, or ended: the timeline stops, and what was recorded becomes the movie.
    pub(crate) fn end_export(&mut self) {
        self.export = None;
        self.settings.autopilot.on = false;
        if self.recording.take().is_some()
            && let Some(live) = &mut self.live
        {
            live.record(None);
            self.say(Tone::Action, tr!("Finishing the movie…"));
        }
    }

    /// The sequence while it's exported: it ends at its end.
    pub(crate) fn exported(&self, mut q: Arc<Sequence>) -> Arc<Sequence> {
        if self.export.is_some() && (q.again || q.goes_on) {
            let q = Arc::make_mut(&mut q);
            (q.again, q.goes_on) = (false, false);
        }
        q
    }
}
