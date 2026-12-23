//! Velo: an audio-first instrument for live visuals.
//! From Ravune (bd10814), trimmed for Velo.
//! Every edit goes through `velo_core` operators, so keymaps, the command palette, undo and
//! (later) MIDI, scripts and agents share one path.

// release builds are a window, not a console program: no terminal opens beside Velo on
// Windows (debug builds keep it for their logs)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
mod i18n;

mod agent;
mod ai;
mod canvas;
mod chat;
mod check;
mod code;
mod dock;
mod export;
mod ffmpeg;
mod files;
mod host;
mod icons;
mod imagegen;
mod keymap;
mod kit;
mod layers;
mod lights;
#[cfg(feature = "link")]
mod link;
mod live;
mod looper;
mod markdown;
mod midi;
mod music;
mod orb;
mod osc;
mod performance;
mod reel;
mod remote;
mod sequence;
mod shelf;
mod shell;
mod specimen;
mod templates;
mod theme;
mod timeline;
mod update;
mod usage;
mod waves;
mod widgets;

use shell::Tone;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use eframe::egui::{self, Event, Frame, Id, Response, RichText};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use theme::Theme;
use velo_core::{CANVAS, Category, Curve, LAUNCH_BEATS, Launch, Layer, LayerBlend, Mapping, ParamInfo, Project, Quantize, SOURCES, Scene, Session, Target, Transition, VARIATIONS, node_kind};
use velo_engine::Engine;
use velo_engine::section::Section;
use widgets::ModView;

/// Our own event loop (spike S1): the engine starts first, on its own GPU device, then eframe
/// runs inside a host that also owns the output window.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    files::log_crashes();
    let event_loop = winit::event_loop::EventLoop::<eframe::UserEvent>::with_user_event().build()?;
    let engine = match Engine::start(Some(Box::new(event_loop.owned_display_handle()))) {
        Ok(engine) => Some(Rc::new(engine)),
        Err(e) => {
            eprintln!("velo: no GPU for the engine, nothing will render: {e}");
            None
        }
    };
    let shared = Rc::new(RefCell::new(host::Shared::default()));
    let icon = eframe::icon_data::from_png_bytes(widgets::ICON_256).expect("assets/icons/png/velo-256.png is a PNG");
    let viewport = egui::ViewportBuilder::default().with_title("Velo").with_icon(icon).with_inner_size([1280.0, 800.0]).with_min_inner_size([900.0, 600.0]);
    // VELO_CAPTURE_TO: a window for screenshots that never gets in anyone's way: off-screen,
    // unfocused, off the taskbar, wherever the profile left it
    let capture = std::env::var_os("VELO_CAPTURE_TO").is_some();
    // (VELO_CAPTURE_SIZE=w,h: another size than 1440 × 900)
    let size = std::env::var("VELO_CAPTURE_SIZE").ok().and_then(|v| v.split_once(',').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]))).unwrap_or([1440.0, 900.0]);
    let viewport = if capture { viewport.with_inner_size(size).with_position([-6000.0, 0.0]).with_active(false).with_taskbar(false) } else { viewport };
    let options = eframe::NativeOptions {
        viewport,
        persist_window: !capture,
        // a separate profile keeps its window and settings apart too
        persistence_path: std::env::var_os("VELO_DATA").and_then(|_| files::data_dir()).map(|d| d.join("app.ron")),
        ..Default::default()
    };
    let (ui_engine, ui_shared) = (engine.clone(), shared.clone());
    let app = eframe::create_native("Velo", options, Box::new(move |cc| Ok(Box::new(App::new(cc, ui_engine.map(|e| live::Live::new(e, ui_shared)))))), &event_loop);
    event_loop.run_app(&mut host::Host::new(app, engine, shared))?;
    Ok(())
}

/// The autopilot's next scene among those that take turns (not a layer, not left out, not the
/// silence scene): the one after `now`, or with `random` (0..1) any but `now`, passing over
/// those whose last cost here (`costs`) is heavy at `hz` unless all of them are. None with
/// fewer than two.
fn next_turn(scenes: &[Arc<Scene>], now: Option<&str>, random: Option<f64>, costs: &std::collections::BTreeMap<String, f32>, hz: f32) -> Option<String> {
    let turns: Vec<&Arc<Scene>> = scenes.iter().filter(|s| s.layer == Layer::Scene && !s.manual && !s.silence).collect();
    if turns.len() < 2 {
        return None;
    }
    // the others in order from the one after `now` (from the first if `now` takes no turns)
    let (from, count) = match now.and_then(|id| turns.iter().position(|s| s.id == id)) {
        Some(at) => (at + 1, turns.len() - 1),
        None => (0, turns.len()),
    };
    let others: Vec<&Arc<Scene>> = (0..count).map(|k| turns[(from + k) % turns.len()]).collect();
    let light: Vec<&Arc<Scene>> = others.iter().copied().filter(|s| !costs.get(&s.id).is_some_and(|&ms| heavy(ms, hz))).collect();
    let pool = if light.is_empty() { others } else { light };
    let pick = random.map_or(0, |r| (r * pool.len() as f64) as usize % pool.len());
    Some(pool[pick].id.clone())
}

/// The share of a frame a scene's own GPU passes may take before its card says HEAVY HERE: the
/// rest is the output's, the preview's and the interface's, drawn on the same GPU.
const HEAVY_SHARE: f32 = 0.75;

/// Whether a scene whose frame last cost `ms` of GPU work goes past what a scene may take of a
/// frame at `hz`.
fn heavy(ms: f32, hz: f32) -> bool {
    ms > HEAVY_SHARE * 1000.0 / hz.max(1.0)
}

/// Every scene measured in turn (`app.measure`): each one edited until the engine has timed it,
/// then a second more, what it cost over that second kept for its card. Only the edited scene
/// moves; the output goes on with whatever is out.
struct Measure {
    /// The scenes still to measure, the next last, and how many there were.
    todo: Vec<String>,
    total: usize,
    /// The scene edited before, edited again at the end.
    back: Option<String>,
    /// The scenes measured so far.
    done: Vec<String>,
    /// When the scene being measured was put in the editor, and when the engine first timed it.
    since: f64,
    timed: Option<f64>,
    /// Its costs since then, added up, and how many.
    sum: f32,
    samples: u32,
}

/// What [`Measure::step`] asks of the app this frame.
#[derive(Debug, PartialEq)]
enum Measuring {
    /// Put this scene in the editor.
    Edit(String),
    /// Wait for the engine.
    Wait,
    /// This scene costs this many ms a frame here.
    Measured(String, f32),
    /// Every scene is done.
    Done,
}

impl Measure {
    /// The first timing's first quarter second is left out (it may hold the build's first
    /// frames; the engine times every 250 ms), then a second of timings is averaged.
    const WARM: f64 = 0.25;
    const SETTLE: f64 = 1.0;
    /// A scene that isn't built and timed in this long (it doesn't build) is passed over.
    const GIVE_UP: f64 = 10.0;

    fn new(mut todo: Vec<String>, back: Option<String>) -> Self {
        todo.reverse();
        Self { total: todo.len(), todo, back, done: Vec::new(), since: 0.0, timed: None, sum: 0.0, samples: 0 }
    }

    /// One frame: `edited` is the scene in the editor, `cost` what the engine says the edited
    /// scene costs (its id and ms), `now` the time in seconds.
    fn step(&mut self, edited: Option<&str>, cost: Option<(&str, f32)>, now: f64) -> Measuring {
        let Some(id) = self.todo.last().cloned() else { return Measuring::Done };
        if edited != Some(id.as_str()) {
            (self.since, self.timed, self.sum, self.samples) = (now, None, 0.0, 0);
            return Measuring::Edit(id);
        }
        match cost.filter(|c| c.0 == id) {
            Some((_, ms)) => {
                let timed = *self.timed.get_or_insert(now);
                if now - timed >= Self::WARM {
                    self.sum += ms;
                    self.samples += 1;
                }
                if now - timed < Self::WARM + Self::SETTLE || self.samples == 0 {
                    return Measuring::Wait;
                }
                self.todo.pop();
                self.done.push(id.clone());
                Measuring::Measured(id, self.sum / self.samples as f32)
            }
            None => {
                // what was timed before a gap (a rebuild, files still loading) was another graph
                (self.timed, self.sum, self.samples) = (None, 0.0, 0);
                if now - self.since > Self::GIVE_UP {
                    self.todo.pop();
                }
                Measuring::Wait
            }
        }
    }
}

/// Where recordings, replays and stills go: Velo in the Movies folder (Videos elsewhere), made
/// if it isn't there.
fn captures_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?);
    let dir = home.join(if cfg!(target_os = "macos") { "Movies" } else { "Videos" }).join("Velo");
    std::fs::create_dir_all(&dir).is_ok().then_some(dir)
}

/// Now, in seconds since 1970 as the clock on the wall reads: local time on a Mac, UTC elsewhere
/// (no time zones without a crate).
fn local_now() -> i64 {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    #[cfg(target_os = "macos")]
    let secs = secs + {
        // SAFETY: localtime_r only writes the tm it's given
        let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
        if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() { 0 } else { tm.tm_gmtoff }
    };
    secs
}

/// Now, for a file's name.
fn stamp() -> String {
    civil(local_now())
}

/// Seconds since 1970 as "2026-12-04 21.41.07" (dots: a colon isn't allowed in a Windows file
/// name), by Howard Hinnant's days-to-civil algorithm.
fn civil(secs: i64) -> String {
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y}-{m:02}-{d:02} {:02}.{:02}.{:02}", rest / 3600, rest / 60 % 60, rest % 60)
}

/// The usual canvas sizes, for the Canvas section's menu.
const RESOLUTIONS: [(&str, u32, u32); 9] =
    [("HD", 1280, 720), ("Full HD", 1920, 1080), ("QHD", 2560, 1440), ("4K UHD", 3840, 2160), ("Ultrawide", 2560, 1080), ("4:3", 1024, 768), ("Square", 1080, 1080), ("Vertical", 1080, 1920), ("LED wall", 1536, 768)];

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    reduce_motion: bool,
    static_grid: bool,
    /// Cables drawn still: no flow, pulses or signal glow along them (on to start with).
    static_cables: bool,
    disable_effects: bool,
    /// The theme in use.
    theme: Theme,
    /// Optional interface accent, independent of node categories and project colors.
    accent: Option<[u8; 3]>,
    /// Themes the user imported.
    themes: Vec<Theme>,
    /// Velo Stage drawn instead of `theme`, for a dark club.
    stage: bool,
    ui_percent: Option<u16>,
    keymap: keymap::Keymap,
    language: i18n::Lang,
    project_view: Workspace,
    chat_docks: dock::ChatDocks,
    layouts: dock::Layouts,
    #[serde(skip)]
    trees: dock::Trees,
    panels: Panels,
    /// What focus mode (Cmd+\) hid, to bring back.
    panels_before_focus: Option<Panels>,
    /// The floating preview card is hidden (P).
    hide_preview: bool,
    /// The preview fills the canvas behind the nodes.
    preview_background: bool,
    /// The canvas split in two: the picture beside (or under) the nodes, and its share of
    /// the canvas (0: the default).
    split: Split,
    split_share: f32,
    /// Cables drawn as a circuit's traces: level and upright runs and 45° turns, turning at
    /// their bends. Off (as it starts), soft curves.
    circuit_cables: bool,
    /// The inspector in a window of its own over everything, instead of docked.
    inspector_floating: bool,
    /// The audio input, remembered per machine.
    audio: live::Input,
    /// Don't ask GitHub for a newer Velo at start (asking is the default).
    no_update_check: bool,
    /// What agents (MCP clients) may do.
    agent: agent::Prefs,
    /// Which AI the AI panel uses, and the local model's endpoint.
    ai: ai::Prefs,
    /// Where AI Image nodes get their pictures.
    imagegen: imagegen::Prefs,
    /// OSC in (on or off, its port) and out.
    osc: osc::Prefs,
    remote: remote::Prefs,
    /// Whether the lights are sent, and where.
    lights: lights::Prefs,
    /// MIDI feedback: the controllers' lights follow Velo (opt-in: an output is the app's alone on Windows).
    midi_feedback: bool,
    /// Auto-BPM: the beat clock follows the music's tempo while it's sure of it.
    auto_bpm: bool,
    /// While auto-BPM leads, a drop after 8 bars or more without bass puts the bar's first
    /// beat on it (off to start with: a wrong one moves quantized launches by whole beats).
    beat_one_on_drops: bool,
    /// Ableton Link on (in builds with it).
    link: bool,
    /// How far ahead of the music the pictures are drawn, in ms: the projector's lag, so the
    /// beat lands on the beat on the wall. A property of this computer's output, not the show.
    lead_ms: f32,
    /// How late the speakers play what the computer plays, in ms (Bluetooth): what Velo hears
    /// of it waits that long. This computer's too, not the show's.
    speaker_ms: f32,
    /// A recording of the output has no sound (it has what Velo hears unless this is on).
    record_mute: bool,
    /// The part of the output recordings, replays and stills keep: all of it, or a frame for phones.
    record_framing: velo_engine::record::Framing,
    /// Each output's corner pin and masks, by where it goes (a display's name, "" for the
    /// window): the venue's cloth and projector, not the show's.
    projections: std::collections::BTreeMap<String, velo_engine::Projection>,
    /// The outputs open when Velo last ran, by where they go (as `projections`): they open again
    /// at start, but on a display that isn't there.
    outputs: Vec<String>,
    /// What each scene cost the GPU a frame when it was last edited here, in ms, by its id:
    /// this computer's, not the show's (its card says when it's more than a frame can take).
    // shortcut: a deleted scene keeps its line (a few bytes), prune by the open project's ids if it ever grows
    scene_costs: std::collections::BTreeMap<String, f32>,
    /// The first-run demo was shown (it opens once, then Project → Open the demo).
    demo_seen: bool,
    /// The frame-time HUD over the canvas (click the fps in the top bar).
    hud: bool,
    adaptive_nodes: bool,
    half_blur: bool,
    minimap: bool,
    /// Full-width previews are the default, independent of the workspace.
    framed_cards: bool,
    /// How tall the timeline's tracks are in their tab (0: as made).
    timeline_h: f32,
    deck_modulations: bool,
    /// The scenes as a list of slim rows (many fit) instead of cards with their pictures large.
    scenes_compact: bool,
    /// The outside code editor for shader files: an app on macOS ("Visual Studio Code"), a
    /// command elsewhere ("code"); empty, the system's app for .wgsl files.
    editor: String,
    /// Projects opened or saved, the latest first (Project → Open Recent).
    recent: Vec<std::path::PathBuf>,
    /// How the autopilot plays (it's off at every start).
    autopilot: Autopilot,
}

/// The autopilot: another scene launched every so many bars or seconds, and on a drop or a new
/// section of the music if asked.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Autopilot {
    #[serde(skip)]
    on: bool,
    /// Bars between launches: 4, 8, 16 or 32.
    bars: u32,
    /// Seconds between launches instead of bars (the clock's, not the music's).
    timed: bool,
    seconds: u32,
    /// Scenes picked at random (never the one out), else in order.
    random: bool,
    /// The project's sequence played instead, if it has one.
    sequence: bool,
    /// A drop (the music back at full after a quieter while) launches the next one too.
    drops: bool,
    /// A new section of the music (a drop, a build, a breakdown, a chill) launches the next one too.
    sections: bool,
    /// Seconds of silence (everything under the Audio In's gate) before the project's silence
    /// scene goes out, if it has one.
    silence_s: u32,
}

impl Default for Autopilot {
    fn default() -> Self {
        Self { on: false, bars: 8, timed: false, seconds: 60, random: false, sequence: false, drops: true, sections: false, silence_s: 8 }
    }
}

impl Autopilot {
    /// Which scene comes next: a choice in one row.
    fn order(&mut self, ui: &mut egui::Ui, t: &Theme) {
        let order = if self.sequence { 2 } else { usize::from(self.random) };
        if let Some(i) = kit::segmented(ui, t, order, &[tr!("In order"), tr!("At random"), tr!("Timeline")]) {
            self.sequence = i == 2;
            self.random = if self.sequence { self.random } else { i == 1 };
        }
    }
}

/// The autopilot's memory between frames: the next turn, and the bass followed fast, slow and
/// at its strongest lately (a drop is the fast one well over the slow one).
#[derive(Default)]
struct Pilot {
    /// The next turn: in beats, or in seconds when it's timed.
    next: Option<f64>,
    timed: bool,
    /// The bass as it is now: followed in 0.4 s, so a kick's pulse is evened out.
    fast: f32,
    /// The bass as it has been: up in 1.5 s, down in 6, so it stays near the top of steady
    /// kicks and has sunk by the end of a breakdown.
    slow: f32,
    /// The strongest `fast` of the last half minute: what a drop is measured against.
    strong: f32,
    last_drop: f64,
    /// Seconds the input has stayed under the gate.
    quiet: f32,
    /// The silence scene is out for the silence, and the scene to go back to after it.
    holding: bool,
    back: Option<String>,
    /// The music's sections as heard here (the Section node's, on this thread), and the beat
    /// the autopilot last turned on.
    sections: velo_engine::section::Sections,
    turned: f64,
}

/// What the autopilot does about silence this frame.
#[derive(Debug, PartialEq)]
enum Hush {
    /// Nothing: its turns as usual.
    Turns,
    /// Still silent: the silence scene stays, no turns.
    Hold,
    /// Silent long enough: this scene (the silence scene) goes out.
    Go(String),
    /// The music is back: the scene that was out before the silence (none: the next turn).
    Back(Option<String>),
}

/// How far over `slow` the bass must come back for a drop, as a part of `strong`. Measured on
/// the test loop through the analyzer: steady kicks stay under 0, the bass back after a bar or
/// two reaches 0.1, after 4 bars or more 0.2 to 0.5 (the least after a long breakdown that
/// keeps some bass, which the analyzer's auto-gain has lifted by then).
const DROP_RISE: f32 = 0.15;
/// The least `strong` a drop is measured against: under it the input is too quiet to tell a
/// drop from hiss.
const DROP_QUIET: f32 = 0.05;

impl Pilot {
    /// The bass this frame, `dt` seconds on: whether the music just dropped (the bass back
    /// after a while without it, not within 4 bars of the last). The level can't say: in a
    /// breakdown the pads are as loud as the kick was. Measured against how strong the bass
    /// has been lately, so a low input gain drops as a high one does.
    fn dropped(&mut self, bass: f32, dt: f32, beats: f64) -> bool {
        let toward = |from: f32, seconds: f32| from + (bass - from) * (dt / seconds).min(1.0);
        self.fast = toward(self.fast, 0.4);
        self.slow = toward(self.slow, if bass > self.slow { 1.5 } else { 6.0 });
        self.strong = self.fast.max(self.strong * (1.0 - (dt / 30.0).min(1.0)));
        // either side of the last: a clock set back must not wait for its old count
        let drop = self.fast - self.slow > DROP_RISE * self.strong.max(DROP_QUIET) && (beats - self.last_drop).abs() > 16.0;
        if drop {
            self.last_drop = beats;
        }
        drop
    }
}

impl Pilot {
    /// Silence this frame, `dt` seconds on (`silent`: all heard since the last frame stayed under
    /// the gate): after `wait` seconds of it the silence scene (`scene`; none unset, or with the
    /// autopilot off) goes out, and when the music returns the one out before (`live`) comes
    /// back. `on_it`: the silence scene is out or on its way.
    fn hush(&mut self, silent: bool, dt: f32, wait: f32, scene: Option<&str>, live: Option<&str>, on_it: bool) -> Hush {
        self.quiet = if silent { self.quiet + dt } else { 0.0 };
        let Some(scene) = scene else {
            self.holding = false;
            return Hush::Turns;
        };
        match (self.holding, silent) {
            (false, true) if self.quiet >= wait => {
                self.holding = true;
                // out already (launched by hand): it stays, and the music back moves on
                self.back = if on_it { None } else { live.map(String::from) };
                if on_it { Hush::Hold } else { Hush::Go(scene.into()) }
            }
            (true, true) => Hush::Hold,
            // the music back: where it was, unless another scene was launched meanwhile
            (true, false) => {
                self.holding = false;
                let back = self.back.take();
                if on_it { Hush::Back(back) } else { Hush::Turns }
            }
            _ => Hush::Turns,
        }
    }
}

/// Where the bass is among [`SOURCES`], as `Live::sources` gives them.
const BASS: usize = 1;

/// Seconds as a short duration: "45 s", "3 min", "1 min 30 s".
fn clock(seconds: u32) -> String {
    match (seconds / 60, seconds % 60) {
        (0, s) => format!("{s} s"),
        (m, 0) => format!("{m} min"),
        (m, s) => format!("{m} min {s} s"),
    }
}

/// The current view is temporary. Only the choice in Preferences follows us into another project.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Workspace {
    #[default]
    Studio,
    Chat,
    Live,
    Timeline,
}

impl Workspace {
    /// Shortcuts and the command palette must leave the hidden Studio layout alone.
    fn accepts(self, id: &str) -> bool {
        match id {
            "app.toggle_scenes" | "app.chat" => matches!(self, Self::Studio | Self::Chat),
            "app.toggle_inspector" | "app.toggle_sources" | "app.focus" | "app.split" | "app.float_inspector" | "app.hud" | "stage.preview" => self == Self::Studio,
            _ => self == Self::Studio || !id.starts_with("canvas."),
        }
    }
}

/// Which panels around the canvas are open.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Panels {
    scenes: bool,
    inspector: bool,
    sources: bool,
    /// The AI (M5), closed until asked for.
    chat: bool,
}

impl Default for Panels {
    fn default() -> Self {
        Self { scenes: true, inspector: true, sources: true, chat: false }
    }
}

impl Panels {
    const NONE: Panels = Panels { scenes: false, inspector: false, sources: false, chat: false };
}

impl Settings {
    /// The theme as drawn: the chosen one (or Velo Stage), with motion off if asked.
    fn effective_theme(&self) -> Theme {
        // a built-in is taken by name, so its updates reach people who picked it before
        let mut theme = if self.stage { Theme::stage() } else { Theme::builtins().into_iter().find(|b| b.name == self.theme.name).unwrap_or_else(|| self.theme.clone()) };
        theme.set_accent(self.accent);
        theme.disable_effects = self.disable_effects;
        if self.reduce_motion {
            theme.motion = 0.0;
        }
        theme
    }
}

#[derive(Default)]
struct Palette {
    query: String,
    selected: usize,
}

/// Where the picture goes when the canvas is split (Cmd+Shift+P cycles through them).
#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
enum Split {
    #[default]
    Off,
    Right,
    Bottom,
}

/// What was asked for before ffmpeg was there to do it.
type Then = Box<dyn FnOnce(&mut App)>;

struct App {
    /// When the engine was last asked to start again.
    restarted: Option<Instant>,
    pilot: Pilot,
    sequence: sequence::Player,
    /// The timeline's music, read or on its way.
    music: Option<music::Music>,
    /// The next timeline's, read ahead.
    music_ahead: Option<music::Music>,
    /// The music's parts, and what they were found for.
    track_parts: (Option<velo_core::Soundtrack>, Arc<[velo_audio::parts::Part]>),
    /// The timeline open last frame: its place, how many there are, and it.
    timeline_open: (usize, usize, Arc<velo_core::Sequence>),
    timeline: timeline::View,
    /// The timeline being made into a movie.
    export: Option<export::Export>,
    /// Every scene being measured (`app.measure`), while it is.
    measure: Option<Measure>,
    session: Session,
    settings: Settings,
    theme: Theme,
    /// The theme changed where no egui context was at hand: applied next frame.
    restyle: bool,
    canvas: canvas::State,
    /// The center between the panels, as it was last frame (the split canvas' parts come from it).
    center_rect: Option<egui::Rect>,
    palette: Option<Palette>,
    workspace: Workspace,
    show_settings: bool,
    show_help: bool,
    rename: Option<shell::Renaming>,
    /// The Shader node whose code is open in the editor.
    editing: Option<String>,
    /// Shader files watched for an outside editor's saves.
    watch: files::Watch,
    /// The MCP server for agents, its log.
    agent: agent::Agent,
    /// The AI panel's conversation.
    chat: chat::Chat,
    /// Pictures being made for AI Image nodes.
    gens: imagegen::Gens,
    /// The OSC port, while it's on.
    osc: Option<osc::Osc>,
    remote: Option<remote::Remote>,
    /// OSC out, while it sends, and each address of the sender's own as it last came (0..1).
    osc_out: osc::Out,
    lights: lights::Panel,
    shelf: shelf::Shelf,
    /// The layers' panel is open.
    layers_open: bool,
    /// What would go wrong tonight, looked over.
    check: check::Check,
    osc_heard: HashMap<String, f32>,
    /// Auto-BPM's last estimate taken, the one before, and when it last set the clock.
    auto: shell::Auto,
    /// The render thread's last frame times (ms), for the HUD's graph.
    frame_times: std::collections::VecDeque<f32>,
    /// Help for whatever the mouse is over (collected this frame, shown next).
    info: String,
    info_next: String,
    toast: Option<shell::Toast>,
    updates: update::Updates,
    /// Every widget in its states (spike S2), when open.
    specimen: Option<specimen::Specimen>,
    cpu: Cpu,
    usage: usage::Usage,
    /// The splash while Velo starts: when it began to fade, once all's ready; none once gone.
    splash: Option<Option<f64>>,
    /// When the splash came up (set on its first frame): what its waits count from.
    splash_from: Option<f64>,
    /// How full the splash's bar is drawn (0..1): it moves every frame, never back.
    splash_bar: f32,
    /// The engine and the audio input; none in headless tests (or without a GPU).
    live: Option<live::Live>,
    /// Controllers: what came in, and MIDI learn.
    midi: midi::Midi,
    learn: midi::Learn,
    /// An empty macro clicked, and its scene: the next value touched in the inspector there is
    /// the one it drives.
    assigning: Option<(String, usize)>,
    /// Space went down at this time; true once the pointer was pressed meanwhile (a pan).
    space: Option<(f64, bool)>,
    /// `VELO_DEMO_SCENES`: a scene to select once the first one is live, and whether to launch it.
    demo_drop: Option<(String, bool)>,
    /// `VELO_REEL`: the film being made of this run, its script playing the pointer and the keys.
    reel: Option<reel::Reel>,
    /// The start screen is up: the recent projects, a new one, one from a file, the demo.
    start: bool,
    /// When the last UI frame started: the next one never comes sooner than the display needs.
    painted: Instant,
    /// What the last frame waited for that, in seconds: not the UI's cost.
    waited: f32,
    // files
    file: Option<PathBuf>,
    saved: Project,
    /// How many files the project's nodes show weren't there when it opened (or after the last
    /// search): File offers Find missing files while there are.
    missing: usize,
    autosaved: Project,
    last_autosave: f64,
    /// The autosave being written on a thread of its own: the copy, and how it went.
    autosaving: Option<std::sync::mpsc::Receiver<(Project, Result<(), String>)>>,
    pending: Option<files::Pending>,
    /// Quitting with the answer given: Some(false) until the close is asked for, then Some(true).
    quitting: Option<bool>,
    /// The restore dialog closed without an answer: offered again next time.
    recovery: Option<Project>,
    /// The output being recorded: to which file, since when.
    recording: Option<(PathBuf, std::time::Instant)>,
    /// The replay buffer, while it keeps the output's last minute (it takes the recording's
    /// place: one or the other runs).
    replay: Option<Arc<velo_engine::record::Replay>>,
    /// No ffmpeg to record with: asking to fetch it, or fetching it.
    ffmpeg: ffmpeg::Fetch,
    /// What needed ffmpeg, to go on with once it's in.
    ffmpeg_then: Option<Then>,
    /// When the ui last ran with the window hidden.
    hidden_pass: Option<std::time::Instant>,
    /// The outputs open when last looked: a change goes to the settings, never the none before
    /// the host opened them at start (nor a run's that opened none).
    outputs_seen: Vec<host::Target>,
}

impl App {
    fn base(settings: Settings, theme: Theme, midi: impl FnOnce() -> midi::Midi, live: Option<live::Live>) -> Self {
        let mut app = Self {
            session: Session::default(),
            settings,
            theme,
            restyle: false,
            canvas: canvas::State::default(),
            center_rect: None,
            palette: None,
            workspace: Workspace::Studio,
            show_settings: false,
            show_help: false,
            rename: None,
            editing: None,
            watch: files::Watch::default(),
            agent: agent::Agent::default(),
            chat: chat::Chat::default(),
            gens: imagegen::Gens::default(),
            osc: None,
            remote: None,
            osc_out: osc::Out::default(),
            lights: lights::Panel::default(),
            shelf: shelf::Shelf::default(),
            layers_open: false,
            check: check::Check::default(),
            osc_heard: HashMap::new(),
            auto: shell::Auto::default(),
            frame_times: std::collections::VecDeque::new(),
            info: String::new(),
            info_next: String::new(),
            toast: None,
            updates: update::Updates::default(),
            specimen: None,
            cpu: Cpu::default(),
            usage: usage::Usage::new(),
            splash: None,
            splash_from: None,
            splash_bar: 0.0,
            live,
            restarted: None,
            pilot: Pilot::default(),
            sequence: sequence::Player::default(),
            music: None,
            music_ahead: None,
            track_parts: Default::default(),
            timeline_open: Default::default(),
            timeline: timeline::View::default(),
            export: None,
            measure: None,
            midi: midi(),
            learn: midi::Learn::default(),
            assigning: None,
            space: None,
            demo_drop: None,
            reel: None,
            start: false,
            painted: Instant::now(),
            waited: 0.0,
            file: None,
            saved: Project::default(),
            missing: 0,
            autosaved: Project::default(),
            last_autosave: 0.0,
            autosaving: None,
            pending: None,
            quitting: None,
            recovery: None,
            recording: None,
            replay: None,
            ffmpeg: ffmpeg::Fetch::default(),
            ffmpeg_then: None,
            hidden_pass: None,
            outputs_seen: Vec::new(),
        };
        app.restore_layout(None);
        app
    }

    fn new(cc: &eframe::CreationContext<'_>, live: Option<live::Live>) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        #[cfg(target_os = "macos")]
        host::quit_asks(cc);
        // one field Velo can't read (a hand edit, another version's) mustn't lose them all unsaid:
        // the stored text is kept, and the start says so
        let read: Option<Settings> = cc.storage.and_then(|s| eframe::get_value(s, "settings"));
        let stored = cc.storage.and_then(|s| s.get_string("settings"));
        let unread = read.is_none() && stored.as_ref().zip(files::data_dir()).is_some_and(|(text, dir)| std::fs::write(dir.join("settings.bak"), text).is_ok());
        let mut settings = read.unwrap_or_default();
        // VELO_DEMO_THEME=stage: the stage theme on (screenshots)
        if std::env::var("VELO_DEMO_THEME").as_deref() == Ok("stage") {
            settings.stage = true;
        }
        i18n::set(settings.language);
        let theme = settings.effective_theme();
        theme.apply(&cc.egui_ctx);
        // Cmd/Ctrl+= and - zoom the canvas, as in Figma: not egui's whole-UI scale
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        cc.egui_ctx.set_zoom_factor(settings.ui_percent.unwrap_or(100).clamp(80, 150) as f32 / 100.);
        let mut app = Self::base(settings, theme, || midi::Midi::start(&cc.egui_ctx), live);
        app.specimen = specimen::Specimen::from_env();
        app.splash = (std::env::var_os("VELO_CAPTURE_TO").is_none() || std::env::var_os("VELO_DEMO_SPLASH").is_some()).then_some(None);
        app.recovery = files::take_recovery();
        // opened by itself, Velo always starts on the start screen, unsaved work from last time
        // offered there (a project loading below, the first run's demo too, closes it); a
        // screenshot run only with VELO_DEMO_START
        let shots = std::env::var_os("VELO_CAPTURE_TO").is_some();
        app.start = std::env::args_os().nth(1).is_none() && (!shots || std::env::var_os("VELO_DEMO_START").is_some());
        if unread {
            app.say(Tone::Error, tr!("Couldn't read your settings: Velo starts with its own (yours are kept in settings.bak)"));
        }
        // `velo show.velo` (also what double-clicking a project file does)
        if let Some(path) = std::env::args_os().nth(1) {
            app.request(files::Pending::Open(path.into()));
        }
        // the first time Velo opens: the demo, live, so the first five minutes start with
        // something moving
        if !app.settings.demo_seen && std::env::args_os().nth(1).is_none() && app.recovery.is_none() && std::env::var_os("VELO_DEMO_GRAPH").is_none() {
            app.settings.demo_seen = true;
            app.request(files::Pending::Demo);
        }
        if std::env::var_os("VELO_DEMO_LIVE").is_some() {
            app.workspace = Workspace::Live;
        }
        // VELO_DEMO_SCENE=n: scene n selected, so it's the one that goes live; past the demo's one
        // scene, template n added (selected) for it
        if let Some(n) = std::env::var("VELO_DEMO_SCENE").ok().and_then(|n| n.parse::<usize>().ok()) {
            match app.session.project.scenes.get(n.saturating_sub(1)) {
                Some(scene) => app.session.active_scene = Some(scene.id.clone()),
                None => {
                    if let Some(template) = templates::TEMPLATES.get(n.saturating_sub(1)) {
                        let _ = templates::add(&mut app.session, template, None);
                        app.saved = app.session.project.clone();
                    }
                }
            }
        }
        app.reel = reel::Reel::from_env();
        // VELO_DEMO_ARRANGE: the first scene shown arranged, as the toolbar's button does (screenshots)
        app.canvas.arrange = std::env::var_os("VELO_DEMO_ARRANGE").is_some();
        // VELO_DEMO_DECK=modulations: the deck on its Modulations tab (screenshots)
        if std::env::var("VELO_DEMO_DECK").as_deref() == Ok("modulations") {
            app.settings.deck_modulations = true;
        }
        // VELO_DEMO_FIND=words: the canvas' search open with them typed (screenshots)
        if let Ok(words) = std::env::var("VELO_DEMO_FIND") {
            app.canvas.find = Some(canvas::Find::with(&words));
        }
        // VELO_DEMO_EDIT=n: scene n selected once the first one is live: edited, not live (tests);
        // VELO_DEMO_EDIT=shared, the shared signals
        if std::env::var("VELO_DEMO_EDIT").as_deref() == Ok(velo_core::SHARED) {
            app.demo_drop = Some((velo_core::SHARED.into(), false));
        }
        if let Some(n) = std::env::var("VELO_DEMO_EDIT").ok().and_then(|n| n.parse::<usize>().ok())
            && let Some(scene) = app.session.project.scenes.get(n.saturating_sub(1))
        {
            app.demo_drop = Some((scene.id.clone(), false));
        }
        // VELO_DEMO_FFMPEG: the question asked when there's no ffmpeg to record with (docs)
        if std::env::var_os("VELO_DEMO_FFMPEG").is_some() {
            app.ffmpeg = ffmpeg::Fetch::Asking;
        }
        // VELO_DEMO_SHARE=spout|ndi|syphon: the program shared that way from the start (tests)
        if let (Ok(way), Some(live)) = (std::env::var("VELO_DEMO_SHARE"), &mut app.live) {
            use velo_engine::share::Share;
            live.share(Some(match way.as_str() {
                "ndi" => Share::Ndi,
                "syphon" => Share::Syphon,
                _ => Share::Spout,
            }));
        }
        // VELO_DEMO_AUTOPILOT=bars|<n>s: the autopilot on, a scene every that many bars or seconds (tests)
        if let Ok(every) = std::env::var("VELO_DEMO_AUTOPILOT") {
            let a = app.settings.autopilot;
            app.settings.autopilot = match every.strip_suffix('s').map(str::parse) {
                Some(Ok(seconds)) => Autopilot { on: true, timed: true, seconds, ..a },
                _ => Autopilot { on: true, timed: false, bars: every.parse().unwrap_or(a.bars), ..a },
            };
        }
        // VELO_DEMO_AGENT: agents on (testing the MCP bridge end to end)
        if std::env::var_os("VELO_DEMO_AGENT").is_some() {
            app.settings.agent.enabled = true;
        }
        // VELO_DEMO_CHAT=prompt: the AI panel open, sending it (end-to-end tests)
        if let Ok(prompt) = std::env::var("VELO_DEMO_CHAT") {
            app.settings.panels.chat = true;
            app.chat.draft = prompt;
            app.chat.send_now = !app.chat.draft.is_empty();
        }
        // VELO_DEMO_PROVIDER=claude|codex|local[:<model>]: which AI the panel uses, with which
        // model (tests)
        if let Ok(p) = std::env::var("VELO_DEMO_PROVIDER") {
            let (name, model) = p.split_once(':').unwrap_or((&p, ""));
            let provider = match name {
                "local" => ai::Provider::Local,
                "codex" => ai::Provider::Codex,
                _ => ai::Provider::ClaudeCode,
            };
            app.settings.ai.provider = provider;
            *provider.model(&mut app.settings.ai) = model.to_string();
        }
        // VELO_DEMO_ENDPOINT=<url>: the local model's endpoint; VELO_DEMO_IMAGES=<url>, the AI
        // Image nodes' (end-to-end tests)
        if let Ok(url) = std::env::var("VELO_DEMO_ENDPOINT") {
            app.settings.ai.endpoint = url;
        }
        if let Ok(url) = std::env::var("VELO_DEMO_IMAGES") {
            app.settings.imagegen.endpoint = url;
        }
        // VELO_DEMO_ATTACH=<picture>[;<picture>…]: attached to the AI panel's next message
        if let Ok(files) = std::env::var("VELO_DEMO_ATTACH") {
            app.settings.panels.chat = true;
            app.chat_attach_files(&files.split(';').map(PathBuf::from).collect::<Vec<_>>());
        }
        // VELO_DEMO_RECORD: the output recorded from the start (end-to-end tests)
        if std::env::var_os("VELO_DEMO_RECORD").is_some() {
            app.toggle_record();
        }
        // VELO_DEMO_OSC=port: OSC on (end-to-end tests)
        if let Some(port) = std::env::var("VELO_DEMO_OSC").ok().and_then(|p| p.parse().ok()) {
            app.settings.osc = osc::Prefs { enabled: true, port, ops: true, ..Default::default() };
        }
        // VELO_DEMO_AUTO_BPM: auto-BPM on (end-to-end tests)
        if std::env::var_os("VELO_DEMO_AUTO_BPM").is_some() {
            app.settings.auto_bpm = true;
        }
        // VELO_DEMO_ISF=file.fs: imported into a scene of its own, wired out (end-to-end tests)
        if let Some(path) = std::env::var_os("VELO_DEMO_ISF").map(PathBuf::from) {
            app.run("scene.add", json!({ "name": "ISF" }));
            app.import_isf(&path);
            if let Some(shader) = app.session.active().and_then(|s| s.nodes.last()).map(|n| n.id.clone()) {
                app.run("node.add", json!({ "kind": "velo.output", "pos": [240.0, 0.0] }));
                if let Some(out) = app.session.active().and_then(|s| s.nodes.last()).map(|n| n.id.clone()) {
                    app.run("edge.connect", json!({ "from": [shader, 0], "to": [out, 0] }));
                }
            }
        }
        // VELO_DEMO_LFO: an LFO in the selected scene, moving its first effect's first parameter
        if std::env::var_os("VELO_DEMO_LFO").is_some()
            && let Some(scene) = app.session.active()
            && let Some(target) = scene.nodes.iter().find(|n| matches!(n.kind.as_str(), "velo.feedback" | "velo.kaleido" | "velo.shapes")).map(|n| n.id.clone())
        {
            app.run("node.add", json!({ "kind": velo_core::LFO, "pos": [0.0, 260.0] }));
            if let Some(lfo) = app.session.active().and_then(|s| s.nodes.last()).map(|n| n.id.clone()) {
                app.run("node.set_param", json!({ "node": lfo, "param": "beats", "value": 2.0 }));
                app.run("mapping.add", json!({ "node": target, "param": "zoom", "source": lfo }));
                app.canvas.selected = vec![lfo];
            }
        }
        // VELO_DEMO_IMAGE=<file or folder>: dropped on the selected scene as an Image node
        if let Some(path) = std::env::var_os("VELO_DEMO_IMAGE") {
            app.import_media(std::path::Path::new(&path));
            // and out: into the Output node
            let ids = app.session.active().and_then(|s| Some((s.nodes.last()?.id.clone(), s.nodes.iter().find(|n| n.kind == "velo.output")?.id.clone())));
            if let Some((image, out)) = ids {
                app.run("edge.connect", json!({ "from": [image, 0], "to": [out, 0] }));
            }
        }
        // VELO_DEMO_NODE=<kind>: a node of that kind put before the Output, selected
        if let Ok(kind) = std::env::var("VELO_DEMO_NODE")
            && let Some(scene) = app.session.active()
            && let Some(out) = scene.nodes.iter().find(|n| n.kind == "velo.output").map(|n| n.id.clone())
        {
            let feeding = scene.wire_into(&out, 0).map(|e| e.from.clone());
            // (VELO_DEMO_PRESET=slug: a Shader or Shader FX running that preset)
            let preset = std::env::var("VELO_DEMO_PRESET").ok().and_then(|slug| velo_engine::PRESETS.iter().chain(&velo_engine::EFFECT_PRESETS).find(|p| p.0 == slug)).map(|p| p.1);
            app.run("node.add", json!({ "kind": kind, "pos": [0.0, 220.0], "code": preset.or_else(|| velo_engine::template(&kind)) }));
            if let Some(new) = app.session.active().and_then(|s| s.nodes.last()).map(|n| n.id.clone()) {
                // only the wires that fit (a signal node takes no picture, but a Probe does)
                let fits = |app: &App, from: (&str, u8), to: (&str, u8)| app.session.active().is_some_and(|s| s.can_connect(from, to).is_ok());
                if let Some((from, port)) = feeding.filter(|(from, port)| fits(&app, (from, *port), (&new, 0))) {
                    app.run("edge.connect", json!({ "from": [from, port], "to": [new, 0] }));
                }
                if fits(&app, (&new, 0), (&out, 0)) {
                    app.run("edge.connect", json!({ "from": [new, 0], "to": [out, 0] }));
                }
                app.canvas.selected = vec![new];
            }
        }
        // VELO_DEMO_PROPS: the selected node's parameters dropped down on the canvas
        if std::env::var_os("VELO_DEMO_PROPS").is_some() {
            app.canvas.props = app.canvas.selected.first().cloned();
        }
        // VELO_DEMO_SPLIT=right|bottom: the canvas split; VELO_DEMO_FLOAT: the inspector floating
        match std::env::var("VELO_DEMO_SPLIT").as_deref() {
            Ok("right") => app.settings.split = Split::Right,
            Ok("bottom") => app.settings.split = Split::Bottom,
            _ => {}
        }
        if std::env::var_os("VELO_DEMO_FLOAT").is_some() {
            app.settings.inspector_floating = true;
        }
        if std::env::var_os("VELO_DEMO_PREFS").is_some() {
            app.show_settings = true;
        }
        // VELO_DEMO_HELP: the shortcut sheet open (screenshots)
        if std::env::var_os("VELO_DEMO_HELP").is_some() {
            app.show_help = true;
        }
        // VELO_DEMO_COMPACT: the scenes as the compact list (screenshots)
        if std::env::var_os("VELO_DEMO_COMPACT").is_some() {
            app.settings.scenes_compact = true;
        }
        // VELO_DEMO_HUD: the frame-time HUD on (screenshots)
        if std::env::var_os("VELO_DEMO_HUD").is_some() {
            app.settings.hud = true;
        }
        // VELO_DEMO_PIN: a window output pinned to a leaning quad with a mask on its left, its
        // projection being adjusted (the preview shows it, handles and all)
        if std::env::var_os("VELO_DEMO_PIN").is_some()
            && let Some(live) = &app.live
        {
            let pin = velo_engine::Projection { corners: [[0.12, 0.08], [0.9, 0.16], [0.82, 0.94], [0.06, 0.86]], masks: vec![vec![[0.0, 0.55], [0.3, 0.6], [0.24, 1.0], [0.0, 1.0]]], soft: 0.01, ..Default::default() };
            app.settings.projections.insert(String::new(), pin);
            let mut s = live.shared.borrow_mut();
            s.requests.push(host::Request::Open(host::Target::Window));
            s.adjust = Some(host::Adjust { selected: Some(1), ..Default::default() });
        }
        // dev and screenshots: a patch to look at (1) or a stress graph of about n nodes
        if let Some(n) = std::env::var("VELO_DEMO_GRAPH").ok().and_then(|v| v.parse().ok()) {
            let mut selected = canvas::demo(&mut app.session, n);
            // VELO_DEMO_MAPPING: Kick moves Kaleido's zoom, selected (a mapped slider to look at)
            if std::env::var_os("VELO_DEMO_MAPPING").is_some()
                && let Some(kaleido) = app.session.active().and_then(|s| s.nodes.iter().find(|n| n.kind == "velo.kaleido")).map(|n| n.id.clone())
            {
                let _ = app.session.run("mapping.add", json!({ "node": kaleido, "param": "zoom", "source": "kick" }));
                // VELO_DEMO_MAPPING=open: its link's popover open too
                if std::env::var("VELO_DEMO_MAPPING").as_deref() == Ok("open")
                    && let Some(source) = app.session.active().and_then(|s| s.node(&kaleido)).and_then(|n| n.mappings.first()).map(|m| m.source.clone())
                {
                    app.canvas.map = Some((kaleido.clone(), source));
                }
                selected = Some(kaleido);
            }
            // VELO_DEMO_SIGNAL: Audio In's bass through a Remap and the beat through an Envelope,
            // the louder of the two (a Math) moving Kaleido's zoom, the Math selected
            if std::env::var_os("VELO_DEMO_SIGNAL").is_some()
                && let Some(kaleido) = app.session.active().and_then(|s| s.nodes.iter().find(|n| n.kind == "velo.kaleido")).map(|n| n.id.clone())
            {
                let mut add = |kind: &str, x: f32, y: f32| {
                    let _ = app.session.run("node.add", json!({ "kind": kind, "pos": [x, y] }));
                    app.session.active().and_then(|s| s.nodes.last()).map(|n| n.id.clone()).unwrap_or_default()
                };
                let (audio, remap) = (add(velo_core::AUDIO, 0.0, 640.0), add(velo_core::REMAP, 260.0, 640.0));
                let (beat, envelope) = (add(velo_core::CLOCK, 0.0, 880.0), add(velo_core::ENVELOPE, 260.0, 880.0));
                let math = add(velo_core::MATH, 520.0, 730.0);
                for (from, port, to, input) in [(&audio, 1, &remap, 0), (&beat, 0, &envelope, 0), (&remap, 0, &math, 0), (&envelope, 0, &math, 1)] {
                    let _ = app.session.run("edge.connect", json!({ "from": [from, port], "to": [to, input] }));
                }
                let _ = app.session.run("node.set_param", json!({ "node": math, "param": "operation", "value": 4.0 }));
                let _ = app.session.run("mapping.add", json!({ "node": kaleido, "param": "zoom", "source": format!("{math}/0") }));
                let _ = app.session.run("node.set_icon", json!({ "node": kaleido, "icon": "🌀" }));
                let _ = app.session.run("scene.set_icon", json!({ "icon": "🔥" }));
                if std::env::var_os("VELO_DEMO_PROPS").is_some() {
                    app.canvas.props = Some(math.clone());
                }
                selected = Some(math.clone());
                // VELO_DEMO_SIGNAL=shared: the chain framed as "Pump" and shared with every
                // scene, the Shared node left in its place selected
                if std::env::var("VELO_DEMO_SIGNAL").as_deref() == Ok("shared") {
                    let chain = [&audio, &remap, &beat, &envelope, &math];
                    let _ = app.session.run("group.add", json!({ "nodes": chain, "name": "Pump" }));
                    let _ = app.session.run("node.share", json!({ "nodes": chain }));
                    selected = app.session.active().and_then(|s| s.nodes.last()).map(|n| n.id.clone());
                }
            }
            // VELO_DEMO_MACROS: named macros driving the patch, variations, bindings; Kaleido
            // selected (its sliders show their macro), MIDI learn on and waiting for Macro 4
            if std::env::var_os("VELO_DEMO_MACROS").is_some()
                && let Some(kaleido) = canvas::demo_macros(&mut app.session)
            {
                selected = Some(kaleido);
                app.learn.on = true;
                app.learn.wait(Target::Macro(3));
                // VELO_DEMO_LOOP with it: Macro 1 loops a bar, Macro 2 records four (their marks)
                if std::env::var_os("VELO_DEMO_LOOP").is_some()
                    && let (Some(live), Some(scene)) = (&mut app.live, app.session.active())
                {
                    for (i, bars) in [(0, 1), (1, 4)] {
                        live.loops.insert((scene.id.clone(), i), looper::Loop::new(bars, live.beats(), scene.macros[i].value));
                    }
                }
            }
            // VELO_DEMO_SURFACES (with VELO_DEMO_GRAPH): a Mapping on a box's three faces, selected, its first surface's
            // top-right corner picked
            if std::env::var_os("VELO_DEMO_SURFACES").is_some() {
                selected = canvas::demo_surfaces(&mut app.session);
                app.canvas.mapping = (0, Some(1));
                // VELO_DEMO_SURFACES=editor: its editor open, a triangle added, the trace running
                if std::env::var("VELO_DEMO_SURFACES").as_deref() == Ok("editor") {
                    (app.canvas.mapping_editor, app.canvas.mapping_outputs) = (selected.clone(), true);
                    for (op, props) in [("surface.add", json!({ "node": selected, "triangle": true })), ("node.set_param", json!({ "node": selected, "param": "trace", "value": 1.0 }))] {
                        app.run(op, props);
                    }
                }
            }
            // VELO_DEMO_SHADER=1|broken: a Shader node's scene, the node selected, its code open
            if let Ok(demo) = std::env::var("VELO_DEMO_SHADER") {
                selected = canvas::demo_shader(&mut app.session, demo == "broken");
                // VELO_DEMO_PRESET=slug: running that preset, its code closed
                let preset = std::env::var("VELO_DEMO_PRESET").ok().and_then(|slug| velo_engine::PRESETS.iter().chain(&velo_engine::EFFECT_PRESETS).find(|p| p.0 == slug));
                match (preset, &selected) {
                    (Some((_, code)), Some(node)) => {
                        let _ = app.session.run("node.set_code", json!({ "node": node, "code": code }));
                    }
                    _ => app.editing.clone_from(&selected),
                }
            }
            // VELO_DEMO_SCENES: a second scene, "Drop", selected while the first goes live; with
            // "armed" it's launched too (on 4 bars: a countdown to look at)
            if let Ok(demo) = std::env::var("VELO_DEMO_SCENES") {
                let intro = app.session.active_scene.clone();
                let _ = app.session.run("scene.rename", json!({ "name": "Intro" }));
                app.demo_drop = canvas::demo_drop(&mut app.session).map(|id| (id, demo == "armed"));
                // the selected scene goes live at start: the first one, then the second is selected
                app.session.active_scene = intro;
                selected = None;
            }
            // a fresh history: undo shouldn't take the demo apart node by node
            let active = app.session.active_scene.take();
            app.session = Session::with_project(app.session.project.clone());
            app.session.active_scene = active;
            app.canvas.selected = selected.into_iter().collect();
            // part of what was opened: closing doesn't ask to save it, or keep it for recovery
            app.saved = app.session.project.clone();
        }
        app.canvas.open_menu = std::env::var_os("VELO_OPEN_NODE_MENU").is_some();
        // the computer's or an app's sound: its tempo leads by default (nobody types a DJ's BPM)
        if matches!(app.settings.audio, live::Input::Computer | live::Input::App { .. }) {
            app.settings.auto_bpm = true;
        }
        // VELO_AUDIO=synth: the test loop instead of a device (tests, screenshots, no permission)
        if let Some(live) = &mut app.live {
            live.audio.listen(live::Audio::first_input(&app.settings.audio));
            live.set_link(app.settings.link);
            live.set_lead(app.settings.lead_ms);
            live.audio.set_lag(app.settings.speaker_ms);
            let mut shared = live.shared.borrow_mut();
            shared.projections.clone_from(&app.settings.projections);
            // (the host opens what's there; a display unplugged since is left out quietly; screenshot runs open none)
            if std::env::var_os("VELO_CAPTURE_TO").is_none() {
                shared.requests.extend(app.settings.outputs.iter().map(|key| host::Request::Open(host::target(key))));
            }
        }
        app
    }

    fn switch_workspace(&mut self, view: Workspace) {
        self.workspace = view;
        self.canvas.menu = None;
        self.canvas.open_menu = false;
        self.chat.focus = view == Workspace::Chat;
    }

    // ---- operators ----------------------------------------------------------

    fn run(&mut self, id: &str, props: Value) {
        let undone = match id {
            "edit.undo" => self.session.undo_label(),
            "edit.redo" => self.session.redo_label(),
            _ => None,
        };
        if let Err(e) = self.session.run(id, props) {
            self.say(Tone::Error, e);
        }
        // back with the edit went the macros the sequence had moved (undoing a macro is about them)
        if undone.is_some_and(|label| !["Set Macro", "Recall Variation", "Randomize Macros"].contains(&label)) {
            self.sequence.set_again();
        }
    }

    fn run_merge(&mut self, id: &str, props: Value, key: &str) {
        if let Err(e) = self.session.run_merge(id, props, key) {
            self.say(Tone::Error, e);
        }
    }

    /// What a frame's widgets asked for, in order: each an operator, its props and, for a drag,
    /// the key that keeps it one undo step.
    fn run_ops(&mut self, ops: Vec<(&'static str, Value, Option<impl AsRef<str>>)>) {
        for (op, props, key) in ops {
            match key {
                Some(key) => self.run_merge(op, props, key.as_ref()),
                None => self.run(op, props),
            }
        }
    }

    /// A toast. Operators' errors arrive in English: they're shown in the interface
    /// language when the catalog has them.
    fn say(&mut self, tone: Tone, msg: impl Into<String>) {
        let msg = msg.into();
        self.toast = Some(shell::Toast::new(tone, i18n::lookup(&msg).map_or(msg, String::from)));
    }

    /// A toast with an Undo on it: `what` comes back in its `acted` when it's clicked.
    fn say_undo(&mut self, msg: impl Into<String>, what: &'static str) {
        self.toast = Some(shell::Toast::new(Tone::Done, msg.into()).with_action(tr!("Undo"), what));
    }

    /// "Label (Ctrl K)" with whatever the keymap binds to `command` right now.
    fn tip(&self, label: &str, command: &str) -> String {
        match self.settings.keymap.label(command) {
            keys if keys.is_empty() => label.to_string(),
            keys => format!("{label} ({keys})"),
        }
    }

    /// What a control does, in a tooltip while the pointer rests on it.
    fn hint(&self, r: &Response, text: impl Into<String>) {
        r.clone().on_hover_text(text.into());
    }

    /// Runs a keymap command (`keymap::COMMANDS`): app actions here, the rest are operators.
    fn command(&mut self, id: &str) {
        match id {
            "app.palette" => self.open_palette(),
            "app.new" => self.request(files::Pending::New),
            "app.open" => self.open_dialog(),
            "app.save" => {
                self.save();
            }
            "app.save_as" => {
                self.save_as();
            }
            "app.import" => self.import_dialog(),
            "app.export" => self.export_dialog(None),
            "app.export_scene" => {
                if let Some(id) = self.session.active_scene.clone() {
                    self.export_dialog(Some(&id));
                }
            }
            "app.preferences" => self.show_settings = !self.show_settings,
            "app.demo" => self.request(files::Pending::Demo),
            "canvas.import_isf" => self.import_isf_dialog(),
            "app.hud" => self.settings.hud ^= true,
            "app.measure" => match self.measure.take() {
                Some(m) => self.measured(m),
                None => self.measure_all(),
            },
            "app.stage_theme" => {
                self.settings.stage ^= true;
                self.theme = self.settings.effective_theme();
                self.restyle = true;
            }
            "app.shortcuts" => self.show_help = !self.show_help,
            "app.specimen" => self.specimen = self.specimen.is_none().then(specimen::Specimen::default),
            "app.rename" => {
                if let Some(scene) = self.session.active() {
                    self.rename = Some(shell::Renaming::new(&scene.id, &scene.name));
                }
            }
            "app.toggle_scenes" if self.workspace == Workspace::Chat => self.chat.scenes_hidden ^= true,
            "app.toggle_scenes" => self.settings.panels.scenes ^= true,
            "app.toggle_inspector" => self.settings.panels.inspector ^= true,
            "app.toggle_sources" => self.settings.panels.sources ^= true,
            "app.chat" if self.workspace == Workspace::Chat => self.chat.focus = true,
            "app.chat" => {
                self.settings.panels.chat ^= true;
                self.chat.focus = self.settings.panels.chat;
            }
            "app.focus" => {
                let p = &mut self.settings.panels;
                if *p == Panels::NONE {
                    *p = self.settings.panels_before_focus.take().unwrap_or_default();
                } else {
                    self.settings.panels_before_focus = Some(*p);
                    *p = Panels::NONE;
                }
            }
            "stage.preview" => self.settings.hide_preview ^= true,
            "app.split" => {
                self.settings.split = match self.settings.split {
                    Split::Off => Split::Right,
                    Split::Right => Split::Bottom,
                    Split::Bottom => Split::Off,
                };
                // back from a split, the picture comes back in its card (picking the split in
                // the preview menu had hidden it)
                if self.settings.split == Split::Off {
                    self.settings.hide_preview = false;
                }
            }
            "app.float_inspector" => {
                self.settings.inspector_floating ^= true;
                self.settings.panels.inspector = true;
            }
            "stage.learn" => {
                let on = !self.learn.on;
                self.learn.stop();
                self.learn.on = on;
            }
            "stage.tap" => {
                // a hand on the tempo locks it, as the tempo menu's Tap does
                self.settings.auto_bpm = false;
                if let Some(live) = &self.live {
                    live.tap();
                }
            }
            "stage.blackout" => {
                if let Some(live) = &mut self.live {
                    live.set_blackout(!live.blackout);
                }
            }
            "stage.freeze" => {
                if let Some(live) = &mut self.live {
                    live.set_freeze(!live.frozen);
                }
            }
            "stage.pattern" => {
                if let Some(live) = &mut self.live {
                    live.set_pattern(!live.pattern);
                }
            }
            "stage.record" => self.toggle_record(),
            "stage.still" => self.save_still(),
            "stage.replay" => self.save_replay(),
            "stage.keep_replay" => self.toggle_replay(),
            "stage.adjust" => {
                let open = self.live.as_ref().map(|live| {
                    let mut s = live.shared.borrow_mut();
                    match (s.adjust.is_some(), !s.outputs.is_empty()) {
                        (true, _) => s.finish(true),
                        (false, true) => s.adjust = Some(host::Adjust::default()),
                        (false, false) => return false,
                    }
                    true
                });
                if open == Some(false) {
                    self.say(Tone::Error, tr!("Open an output first: its projection is adjusted on it"));
                }
            }
            "stage.lights" => self.lights.open ^= true,
            "stage.layers" => self.layers_open ^= true,
            "stage.check" => self.check.open ^= true,
            "stage.launch" => {
                if let Some(scene) = self.session.active_scene.clone() {
                    self.launch(&scene);
                }
            }
            "stage.auto" => {
                // back to playing by itself: the autopilot on, every layer on, and off a scene
                // launched by hand that the autopilot leaves alone
                self.settings.autopilot.on = true;
                if let Some(live) = &mut self.live {
                    live.off.clear();
                }
                if self.held_by_hand() && !self.sequence_leads() {
                    self.turn(None);
                }
            }
            "stage.sequence" => self.toggle_sequence(),
            "stage.hold" => self.sequence.hold = !self.sequence.hold && !self.session.project.sequence.steps.is_empty(),
            // a drop by hand, heard or not: the next scene at once, through white
            "stage.drop" => self.turn(Some(Launch { transition: Transition::Flash, duration: 1.0, quantize: Quantize::Off })),
            id if id.starts_with("stage.scene_") => {
                let n: usize = id["stage.scene_".len()..].parse().unwrap_or(0);
                if let Some(scene) = n.checked_sub(1).and_then(|i| self.session.project.scenes.get(i)).map(|s| s.id.clone()) {
                    self.launch(&scene);
                }
            }
            "canvas.add" => self.canvas.open_menu = true,
            "canvas.find" => self.canvas.find.get_or_insert_default().refocus(),
            "canvas.home" => self.canvas.zoom_to = Some(canvas::ZoomTo::Fit),
            "canvas.zoom_selection" => self.canvas.zoom_to = Some(canvas::ZoomTo::Selection),
            "canvas.zoom_100" => self.canvas.zoom_to = Some(canvas::ZoomTo::Level(1.0)),
            "canvas.zoom_in" => self.canvas.zoom_to = Some(canvas::ZoomTo::In),
            "canvas.zoom_out" => self.canvas.zoom_to = Some(canvas::ZoomTo::Out),
            "canvas.select_all" => self.select_all_nodes(),
            "canvas.toggle" => self.toggle_nodes(),
            "canvas.duplicate" => self.duplicate_nodes(),
            "canvas.copy" => {
                self.copy_nodes();
            }
            "canvas.cut" => self.cut_nodes(),
            "canvas.paste" => self.canvas.paste = true,
            // the selected nodes framed together under a name (its title's typed on the canvas)
            "canvas.group" if !self.canvas.selected.is_empty() => self.run("group.add", json!({ "nodes": self.canvas.selected })),
            "canvas.delete" => self.delete_selection(),
            _ => self.run(id, json!({})),
        }
    }

    /// Puts a scene on the output with its launch settings (on its boundary, once built).
    fn launch(&mut self, scene: &str) {
        if let (Some(live), Some(scene)) = (&mut self.live, self.session.project.scene(scene)) {
            live.launch(scene);
        }
    }

    /// A scene left out of the autopilot is on the output: launched by hand, it stays until the
    /// autopilot is asked back (`stage.auto`) or another scene is launched.
    fn held_by_hand(&self) -> bool {
        let live = self.live.as_ref().and_then(|l| l.live_scene());
        live.and_then(|id| self.session.project.scene(id)).is_some_and(|s| s.manual && s.layer == Layer::Scene)
    }

    /// The autopilot's next scene (any but the one out) launched now, `launch`'s way or its own,
    /// whether the autopilot is on or not; its next turn counts from here.
    fn turn(&mut self, launch: Option<Launch>) {
        if self.sequence_leads() {
            return self.skip_block(launch);
        }
        let hz = self.output_hz();
        let Some(live) = &mut self.live else { return };
        let random = (live.beats() * 7919.0).fract().abs();
        let Some(id) = next_turn(&self.session.project.scenes, live.live_scene(), Some(random), &self.settings.scene_costs, hz) else { return };
        let Some(scene) = self.session.project.scene(&id) else { return };
        match launch {
            Some(launch) => live.launch_with(scene, launch),
            None => live.launch(scene),
        }
        self.pilot.next = None;
    }

    /// A dialog or menu has the keyboard.
    fn modal(&self) -> bool {
        self.palette.is_some() || self.pending.is_some() || self.recovery.is_some() || self.rename.is_some() || self.show_help || self.check.open || self.canvas.menu.is_some()
    }

    // ---- input --------------------------------------------------------------

    fn handle_keys(&mut self, ctx: &egui::Context) {
        let typing = ctx.text_edit_focused(); // a focused button or knob still lets shortcuts through
        if typing || self.modal() || self.show_settings {
            self.space = None;
            return; // typing in a field or a dialog is open
        }
        // Esc leaves MIDI learn first (the canvas' Esc deselects)
        if (self.learn.on || self.learn.target.is_some()) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.learn.stop();
        }
        if self.assigning.is_some() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.assigning = None;
        }
        if self.measure.is_some() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.command("app.measure");
        }
        // the canvas' keys: bare ones (Tab, H, Delete…) where it has the keyboard, chords
        // (Cmd/Ctrl+A, Shift+1…) wherever it shows, as in Figma
        let canvas = self.canvas_keys(ctx);
        let shown = self.session.active().is_some();
        // the keymap; exact modifiers, so Ctrl+K never fires for Ctrl+Shift+K
        let bindings = self.settings.keymap.bindings();
        let (mut fired, mut keys) = (Vec::new(), Vec::new());
        // Space is shared (docs/product.md §7.6): held with a drag it pans the canvas; a tap
        // fires its binding when it's let go
        const TAP: f64 = 0.35;
        let (now, pressing) = ctx.input(|i| (i.time, i.pointer.any_down()));
        let mut space = self.space.map(|(at, used)| (at, used || pressing));
        let ours = |id: &str, k: &egui::KeyboardShortcut| self.workspace.accepts(id) && (!id.starts_with("canvas.") || canvas || (shown && !k.modifiers.is_none()));
        ctx.input_mut(|i| {
            i.events.retain(|e| match e {
                Event::Key { key, physical_key, pressed, repeat: false, modifiers } => {
                    let key = keymap::chord_key(*key, *physical_key, *modifiers);
                    if key == egui::Key::Space && modifiers.is_none() {
                        if *pressed {
                            space = Some((now, false));
                            return false;
                        }
                        if !space.take().is_some_and(|(at, used)| !used && now - at < TAP) {
                            return false;
                        }
                    } else if !*pressed {
                        return true;
                    }
                    // the project's keys come before the keymap's (docs/control.md §3): a key a
                    // control waits to learn, or one a binding has, runs no command
                    if modifiers.is_none() && self.takes_key(key) {
                        keys.push(key);
                        return false;
                    }
                    let found = bindings.iter().find(|(id, k)| keymap::fires(key, *modifiers, k) && ours(id, k));
                    match found {
                        Some(&(id, _)) => {
                            fired.push(id);
                            false
                        }
                        None => true,
                    }
                }
                // egui sends Cmd+C, X and V as the clipboard's events, not keys: they fire what
                // those chords are bound to, and stay for whatever else reads them (a label's text)
                Event::Copy | Event::Cut | Event::Paste(_) | Event::PasteImage(_) => {
                    let key = match e {
                        Event::Copy => egui::Key::C,
                        Event::Cut => egui::Key::X,
                        _ => egui::Key::V,
                    };
                    fired.extend(bindings.iter().find(|(id, k)| keymap::fires(key, egui::Modifiers::COMMAND, k) && ours(id, k)).map(|&(id, _)| id));
                    true
                }
                _ => true,
            })
        });
        self.space = space;
        for key in keys {
            self.key_press(key, now);
        }
        for id in fired {
            // where there's no scene to select, its key is the transport's, as in every editor
            self.command(if id == "stage.launch" && self.workspace == Workspace::Timeline { "stage.sequence" } else { id });
        }
    }

    // ---- regions (docs/product.md §7.1) -------------------------------------

    /// Scenes, as cards: LIVE on the one going out, a countdown on a launch; number keys
    /// launch them.
    fn scenes_rail(&mut self, ui: &mut egui::Ui) {
        let t = self.theme.clone();
        let chat = self.workspace == Workspace::Chat;
        // along the top or the bottom: a strip of cards side by side, not a list
        let strip = ui.max_rect().width() > 2.0 * ui.max_rect().height();
        kit::region(ui);
        kit::bar(ui, &t, |ui| {
            let title = ui.max_rect();
            kit::heading(ui, &t, icons::STACK, tr!("SCENES"));
            kit::right(ui, |ui| {
                if kit::icon_button(ui, &t, self.dock_edge(dock::Pane::Scenes).caret(), &self.tip(tr!("Hide scenes"), "app.toggle_scenes"), false).clicked() {
                    self.command("app.toggle_scenes");
                }
                if !chat {
                    if kit::icon_button(ui, &t, icons::STACK, &self.tip(tr!("Layers: what stays over and under the scene on air"), "stage.layers"), self.layers_open).clicked() {
                        self.command("stage.layers");
                    }
                    self.autopilot_button(ui, &t, false);
                    // cards with their pictures large, or slim rows: more of them in view
                    let compact = self.settings.scenes_compact;
                    let (icon, tip) = if compact { (icons::SQUARES_FOUR, tr!("Show the scenes as cards")) } else { (icons::LIST_BULLETS, tr!("Show the scenes as a compact list")) };
                    if !strip && kit::icon_button(ui, &t, icon, tip, false).clicked() {
                        self.settings.scenes_compact = !compact;
                    }
                }
                // a new scene: empty, or from a template
                let plus = kit::icon_button(ui, &t, icons::PLUS, &self.tip(tr!("New scene"), "scene.add"), false);
                kit::menu(&t, &plus).width(300.0).show(|ui| {
                    if ui.button(format!("{}  {}", icons::PLUS, tr!("Empty scene"))).clicked() {
                        self.run("scene.add", json!({}));
                    }
                    ui.separator();
                    kit::menu_title(ui, &t, tr!("FROM A TEMPLATE"));
                    for template in &templates::TEMPLATES {
                        let r = ui.button(format!("{}  {}", icons::WAVE_SINE, i18n::t(template.name))).on_hover_text(i18n::t(template.description));
                        if r.clicked() {
                            if let Err(e) = templates::add(&mut self.session, template, Some("template")) {
                                self.say(Tone::Error, e);
                            }
                            self.session.close_merge();
                        }
                    }
                    ui.separator();
                    self.shelf_menu(ui, &t, plus.clicked());
                });
                dock::Pane::Scenes.handle(ui, title.with_max_x(ui.available_rect_before_wrap().right()));
            });
        });
        let scenes = self.session.project.scenes.clone();
        let active = self.session.active_scene.clone();
        // none yet: a hand of ghost cards, what a scene is, and the button to make one
        if scenes.is_empty() {
            if chat || strip {
                ui.add_space(t.pad);
                ui.vertical_centered(|ui| {
                    kit::hint(ui, &t, tr!("No scenes yet"));
                    if !chat && kit::button(ui, &t, Some(icons::PLUS), tr!("New scene"), false).clicked() {
                        self.run("scene.add", json!({}));
                    }
                });
                return;
            }
            let area = ui.available_rect_before_wrap().shrink2(egui::vec2(t.pad * 1.5, 0.0));
            let spread = ui.rect_contains_pointer(ui.max_rect());
            ui.scope_builder(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.add_space((area.height() * 0.4 - 130.0).max(t.pad * 2.0));
                widgets::scene_deck(ui, &t, spread);
                ui.add_space(t.pad);
                ui.label(RichText::new(tr!("No scenes yet")).size(t.text_lg).color(t.fg_text));
                ui.label(RichText::new(tr!("A scene is one look of your show, launched by its number key.")).font(t.small()).color(t.fg_muted));
                ui.add_space(t.pad);
                if kit::button(ui, &t, Some(icons::PLUS), tr!("New scene"), false).clicked() {
                    self.run("scene.add", json!({}));
                }
            });
            return;
        }
        // the shared signals over the scenes or beside them, still while the scenes scroll
        let mut rest = ui.available_rect_before_wrap();
        if !chat {
            let mut button = rest;
            if strip {
                button.max.x = rest.left() + 132.0;
                rest.min.x = button.max.x;
            } else {
                button.max.y = rest.top() + t.bar_h;
                rest.min.y = button.max.y;
            }
            self.shared_signals(ui, &t, active.as_deref(), button, strip);
        }
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(rest));
        if strip {
            kit::scroll_row(ui, &t, "scenes strip", |ui| {
                let height = ui.available_height();
                // each the canvas' 16:9, as tall as the strip
                let size = egui::vec2((height * 16.0 / 9.0).round(), height);
                let cards: Vec<egui::Rect> = scenes.iter().enumerate().map(|(i, scene)| ui.allocate_ui(size, |ui| self.scene_card(ui, &t, i, scene, active.as_ref() == Some(&scene.id), scenes.len(), Some(height))).inner).collect();
                self.scene_drop(ui, &t, &scenes, &cards, true);
            });
            return;
        }
        kit::scroll(ui, &t, "scenes", true, t.bg_panel, |ui| {
            ui.spacing_mut().item_spacing.y = if chat || self.settings.scenes_compact { 2.0 } else { t.gap * 1.5 };
            let cards: Vec<egui::Rect> = scenes.iter().enumerate().map(|(i, scene)| self.scene_card(ui, &t, i, scene, active.as_ref() == Some(&scene.id), scenes.len(), None)).collect();
            self.scene_drop(ui, &t, &scenes, &cards, false);
        });
    }

    /// The shared signals' button: not a scene (never launched, layered or in the autopilot),
    /// their canvas the place for what every scene reads of the music.
    fn shared_signals(&mut self, ui: &mut egui::Ui, t: &Theme, active: Option<&str>, rect: egui::Rect, upright: bool) {
        let signals = self.session.project.shared.nodes.iter().filter(|n| velo_core::shareable(&n.kind)).count();
        let r = widgets::shared_button(ui, t, rect, upright, active == Some(velo_core::SHARED), signals);
        self.hint(&r, tr!("Signal nodes that run once for the whole show: every scene can map their outputs (the deck's sources). Click to edit them"));
        if r.clicked() {
            self.run("scene.select", json!({ "scene": velo_core::SHARED }));
        }
    }

    /// A scene card dragged over the list (or along the `strip`): a line where it would land, the
    /// move on release.
    fn scene_drop(&mut self, ui: &egui::Ui, t: &Theme, scenes: &[Arc<Scene>], cards: &[egui::Rect], strip: bool) {
        let Some(drag) = egui::DragAndDrop::payload::<widgets::SceneDrag>(ui.ctx()) else { return };
        let Some(from) = scenes.iter().position(|s| s.id == drag.0) else { return };
        if let Some(to) = widgets::drop_place(ui, t, from, cards, strip) {
            self.run("scene.move", json!({ "scene": drag.0, "to": to }));
        }
    }

    /// One scene's card, dragged by its body to another place; where it is. `height`: the strip's,
    /// always a card there.
    #[allow(clippy::too_many_arguments)]
    fn scene_card(&mut self, ui: &mut egui::Ui, t: &Theme, i: usize, scene: &Scene, active: bool, count: usize, height: Option<f32>) -> egui::Rect {
        // LIVE pulses with the beat; a launch counts down to its boundary
        let layer = (scene.layer != Layer::Scene).then(|| (scene.layer == Layer::Top, self.live.as_ref().is_none_or(|l| !l.off.contains(&scene.id))));
        // its GPU cost as last measured here, when it's more than the output's frames leave it
        let hz = self.output_hz();
        let cost = self.settings.scene_costs.get(&scene.id).copied().filter(|&ms| heavy(ms, hz));
        let state = match &self.live {
            Some(l) => widgets::CardState {
                selected: active,
                live: (l.live_scene() == Some(scene.id.as_str())).then(|| if t.disable_effects { 0. } else { l.clock()[1] }),
                armed: l.armed(&scene.id),
                shot: l.shot(&scene.id),
                layer,
                heavy: cost.is_some(),
                height,
                note: None,
            },
            None => widgets::CardState { selected: active, layer, heavy: cost.is_some(), height, ..Default::default() },
        };
        // the card itself drags (a drag-only widget over it would eat its clicks)
        let compact = height.is_none() && (self.workspace == Workspace::Chat || self.settings.scenes_compact);
        let draw = if compact { widgets::scene_row } else { widgets::scene_card };
        let resp = draw(ui, t, i, &scene.name, &scene.icon, widgets::hue_of(&scene.id), state).interact(egui::Sense::drag());
        // Toggle a layer without selecting it or interrupting the live scene.
        if let Some((_, on)) = layer {
            let at = resp.rect.right_center() - egui::vec2(17., if compact { 0. } else { resp.rect.height() * 0.5 - 18. });
            let eye = egui::Rect::from_center_size(at, egui::Vec2::splat(25.));
            let toggle = ui.interact(eye, resp.id.with("layer visibility"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if on { tr!("Turn off") } else { tr!("Turn on") });
            let ink = if on || toggle.hovered() { t.fg_text } else { t.fg_muted };
            ui.painter().rect_filled(eye, 7, if toggle.hovered() { t.bg_control } else { t.bg_base.gamma_multiply(0.8) });
            kit::icon_at(ui.painter(), at, icons::EYE, 15., ink);
            if !on {
                ui.painter().line_segment([at - egui::vec2(6., 6.), at + egui::vec2(6., 6.)], egui::Stroke::new(1.5, ink));
            }
            if toggle.clicked() {
                self.launch(&scene.id);
                return resp.rect;
            }
        }
        if resp.drag_started() {
            egui::DragAndDrop::set_payload(ui.ctx(), widgets::SceneDrag(scene.id.clone()));
        }
        if resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        let rect = resp.rect;
        let hint = tr!("Click to select · its number key launches it · drag to reorder · double-click to rename · right-click for more");
        match cost {
            Some(ms) => self.hint(
                &resp,
                format!(
                    "{}\n{hint}",
                    tr!("Heavy here: {} ms of GPU work a frame when last edited or measured, of the {} ms a frame lasts at {} Hz: it may drop frames", format!("{ms:.1}"), format!("{:.1}", 1000.0 / hz), format!("{hz:.0}"))
                ),
            ),
            None => self.hint(&resp, hint),
        }
        let target = Target::LaunchScene(i);
        if self.learnable(ui, &resp, &target) {
            return rect;
        }
        if resp.clicked() && !active {
            self.run("scene.select", json!({ "scene": scene.id }));
            self.chat.focus = self.workspace == Workspace::Chat;
        }
        if resp.double_clicked() {
            self.rename = Some(shell::Renaming::new(&scene.id, &scene.name));
        }
        kit::context_menu(t, &resp).show(|ui| {
            if ui.button(format!("{}  {}", icons::PLAY, tr!("Launch"))).clicked() {
                self.launch(&scene.id);
            }
            if ui.button(format!("{}  {}", icons::PENCIL_SIMPLE, tr!("Rename…"))).clicked() {
                self.rename = Some(shell::Renaming::new(&scene.id, &scene.name));
            }
            if ui.button(format!("{}  {}", icons::COPY, tr!("Duplicate"))).clicked() {
                self.run("scene.duplicate", json!({ "scene": scene.id }));
            }
            ui.menu_button(format!("{}  {}", icons::ARROWS_DOWN_UP, tr!("Move")), |ui| {
                let last = count - 1;
                for (label, to, can) in [(tr!("To the top"), 0, i > 0), (tr!("Up"), i.saturating_sub(1), i > 0), (tr!("Down"), i + 1, i < last), (tr!("To the bottom"), last, i < last)] {
                    if ui.add_enabled(can, egui::Button::new(label)).clicked() {
                        self.run("scene.move", json!({ "scene": scene.id, "to": to }));
                    }
                }
            });
            if ui.button(format!("{}  {}", icons::FLOPPY_DISK, tr!("Export as a project…"))).on_hover_text(tr!("One file with this scene and its media, to share or to start a show from")).clicked() {
                self.export_dialog(Some(&scene.id));
            }
            if ui.button(format!("{}  {}", icons::BOOKMARK_SIMPLE, tr!("Keep in My scenes"))).on_hover_text(tr!("With its files, for every show: it's in the + of the scenes")).clicked() {
                self.keep_scene(ui.ctx(), &scene.id);
            }
            // a layer: always over or under whichever scene goes out
            ui.menu_button(format!("{}  {}", icons::STACK, tr!("Layer")), |ui| {
                let roles = [(Layer::Scene, tr!("A scene, launched like the others")), (Layer::Top, tr!("Always on top")), (Layer::Bottom, tr!("Always underneath"))];
                for (layer, label) in roles {
                    if kit::menu_tick(ui, t, scene.layer == layer, label).clicked() {
                        self.run("scene.set_layer", json!({ "scene": scene.id, "layer": layer }));
                        ui.close();
                    }
                }
                if scene.layer != Layer::Scene {
                    ui.separator();
                    kit::menu_title(ui, t, tr!("BLEND"));
                    let blends = [(LayerBlend::Over, tr!("Over, through its transparency")), (LayerBlend::Add, tr!("Add")), (LayerBlend::Screen, tr!("Screen: lights on black")), (LayerBlend::Multiply, tr!("Multiply: darks on white"))];
                    for (blend, label) in blends {
                        if kit::menu_tick(ui, t, scene.blend == blend, label).clicked() {
                            self.run("scene.set_layer", json!({ "scene": scene.id, "blend": blend }));
                            ui.close();
                        }
                    }
                }
            });
            if scene.layer == Layer::Scene && kit::menu_tick(ui, t, !scene.manual, tr!("In the autopilot")).clicked() {
                self.run("scene.set_autopilot", json!({ "scene": scene.id, "on": scene.manual }));
            }
            // what every scene costs this computer, for the cards' HEAVY HERE and the autopilot
            let measure = if self.measure.is_some() { tr!("Stop measuring") } else { tr!("Measure every scene") };
            let keys = self.settings.keymap.keys("app.measure").first().map(keymap::text).unwrap_or_default();
            if ui.add(egui::Button::new(format!("{}  {measure}", icons::GAUGE)).shortcut_text(keys)).on_hover_text(tr!("Each scene in the editor for a second or two, timed on this GPU; the output goes on as it is")).clicked() {
                self.command("app.measure");
            }
            ui.menu_button(format!("{}  {}", if scene.icon.is_empty() { "✨" } else { scene.icon.as_str() }, tr!("Icon")), |ui| {
                if let Some(icon) = widgets::emoji_grid(ui, &scene.icon) {
                    self.run("scene.set_icon", json!({ "scene": scene.id, "icon": icon }));
                    ui.close();
                }
            });
            // a whole scene gone: held, not clicked
            if kit::hold_button(ui, t, Some(icons::TRASH), tr!("Hold to delete"), tr!("Deleted"), 0.8) {
                self.run("scene.remove", json!({ "scene": scene.id }));
            }
            ui.separator();
            self.learn_items(ui, &target);
        });
        rect
    }

    /// The middle of the window, between the floating panels: the node canvas shows through
    /// (it's drawn under everything), or the layers' empty state. A floating toolbar, Figma
    /// UI3's, names the scene and switches the view.
    /// The split canvas' two parts (the nodes', the picture's), from the center as it was last
    /// frame; none unsplit.
    fn split_panes(&self) -> Option<(egui::Rect, egui::Rect)> {
        let view = self.center_rect?;
        let share = if self.settings.split_share > 0.0 { self.settings.split_share } else { 0.4 };
        match self.settings.split {
            Split::Off => None,
            Split::Right => {
                let x = (view.right() - view.width() * share).round();
                Some((egui::Rect::from_min_max(view.min, egui::pos2(x, view.bottom())), egui::Rect::from_min_max(egui::pos2(x, view.top()), view.max)))
            }
            Split::Bottom => {
                let y = (view.bottom() - view.height() * share).round();
                Some((egui::Rect::from_min_max(view.min, egui::pos2(view.right(), y)), egui::Rect::from_min_max(egui::pos2(view.left(), y), view.max)))
            }
        }
    }

    /// The split canvas' picture: the scene going out, whole, under a bar saying what it is;
    /// its inner edge drags to share the canvas differently.
    fn picture_pane(&mut self, ui: &mut egui::Ui, t: &Theme, pane: egui::Rect) {
        let painter = ui.painter_at(pane);
        painter.rect_filled(pane, 0, t.bg_base);
        let right = self.settings.split == Split::Right;
        let edge =
            if right { egui::Rect::from_min_max(pane.min - egui::vec2(3.0, 0.0), egui::pos2(pane.left() + 3.0, pane.bottom())) } else { egui::Rect::from_min_max(pane.min - egui::vec2(0.0, 3.0), egui::pos2(pane.right(), pane.top() + 3.0)) };
        let drag = ui.interact(edge, Id::unique("split-edge"), egui::Sense::drag());
        let hot = drag.hovered() || drag.dragged();
        if right {
            painter.vline(pane.left(), pane.y_range(), egui::Stroke::new(if hot { 2.0 } else { 1.0 }, if hot { t.accent } else { t.line }));
        } else {
            painter.hline(pane.x_range(), pane.top(), egui::Stroke::new(if hot { 2.0 } else { 1.0 }, if hot { t.accent } else { t.line }));
        }
        if hot {
            ui.ctx().set_cursor_icon(if right { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::ResizeVertical });
        }
        if let (Some(p), Some(view)) = (drag.interact_pointer_pos().filter(|_| drag.dragged()), self.center_rect) {
            let share = if right { (view.right() - p.x) / view.width() } else { (view.bottom() - p.y) / view.height() };
            self.settings.split_share = share.clamp(0.15, 0.85);
        }
        let name = self.session.active().map(|s| s.name.clone()).unwrap_or_default();
        let on_air = self.live.as_ref().is_none_or(|l| l.live_scene() == self.session.active().map(|s| s.id.as_str()));
        let bar = egui::Rect::from_min_size(pane.min, egui::vec2(pane.width(), t.control_h + 2. * t.pad));
        let (what, color) = if on_air { (tr!("LIVE"), t.accent) } else { (tr!("PREVIEW"), t.fg_muted) };
        let label = painter.text(bar.left_center() + egui::vec2(t.pad, 0.0), egui::Align2::LEFT_CENTER, what, Theme::mono(t.text_xs), color);
        kit::fit_text(&painter, label.right_center() + egui::vec2(t.gap, 0.0), egui::Align2::LEFT_CENTER, format!("· {name}"), t.small(), t.fg_text, bar.right() - label.right() - 2. * t.pad - t.control_h);
        let close = egui::Rect::from_center_size(bar.right_center() - egui::vec2(t.pad + t.control_h / 2.0, 0.0), egui::Vec2::splat(t.control_h));
        if ui.put(close, |ui: &mut egui::Ui| kit::icon_button(ui, t, icons::X, tr!("Hide the preview"), false)).clicked() {
            self.settings.split = Split::Off;
            self.settings.hide_preview = true;
        }
        self.paint_preview(ui, t, egui::Rect::from_min_max(egui::pos2(pane.left(), bar.bottom()), pane.max));
    }

    fn paint_preview(&self, ui: &egui::Ui, t: &Theme, pane: egui::Rect) {
        let painter = ui.painter_at(pane);
        let area = pane.shrink(t.pad);
        let c = self.session.project.canvas;
        let aspect = c.width.max(1) as f32 / c.height.max(1) as f32;
        let size = if area.width() / area.height().max(1.0) > aspect { egui::vec2(area.height() * aspect, area.height()) } else { egui::vec2(area.width(), area.width() / aspect) };
        let rect = egui::Rect::from_center_size(area.center(), size);
        match self.live.as_ref().and_then(live::Live::picture) {
            Some(id) => egui::Image::new((id, size)).corner_radius(t.radius_sm).tint(t.picture_tint()).paint_at(ui, rect),
            None => {
                painter.rect_filled(rect, t.radius_sm, t.bg_field);
                kit::fit_text(&painter, rect.center(), egui::Align2::CENTER_CENTER, tr!("Nothing goes out yet"), t.small(), t.fg_muted, rect.width());
            }
        }
    }

    fn center(&mut self, ui: &mut egui::Ui) {
        let t = self.theme.clone();
        let whole = ui.max_rect();
        self.center_rect = Some(whole);
        // split: the picture's part, then the inspector docked at the nodes' edge
        let mut view = whole;
        if let Some((nodes, picture)) = self.split_panes() {
            self.picture_pane(ui, &t, picture);
            view = nodes;
            if self.inspector_inside_split() {
                let column = egui::Rect::from_min_max(egui::pos2(view.right() - 268.0, view.top()), view.max);
                ui.painter().rect_filled(column, 0, t.bg_panel);
                ui.painter().vline(column.left(), column.y_range(), egui::Stroke::new(1.0, t.line));
                let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(column.shrink2(egui::vec2(0.0, 0.0))));
                inner.set_clip_rect(column);
                kit::docked(&mut inner, |ui| self.inspector(ui));
                view.max.x = column.left();
            }
        }
        self.canvas.view = Some(view);
        if self.settings.hud {
            self.hud(ui.ctx(), &t, view);
        }
        let Some(name) = self.session.active().map(|s| s.name.clone()) else {
            kit::empty_state(ui, &t, icons::STACK, tr!("No scene selected"), tr!("Add a scene on the left to start."));
            return;
        };
        self.canvas.covered = None;
        // a canvas squeezed between the panels keeps room to work: the card (184 wide at least)
        // would cover all of it
        if !self.settings.hide_preview && self.settings.split == Split::Off && view.width() >= 300.0 {
            self.preview_card(ui.ctx(), &t, view);
        }
        // A side chat and both rails can leave less than a full toolbar's width.
        let compact = view.width() < 254.0;
        let mut t = t;
        if compact {
            t.control_h = ((view.width() - 2.0 * t.pad - 2.0 * t.gap - 2.0) / 7.0).clamp(18.0, t.control_h);
        }
        let (at, align) = if view.width() < 820.0 { (view.left_bottom() + egui::vec2(t.pad, -t.pad), egui::Align2::LEFT_BOTTOM) } else { (view.center_bottom() - egui::vec2(0.0, t.pad), egui::Align2::CENTER_BOTTOM) };
        kit::pill(ui.ctx(), &t, "toolbar", at, align, |ui| {
            if compact {
                ui.spacing_mut().item_spacing.x = 0.0;
            } else {
                ui.add_space(t.pad - t.gap);
            }
            let max_name = (view.width() - 645.0).clamp(0.0, 130.0);
            if max_name > 26.0 {
                let w = ui.painter().layout_no_wrap(name.clone(), t.body(), t.fg_text).size().x.min(max_name);
                let (r, _) = ui.allocate_exact_size(egui::vec2(w, t.control_h), egui::Sense::hover());
                kit::fit_text(ui.painter(), r.left_center(), egui::Align2::LEFT_CENTER, &name, t.body(), t.fg_text, w);
                kit::vsep(ui, &t);
            }
            if kit::icon_button(ui, &t, icons::PLUS, &self.tip(tr!("Add a node"), "canvas.add"), false).clicked() {
                self.canvas.open_menu = true;
            }
            let split = self.settings.split != Split::Off;
            if kit::icon_button(ui, &t, icons::SQUARE_SPLIT_HORIZONTAL, &self.tip(tr!("Split the canvas: the picture beside the nodes, under them, or off"), "app.split"), split).clicked() {
                self.command("app.split");
            }
            if kit::icon_button(ui, &t, icons::CROSSHAIR, &self.tip(tr!("Zoom to fit"), "canvas.home"), false).clicked() {
                self.canvas.zoom_to = Some(canvas::ZoomTo::Fit);
            }
            if kit::icon_button(ui, &t, icons::TREE_STRUCTURE, tr!("Arrange the nodes"), false).clicked() {
                self.canvas.arrange = true;
            }
            let tie = self.canvas.tie_tool;
            if kit::icon_button(ui, &t, icons::GIT_MERGE, tr!("Tie cables: drag a line across them (or Alt+drag any time)"), tie).clicked() {
                self.canvas.tie_tool = !tie;
            }
            let circuit = self.settings.circuit_cables;
            if kit::icon_button(ui, &t, icons::PATH, if circuit { tr!("Cables as soft curves") } else { tr!("Cables as traces: straight runs and 45° turns, to lay out by their bends") }, circuit).clicked() {
                self.settings.circuit_cables = !circuit;
            }
            let hidden = self.canvas.hidden;
            if kit::icon_button(ui, &t, icons::EYE, if hidden { tr!("Show the nodes") } else { tr!("Hide the nodes: the picture alone") }, hidden).clicked() {
                self.canvas.hidden = !hidden;
            }
        });
    }

    /// The autopilot's button: lit while it plays, its settings in a popover.
    fn autopilot_button(&mut self, ui: &mut egui::Ui, t: &Theme, deck: bool) {
        // the scenes that can hold the silence, and the one that does
        let scenes: Vec<(String, String)> = self.session.project.scenes.iter().filter(|s| s.layer == Layer::Scene).map(|s| (s.id.clone(), s.name.clone())).collect();
        let silence = self.session.project.scenes.iter().position(|s| s.silence && s.layer == Layer::Scene).and_then(|i| scenes.iter().position(|(id, _)| *id == self.session.project.scenes[i].id));
        let mut pick = None;
        let leads = self.sequence_leads();
        let a = &mut self.settings.autopilot;
        let tip = match (a.on, a.timed) {
            (false, _) => tr!("Autopilot: off").to_string(),
            _ if leads => tr!("Autopilot: the timeline").to_string(),
            (true, false) => tr!("Autopilot: a scene every {} bars", a.bars),
            (true, true) => tr!("Autopilot: a scene every {}", clock(a.seconds)),
        };
        // in the deck its title has the plane and its switch says it's on
        let (icon, lit) = if deck { (icons::SLIDERS_HORIZONTAL, false) } else { (icons::AIRPLANE_TILT, a.on) };
        let r = kit::icon_button(ui, t, icon, &tip, lit);
        let popup = egui::Popup::from_toggle_button_response(&r).frame(kit::popover_frame(ui.ctx(), t)).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(260.0);
        popup.show(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(t.gap * 2.0, t.gap * 2.0);
            kit::setting(ui, t, tr!("Autopilot"), tr!("Launches another scene by itself, each its own way"), |ui| kit::switch(ui, t, &mut a.on, tr!("Autopilot")));
            kit::label(ui, t, tr!("Order"));
            a.order(ui, t);
            if a.sequence && !leads {
                kit::hint(ui, t, tr!("The timeline is empty: add scenes to it in its tab"));
            }
            // on the music's bars, or on the clock (the sequence's blocks have their own)
            if !leads {
                kit::label(ui, t, tr!("Every"));
                if let Some(i) = kit::segmented(ui, t, usize::from(a.timed), &[tr!("In bars"), tr!("In seconds")]) {
                    a.timed = i == 1;
                }
                if a.timed {
                    let presets = [30, 60, 180, 300];
                    let at = presets.iter().position(|s| *s == a.seconds).unwrap_or(usize::MAX);
                    if let Some(i) = kit::segmented(ui, t, at, &presets.map(clock).each_ref().map(String::as_str)) {
                        a.seconds = presets[i];
                    }
                    kit::scrub(ui, t, tr!("SECONDS"), &mut a.seconds, 5..=3600, ui.available_width());
                } else {
                    let bars = [4, 8, 16, 32];
                    let at = bars.iter().position(|b| *b == a.bars).unwrap_or(1);
                    if let Some(i) = kit::segmented(ui, t, at, &[tr!("4 bars"), tr!("8 bars"), tr!("16 bars"), tr!("32 bars")]) {
                        a.bars = bars[i];
                    }
                }
                kit::setting(ui, t, tr!("On drops"), tr!("The music back at full after a quieter while launches the next one too"), |ui| kit::switch(ui, t, &mut a.drops, tr!("On drops")));
                kit::setting(ui, t, tr!("On sections"), tr!("A drop, a build, a breakdown or a chill coming in launches the next one too"), |ui| kit::switch(ui, t, &mut a.sections, tr!("On sections")));
            }
            // a scene to hold while the music stops (a changeover, before the set), and how long first
            kit::label(ui, t, tr!("When silent"));
            let r = kit::select(ui, t, None, silence.map_or(tr!("None"), |i| scenes[i].1.as_str()));
            pick = kit::choice_menu(ui, t, &r, Some(silence.map_or(0, |i| i + 1)), || std::iter::once(tr!("None")).chain(scenes.iter().map(|(_, name)| name.as_str())));
            if silence.is_some() {
                kit::scrub(ui, t, tr!("AFTER SECONDS"), &mut a.silence_s, 1..=120, ui.available_width());
                kit::hint(ui, t, tr!("Under the Audio In's gate that long, this scene goes out; when the music returns, the one before comes back."));
            }
        });
        match pick {
            Some(0) => {
                if let Some(i) = silence {
                    self.run("scene.set_silence", json!({ "scene": scenes[i].0, "on": false }));
                }
            }
            Some(i) => self.run("scene.set_silence", json!({ "scene": scenes[i - 1].0, "on": true })),
            None => {}
        }
    }

    /// Parameters of whatever is selected; with nothing selected, the canvas.
    fn inspector(&mut self, ui: &mut egui::Ui) {
        let t = self.theme.clone();
        kit::region(ui);
        kit::bar(ui, &t, |ui| {
            let title = ui.max_rect();
            kit::heading(ui, &t, icons::SLIDERS, tr!("INSPECTOR"));
            kit::right(ui, |ui| {
                let (icon, close) = if self.settings.inspector_floating { (icons::X, tr!("Hide inspector")) } else { (self.dock_edge(dock::Pane::Inspector).caret(), tr!("Hide inspector")) };
                if kit::icon_button(ui, &t, icon, &self.tip(close, "app.toggle_inspector"), false).clicked() {
                    self.settings.panels.inspector = false;
                }
                let (icon, tip) = if self.settings.inspector_floating { (icons::SIDEBAR_SIMPLE, tr!("Dock the inspector")) } else { (icons::ARROW_SQUARE_OUT, tr!("Inspector in a window of its own")) };
                if kit::icon_button(ui, &t, icon, &self.tip(tip, "app.float_inspector"), false).clicked() {
                    self.command("app.float_inspector");
                }
                if !self.settings.inspector_floating {
                    dock::Pane::Inspector.handle(ui, title.with_max_x(ui.available_rect_before_wrap().right()));
                }
            });
        });
        let selected = self.canvas.selected.clone();
        let note = self.canvas.note.clone().filter(|_| selected.is_empty());
        // one node: its name and what's done to it stay on top, its settings scroll under them;
        // a note: its words and how they are set; none, the scene's
        match selected.as_slice() {
            [one] => self.node_header(ui, &t, one),
            [] if note.is_none() => self.scene_header(ui, &t),
            _ => {}
        }
        let (key, now) = (Id::unique("inspected"), ui.input(|i| i.time));
        let since = ui.data(|d| d.get_temp::<(Vec<String>, f64)>(key)).filter(|(was, _)| *was == selected).map_or(now, |(_, at)| at);
        ui.data_mut(|d| d.insert_temp(key, (selected.clone(), since)));
        let shown = if t.motion > 0.0 { kit::ease(((now - since) / 0.2) as f32) } else { 1.0 };
        if shown < 1.0 {
            ui.ctx().request_repaint();
        }
        ui.multiply_opacity(shown);
        kit::scroll(ui, &t, ("inspector", selected.first().or(note.as_ref())), true, t.bg_panel, |ui| {
            if let [one] = selected.as_slice() {
                return self.node_inspector(ui, &t, one);
            }
            if let Some(note) = &note {
                return self.note_inspector(ui, &t, note);
            }
            if selected.len() > 1 {
                let duplicate = self.settings.keymap.label("canvas.duplicate");
                kit::section(ui, &t, icons::SELECTION_PLUS, tr!("SELECTION"), true, |ui| {
                    ui.label(RichText::new(tr!("{} nodes selected", selected.len())).font(t.body()).color(t.fg_text));
                    kit::hint(ui, &t, &tr!("Drag one to move them all. Delete removes them, {} duplicates them.", duplicate));
                    ui.add_space(t.gap);
                    // framed together under a name, to keep a big graph in order
                    if kit::button(ui, &t, Some(icons::SQUARES_FOUR), &self.tip(tr!("Group"), "canvas.group"), false).clicked() {
                        self.command("canvas.group");
                    }
                    // signal nodes of a scene: one copy for every scene, a linked node left here
                    let shareable = self.session.active().is_some_and(|s| s.id != velo_core::SHARED && selected.iter().all(|id| s.node(id).is_some_and(|n| velo_core::shareable(&n.kind))));
                    if shareable
                        && kit::button(ui, &t, Some(icons::BROADCAST), tr!("Share with every scene"), false)
                            .on_hover_text(tr!("Moves them into the shared signals, which run once for every scene, and leaves a linked node here in their place"))
                            .clicked()
                    {
                        self.run("node.share", json!({ "nodes": selected }));
                    }
                });
                return;
            }
            let first = !self.launch_settings(ui, &t);
            kit::section(ui, &t, icons::FRAME_CORNERS, tr!("CANVAS"), first, |ui| {
                let c = self.session.project.canvas;
                // the usual sizes, or any: W, H and the frame rate scrub like Figma's fields
                let preset = RESOLUTIONS.iter().find(|r| (r.1, r.2) == (c.width, c.height));
                let text = preset.map_or_else(|| tr!("Custom · {}×{}", c.width, c.height), |r| format!("{} · {}×{}", i18n::t(r.0), r.1, r.2));
                let r = kit::select(ui, &t, None, &text);
                let pick = kit::choice_menu(ui, &t, &r, RESOLUTIONS.iter().position(|r| preset.is_some_and(|p| p.0 == r.0)), || RESOLUTIONS.iter().map(|(name, w, h)| format!("{} · {w}×{h}", i18n::t(name))));
                if let Some(i) = pick {
                    let (_, w, h) = RESOLUTIONS[i];
                    self.run("project.set_canvas", json!({ "width": w, "height": h }));
                }
                ui.add_space(t.gap);
                let width = (ui.available_width() - 2.0 * t.gap) / 3.0;
                ui.horizontal(|ui| {
                    for ((label, mut value), (key, info)) in [("W", c.width), ("H", c.height), ("FPS", c.fps)].into_iter().zip(["width", "height", "fps"].into_iter().zip(&CANVAS)) {
                        let r = kit::scrub(ui, &t, label, &mut value, info.min as u32..=info.max as u32, width);
                        if r.changed() {
                            self.run_merge("project.set_canvas", json!({ key: value }), key);
                        }
                        if r.drag_stopped() || r.lost_focus() {
                            self.session.close_merge();
                        }
                    }
                });
                kit::hint(ui, &t, tr!("Displays follow their refresh rate. Otherwise the canvas sets the pace."));
            });
        });
    }

    /// The selected scene's launch settings (docs/scenes.md §3): how it replaces the live
    /// scene, and on which boundary. False with no scene.
    fn launch_settings(&mut self, ui: &mut egui::Ui, t: &Theme) -> bool {
        let Some(scene) = self.session.active() else { return false };
        // the shared signals go out with every scene: what they are instead
        if scene.id == velo_core::SHARED {
            kit::section(ui, t, icons::BROADCAST, tr!("SHARED SIGNALS"), true, |ui| {
                kit::hint(
                    ui,
                    t,
                    tr!(
                        "Signal nodes that run once a frame for the whole show, whichever scenes are on: the live one, one fading out, the layers, the one you edit. Every scene can map their outputs: drag one from the deck's sources onto a slider. Change a threshold here and every scene follows."
                    ),
                );
            });
            return true;
        }
        let (id, launch) = (scene.id.clone(), scene.launch);
        let (mut set, mut close) = (None, false);
        kit::section(ui, t, icons::PLAY_CIRCLE, tr!("LAUNCH"), true, |ui| {
            let names: Vec<&str> = Transition::ALL.iter().map(|x| i18n::t(x.label())).collect();
            let at = Transition::ALL.iter().position(|x| *x == launch.transition).unwrap_or(0);
            let r = kit::select_named(ui, t, tr!("Transition"), names[at]);
            if let Some(i) = kit::choice_menu(ui, t, &r, Some(at), || names) {
                set = Some(json!({ "transition": Transition::ALL[i] }));
            }
            kit::label(ui, t, tr!("Starts on"));
            let at = Quantize::ALL.iter().position(|x| *x == launch.quantize).unwrap_or(0);
            if let Some(i) = kit::segmented(ui, t, at, &[tr!("Now"), tr!("Beat"), tr!("Bar"), tr!("4 bars")]) {
                set = Some(json!({ "quantize": Quantize::ALL[i] }));
            }
            if launch.transition != Transition::Cut {
                ui.add_space(t.gap);
                // how long the transition takes, in beats: a number to scrub, as the canvas' size
                let mut beats = launch.duration.round().max(1.0) as u32;
                let r = kit::scrub(ui, t, tr!("BEATS"), &mut beats, LAUNCH_BEATS.min as u32..=LAUNCH_BEATS.max as u32, ui.available_width());
                if r.changed() {
                    set = Some(json!({ "duration": beats as f32 }));
                }
                close = r.drag_stopped() || r.lost_focus();
            }
            ui.add_space(t.gap);
            kit::hint(ui, t, tr!("Launch it with its number key, or with Space while it's selected."));
        });
        if let Some(mut props) = set {
            props["scene"] = json!(id);
            let merge = props.get("duration").is_some();
            if merge {
                self.run_merge("scene.set_launch", props, &format!("launch {id}"));
            } else {
                self.run("scene.set_launch", props);
            }
        }
        if close {
            self.session.close_merge();
        }
        true
    }

    /// The selected scene while no node is: its name (a click renames it), how many nodes it
    /// has, and Launch, or LIVE while it's on air.
    fn scene_header(&mut self, ui: &mut egui::Ui, t: &Theme) {
        let Some(scene) = self.session.active() else { return };
        let (id, name, count) = (scene.id.clone(), scene.name.clone(), scene.nodes.len());
        let on_air = self.live.as_ref().is_some_and(|l| l.live_scene() == Some(id.as_str()));
        // the shared signals: never launched or renamed
        let shared = id == velo_core::SHARED;
        let layer_on = (scene.layer != Layer::Scene).then(|| self.live.as_ref().is_none_or(|l| !l.off.contains(&id)));
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), t.bar_h + 20.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 0.0, t.bg_panel);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, egui::Stroke::new(1.0, t.line));
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(t.pad, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        row.spacing_mut().item_spacing = egui::vec2(t.gap, 0.0);
        let (mut launch, mut rename) = (false, false);
        if on_air {
            row.label(RichText::new(tr!("LIVE")).font(Theme::mono(t.text_xs)).extra_letter_spacing(1.0).color(t.accent));
        } else if let Some(on) = layer_on {
            launch = kit::icon_button(&mut row, t, icons::POWER, if on { tr!("Turn off") } else { tr!("Turn on") }, on).clicked();
        } else if !shared {
            let tip = self.tip(tr!("Launch"), "stage.launch");
            launch = kit::button(&mut row, t, Some(icons::PLAY), tr!("Launch"), false).on_hover_text(tip).clicked();
        }
        row.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(t.gap * 2.0, 2.0);
            let (spot, _) = ui.allocate_exact_size(egui::vec2(t.control_h, t.control_h), egui::Sense::hover());
            let (tint, icon) = if shared { (t.cat_signal, icons::BROADCAST) } else { (t.accent, icons::STACK) };
            ui.painter().rect_filled(spot, t.radius_sm, Theme::mix(t.bg_control, tint, if on_air { 0.25 } else { 0.1 }));
            kit::icon_at(ui.painter(), spot.center(), icon, 15.0, if on_air || shared { tint } else { t.fg_text });
            let room = ui.available_rect_before_wrap();
            let (left, mid, width) = (room.left(), room.center().y, room.width());
            let name = if shared { tr!("Shared signals").to_string() } else { name.clone() };
            let (named, _) = kit::fit_text(ui.painter(), egui::pos2(left, mid - 9.0), egui::Align2::LEFT_CENTER, &name, egui::FontId::proportional(t.text_md + 2.), t.fg_text, width);
            let what = match (shared, count) {
                _ if layer_on.is_some() => format!("{} · {}", tr!("Layer"), if scene.layer == Layer::Top { tr!("ON TOP") } else { tr!("UNDER") }),
                (true, 1) => tr!("Every scene's · 1 node").to_string(),
                (true, _) => tr!("Every scene's · {} nodes", count),
                (false, 1) => tr!("Scene · 1 node").to_string(),
                (false, _) => tr!("Scene · {} nodes", count),
            };
            kit::fit_text(ui.painter(), egui::pos2(left, mid + 9.0), egui::Align2::LEFT_CENTER, what, t.small(), t.fg_muted, width);
            rename = !shared && ui.interact(named, egui::Id::unique(("scene name", &id)), egui::Sense::click()).on_hover_text(tr!("Rename…")).clicked();
        });
        if launch {
            self.launch(&id);
        }
        if rename {
            self.rename = Some(shell::Renaming::new(id, name));
        }
    }

    /// One node: its name and kind, then each port and what it's wired to.
    fn node_inspector(&mut self, ui: &mut egui::Ui, t: &Theme, id: &str) {
        let Some(scene) = self.session.active() else { return };
        let Some(node) = scene.node(id) else { return };
        let kind = node_kind(&node.kind);
        let name_of = |id: &str| scene.node(id).map_or_else(|| id.to_string(), |n| n.name.clone());
        let port_name = |id: &str, port: u8, output: bool| {
            let k = scene.node(id).and_then(|n| node_kind(&n.kind));
            let names = k.map_or(&[][..], |k| if output { k.outputs } else { k.inputs });
            names.get(usize::from(port)).map_or_else(|| port.to_string(), |n| n.to_string())
        };
        let inputs: Vec<(String, Vec<String>)> = kind
            .map_or(&[][..], |k| k.inputs)
            .iter()
            .take(velo_core::inputs_shown(scene, node))
            .enumerate()
            .map(|(i, p)| (p.to_string(), scene.wire_into(id, i as u8).map(|e| format!("{} · {}", name_of(&e.from.0), port_name(&e.from.0, e.from.1, true))).into_iter().collect()))
            .collect();
        let outputs: Vec<(String, Vec<String>)> = kind
            .map_or(&[][..], |k| k.outputs)
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let wires = scene.edges.iter().filter(|e| e.from.0 == id && usize::from(e.from.1) == i).map(|e| format!("{} · {}", name_of(&e.to.0), port_name(&e.to.0, e.to.1, false)));
                // and what it moves (a signal's dashed wires)
                let moves = scene.nodes.iter().flat_map(|n| n.mappings.iter().filter(move |m| velo_core::signal_output(&m.source) == Some((id, i as u8))).map(move |m| format!("{} · {}", n.name, param_name(n, &m.param))));
                // a shared signal's, in every scene
                let shared = (scene.id == velo_core::SHARED).then_some(&self.session.project.scenes).into_iter().flatten();
                let everywhere = shared.flat_map(|s| {
                    s.nodes.iter().flat_map(move |n| n.mappings.iter().filter(move |m| velo_core::shared_output(&m.source) == Some((id, i as u8))).map(move |m| format!("{} · {} · {}", s.name, n.name, param_name(n, &m.param))))
                });
                (p.to_string(), wires.chain(moves).chain(everywhere).collect())
            })
            .collect();
        let (node_id, kind_id) = (node.id.clone(), node.kind.clone());
        let start = ui.cursor().top();
        if velo_core::is_shader(&kind_id) {
            self.preset_section(ui, t, &node_id);
            self.code_section(ui, t, &node_id);
        }
        if velo_core::shows_media(&kind_id) {
            self.media_section(ui, t, &node_id, false);
        }
        if kind_id == velo_core::MEDIA_LIST {
            self.media_list_section(ui, t, &node_id);
        }
        if kind_id == velo_core::AI_IMAGE {
            self.ai_image_section(ui, t, &node_id, false);
            self.media_list_section(ui, t, &node_id);
        }
        if kind_id == velo_core::PARTICLES {
            self.sprite_section(ui, t, &node_id);
        }
        if kind_id == velo_core::MESH {
            self.mesh_section(ui, t, &node_id);
        }
        if kind_id == velo_core::LIVE {
            self.live_section(ui, t, &node_id);
        }
        if kind_id == "velo.grid" {
            self.grid_section(ui, t, &node_id, false);
        } else if kind_id == velo_core::MAPPING {
            self.mapping_section(ui, t, &node_id, false);
        } else if kind_id == velo_core::SHARED_IN {
            self.shared_link(ui, t, &node_id);
        } else {
            self.node_params(ui, t, &node_id, ui.cursor().top() == start);
        }
        // what comes in and goes out, one section drawn as a patch bay: the node's edge down the
        // left, a jack a port, a cable off to what it's wired to. Past four ports a side, the
        // wired ones and a count of the rest
        kit::section(ui, t, icons::PLUGS_CONNECTED, tr!("WIRES"), false, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let sides = [(&inputs, true), (&outputs, false)];
            let shown: Vec<(&String, &Vec<String>, bool)> = sides.iter().flat_map(|(ports, incoming)| ports.iter().filter(|(_, to)| ports.len() <= 4 || !to.is_empty()).map(|(port, to)| (port, to, *incoming))).collect();
            for (i, (port, to, incoming)) in shown.iter().enumerate() {
                widgets::wire_row(ui, t, port, *incoming, to, (i > 0, i + 1 < shown.len()));
            }
            let free: usize = sides.iter().filter(|(ports, _)| ports.len() > 4).map(|(ports, _)| ports.iter().filter(|(_, to)| to.is_empty()).count()).sum();
            if free > 0 {
                ui.add_space(t.gap);
                kit::hint(ui, t, &tr!("{} more, not wired", free));
            }
        });
    }

    /// A Shared node: the shared signal it's linked to and what feeds that one, each with its
    /// settings. They're the shared signals' own, so they're locked until Edit here is on: a
    /// change is a change in every scene that reads them.
    fn shared_link(&mut self, ui: &mut egui::Ui, t: &Theme, node: &str) {
        let project = &self.session.project;
        let link = self.session.active().and_then(|s| s.node(node)).and_then(|n| n.link.as_deref()).and_then(velo_core::shared_output);
        let Some((to, port)) = link.filter(|(id, _)| project.shared.node(id).is_some()).map(|(id, port)| (id.to_string(), port)) else {
            kit::section(ui, t, icons::BROADCAST, tr!("SHARED SIGNAL"), false, |ui| {
                kit::hint(ui, t, tr!("The shared signal it was linked to is gone, so it reads 0. Undo brings it back."));
            });
            return;
        };
        // the chain behind the output: the node, then what's wired into it, upstream
        let mut chain = vec![to.clone()];
        let mut i = 0;
        while i < chain.len() {
            let feeds: Vec<String> = project.shared.edges.iter().filter(|e| e.to.0 == chain[i]).map(|e| e.from.0.clone()).collect();
            for from in feeds {
                if !chain.contains(&from) {
                    chain.push(from);
                }
            }
            i += 1;
        }
        // the scenes that read any of it, through a Shared node or a mapping
        let reads = |s: &&Arc<Scene>| s.nodes.iter().flat_map(|n| n.link.iter().chain(n.mappings.iter().map(|m| &m.source))).filter_map(|source| velo_core::shared_output(source)).any(|(id, _)| chain.iter().any(|c| c == id));
        let scenes = project.scenes.iter().filter(reads).count();
        // by its group's name where it's the group's output, as the node menu and the deck call it
        let name = shared_sources(project).into_iter().find(|(key, _)| *key == velo_core::shared_key(&to, port)).map_or_else(|| output_name(&project.shared, &to, port), |(_, name)| name);
        let names: Vec<String> = chain.iter().map(|id| project.shared.node(id).map_or_else(String::new, |n| n.name.clone())).collect();
        let (mut open, mut go, mut local) = (self.canvas.unlocked.contains(&to), false, false);
        kit::section(ui, t, icons::BROADCAST, tr!("SHARED SIGNAL"), false, |ui| {
            let line = if scenes == 1 { tr!("{} · read by this scene only", name) } else { tr!("{} · read by {} scenes", name, scenes) };
            ui.label(RichText::new(line).font(t.body()).color(t.fg_text));
            ui.add_space(t.gap);
            let hint = match (open, scenes) {
                (false, _) => tr!("Locked: its settings are the shared signals' own, the same in every scene.").to_string(),
                (true, 1) => tr!("What you change here changes in the shared signals. Only this scene reads them for now.").to_string(),
                (true, n) => format!("{}  {}", icons::WARNING, tr!("What you change here changes in all {} scenes that read it.", n)),
            };
            kit::setting(ui, t, tr!("Edit here"), &hint, |ui| kit::switch(ui, t, &mut open, tr!("Edit here")));
            ui.add_space(t.gap);
            ui.horizontal_wrapped(|ui| {
                go = kit::button(ui, t, Some(icons::ARROW_SQUARE_OUT), tr!("Open in Shared signals"), false).clicked();
                local = kit::button(ui, t, Some(icons::LINK_BREAK), tr!("Make local"), false).on_hover_text(tr!("This scene's own copy of it and of what feeds it, to change here alone: the other scenes keep the shared one")).clicked();
            });
        });
        if open {
            self.canvas.unlocked.insert(to.clone());
        } else {
            self.canvas.unlocked.remove(&to);
        }
        for (id, name) in chain.iter().zip(&names) {
            egui::Frame::new().inner_margin(egui::Margin { left: t.pad as i8, right: t.pad as i8, top: (t.gap * 2.0) as i8, bottom: 0 }).show(ui, |ui| kit::caps(ui, t, &name.to_uppercase()));
            ui.add_enabled_ui(open, |ui| self.node_params(ui, t, id, false));
        }
        if go {
            self.run("scene.select", json!({ "scene": velo_core::SHARED }));
            self.canvas.selected = vec![to];
        } else if local {
            // its copy selected in its place: the node that was behind it, last of the scene's
            // nodes that came with it
            let before: Vec<String> = self.session.active().map(|s| s.nodes.iter().map(|n| n.id.clone()).collect()).unwrap_or_default();
            self.run("node.make_local", json!({ "node": node }));
            let new = self.session.active().and_then(|s| s.nodes.iter().find(|n| !before.contains(&n.id) && n.name.starts_with(names[0].as_str()))).map(|n| n.id.clone());
            self.canvas.selected = new.into_iter().collect();
        }
    }

    /// The selected node, over its scrolling inspector: its icon, its name (a click renames
    /// it) and kind, and what's done to the node itself: on or off, duplicate, delete.
    /// A note chosen on the canvas: its words, and how they are set.
    fn note_inspector(&mut self, ui: &mut egui::Ui, t: &Theme, id: &str) {
        let Some(note) = self.session.active().and_then(|s| s.notes.iter().find(|n| n.id == id)).cloned() else { return };
        kit::section(ui, t, icons::TEXT_T, tr!("NOTE"), true, |ui| {
            let mut words = note.text.clone();
            let r = ui.add(egui::TextEdit::multiline(&mut words).desired_rows(2).desired_width(f32::INFINITY).font(t.body()));
            if r.changed() {
                self.run_merge("note.set", json!({ "note": id, "text": words }), &format!("note {id}"));
            }
            if r.lost_focus() {
                self.session.close_merge();
            }
            ui.add_space(t.gap);
            // its size as the canvas draws it at 100 %
            let mut points = (canvas::NOTE_SIZE * note.size).round();
            let drag = egui::DragValue::new(&mut points).range(8.0..=208.0).speed(0.5).fixed_decimals(0);
            let r = kit::scrub_with(ui, t, tr!("Size"), drag, ui.available_width());
            if r.changed() {
                self.run_merge("note.set", json!({ "note": id, "size": points / canvas::NOTE_SIZE }), &format!("note size {id}"));
            }
            if r.drag_stopped() || r.lost_focus() {
                self.session.close_merge();
            }
            kit::label(ui, t, tr!("Font"));
            if let Some(i) = kit::segmented(ui, t, usize::from(note.mono), &["Inter", "Mono"]) {
                self.run("note.set", json!({ "note": id, "mono": i == 1 }));
            }
            ui.add_space(t.gap);
            ui.horizontal(|ui| {
                if kit::button(ui, t, None, tr!("Bold"), note.bold).clicked() {
                    self.run("note.set", json!({ "note": id, "bold": !note.bold }));
                }
                if kit::button(ui, t, None, tr!("Italic"), note.italic).clicked() {
                    self.run("note.set", json!({ "note": id, "italic": !note.italic }));
                }
            });
            ui.add_space(t.gap);
            if kit::action(ui, t, kit::Variant::Ghost, Some(icons::TRASH), tr!("Delete note")).clicked() {
                self.command("canvas.delete");
            }
        });
    }

    fn node_header(&mut self, ui: &mut egui::Ui, t: &Theme, id: &str) {
        let Some(scene) = self.session.active() else { return };
        let Some(node) = scene.node(id) else { return };
        let kind = node_kind(&node.kind);
        let (name, scene_id, icon, off) = (node.name.clone(), scene.id.clone(), node.icon.clone(), node.off);
        // what kind of node it is; renamed, its kind too
        let what = kind.map_or_else(
            || node.kind.clone(),
            |k| {
                let role = i18n::t(role_of(k));
                if node.name == k.label || node.name == i18n::t(k.label) { role.to_string() } else { format!("{} · {role}", i18n::t(k.label)) }
            },
        );
        let dot = kind.map_or(t.fg_muted, |k| t.category(k.category));
        let output = kind.is_some_and(|k| k.category == Category::Output);
        let signal = kind.is_some_and(|k| k.category == Category::Signal);
        let live = self.live.as_ref().filter(|_| !off);
        let thumb = live.and_then(|l| l.thumb(id));
        let rate = live.and_then(|l| l.node_rate(id, signal));
        let cost = live.and_then(|l| l.cost(id));
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 62.0), egui::Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, 0, Theme::mix(t.bg_panel, dot, if off { 0.0 } else { 0.065 }));
        painter.hline(rect.x_range(), rect.bottom() - 0.5, egui::Stroke::new(1.0, t.line));
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(t.pad, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        row.spacing_mut().item_spacing = egui::vec2(1.0, 0.0);
        let (mut act, mut new_icon) = (None, None);
        if kit::icon_button(&mut row, t, icons::TRASH, &self.tip(tr!("Delete node"), "canvas.delete"), false).clicked() {
            act = Some("delete");
        }
        if kit::icon_button(&mut row, t, icons::COPY, &self.tip(tr!("Duplicate"), "canvas.duplicate"), false).clicked() {
            act = Some("duplicate");
        }
        if !output && kit::icon_button(&mut row, t, icons::POWER, &self.tip(if off { tr!("Turn on") } else { tr!("Turn off") }, "canvas.toggle"), !off).clicked() {
            act = Some("toggle");
        }
        row.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(t.gap * 2.0, 2.0);
            new_icon = widgets::icon_picker(ui, t, &icon, dot);
            // the name over the kind, centered on the icon; a click on the name renames it
            let room = ui.available_rect_before_wrap();
            let (left, mid, width) = (room.left(), room.center().y, room.width());
            let (named, _) = kit::fit_text(ui.painter(), egui::pos2(left, mid - 9.0), egui::Align2::LEFT_CENTER, &name, egui::FontId::proportional(t.text_md + 2.), t.fg_text, width);
            kit::fit_text(ui.painter(), egui::pos2(left, mid + 9.0), egui::Align2::LEFT_CENTER, what, t.small(), t.fg_muted, width);
            if ui.interact(named, egui::Id::unique(("node name", id)), egui::Sense::click()).on_hover_text(tr!("Rename… (or double-click the node)")).clicked() {
                act = Some("rename");
            }
        });
        // Reuse the canvas atlas so the monitor needs no extra render pass.
        if thumb.is_some() || rate.is_some() || cost.is_some() {
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), if thumb.is_some() { 64. } else { 34. }), egui::Sense::hover());
            let p = ui.painter_at(r);
            p.rect_filled(r, 0, t.bg_base);
            let mut left = r.left() + t.pad;
            if let Some((tex, uv)) = thumb {
                let preview = egui::Rect::from_center_size(egui::pos2(left + 42., r.center().y), egui::vec2(84., 47.25));
                egui::Image::new((tex, preview.size())).uv(uv).corner_radius(t.radius_sm).tint(t.picture_tint()).paint_at(ui, preview);
                left = preview.right() + t.pad;
            }
            if let Some(rate) = rate {
                p.circle_filled(egui::pos2(left + 3., r.center().y), 3., if rate.limited { t.warn } else { dot });
                left = p.text(egui::pos2(left + 12., r.center().y), egui::Align2::LEFT_CENTER, rate.label(), Theme::mono(t.text_sm), t.fg_text).right() + t.gap;
            }
            if let Some(ms) = cost {
                kit::fit_text(&p, r.right_center() - egui::vec2(t.pad, 0.), egui::Align2::RIGHT_CENTER, format!("{ms:.1} ms"), Theme::mono(t.text_sm), t.fg_muted, (r.right() - left - t.pad).max(0.));
            }
        }
        if let Some(icon) = new_icon {
            self.run("node.set_icon", json!({ "node": id, "icon": icon }));
        }
        match act {
            Some("rename") => self.rename = Some(shell::Renaming::node(&scene_id, id, &name)),
            Some("toggle") => self.run("node.toggle", json!({ "nodes": [id] })),
            Some("duplicate") => {
                self.canvas.selected = vec![id.to_string()];
                self.duplicate_nodes();
            }
            Some("delete") => {
                self.canvas.selected = vec![id.to_string()];
                self.delete_selection();
            }
            _ => {}
        }
    }

    /// The deck under everything, the window's width (docs/scenes.md §2): what you play, in view
    /// whatever the inspector shows. Scene controls and signal routing share the space,
    /// so all eight macro knobs fit without squeezing the live source meters.
    fn deck(&mut self, ui: &mut egui::Ui) {
        let t = self.theme.clone();
        let dock = ui.max_rect();
        let header = dock.with_max_y(dock.top() + t.control_h + 2.0 * t.gap);
        dock::Pane::Deck.handle(ui, header);
        let Some(scene) = self.session.active() else {
            kit::bar(ui, &t, |ui| kit::heading(ui, &t, icons::GAUGE, tr!("MACROS")));
            return;
        };
        let shared = scene.id == velo_core::SHARED;
        let count = scene.nodes.iter().map(|n| n.mappings.len()).sum::<usize>();
        if self.assigning.as_ref().is_some_and(|(at, _)| shared || *at != scene.id) {
            self.assigning = None;
        }
        // A side dock stacks the deck blocks and wraps the knobs. Keep a
        // fixed handle and the mode switch in reach even with a short stack.
        if dock.width() < 660.0 || dock.height() < 130.0 {
            kit::region(ui);
            kit::bar(ui, &t, |ui| {
                let (spot, _) = ui.allocate_exact_size(egui::vec2(20.0, t.control_h), egui::Sense::hover());
                kit::icon_at(ui.painter(), spot.center(), icons::DOTS_NINE, 16.0, t.fg_muted);
                if shared {
                    kit::caps(ui, &t, tr!("SOURCES"));
                } else {
                    kit::right(ui, |ui| self.deck_tabs(ui, &t, count));
                }
            });
            kit::scroll(ui, &t, "stacked deck", true, t.bg_panel, |ui| {
                if shared {
                    self.sources_block(ui, &t, None);
                } else if self.settings.deck_modulations {
                    self.modulation_lanes(ui, &t, count, true);
                } else if let Some(scene) = self.session.active() {
                    let (id, macros, variations) = (scene.id.clone(), scene.macros.clone(), scene.variations.clone());
                    self.variations_block(ui, &t, &id, &macros, &variations);
                    kit::divider(ui, &t);
                    self.macros_block(ui, &t, &id, &macros, None);
                }
            });
            return;
        }
        // its lines run edge to edge: one under the blocks' titles the dock's width, one between
        // two blocks its height
        let mut split = None;
        egui::Frame::new().inner_margin(egui::Margin::symmetric(t.pad as i8, t.gap as i8)).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = t.pad;
                if shared {
                    ui.vertical(|ui| self.sources_block(ui, &t, None));
                } else if self.settings.deck_modulations {
                    split = Some(self.modulation_lanes(ui, &t, count, false));
                } else if let Some(scene) = self.session.active() {
                    let (id, macros, variations) = (scene.id.clone(), scene.macros.clone(), scene.variations.clone());
                    ui.vertical(|ui| {
                        ui.set_width(VARIATIONS_W);
                        self.variations_block(ui, &t, &id, &macros, &variations);
                    });
                    split = Some(Self::deck_split(ui));
                    ui.vertical(|ui| self.macros_block(ui, &t, &id, &macros, Some(count)));
                }
            });
        });
        Self::deck_rules(ui, &t, dock, split.as_slice());
    }

    /// A deck's lines, edge to edge: one under its blocks' titles the dock's width, one down its
    /// height at each of `splits`.
    fn deck_rules(ui: &egui::Ui, t: &Theme, dock: egui::Rect, splits: &[f32]) {
        let painter = ui.painter().with_clip_rect(dock);
        let line = egui::Stroke::new(1.0, t.line);
        painter.hline(dock.x_range(), dock.top() + t.gap + t.control_h + t.gap + 0.5, line);
        for &x in splits {
            painter.vline(x, dock.y_range(), line);
        }
    }

    /// Room between two blocks of the deck for the line `deck` draws down its whole height: where
    /// that line goes.
    fn deck_split(ui: &mut egui::Ui) -> f32 {
        ui.allocate_exact_size(egui::vec2(1.0, 1.0), egui::Sense::hover()).0.center().x.round() + 0.5
    }

    /// Keep the selector in the rightmost heading so the deck never takes another row.
    fn deck_tabs(&mut self, ui: &mut egui::Ui, t: &Theme, count: usize) {
        let labels = [tr!("Scene"), &tr!("Modulations · {}", count)];
        if let Some(i) = kit::segmented(ui, t, usize::from(self.settings.deck_modulations), &labels) {
            self.settings.deck_modulations = i == 1;
            self.assigning = None;
        }
    }

    /// The deck's Modulations: a lane a source, the ones that move something first. A lane's
    /// head is the source moving live (dragged onto a slider, it maps it; its + picks a
    /// parameter for it); under it, a bar for each parameter it moves, as long as the amount.
    fn modulation_lanes(&mut self, ui: &mut egui::Ui, t: &Theme, count: usize, stacked: bool) -> f32 {
        let Some(scene) = self.session.active_shared() else { return 0.0 };
        // what's on show, taken out of the scene first: the lanes change it as they're drawn
        struct Route {
            node: String,
            target: String,
            mapping: Mapping,
        }
        let mut lanes: Vec<(Source, Vec<Route>)> = self.deck_sources().into_iter().map(|s| (s, Vec::new())).collect();
        for n in &scene.nodes {
            for m in &n.mappings {
                let at = lanes.iter().position(|(s, _)| s.key == m.source).unwrap_or_else(|| {
                    // a signal node's output: no source of the deck's, a lane all the same
                    let level = self.live.as_ref().map_or(0.0, |l| l.level(&m.source));
                    lanes.push((Source { key: m.source.clone(), name: mapping_source(&self.session.project, &scene, &m.source), level, kind: widgets::Meter::Level, group: 5 }, Vec::new()));
                    lanes.len() - 1
                });
                lanes[at].1.push(Route { node: n.id.clone(), target: format!("{} · {}", n.name, param_name(n, &m.param)), mapping: m.clone() });
            }
        }
        // the ones in use first, each kind in its place among them
        lanes.sort_by_key(|(_, routes)| routes.is_empty());
        // (asked for by an open menu only)
        let params = || -> Vec<Mappable> { scene.nodes.iter().map(|n| (n.id.clone(), n.name.clone(), canvas::mappable(n))).filter(|(_, _, params)| !params.is_empty()).collect() };
        let every: Vec<(String, String)> = lanes.iter().map(|(s, _)| (s.key.clone(), s.name.clone())).collect();
        let mut ops = Vec::new();
        let mut close = false;
        let body = MACROS_H + t.text_xs + 4.0;
        let (inset, gap) = (6.0, 4.0);
        let row = egui::vec2(ROUTE_W, (body - 2.0 * inset - widgets::STRIP_H - 2.0 * gap) / 2.0);
        let (active, idle): (Vec<_>, Vec<_>) = lanes.iter().partition(|(_, routes)| !routes.is_empty());
        // the block of the ones in use: as wide as they are, up to a little over half the dock
        let wide: f32 = active.iter().map(|(_, routes)| routes.len().div_ceil(2) as f32 * (ROUTE_W + gap) + 2.0 * inset).sum();
        let width = if stacked { ui.available_width() } else { wide.clamp(260.0, (ui.available_width() * 0.56).max(260.0)) };
        ui.vertical(|ui| {
            ui.set_width(width);
            Self::deck_head(ui, t, icons::PATH, tr!("MODULATIONS"), tr!("What the music moves: drag a source onto any slider, or use + on a source"), |ui| {
                let add = kit::button(ui, t, Some(icons::PLUS), tr!("Connect"), false);
                kit::menu(t, &add).show(|ui| connect_menu(ui, &params(), &every, &mut ops));
            });
            if active.is_empty() {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                kit::hint(ui, t, tr!("Nothing is moved by the music yet. Drag a source onto any slider, or press its +."));
            }
            kit::hscroll(ui, "lanes", |ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (source, routes) in active {
                    let cols = routes.len().div_ceil(2) as f32;
                    let width = cols * ROUTE_W + (cols - 1.0) * gap;
                    ui.push_id(&source.key, |ui| {
                        egui::Frame::new().fill(t.bg_field).corner_radius(t.radius_md).inner_margin(inset).show(ui, |ui| {
                            // (the row of lanes lays out sideways: a lane stacks its head over its bars)
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                ui.set_height(body - 2.0 * inset);
                                ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                                lane_head(ui, t, source, width, params, &mut ops);
                                ui.horizontal_top(|ui| {
                                    for pair in routes.chunks(2) {
                                        ui.vertical(|ui| {
                                            for r in pair {
                                                let m = &r.mapping;
                                                ui.push_id((&r.node, &m.param), |ui| {
                                                    let title = format!("{} → {}", source.name, r.target);
                                                    let (chip, value) = widgets::route_bar(ui, t, &r.target, m.amount, source.level, row);
                                                    if let Some(value) = value {
                                                        map_ops(&widgets::MapEdit { amount: Some(value), ..Default::default() }, &r.node, m, &mut ops);
                                                    }
                                                    close |= chip.drag_stopped() || chip.lost_focus();
                                                    let chip = chip.on_hover_text(tr!("{}: drag to set how far, click for its envelope or to remove it", title));
                                                    if let Some(edit) = widgets::mapping_popup(t, &chip, &title, m) {
                                                        map_ops(&edit, &r.node, m, &mut ops);
                                                        close |= edit.done;
                                                    }
                                                });
                                            }
                                        });
                                    }
                                });
                            });
                        });
                    });
                }
            });
        });
        let split = if stacked {
            kit::divider(ui, t);
            0.0
        } else {
            Self::deck_split(ui)
        };
        // every other source there is to use, two rows of them: they only need their heads
        ui.vertical(|ui| {
            Self::deck_head(ui, t, icons::WAVEFORM, tr!("SOURCES"), tr!("What moves with the music: drag one onto any slider and the music moves it"), |ui| {
                if !stacked {
                    self.deck_tabs(ui, t, count);
                }
            });
            kit::hscroll(ui, "idle sources", |ui| {
                let between = 14.0;
                ui.spacing_mut().item_spacing.x = t.pad;
                for pair in idle.chunks(2) {
                    ui.vertical(|ui| {
                        ui.set_height(body);
                        ui.spacing_mut().item_spacing.y = between;
                        ui.add_space((body - 2.0 * widgets::STRIP_H - between) / 2.0 - between);
                        for (source, _) in pair {
                            ui.push_id(&source.key, |ui| lane_head(ui, t, source, LANE_IDLE, params, &mut ops));
                        }
                    });
                }
            });
        });
        self.run_ops(ops);
        if close {
            self.session.close_merge();
        }
        split
    }

    /// Every source of the deck, in its order: the audio's levels and melody, its hits, the
    /// beat clock, the scene's LFOs, the shared signals' outputs.
    fn deck_sources(&self) -> Vec<Source> {
        let values = self.live.as_ref().map(live::Live::sources);
        let beats = self.live.as_ref().map_or(0.0, live::Live::beats);
        let mut all: Vec<Source> = [0, 1, 2, 3, 9, 4, 5, 6, 7, 8]
            .into_iter()
            .map(|i| {
                let id = SOURCES[i];
                let (kind, group) = match id {
                    "kick" => (widgets::Meter::Hit(widgets::TE_ORANGE), 1),
                    "snare" => (widgets::Meter::Hit(widgets::TE_BLUE), 1),
                    "hat" => (widgets::Meter::Hit(widgets::TE_GREEN), 1),
                    "beat" => (widgets::Meter::Beat, 2),
                    "bar_phase" => (widgets::Meter::Phase, 2),
                    _ => (widgets::Meter::Level, 0),
                };
                Source { key: id.to_string(), name: source_label(id).to_string(), level: values.as_ref().map_or(0.0, |v| v[i]), kind, group }
            })
            .collect();
        // the scene's LFOs: sources too, by their node's id
        if let Some(scene) = self.session.active().filter(|s| s.id != velo_core::SHARED) {
            all.extend(scene.nodes.iter().filter(|n| n.kind == velo_core::LFO).map(|n| {
                let level = velo_engine::signal::Lfo::from_params(|p| n.params.get(p).map(|v| v[0])).at(beats);
                Source { key: n.id.clone(), name: n.name.clone(), level, kind: widgets::Meter::Level, group: 3 }
            }));
        }
        // the shared signals' outputs, every scene's to map, marked as shared
        all.extend(shared_sources(&self.session.project).into_iter().map(|(key, name)| {
            let level = self.live.as_ref().map_or(0.0, |l| l.level(&key));
            Source { key, name: format!("{} {name}", icons::BROADCAST), level, kind: widgets::Meter::Level, group: 4 }
        }));
        all
    }

    /// A block's title in the deck, with what it's for in its tooltip and its own buttons on
    /// the right.
    fn deck_head<R>(ui: &mut egui::Ui, t: &Theme, icon: &str, title: &str, about: &str, right: impl FnOnce(&mut egui::Ui) -> R) -> R {
        let out = ui
            .horizontal(|ui| {
                ui.set_height(t.control_h);
                kit::heading(ui, t, icon, title).on_hover_text(about);
                kit::right(ui, right)
            })
            .inner;
        // (the line under every block's title is the dock's own: `deck` draws it edge to edge)
        ui.add_space(t.gap + 1.0);
        out
    }

    /// The variations: a pad for each, + to store one, the dice for somewhere new.
    fn variations_block(&mut self, ui: &mut egui::Ui, t: &Theme, id: &str, macros: &[velo_core::Macro], variations: &[velo_core::Variation]) {
        let random = Self::deck_head(ui, t, icons::GRID_FOUR, tr!("VARIATIONS"), tr!("Where the macros are, kept: click one to go back there, Shift+click to morph there over a bar"), |ui| {
            kit::icon_button(ui, t, icons::SHUFFLE, tr!("Every macro that drives something to a random position: click again for another"), false).clicked()
        });
        if random {
            self.run("macro.randomize", json!({ "scene": id }));
        }
        // a key each, four a row: the next one + to store, the rest where they'll be
        ui.horizontal_wrapped(|ui| {
            // room for the controllers' badges on the keys' corners
            ui.spacing_mut().item_spacing = egui::vec2(t.gap, t.pad);
            for (k, v) in variations.iter().enumerate() {
                self.variation_button(ui, t, id, k, v, macros);
            }
            let store = tr!("Store where the macros are now as a variation");
            if variations.len() < VARIATIONS && widgets::deck_key(ui, t, variation_key(t), icons::PLUS, store, false).on_hover_text(store).clicked() {
                self.run("variation.store", json!({ "scene": id }));
            }
            for k in variations.len() + 1..VARIATIONS {
                widgets::key_socket(ui, t, variation_key(t), &midi::variation_letter(k).to_string());
            }
        });
    }

    /// What a macro drives, by name.
    fn drives(&self, m: &velo_core::Macro) -> String {
        m.targets.iter().map(|x| self.target_name(&Target::Param { node: x.node.clone(), param: x.param.clone() })).collect::<Vec<_>>().join(", ")
    }

    /// The scene's eight macros: knobs, an empty one a slot to give a value to.
    fn macros_block(&mut self, ui: &mut egui::Ui, t: &Theme, id: &str, macros: &[velo_core::Macro], count: Option<usize>) {
        // what each macro drives, for its tooltip
        let drives: Vec<String> = macros.iter().map(|m| self.drives(m)).collect();
        if let Some((_, i)) = self.assigning {
            self.info_next = tr!("Touch any value in the inspector and {} drives it · Esc cancels", midi::macro_name(&macros[i], i));
        }
        Self::deck_head(ui, t, icons::GAUGE, tr!("MACROS"), tr!("This scene's eight knobs: click an empty one, then touch any value for it to drive; right-click one to rename it or learn MIDI"), |ui| {
            if let Some(count) = count {
                self.deck_tabs(ui, t, count);
            }
            if ui.available_width() > 105.0 {
                let used = macros.iter().filter(|m| !m.targets.is_empty()).count();
                ui.label(RichText::new(tr!("{} of 8 assigned", used)).small().color(t.fg_muted));
            }
        });
        if count.is_none() {
            let columns = ((ui.available_width() / MACRO_SLOT) as usize).clamp(1, 4);
            let slot = ui.available_width() / columns as f32;
            for (row, group) in macros.chunks(columns).enumerate() {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (col, m) in group.iter().enumerate() {
                        let i = row * columns + col;
                        ui.allocate_ui_with_layout(egui::vec2(slot, MACROS_H + t.text_xs + 4.0), egui::Layout::top_down(egui::Align::Center), |ui| self.macro_knob(ui, t, id, i, m, &drives[i]));
                    }
                });
            }
            return;
        }
        // spread over the block, a knob a slot; scrolling once they don't fit
        let slot = (ui.available_width() / macros.len().max(1) as f32).max(MACRO_SLOT);
        kit::hscroll(ui, "macros", |ui| {
            // the slots' tops in line
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for (i, m) in macros.iter().enumerate() {
                    ui.allocate_ui_with_layout(egui::vec2(slot, MACROS_H + t.text_xs + 4.0), egui::Layout::top_down(egui::Align::Center), |ui| self.macro_knob(ui, t, id, i, m, &drives[i]));
                }
            });
        });
    }

    /// Every source moving live: the audio's levels, hits and melody, the beat clock, the
    /// scene's LFOs; each dragged onto a slider maps it.
    fn sources_block(&mut self, ui: &mut egui::Ui, t: &Theme, count: Option<usize>) {
        let sources = self.deck_sources();
        Self::deck_head(ui, t, icons::WAVEFORM, tr!("SOURCES"), tr!("What moves with the music: drag one onto any slider and the music moves it"), |ui| {
            if let Some(n) = count {
                self.deck_tabs(ui, t, n);
            }
        });
        if self.live.is_none() {
            ui.label(RichText::new(tr!("The audio's levels, the beat and LFOs show here once the engine runs.")).small().color(t.fg_muted));
            return;
        }
        let height = MACROS_H + t.text_xs + 4.0;
        kit::hscroll(ui, "sources", |ui| {
            ui.spacing_mut().item_spacing.x = t.gap;
            // meters, pads, lamps: a little room between one kind and the next
            let mut group = 0;
            for s in &sources {
                if s.group != group {
                    group = s.group;
                    ui.add_space(t.pad);
                }
                let what = if s.group == 4 { tr!("{}, a shared signal: drag it onto any slider of any scene", s.name) } else { tr!("{}: drag it onto any slider and the music moves it", s.name) };
                widgets::source_meter(ui, t, &s.key, &s.name, s.level, s.kind, height).on_hover_text(what);
            }
        });
    }

    fn macro_knob(&mut self, ui: &mut egui::Ui, t: &Theme, scene: &str, i: usize, m: &velo_core::Macro, drives: &str) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let name = midi::macro_name(m, i);
        let target = Target::Macro(i as u8);
        // an empty one is a slot, not a knob turning nothing: click it, then touch a value
        let empty = m.targets.is_empty() && !self.learn.on;
        let waiting = self.assigning.as_ref().is_some_and(|a| a.0 == scene && a.1 == i);
        let learning = self.learn.target.as_ref() == Some(&target);
        // Adjacent pairs share an arc color.
        let cap = widgets::cap_color(t, i);
        widgets::numbered(ui, t, i + 1, &m.name, if empty && !waiting { t.fg_muted } else { cap });
        // its loop, if it has one: the knob shows what the loop plays
        let looping = self.live.as_ref().and_then(|l| l.loops.get(&(scene.to_string(), i)).map(|lp| (lp.phase, lp.shown, lp.progress(l.beats()))));
        let shown = looping.filter(|lp| lp.0 == looper::Phase::Playing).map_or(m.value, |lp| lp.1);
        let (r, v) = if empty { (widgets::macro_slot(ui, t, waiting, cap), None) } else { widgets::deck_knob(ui, t, &MACRO, &name, shown, cap, learning) };
        if let Some((phase, _, progress)) = looping {
            widgets::loop_mark(ui, t, r.rect, phase, progress);
        }
        if empty && r.clicked() {
            self.assigning = (!waiting).then(|| (scene.to_string(), i));
        }
        // under it, the controller that turns it, else what it drives
        let (below, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), t.text_xs + 4.0), egui::Sense::hover());
        if let Some(label) = self.binding_label(&target) {
            ui.painter().text(below.center(), egui::Align2::CENTER_CENTER, label, Theme::mono(t.text_xs), t.accent);
        } else if !drives.is_empty() {
            let first = drives.split(", ").next().unwrap_or_default();
            // (a macro named as its parameter: of which node is all there's left to say)
            let first = first.split_once(" · ").filter(|(_, param)| param.eq_ignore_ascii_case(&name)).map_or(first, |(node, _)| node);
            let more = m.targets.len().saturating_sub(1);
            let short = if more > 0 { format!("{first} +{more}") } else { first.to_string() };
            kit::fit_text(ui.painter(), below.center(), egui::Align2::CENTER_CENTER, short.to_uppercase(), Theme::mono(t.text_xs - 1.0), t.fg_muted, below.width() - t.gap);
        }
        if self.learn.on || learning {
            widgets::learn_ring(ui, t, r.rect, learning);
        }
        if self.learn.on {
            if r.clicked() {
                self.learn.wait(target.clone());
            }
        } else if let Some(v) = v {
            self.run_merge("macro.set", json!({ "scene": scene, "index": i, "value": v }), &format!("macro {scene} {i}"));
        }
        if r.drag_stopped() || r.lost_focus() {
            self.session.close_merge();
        }
        let tip = if drives.is_empty() { tr!("{} drives nothing yet: click it, then touch any value in the inspector", name) } else { tr!("{} drives {} · right-click to rename, loop or learn MIDI", name, drives) };
        self.hint(&r, tip);
        kit::context_menu(t, &r).show(|ui| {
            if ui.add_enabled(m.value != MACRO.default, egui::Button::new(format!("{}  {}", icons::ARROW_U_UP_LEFT, tr!("Reset")))).clicked() {
                self.run("macro.set", json!({ "scene": scene, "index": i, "value": MACRO.default }));
                ui.close();
            }
            if ui.button(format!("{}  {}", icons::PENCIL_SIMPLE, tr!("Rename…"))).clicked() {
                self.rename = Some(shell::Renaming::macro_(scene, i, &m.name));
                ui.close();
            }
            if !empty && let Some(live) = &mut self.live {
                ui.separator();
                let key = (scene.to_string(), i);
                for (bars, label) in [(1, tr!("Loop 1 bar")), (2, tr!("Loop 2 bars")), (4, tr!("Loop 4 bars"))] {
                    if ui.button(format!("{}  {label}", icons::ARROWS_CLOCKWISE)).on_hover_text(tr!("Records what this macro does from the next bar, then plays it by itself until you touch it")).clicked() {
                        let l = looper::Loop::new(bars, live.beats(), m.value);
                        live.loops.insert(key.clone(), l);
                        ui.close();
                    }
                }
                if ui.add_enabled(live.loops.contains_key(&key), egui::Button::new(format!("{}  {}", icons::X, tr!("Stop loop")))).clicked() {
                    live.loops.remove(&key);
                    ui.close();
                }
            }
            ui.separator();
            self.learn_items(ui, &target);
        });
    }

    /// A variation's button: its letter, lit while the macros are where it has them.
    fn variation_button(&mut self, ui: &mut egui::Ui, t: &Theme, scene: &str, k: usize, v: &velo_core::Variation, macros: &[velo_core::Macro]) {
        let on = v.macros.iter().zip(macros).all(|(a, m)| (a - m.value).abs() < 1e-4);
        let letter = midi::variation_letter(k).to_string();
        let r = widgets::deck_key(ui, t, variation_key(t), &letter, &letter, on);
        let target = Target::Variation(k);
        let what = if v.name.is_empty() { letter.clone() } else { format!("{letter} · {}", v.name) };
        self.hint(&r, tr!("Variation {}: click recalls it · Shift+click morphs there over a bar · right-click for more", what));
        if self.learnable(ui, &r, &target) {
            return;
        }
        let recall = |morph: bool| {
            let mut props = json!({ "scene": scene, "index": k });
            if morph {
                props["morph_beats"] = json!(MORPH_BEATS);
            }
            props
        };
        if r.clicked() {
            let shift = ui.input(|i| i.modifiers.shift);
            self.run("variation.recall", recall(shift));
        }
        kit::context_menu(t, &r).show(|ui| {
            if ui.button(format!("{}  {}", icons::PLAY, tr!("Recall"))).clicked() {
                self.run("variation.recall", recall(false));
                ui.close();
            }
            if ui.button(format!("{}  {}", icons::WAVE_SINE, tr!("Morph there over a bar"))).clicked() {
                self.run("variation.recall", recall(true));
                ui.close();
            }
            ui.separator();
            self.learn_items(ui, &target);
            ui.separator();
            if ui.button(format!("{}  {}", icons::TRASH, tr!("Remove"))).clicked() {
                self.run("variation.remove", json!({ "scene": scene, "index": k }));
                ui.close();
            }
        });
    }

    /// The engine follows the active scene; the preview comes back.
    /// A lost GPU or a render thread that stopped drawing: the event loop starts the engine
    /// again; a new one is taken up as at start, the scene that was out back out at once.
    fn watch_engine(&mut self, now: f64) {
        let unplugged = self.live.as_ref().and_then(|l| l.shared.borrow_mut().unplugged.take());
        if let Some(name) = unplugged {
            self.say(Tone::Error, tr!("{} was unplugged: the output closed", name));
        }
        let reopened = self.live.as_ref().and_then(|l| l.shared.borrow_mut().reopened.take());
        if let Some(name) = reopened {
            self.say(Tone::Done, tr!("{} is back: the output opened again", name));
        }
        let Some(live) = &self.live else { return };
        // VELO_DEMO_LOSE=seconds: the GPU device destroyed that long in, as a driver reset does
        // (tests of the restart)
        if let Some(at) = std::env::var("VELO_DEMO_LOSE").ok().and_then(|s| s.parse::<f64>().ok())
            && self.restarted.is_none()
            && now > at
            && !live.engine.status.lost.load(std::sync::atomic::Ordering::Relaxed)
        {
            live.engine.device().destroy();
        }
        let fresh = live.shared.borrow_mut().fresh.take();
        match fresh {
            Some(Ok(engine)) => {
                let (shared, was, blackout, sharing, pattern, speed) = (live.shared.clone(), live.live_scene().map(String::from), live.blackout, live.sharing, live.pattern, live.speed);
                let mut live = live::Live::new(engine, shared);
                live.share(sharing);
                live.audio.listen(live::Audio::first_input(&self.settings.audio));
                live.set_link(self.settings.link);
                live.set_lead(self.settings.lead_ms);
                live.audio.set_lag(self.settings.speaker_ms);
                live.set_blackout(blackout);
                live.set_pattern(pattern);
                live.set_speed(speed);
                if let Some(scene) = was.and_then(|id| self.session.project.scene(&id)) {
                    live.resume(scene);
                }
                self.live = Some(live);
                self.sequence.rolling = false;
                self.say(Tone::Error, tr!("The GPU stopped answering: Velo started its engine again"));
                // the replay ran in the engine that went
                if self.replay.take().is_some() {
                    self.say(Tone::Error, tr!("The replay stopped with the engine: turn it on again to keep the last minute"));
                }
            }
            Some(Err(e)) => self.say(Tone::Error, tr!("The GPU stopped answering and didn't come back: {}", e)),
            None if live.broken() && self.restarted.is_none_or(|at| at.elapsed() > Duration::from_secs(10)) => {
                self.restarted = Some(Instant::now());
                live.shared.borrow_mut().requests.push(host::Request::Restart);
            }
            None => {}
        }
    }

    /// The autopilot, once a frame (`now` in seconds): on its turn (on bars a beat early, so the
    /// scene's own boundary lands on it; on time when the seconds are up) or on a drop, the next
    /// scene is launched, its own way, unless one is waiting.
    fn autopilot(&mut self, dt: f32, now: f64) {
        let a = self.settings.autopilot;
        let timeline = a.on && self.sequence_leads();
        self.sequence.rolling &= timeline;
        let Some(live) = &self.live else { return };
        if live.mix > 0. {
            self.pilot.next = None;
            return;
        }
        let beats = live.beats();
        // heard every frame, the autopilot on or not: switched on mid-track it must not take
        // the bass it never followed for one that just came back
        let drop = self.pilot.dropped(live.sources()[BASS], dt, beats);
        let dropped = drop && a.drops;
        // the sections too: a drop turns unless a turn came in the last bar, another section
        // only 4 bars after one
        let was = self.pilot.sections.section();
        let section = self.pilot.sections.step(velo_engine::section::BANDS.map(|(low, high)| live.engine.wave.band(low, high)), beats, dt);
        let new = section != was && section != Section::None;
        if new && section == Section::Drop && self.pilot.sections.after >= 8 && self.settings.beat_one_on_drops && self.music_leads() {
            // the beat nearest where the drop was heard becomes a bar's first: whole beats, the
            // phase as auto-BPM has it
            let bpm = live.clock()[0];
            let heard = beats - f64::from(velo_engine::section::LAG_S + self.settings.lead_ms / 1000.0) * f64::from(bpm) / 60.0;
            // moved by whole beats on the engine's own clock: a beat count read here is a frame old
            live.shift_beats(velo_engine::section::downbeat_shift(heard));
            self.pilot.next = None;
        }
        let since = (beats - self.pilot.turned).abs();
        let sectioned = a.sections && new && since >= if section == Section::Drop { 4.0 } else { 16.0 };
        // silence too, every frame; the silence scene only goes out while the autopilot plays
        let scene = a.on.then(|| self.session.project.scenes.iter().find(|s| s.silence && s.layer == Layer::Scene)).flatten().map(|s| s.id.clone());
        let on_it = scene.as_deref().is_some_and(|s| live.live_scene() == Some(s) || live.armed(s).is_some());
        let out = live.live_scene().map(String::from);
        // (the timeline's own music is quiet where it's quiet: the blocks are laid over it)
        let silent = live.audio.silent() && live.audio.timeline.is_none() && !(timeline && self.song().is_some());
        match self.pilot.hush(silent, dt, a.silence_s as f32, scene.as_deref(), out.as_deref(), on_it) {
            Hush::Turns => {}
            Hush::Hold => return,
            Hush::Go(id) => {
                self.launch(&id);
                self.pilot.next = None;
                return;
            }
            // the sequence takes up the block it was on
            Hush::Back(_) if self.sequence_leads() => self.sequence.rolling = false,
            Hush::Back(back) => {
                match back.filter(|id| self.session.project.scene(id).is_some()) {
                    Some(id) => self.launch(&id),
                    None => self.turn(None),
                }
                self.pilot.next = None;
                return;
            }
        }
        if timeline {
            self.pilot.next = None;
            return self.play_sequence(drop);
        }
        let Some(live) = &self.live else { return };
        // a scene launched by hand that takes no turns is the performer's: it stays
        if !a.on || self.held_by_hand() || self.session.project.scenes.len() < 2 || self.pilot.timed != a.timed {
            (self.pilot.next, self.pilot.timed) = (None, a.timed);
            return;
        }
        // where the turn is counted, how long a turn is, and how early it's taken
        let (at, period, early) = if a.timed { (now, f64::from(a.seconds.max(1)), 0.0) } else { (beats, f64::from(a.bars.max(1)) * 4.0, 1.0) };
        let next = *self.pilot.next.get_or_insert(if a.timed { now + period } else { (beats / period).floor() * period + period });
        if live.engine.status.armed().is_some() || (at < next - early && !dropped && !sectioned) {
            return;
        }
        self.pilot.turned = beats;
        // on the clock the next turn counts from this launch; on bars it stays on the grid
        self.pilot.next = Some(match (at >= next - early, a.timed) {
            (_, true) => now + period,
            (true, false) => next + period,
            (false, false) => next,
        });
        let random = a.random.then(|| (beats * 7919.0).fract().abs());
        if let Some(id) = next_turn(&self.session.project.scenes, live.live_scene(), random, &self.settings.scene_costs, self.output_hz()) {
            self.launch(&id);
        }
    }

    /// Starts measuring every scene (`app.measure`), from the first.
    fn measure_all(&mut self) {
        let Some(live) = &self.live else { return };
        if !live.engine.device().features().contains(eframe::wgpu::Features::TIMESTAMP_QUERY) {
            self.say(Tone::Error, tr!("This GPU doesn't time its work: there's nothing to measure the scenes with"));
            return;
        }
        let scenes = self.session.project.scenes.iter().map(|s| s.id.clone()).collect();
        self.measure = Some(Measure::new(scenes, self.session.active_scene.clone()));
    }

    /// The measuring's frame: the next scene in the editor, its cost kept once settled, and
    /// how far along in the status bar.
    fn measure_step(&mut self, ctx: &egui::Context) {
        let Some(m) = &mut self.measure else { return };
        let project = &self.session.project;
        // a scene deleted meanwhile is passed over
        m.todo.retain(|id| project.scene(id).is_some());
        // while its files still load the graph is built again once they're in: not timed till then
        let loading = self.live.as_ref().zip(m.todo.last().and_then(|id| project.scene(id))).is_some_and(|(l, s)| s.nodes.iter().any(|n| l.media(&n.id).is_some_and(|m| m.get().is_none())));
        let cost = self.live.as_ref().and_then(|l| l.scene_cost()).filter(|_| !loading).map(|(id, ms)| (id.to_string(), ms));
        match m.step(self.session.active_scene.as_deref(), cost.as_ref().map(|(id, ms)| (id.as_str(), *ms)), ctx.input(|i| i.time)) {
            Measuring::Edit(id) => self.run("scene.select", json!({ "scene": id })),
            Measuring::Wait => {}
            Measuring::Measured(id, ms) => _ = self.settings.scene_costs.insert(id, ms),
            Measuring::Done => {
                if let Some(m) = self.measure.take() {
                    self.measured(m);
                }
                return;
            }
        }
        if let Some(m) = &self.measure
            && let Some(scene) = m.todo.last().and_then(|id| self.session.project.scene(id))
        {
            self.info_next = tr!("Measuring every scene · {} of {}: {} · Esc stops", m.total - m.todo.len() + 1, m.total, scene.name);
        }
        ctx.request_repaint();
    }

    /// The measuring over (done or stopped): the scene edited before back in the editor, and
    /// how many of those measured are heavy here.
    fn measured(&mut self, m: Measure) {
        self.check.open |= std::mem::take(&mut self.check.back);
        if let Some(back) = m.back.filter(|id| id == velo_core::SHARED || self.session.project.scene(id).is_some()) {
            self.run("scene.select", json!({ "scene": back }));
        }
        let hz = self.output_hz();
        if m.done.is_empty() {
            return self.say(Tone::Action, tr!("No scene was measured"));
        }
        let heavies = m.done.iter().filter(|id| self.settings.scene_costs.get(*id).is_some_and(|&ms| heavy(ms, hz))).count();
        self.say(if heavies > 0 { Tone::Action } else { Tone::Done }, tr!("Scenes measured: {} of {} heavy here", heavies, m.done.len()));
    }

    fn sync_live(&mut self, ctx: &egui::Context) {
        self.watch_engine(ctx.input(|i| i.time));
        self.sync_timeline();
        self.autopilot(ctx.input(|i| i.stable_dt).min(0.1), ctx.input(|i| i.time));
        self.keep_music();
        self.export_step();
        self.hear_take();
        self.measure_step(ctx);
        self.usage.sample(self.live.as_ref().map(|l| l.fps));
        let wanted = self.preview_wanted();
        let Some(live) = &mut self.live else { return };
        live.program_monitor = matches!(self.workspace, Workspace::Live | Workspace::Timeline);
        live.budget = self.usage.vram_budget;
        #[cfg(target_os = "macos")]
        {
            live.shared_memory = self.usage.memory_total;
        }
        if let Some((scene, beats)) = self.session.morph.take() {
            live.morph(scene, beats);
        }
        let scene = self.session.active();
        live.engine.status.adaptive.store(self.settings.adaptive_nodes, Relaxed);
        let mut error = live.sync(ctx, &self.session.project, self.session.revision(), scene, wanted, self.settings.half_blur);
        // what the edited scene costs the GPU, kept for its card's heavy badge
        if let Some((id, ms)) = live.scene_cost() {
            // a new line only the first time: this runs every frame
            match self.settings.scene_costs.get_mut(id) {
                // smoothed over about a second, so a scene near the line doesn't flicker on and off
                Some(was) => *was += (ms - *was) * 0.02,
                None => _ = self.settings.scene_costs.insert(id.to_string(), ms),
            }
        }
        // sharing that stopped (no NDI runtime, no DirectX 11): said, and off
        let unshared = live.engine.status.share_error.lock().ok().and_then(|mut e| e.take());
        if unshared.is_some() {
            live.sharing = None;
        }
        // a recording finished (stopped here, or failed on its own)
        let recorded = live.engine.status.recorded.lock().ok().and_then(|mut r| r.take());
        // and a still or a replay saved
        let saved = live.engine.status.saved.lock().ok().and_then(|mut s| s.take());
        // what the GPU refused that no build caught: said, never a crash
        if let Some(e) = live.engine.status.gpu_error.lock().ok().and_then(|mut e| e.take()) {
            error.get_or_insert(e);
        }
        // the Audio In being tuned sets the detectors: the selected one, else the edited scene's
        // first, else the live scene's, else the shared signals' (one input, one analyzer): an
        // Audio In shared from a scene goes on tuning them
        fn audio_in<'a>(s: Option<&'a velo_core::Scene>, selected: &[String]) -> Option<&'a velo_core::Node> {
            let mut ins = s?.nodes.iter().filter(|n| n.kind == velo_core::AUDIO && !n.off);
            ins.clone().find(|n| selected.contains(&n.id)).or_else(|| ins.next())
        }
        let tuner = audio_in(scene, &self.canvas.selected).or_else(|| audio_in(live.live_scene().and_then(|id| self.session.project.scene(id)), &[])).or_else(|| audio_in(Some(&self.session.project.shared), &[]));
        let detection = live::detection(tuner);
        live.audio.tune(detection);
        if live.live_scene().is_some()
            && let Some((drop, launch)) = self.demo_drop.take()
        {
            if let Some(scene) = self.session.project.scene(&drop).filter(|_| launch) {
                live.launch(scene);
            }
            self.session.active_scene = Some(drop);
        }
        if let Some(e) = error {
            self.say(Tone::Error, tr!("A node couldn't be built: {}", e));
        }
        if let Some(e) = unshared {
            self.say(Tone::Error, tr!("Sharing stopped: {}", e));
        }
        match recorded {
            Some(Ok(path)) => self.toast = Some(shell::Toast::file(tr!("Recorded {}", path.display()), &path)),
            // the replay runs where a recording would: when it's on, it's what stopped
            Some(Err(e)) if self.replay.take().is_some() => self.say(Tone::Error, tr!("The replay stopped: {}", e)),
            Some(Err(e)) => {
                self.recording = None;
                if self.export.is_some() {
                    self.end_export();
                }
                self.say(Tone::Error, tr!("The recording stopped: {}", e));
            }
            None => {}
        }
        match saved {
            Some(Ok(path)) => self.toast = Some(shell::Toast::file(tr!("Saved {}", path.display()), &path)),
            Some(Err(e)) => self.say(Tone::Error, tr!("Couldn't save it: {}", e)),
            None => {}
        }
    }

    /// Records the output to a new movie in the Movies folder (Videos elsewhere), or stops it.
    fn toggle_record(&mut self) {
        if self.replay.is_some() {
            return self.say(Tone::Error, tr!("Turn the replay off to record: one or the other runs"));
        }
        let name = self.file_name();
        let found = if self.recording.is_none() { ffmpeg::find() } else { None };
        let Some(live) = &mut self.live else { return };
        if self.recording.take().is_some() {
            live.record(None);
            self.say(Tone::Action, tr!("Finishing the recording…"));
            return;
        }
        // none on the computer: Velo asks to fetch one, and records once it's in
        let Some(ffmpeg) = found else {
            return self.offer_ffmpeg(|app| {
                if app.recording.is_none() {
                    app.toggle_record();
                }
            });
        };
        let Some(dir) = captures_dir() else {
            self.say(Tone::Error, tr!("No folder to record into"));
            return;
        };
        let Some(path) = (1..10_000).map(|n| dir.join(format!("{name} {n}.mp4"))).find(|p| !p.exists()) else { return };
        let canvas = &self.session.project.canvas;
        let audio = (!self.settings.record_mute).then(|| live.heard());
        live.record(Some(velo_engine::record::Spec { path: path.clone(), size: [canvas.width, canvas.height], fps: canvas.fps.max(1), audio, ffmpeg, framing: self.settings.record_framing, replay: None, from: None }));
        self.recording = Some((path, std::time::Instant::now()));
        self.say(Tone::Action, if self.settings.record_mute { tr!("Recording the output, without sound") } else { tr!("Recording the output and its sound") });
    }

    /// A new file beside the recordings for a still or a replay: the project's name and the time.
    fn capture_path(&self, ext: &str) -> Option<PathBuf> {
        let (dir, name) = (captures_dir()?, format!("{} {}", self.file_name(), stamp()));
        (1..100).map(|n| dir.join(if n == 1 { format!("{name}.{ext}") } else { format!("{name} {n}.{ext}") })).find(|p| !p.exists())
    }

    /// The output's next frame saved full size as a PNG beside the recordings, the framing's part
    /// of it; a toast says where.
    fn save_still(&mut self) {
        let Some(path) = self.capture_path("png") else { return self.say(Tone::Error, tr!("No folder to record into")) };
        if let Some(live) = &self.live {
            live.engine.send(velo_engine::Command::Still { path, framing: self.settings.record_framing });
        }
    }

    /// The replay buffer on (the output's last minute kept on disk, to save at any moment), or
    /// off, its files let go. It runs where a recording would, so not beside one.
    fn toggle_replay(&mut self) {
        if let Some(live) = &mut self.live
            && self.replay.take().is_some()
        {
            live.record(None);
            return;
        }
        if self.recording.is_some() {
            return self.say(Tone::Error, tr!("Stop the recording first: one or the other runs"));
        }
        if !velo_engine::record::HARDWARE {
            return self.say(Tone::Error, tr!("The replay needs the GPU's video encoder, which Velo uses on a Mac: here it would take several CPU cores all show long"));
        }
        let Some(ffmpeg) = ffmpeg::find() else { return self.say(Tone::Error, tr!("The replay needs ffmpeg: Record offers to download it")) };
        let Some(live) = &mut self.live else { return };
        let replay = match velo_engine::record::Replay::new((!self.settings.record_mute).then(|| live.heard())) {
            Ok(replay) => replay,
            Err(e) => return self.say(Tone::Error, tr!("The replay couldn't start: {}", e)),
        };
        let canvas = &self.session.project.canvas;
        let spec = velo_engine::record::Spec { path: replay.dir.clone(), size: [canvas.width, canvas.height], fps: canvas.fps.max(1), audio: None, ffmpeg, framing: self.settings.record_framing, replay: Some(replay.clone()), from: None };
        live.record(Some(spec));
        self.replay = Some(replay);
        self.say(Tone::Action, tr!("Keeping the output's last minute: Save the replay keeps it"));
    }

    /// The replay's last minute saved as a movie beside the recordings, on a thread of its own.
    fn save_replay(&mut self) {
        let Some(replay) = self.replay.clone() else { return self.say(Tone::Error, tr!("The replay is off: turn it on in Record's right-click menu")) };
        let (Some(path), Some(ffmpeg), Some(live)) = (self.capture_path("mp4"), ffmpeg::find(), &self.live) else { return self.say(Tone::Error, tr!("No folder to record into")) };
        let saved = live.engine.status.saved.clone();
        let spawned = std::thread::Builder::new().name("velo replay".into()).spawn(move || {
            let result = velo_engine::record::save_replay(&replay, &ffmpeg, &path);
            if let Ok(mut saved) = saved.lock() {
                *saved = Some(result);
            }
        });
        match spawned {
            Ok(_) => self.say(Tone::Action, tr!("Saving the replay…")),
            Err(e) => self.say(Tone::Error, tr!("Couldn't save it: {}", e.to_string())),
        }
    }

    /// The preview is wanted where it shows: the floating card, behind the canvas, the split
    /// canvas' picture (it hides the card: without it here, the picture beside or under the nodes
    /// froze while an output window kept going), or an Output node's viewer.
    fn preview_wanted(&self) -> bool {
        if self.workspace != Workspace::Studio {
            return true;
        }
        let output_node = self.session.active().is_some_and(|s| s.nodes.iter().any(|n| node_kind(&n.kind).is_some_and(|k| k.category == Category::Output)));
        !self.settings.hide_preview || self.settings.preview_background || self.settings.split != Split::Off || output_node
    }

    /// Where the outputs are, in the order they opened.
    fn live_outputs(&self) -> Vec<host::Target> {
        self.live.as_ref().map(|l| l.shared.borrow().outputs.clone()).unwrap_or_default()
    }

    /// The frames a second the output shows: the refresh of the display the first output is on
    /// (it paces the engine), else the canvas's frame rate.
    fn output_hz(&self) -> f32 {
        let canvas = self.session.project.canvas.fps.max(1) as f32;
        let Some(live) = &self.live else { return canvas };
        let shared = live.shared.borrow();
        let hz = match shared.outputs.first() {
            Some(host::Target::Display(name)) => shared.displays.iter().find(|d| &d.name == name).and_then(|d| d.hz),
            _ => None,
        };
        hz.filter(|&hz| hz >= 1.0).unwrap_or(canvas)
    }

    /// The frame-time HUD over the canvas's top-left corner: the engine's rate, the render
    /// thread's frame times of the last few seconds against the canvas's budget, frames late
    /// for the output and stalls, and what the UI costs.
    fn hud(&mut self, ctx: &egui::Context, t: &Theme, view: egui::Rect) {
        let Some(live) = &self.live else { return };
        let s = &live.engine.status;
        let (fps, us, late, stalls) = (live.fps, s.frame_us.load(Relaxed), s.late.load(Relaxed), s.stalls.load(Relaxed));
        self.frame_times.push_back(us as f32 / 1000.0);
        while self.frame_times.len() > 240 {
            self.frame_times.pop_front();
        }
        let budget = 1000.0 / self.output_hz();
        let (ui_avg, ui_worst) = self.cpu.stats();
        let times = &self.frame_times;
        egui::Area::new(Id::unique("hud")).order(egui::Order::Middle).fixed_pos(view.left_top() + egui::vec2(t.pad, t.pad)).interactable(false).show(ctx, |ui| {
            Frame::new().fill(t.bg_panel).stroke(egui::Stroke::new(1.0, t.line)).corner_radius(t.radius_md).inner_margin(t.pad).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = t.gap;
                let line = |ui: &mut egui::Ui, text: String, color| ui.label(RichText::new(text).font(Theme::mono(t.text_xs)).color(color));
                ui.horizontal(|ui| {
                    line(ui, tr!("ENGINE").into(), t.fg_muted);
                    ui.label(RichText::new(format!("{fps:.0} fps")).font(Theme::mono(t.text_md)).color(t.fg_text));
                });
                // each frame's time, one pixel each from the right; the budget as a line
                let (rect, _) = ui.allocate_exact_size(egui::vec2(240.0, 48.0), egui::Sense::hover());
                let top = (budget * 2.0).max(times.iter().copied().fold(0.0, f32::max));
                let y = |ms: f32| rect.bottom() - (ms / top).min(1.0) * rect.height();
                let painter = ui.painter();
                painter.rect_filled(rect, t.radius_sm, t.bg_field);
                painter.hline(rect.x_range(), y(budget), egui::Stroke::new(1.0, t.warn.gamma_multiply(0.6)));
                let n = times.len();
                let points = times.iter().enumerate().map(|(i, &ms)| egui::pos2(rect.right() - (n - 1 - i) as f32, y(ms))).collect();
                painter.add(egui::Shape::line(points, egui::Stroke::new(1.0, t.accent)));
                line(ui, tr!("frame {} ms · budget {} ms", format!("{:.2}", us as f32 / 1000.0), format!("{budget:.1}")), t.fg_text);
                line(ui, tr!("late {} · stalls {}", late, stalls), if late + stalls > 0 { t.warn } else { t.fg_muted });
                line(ui, tr!("UI {} ms · worst {} ms", format!("{:.1}", ui_avg * 1000.0), format!("{:.1}", ui_worst * 1000.0)), t.fg_muted);
            });
        });
    }

    fn preview_overrides(&self, ui: &mut egui::Ui, t: &Theme) {
        use egui::{Align2, Sense, vec2};
        let w = ui.available_width();
        let (blackout, frozen, pattern) = self.live.as_ref().map_or((false, false, false), |l| (l.blackout, l.frozen, l.pattern));
        // adjusting the projection, the preview shows it landing on the output
        let adjusting = self.live.as_ref().is_some_and(|l| l.shared.borrow().adjust.is_some());
        // Output overrides stay visible even when the scene name is long.
        for (on, what, color) in [(blackout, tr!("BLACKOUT"), t.warn), (frozen, tr!("FROZEN"), t.accent), (pattern, tr!("TEST PATTERN"), t.warn), (adjusting, tr!("PROJECTION"), t.accent)] {
            if on {
                let (strip, _) = ui.allocate_exact_size(vec2(w, 19.0), Sense::hover());
                ui.painter().rect_filled(strip, 0, color.gamma_multiply(0.10));
                kit::fit_text(ui.painter(), strip.center(), Align2::CENTER_CENTER, what, Theme::mono(t.text_xs), color, w - t.pad);
            }
        }
    }

    /// The floating monitor keeps the output unobstructed. Drag its lower left corner
    /// to resize around the top right pivot, or double click the grip for automatic sizing.
    fn preview_card(&mut self, ctx: &egui::Context, t: &Theme, view: egui::Rect) {
        use egui::{Align, Align2, CornerRadius, Layout, Rect, Sense, Stroke, vec2};
        let c = self.session.project.canvas;
        let aspect = c.width.max(1) as f32 / c.height.max(1) as f32;
        let max_h = (view.height() * 0.75 - t.bar_h).max(64.0);
        let max_w = (view.width() * 0.75).min(max_h * aspect).max(184.0);
        let w = self.canvas.preview_width.unwrap_or((view.width() * 0.32).min(304.0)).clamp(184.0, max_w);
        let h = (w / aspect).clamp(60.0, max_h);
        let picture = self.live.as_ref().and_then(live::Live::picture);
        let tip = self.tip(tr!("Hide the preview"), "stage.preview");
        // the program while the selected scene is the live one, else that scene alone, with
        // its Launch button (or its countdown, once launched)
        // (while the shared signals are edited it shows the program: the live scene's)
        let shown = self.session.active().filter(|s| s.id != velo_core::SHARED).or_else(|| self.live.as_ref().and_then(|l| l.live_scene()).and_then(|id| self.session.project.scene(id)));
        let (scene, name) = shown.map(|s| (s.id.clone(), s.name.clone())).unwrap_or_default();
        let on_air = self.live.as_ref().is_none_or(|l| l.live_scene() == Some(scene.as_str()));
        let armed = self.live.as_ref().and_then(|l| l.armed(&scene));
        let launch_tip = self.tip(tr!("Launch"), "stage.launch");
        // A small tally light follows the beat without flashing the entire window.
        let beat = if on_air && t.motion > 0.0 { self.live.as_ref().map_or(0.0, |l| l.clock()[1]) } else { 0.0 };
        let mut launch = false;
        let (mut hide, mut behind) = (false, self.settings.preview_background);
        // a little window: drag it anywhere, it stays where you left it
        let shown =
            egui::Area::new(Id::unique("preview-card")).order(egui::Order::Middle).default_pos(view.right_top() + egui::vec2(-t.pad, t.pad)).pivot(egui::Align2::RIGHT_TOP).movable(true).constrain_to(view.shrink(t.pad)).show(ctx, |ui| {
                Frame::new().fill(t.bg_panel).stroke(Stroke::new(1.0, t.line)).corner_radius(t.radius_md).shadow(ctx.global_style().visuals.popup_shadow).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
                    ui.set_width(w);
                    ui.allocate_ui_with_layout(vec2(w, t.bar_h), Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(t.gap);
                        hide = kit::icon_button(ui, t, icons::X, &tip, false).clicked();
                        if kit::icon_button(ui, t, icons::PICTURE_IN_PICTURE, tr!("Show the preview behind the canvas"), behind).clicked() {
                            behind ^= true;
                        }
                        if !on_air {
                            let r = kit::icon_button(ui, t, icons::PLAY, &launch_tip, armed.is_some());
                            launch = !self.learnable(ui, &r, &Target::LaunchSelected) && r.clicked();
                            if let Some(progress) = armed {
                                widgets::countdown(ui, t, progress);
                            }
                        } else if w >= 280.0 {
                            ui.label(RichText::new(format!("{}×{}", c.width, c.height)).font(Theme::mono(t.text_xs)).color(t.fg_muted));
                            ui.add_space(t.gap);
                        }
                        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), t.bar_h), Sense::hover());
                        let painter = ui.painter_at(bar);
                        let (what, color) = if on_air { (tr!("LIVE"), t.accent) } else { (tr!("PREVIEW"), t.fg_muted) };
                        let label = painter.layout_no_wrap(what.into(), Theme::mono(t.text_xs), color);
                        let light = bar.left_center() + vec2(16.0, 0.0);
                        let compact = bar.width() < label.size().x + 68.0;
                        let width = if compact { 16.0 } else { label.size().x + 22.0 };
                        let chip = Rect::from_center_size(light + vec2(width / 2.0 - 8.0, 0.0), vec2(width, 18.0));
                        painter.rect_filled(chip, t.radius_sm, color.gamma_multiply(0.10));
                        painter.circle_filled(light, 3.0 + 3.5 * beat, color.gamma_multiply(0.22 * beat));
                        painter.circle_filled(light, 2.6, color);
                        if !compact {
                            painter.galley(light + vec2(6.0, -label.size().y / 2.0), label, color);
                        }
                        let at = chip.right_center() + vec2(t.pad, 0.0);
                        let (_, cut) = kit::fit_text(&painter, at, Align2::LEFT_CENTER, &name, t.body(), t.fg_text, bar.right() - at.x - t.gap);
                        if compact || cut {
                            ui.interact(bar, ui.scope_id().with("scene"), Sense::hover()).on_hover_text(format!("{what} · {name}"));
                        }
                    });
                    self.preview_overrides(ui, t);
                    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                    let corners = CornerRadius { sw: t.radius_md, se: t.radius_md, ..CornerRadius::ZERO };
                    let painter = ui.painter();
                    painter.rect_filled(rect, corners, t.bg_field);
                    if let Some(id) = picture {
                        let size = vec2(w.min(h * aspect), h.min(w / aspect));
                        let round = if (size - rect.size()).length() < 0.5 { corners } else { CornerRadius::ZERO };
                        egui::Image::new((id, size)).corner_radius(round).tint(t.picture_tint()).paint_at(ui, Rect::from_center_size(rect.center(), size));
                    } else {
                        kit::fit_text(painter, rect.center(), Align2::CENTER_CENTER, tr!("Nothing goes out yet"), t.small(), t.fg_muted, w - t.pad);
                    }
                    let grip = Rect::from_min_size(rect.left_bottom() - vec2(0.0, 21.0), vec2(21.0, 21.0));
                    let resize = ui.interact(grip, ui.scope_id().with("resize"), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeNeSw);
                    if resize.double_clicked() {
                        self.canvas.preview_width = None;
                    } else if resize.dragged() {
                        let axis = vec2(-1.0, 1.0 / aspect);
                        let delta = resize.drag_delta().dot(axis) / axis.length_sq();
                        self.canvas.preview_width = Some((w + delta).clamp(184.0, max_w));
                    }
                    if resize.hovered() || resize.dragged() || ui.rect_contains_pointer(rect) {
                        for length in [5.0, 10.0] {
                            let p = rect.left_bottom() + vec2(5.0, -5.0);
                            let line = [p - vec2(0.0, length), p + vec2(length, 0.0)];
                            painter.line_segment(line, Stroke::new(3.0, egui::Color32::BLACK.gamma_multiply(0.45)));
                            painter.line_segment(line, Stroke::new(1.3, egui::Color32::WHITE));
                        }
                    }
                });
            });
        self.canvas.covered = Some(shown.response.rect);
        if hide {
            self.settings.hide_preview = true;
        }
        if launch {
            self.launch(&scene);
        }
        self.settings.preview_background = behind;
    }

    /// A Grid's settings shown as what they are: the grid's size and gaps, a map of its
    /// cells (each with the picture of the input that fills it), and the picked cell's input,
    /// fit and corners.
    fn grid_section(&mut self, ui: &mut egui::Ui, t: &Theme, node: &str, first: bool) {
        let Some(scene) = self.session.active_shared() else { return };
        let Some(n) = scene.node(node).cloned() else { return };
        let get = |id: &str| n.params.get(id).copied();
        let (cols, rows) = (get("columns").map_or(2, |v| v[0].round() as u32).clamp(1, 4), get("rows").map_or(2, |v| v[0].round() as u32).clamp(1, 4));
        let (gap, gaps) = (get("gap").map_or(0.0, |v| v[0]).max(0.0), get("gaps").map_or(0, |v| v[0].round() as usize).min(2));
        let back = get("background").unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let cell_of = |c: usize| get(&format!("cell_{}", c + 1)).unwrap_or(if c < 8 { [(c + 1) as f32, 0.0, 0.0, 0.0] } else { [0.0; 4] });
        // what feeds each input: its node's id and name
        let feeds: Vec<Option<(String, String)>> = (0..8u8).map(|p| scene.wire_into(node, p).and_then(|e| scene.node(&e.from.0)).map(|f| (f.id.clone(), f.name.clone()))).collect();
        let mut sets: Vec<(String, [f32; 4], bool)> = Vec::new();
        let mut close = false;
        kit::section(ui, t, icons::GRID_FOUR, tr!("GRID"), first, |ui| {
            ui.add_space(t.gap);
            let w = (ui.available_width() - t.gap) / 2.0;
            ui.horizontal(|ui| {
                for (label, id, mut v) in [(tr!("COLUMNS"), "columns", cols), (tr!("ROWS"), "rows", rows)] {
                    let r = kit::scrub(ui, t, label, &mut v, 1..=4, w);
                    if r.changed() {
                        sets.push((id.into(), [v as f32, 0.0, 0.0, 0.0], true));
                    }
                    close |= r.drag_stopped() || r.lost_focus();
                }
            });
            ui.horizontal(|ui| {
                let mut px = gap.round() as u32;
                let r = kit::scrub(ui, t, tr!("GAP PX"), &mut px, 0..=200, w);
                if r.changed() {
                    sets.push(("gap".into(), [px as f32, 0.0, 0.0, 0.0], true));
                }
                close |= r.drag_stopped() || r.lost_focus();
                // the background beside it, in what's left of the row
                let (r, picked) = widgets::color(ui, t, tr!("Background"), back);
                r.on_hover_text(tr!("Background"));
                if let Some(c) = picked {
                    sets.push(("background".into(), c, true));
                }
            });
            kit::label(ui, t, tr!("Gaps"));
            if let Some(i) = kit::segmented(ui, t, gaps, &[tr!("Everywhere"), tr!("Inside"), tr!("Outside")]) {
                sets.push(("gaps".into(), [i as f32, 0.0, 0.0, 0.0], false));
            }
        });
        // the map: the canvas' shape, the cells as the shader lays them out
        let count = (cols * rows) as usize;
        let mut picked = self.canvas.grid_cell.min(count - 1);
        let canvas = self.session.project.canvas;
        let size = egui::vec2(canvas.width.max(1) as f32, canvas.height.max(1) as f32);
        kit::section(ui, t, icons::IMAGES, tr!("CELLS"), false, |ui| {
            ui.add_space(t.gap);
            let width = ui.available_width();
            let (map, _) = ui.allocate_exact_size(egui::vec2(width, width * size.y / size.x), egui::Sense::hover());
            let k = width / size.x;
            let back_color: egui::Color32 = egui::Rgba::from_rgb(back[0], back[1], back[2]).into();
            ui.painter().rect_filled(map, t.radius_sm, back_color);
            let outer = if gaps != 1 { gap } else { 0.0 } * k;
            let inner = if gaps != 2 { gap } else { 0.0 } * k;
            let grid = egui::vec2(cols as f32, rows as f32);
            let cell = ((map.size() - egui::Vec2::splat(2.0 * outer) - (grid - egui::Vec2::splat(1.0)) * inner) / grid).max(egui::vec2(4.0, 4.0));
            for c in 0..count {
                let (x, y) = ((c as u32 % cols) as f32, (c as u32 / cols) as f32);
                let r = egui::Rect::from_min_size(map.min + egui::vec2(outer + x * (cell.x + inner), outer + y * (cell.y + inner)), cell);
                let s = cell_of(c);
                let input = s[0].round() as usize;
                let corner = (s[2] * k).clamp(0.0, cell.min_elem() / 2.0);
                let source = input.checked_sub(1).and_then(|i| feeds.get(i)).and_then(|f| f.as_ref());
                match source.and_then(|(id, _)| self.live.as_ref().and_then(|l| l.thumb(id))) {
                    Some((tex, uv)) => egui::Image::new((tex, r.size())).uv(uv).corner_radius(corner).tint(t.picture_tint()).paint_at(ui, r),
                    None => {
                        ui.painter().rect_filled(r, corner, t.bg_field);
                    }
                }
                // the cell's number in its corner; in its middle, what it shows when nothing's drawn
                kit::fit_text(ui.painter(), r.left_top() + egui::vec2(6.0, 4.0), egui::Align2::LEFT_TOP, (c + 1).to_string(), Theme::mono(t.text_xs), t.fg_text, r.width() - 8.0);
                if source.is_none() {
                    let text = if input == 0 { tr!("None").to_string() } else { tr!("Input {}", input) };
                    kit::fit_text(ui.painter(), r.center(), egui::Align2::CENTER_CENTER, text, t.small(), t.fg_muted, r.width() - 8.0);
                }
                let resp = ui.interact(r, ui.scope_id().with(("grid cell", node, c)), egui::Sense::click()).on_hover_text(tr!("Cell {}", c + 1));
                if resp.clicked() {
                    picked = c;
                }
                let (width, color) = if c == picked {
                    (2.0, t.accent)
                } else if resp.hovered() {
                    (1.0, t.fg_muted)
                } else {
                    (1.0, t.line)
                };
                ui.painter().rect_stroke(r, corner, egui::Stroke::new(width, color), egui::StrokeKind::Inside);
            }
        });
        self.canvas.grid_cell = picked;
        // the picked cell
        let s = cell_of(picked);
        let id = format!("cell_{}", picked + 1);
        kit::section(ui, t, icons::IMAGE_SQUARE, &tr!("CELL {}", picked + 1), false, |ui| {
            ui.add_space(t.gap);
            let input = (s[0].round().max(0.0) as usize).min(8);
            let name = |i: usize| match i {
                0 => tr!("None").to_string(),
                i => feeds[i - 1].as_ref().map_or_else(|| tr!("{} · not wired", i), |f| format!("{i} · {}", f.1)),
            };
            let r = kit::select_named(ui, t, tr!("Input"), &name(input));
            if let Some(i) = kit::choice_menu(ui, t, &r, Some(input), || (0..=8).map(name)) {
                sets.push((id.clone(), [i as f32, s[1], s[2], 0.0], false));
            }
            let fit = (s[1].round().max(0.0) as usize).min(2);
            kit::label(ui, t, tr!("Fit"));
            if let Some(f) = kit::segmented(ui, t, fit, &[tr!("Fill"), tr!("Fit"), tr!("Stretch")]) {
                sets.push((id.clone(), [s[0], f as f32, s[2], 0.0], false));
            }
            let mut radius = s[2].round().max(0.0) as u32;
            let r = kit::scrub(ui, t, tr!("CORNERS PX"), &mut radius, 0..=200, ui.available_width());
            if r.changed() {
                sets.push((id.clone(), [s[0], s[1], radius as f32, 0.0], true));
            }
            close |= r.drag_stopped() || r.lost_focus();
        });
        self.set_surfaces(node, sets, close);
    }

    /// A Mapping's settings: its background and outlines, then a small map of its surfaces, each
    /// with its picture on it as the projector gets it, and the button that opens its editor
    /// ([`Self::mapping_editor`]), where surfaces are added and removed; then what its surfaces
    /// do on the beat, as any node's parameters.
    fn mapping_section(&mut self, ui: &mut egui::Ui, t: &Theme, node: &str, first: bool) {
        let Some(list) = self.surfaces(node) else { return };
        let Some(n) = self.session.active().and_then(|s| s.node(node)).cloned() else { return };
        let mut sets: Vec<(String, [f32; 4], bool)> = Vec::new();
        kit::section(ui, t, icons::FRAME_CORNERS, tr!("MAPPING"), first, |ui| {
            ui.add_space(t.gap);
            let (_, picked) = widgets::color(ui, t, tr!("Background"), mapping_param(&n, "background"));
            if let Some(c) = picked {
                sets.push(("background".into(), c, true));
            }
            ui.horizontal(|ui| {
                kit::label(ui, t, tr!("Outlines"));
                let mut on = mapping_param(&n, "outlines")[0] > 0.5;
                if kit::right(ui, |ui| kit::switch(ui, t, &mut on, tr!("Outlines"))).on_hover_text(tr!("The surfaces' edges and corners, on the output too, to line them up")).changed() {
                    sets.push(("outlines".into(), [f32::from(u8::from(on)), 0.0, 0.0, 0.0], false));
                }
            });
        });
        let canvas = self.session.project.canvas;
        let (mut close, mut open) = (false, false);
        kit::section(ui, t, icons::IMAGES, tr!("SURFACES"), false, |ui| {
            ui.add_space(t.gap);
            let width = ui.available_width();
            let (map, resp) = ui.allocate_exact_size(egui::vec2(width, width * canvas.height.max(1) as f32 / canvas.width.max(1) as f32), egui::Sense::click_and_drag());
            close = self.surface_map(ui, t, &list, mapping_param(&n, "background"), map, &resp, &mut sets);
            if list.is_empty() {
                kit::hint(ui, t, tr!("Wire a picture into an input, or add a surface in the editor: each one is placed by its corners."));
            } else {
                kit::hint(ui, t, tr!("Drag a corner to where it meets the thing; let go by another surface's corner and they join. The arrows move the picked one a pixel, Shift ten."));
            }
            open = kit::actions(ui, t, &[(kit::Variant::Outline, Some(icons::ARROW_SQUARE_OUT), tr!("Open the editor"))])[0]
                .clone()
                .on_hover_text(tr!("The surfaces in a large window: add and remove them, quads and triangles, and place their corners on the outputs themselves"))
                .clicked();
        });
        self.set_surfaces(node, sets, close);
        if open {
            // its corners on the outputs from the start: Esc there, or its switch, takes them off
            (self.canvas.mapping_editor, self.canvas.mapping_outputs) = (Some(node.to_string()), true);
        }
        self.shader_params(ui, t, node, false);
    }

    /// The surfaces a Mapping node of the edited scene has (None: no such node there).
    fn surfaces(&self, node: &str) -> Option<Vec<Surface>> {
        let scene = self.session.active()?;
        let n = scene.node(node).filter(|n| n.kind == velo_core::MAPPING)?;
        let surface = |s: usize| {
            let triangle = velo_core::surface(scene, n, s)? == velo_core::Surface::Triangle;
            let (top, bottom) = (mapping_param(n, &format!("top_{}", s + 1)), mapping_param(n, &format!("bottom_{}", s + 1)));
            // as the shader goes round a quad: top_n holds its first two, bottom_n the bottom-left
            // then the bottom-right; a triangle has top_n's first for its top
            let quad = [[top[0], top[1]], [top[2], top[3]], [bottom[2], bottom[3]], [bottom[0], bottom[1]]];
            let corners = if triangle { vec![quad[0], quad[2], quad[3]] } else { quad.to_vec() };
            let feed = scene.wire_into(node, s as u8).and_then(|e| scene.node(&e.from.0)).map(|f| (f.id.clone(), f.name.clone()));
            Some(Surface { n: s, triangle, top, bottom, corners, feed })
        };
        Some((0..velo_core::SURFACES).filter_map(surface).collect())
    }

    /// Drag edits share an undo step until the drag ends.
    fn set_surfaces(&mut self, node: &str, sets: Vec<(String, [f32; 4], bool)>, ends: bool) {
        for (param, value, merge) in sets {
            let props = json!({ "node": node, "param": param, "value": value });
            if merge {
                self.run_merge("node.set_param", props, &format!("param {node} {param}"));
            } else {
                self.run("node.set_param", props);
            }
        }
        if ends {
            self.session.close_merge();
        }
    }

    /// A Mapping's surfaces on `map`, a rectangle of the picture's shape that `resp` senses:
    /// each with its picture on it as the projector gets it. A corner drags to where it meets
    /// the thing, and joins another surface's corner when let go by it; while the pointer is on
    /// the map the arrows move the picked corner a pixel (Shift: ten). What that changes goes to
    /// `sets` (as [`Self::set_surfaces`] takes them); true once a drag ends.
    #[allow(clippy::too_many_arguments)]
    fn surface_map(&mut self, ui: &egui::Ui, t: &Theme, list: &[Surface], back: [f32; 4], map: egui::Rect, resp: &egui::Response, sets: &mut Vec<(String, [f32; 4], bool)>) -> bool {
        use velo_engine::projection;
        let canvas = self.session.project.canvas;
        let size = egui::vec2(canvas.width.max(1) as f32, canvas.height.max(1) as f32);
        let (mut surface, mut corner) = self.canvas.mapping;
        let on_map = |q: [f32; 2]| map.min + egui::vec2(q[0], q[1]) * map.size();
        let off_map = |p: egui::Pos2| [(p.x - map.min.x) / map.width(), (p.y - map.min.y) / map.height()];
        // the corner within reach of p: the picked surface's first (a box's faces share
        // corners), else the nearest
        let near = |p: egui::Pos2, prefer: usize| {
            let all = list.iter().flat_map(|s| s.corners.iter().enumerate().map(move |(c, q)| (s.n, c, on_map(*q).distance(p))));
            all.filter(|n| n.2 < 10.0).min_by(|a, b| (a.0 != prefer).cmp(&(b.0 != prefer)).then(a.2.total_cmp(&b.2))).map(|n| (n.0, n.1))
        };
        // pressed: that corner picked, else the surface pressed inside (the one on top)
        if (resp.drag_started() || resp.clicked())
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
        {
            (surface, corner) = match near(p, surface) {
                Some((s, c)) => (s, Some(c)),
                None => list.iter().rev().find(|s| projection::contains(&s.corners, off_map(p))).map_or((surface, None), |s| (s.n, None)),
            };
        }
        let held = list.iter().find(|s| s.n == surface).and_then(|s| Some((s, corner.filter(|&c| c < s.corners.len())?)));
        if let Some((s, c)) = held
            && resp.dragged()
        {
            let (param, value) = s.moved(c, off_map(on_map(s.corners[c]) + resp.drag_delta()));
            sets.push((param, value, true));
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if resp.hover_pos().is_some_and(|p| near(p, surface).is_some()) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        // let go near another surface's corner: on it exactly, so a box's faces meet with no gap
        if let Some((s, c)) = held
            && resp.drag_stopped()
            && let Some(o) = list.iter().filter(|o| o.n != s.n).flat_map(|o| &o.corners).find(|o| on_map(**o).distance(on_map(s.corners[c])) < 6.0)
        {
            let (param, value) = s.moved(c, *o);
            sets.push((param, value, true));
        }
        // the arrows, Shift's first (a plain arrow's pattern would take those too)
        if let Some((s, c)) = held
            && resp.hovered()
        {
            let mut nudge = egui::Vec2::ZERO;
            for (key, d) in [(egui::Key::ArrowLeft, egui::vec2(-1.0, 0.0)), (egui::Key::ArrowRight, egui::vec2(1.0, 0.0)), (egui::Key::ArrowUp, egui::vec2(0.0, -1.0)), (egui::Key::ArrowDown, egui::vec2(0.0, 1.0))] {
                for (modifiers, k) in [(egui::Modifiers::SHIFT, 10.0), (egui::Modifiers::NONE, 1.0)] {
                    nudge += d * k * f32::from(u8::from(ui.input_mut(|i| i.consume_key(modifiers, key))));
                }
            }
            if nudge != egui::Vec2::ZERO {
                let q = s.corners[c];
                let (param, value) = s.moved(c, [q[0] + nudge.x / size.x, q[1] + nudge.y / size.y]);
                sets.push((param, value, true));
            }
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, tr!("Surfaces")));
        let painter = ui.painter_at(map);
        painter.rect_filled(map, t.radius_sm, egui::Color32::from(egui::Rgba::from_rgb(back[0], back[1], back[2])));
        // each picture on its surface as the shader lays it: a quad's through its homography, on
        // a fine grid; a triangle's own three corners (it is flat); white with nothing wired
        const N: u32 = 8;
        for s in list {
            let q: Vec<egui::Pos2> = s.corners.iter().map(|c| on_map(*c)).collect();
            let Some((tex, uv)) = s.feed.as_ref().and_then(|(id, _)| self.live.as_ref()?.thumb(id)) else {
                if s.feed.is_none() {
                    painter.add(egui::Shape::convex_polygon(q, t.picture_tint(), egui::Stroke::NONE));
                }
                continue;
            };
            let mut mesh = egui::Mesh::with_texture(tex);
            if s.triangle {
                for (pos, k) in q.into_iter().zip([[0.5, 0.0], [1.0, 1.0], [0.0, 1.0]]) {
                    mesh.vertices.push(egui::epaint::Vertex { pos, uv: uv.lerp_inside(k), color: t.picture_tint() });
                }
                mesh.add_triangle(0, 1, 2);
            } else if let Some(h) = projection::homography(&[s.corners[0], s.corners[1], s.corners[2], s.corners[3]]) {
                for j in 0..=N {
                    for i in 0..=N {
                        let k = egui::vec2(i as f32, j as f32) / N as f32;
                        mesh.vertices.push(egui::epaint::Vertex { pos: on_map(projection::map(&h, [k.x, k.y])), uv: uv.lerp_inside(k), color: t.picture_tint() });
                    }
                }
                for j in 0..N {
                    for i in 0..N {
                        let a = j * (N + 1) + i;
                        mesh.add_triangle(a, a + 1, a + N + 2);
                        mesh.add_triangle(a, a + N + 2, a + N + 1);
                    }
                }
            }
            painter.add(mesh);
        }
        // the edges, the picked surface's on top with its corners
        let mut order: Vec<&Surface> = list.iter().collect();
        order.sort_by_key(|s| s.n == surface);
        for s in order {
            let q: Vec<egui::Pos2> = s.corners.iter().map(|c| on_map(*c)).collect();
            let picked = s.n == surface;
            let (stroke, dot) = if picked { (egui::Stroke::new(1.5, t.accent), 4.0) } else { (egui::Stroke::new(1.0, t.fg_muted), 2.5) };
            painter.add(egui::Shape::closed_line(q.clone(), stroke));
            let middle = q.iter().fold(egui::Vec2::ZERO, |m, p| m + p.to_vec2() / q.len() as f32).to_pos2();
            // on a surface of plain light the number is dark
            let ink = if s.feed.is_none() { t.bg_panel } else { t.fg_text };
            kit::fit_text(&painter, middle, egui::Align2::CENTER_CENTER, (s.n + 1).to_string(), Theme::mono(t.text_xs), ink, map.width());
            for (c, p) in q.into_iter().enumerate() {
                let on = picked && corner == Some(c);
                painter.circle(p, if on { 5.0 } else { dot }, if on { t.accent } else { t.bg_panel }, stroke);
            }
        }
        self.canvas.mapping = (surface, corner);
        resp.drag_stopped()
    }

    /// A Mapping's editor, a window of its own: its surfaces over their pictures, large enough
    /// to place a corner to the pixel; beside them the list of its surfaces (add one, remove
    /// one, a quad or a triangle), the picked corner's place in numbers, and the switch that
    /// puts the corners on the outputs, to be dragged there.
    fn mapping_editor(&mut self, ctx: &egui::Context) {
        const SIDE: f32 = 264.0;
        let node = self.canvas.mapping_editor.clone().filter(|n| self.surfaces(n).is_some());
        // the corners on the outputs first: what was moved there is in the list drawn below
        // only while its scene is the one going out: corners nobody sees must not be dragged
        let on_air = self.live.as_ref().is_some_and(|l| l.live_scene().is_some() && l.live_scene() == self.session.active().map(|s| s.id.as_str()));
        self.corners_on_outputs(ctx, node.as_deref().filter(|_| self.canvas.mapping_outputs && on_air));
        let Some(node) = node else {
            self.canvas.mapping_editor = None;
            return;
        };
        let (Some(list), Some(n)) = (self.surfaces(&node), self.session.active().and_then(|s| s.node(&node)).cloned()) else { return };
        let outputs = self.live.as_ref().map_or(0, |l| l.shared.borrow().outputs.len());
        let canvas = self.session.project.canvas;
        let size = egui::vec2(canvas.width.max(1) as f32, canvas.height.max(1) as f32);
        let t = self.theme.clone();
        let mut sets: Vec<(String, [f32; 4], bool)> = Vec::new();
        let (mut close, mut ends, mut on_outputs) = (false, false, self.canvas.mapping_outputs);
        // asked for in the list: a surface added (true: a triangle), one removed, the picked
        // one's shape (true: a triangle), the picked one back where it starts
        let (mut add, mut remove, mut shape, mut reset) = (None, None, None, false);
        egui::Window::new("mapping editor")
            .id(Id::unique("mapping-editor"))
            .title_bar(false)
            .frame(kit::window_frame(ctx, &t))
            .resizable(true)
            .default_size([900.0, 460.0])
            .min_size([560.0, 320.0])
            // first at the canvas' left and low, clear of the preview card in its top-right corner
            .default_pos(self.center_rect.map_or(egui::pos2(260.0, 260.0), |r| r.left_top() + egui::vec2(t.pad, 200.0)))
            .show(ctx, |ui| {
                kit::region(ui);
                kit::bar(ui, &t, |ui| {
                    ui.label(RichText::new(format!("{}  {}", icons::FRAME_CORNERS, tr!("{} · surfaces", n.name))).strong());
                    kit::right(ui, |ui| close = kit::icon_button(ui, &t, icons::X, tr!("Close"), false).clicked());
                });
                // the map fills what the list beside it leaves, at the picture's shape
                let body = ui.available_rect_before_wrap();
                ui.allocate_rect(body, egui::Sense::hover());
                let side = egui::Rect::from_min_max(egui::pos2(body.right() - SIDE, body.top()), body.max);
                let room = egui::Rect::from_min_max(body.min, egui::pos2(side.left(), body.bottom())).shrink(t.pad);
                let k = (room.width() / size.x).min(room.height() / size.y).max(0.0);
                let map = egui::Rect::from_center_size(room.center(), size * k);
                let resp = ui.interact(map, Id::unique("mapping-editor-map"), egui::Sense::click_and_drag());
                ends = self.surface_map(ui, &t, &list, mapping_param(&n, "background"), map, &resp, &mut sets);
                ui.painter().vline(side.left(), side.y_range(), egui::Stroke::new(1.0, t.line));
                let (surface, corner) = self.canvas.mapping;
                let picked = list.iter().find(|s| s.n == surface);
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(side.with_min_x(side.left() + 1.0)));
                // edge to edge, its padding inside
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut ui, |ui| {
                    Frame::new().inner_margin(t.pad).show(ui, |ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(t.gap, t.gap);
                        kit::section(ui, &t, icons::IMAGES, tr!("SURFACES"), true, |ui| {
                            ui.add_space(t.gap);
                            for s in &list {
                                ui.horizontal(|ui| {
                                    let what = if s.triangle { tr!("Triangle") } else { tr!("Quad") };
                                    let name = match &s.feed {
                                        Some((_, from)) => format!("{} · {what} · {from}", s.n + 1),
                                        None => format!("{} · {what}", s.n + 1),
                                    };
                                    if kit::button(ui, &t, None, &name, s.n == surface).clicked() {
                                        self.canvas.mapping = (s.n, None);
                                    }
                                    if kit::right(ui, |ui| widgets::remove_button(ui, &t, &tr!("Remove surface {}", s.n + 1))).clicked() {
                                        remove = Some(s.n);
                                    }
                                });
                            }
                            if list.is_empty() {
                                kit::hint(ui, &t, tr!("No surface yet: add one here, or wire a picture into an input."));
                            }
                            ui.add_enabled_ui(list.len() < velo_core::SURFACES, |ui| {
                                let shown = kit::actions(ui, &t, &[(kit::Variant::Outline, Some(icons::PLUS), tr!("New quad")), (kit::Variant::Outline, Some(icons::PLUS), tr!("New triangle"))]);
                                if shown[0].clone().on_hover_text(tr!("Add a surface of four corners: white until a picture is wired into the input of its number")).clicked() {
                                    add = Some(false);
                                }
                                if shown[1].clone().on_hover_text(tr!("Add a surface of three corners: white until a picture is wired into the input of its number")).clicked() {
                                    add = Some(true);
                                }
                            });
                        });
                        if let Some(s) = picked {
                            kit::section(ui, &t, icons::FRAME_CORNERS, &tr!("SURFACE {}", s.n + 1), false, |ui| {
                                ui.add_space(t.gap);
                                // (a click on the shape it has already changes nothing)
                                if let Some(i) = kit::segmented(ui, &t, usize::from(s.triangle), &[tr!("Quad"), tr!("Triangle")]) {
                                    shape = Some(i == 1).filter(|&triangle| triangle != s.triangle);
                                }
                                // the picked corner's place, in the picture's pixels
                                if let Some(c) = corner.filter(|&c| c < s.corners.len()) {
                                    ui.add_space(t.gap);
                                    let w = (ui.available_width() - t.gap) / 2.0;
                                    ui.horizontal(|ui| {
                                        let mut at = [s.corners[c][0] * size.x, s.corners[c][1] * size.y];
                                        for (axis, label) in ["X", "Y"].into_iter().enumerate() {
                                            let r = kit::scrub_with(ui, &t, label, egui::DragValue::new(&mut at[axis]).range(0.0..=size[axis]).speed(1.0).max_decimals(1), w);
                                            if r.changed() {
                                                let (param, value) = s.moved(c, [at[0] / size.x, at[1] / size.y]);
                                                sets.push((param, value, true));
                                            }
                                            ends |= r.drag_stopped() || r.lost_focus();
                                        }
                                    });
                                } else {
                                    kit::hint(ui, &t, tr!("Pick a corner to move it, or to type where it is."));
                                }
                                reset = kit::ghost(ui, &t, Some(icons::ARROWS_CLOCKWISE), &tr!("Reset surface {}", s.n + 1)).clicked();
                            });
                        }
                        kit::section(ui, &t, icons::MONITOR, tr!("ON THE OUTPUTS"), false, |ui| {
                            ui.horizontal(|ui| {
                                kit::label(ui, &t, tr!("Corners on the outputs"));
                                kit::right(ui, |ui| kit::switch(ui, &t, &mut on_outputs, tr!("Corners on the outputs")));
                            });
                            kit::hint(
                                ui,
                                &t,
                                if outputs == 0 {
                                    tr!("Open an output (the Output menu) to place the corners on it, looking at the thing itself.")
                                } else if !on_air {
                                    tr!("This scene isn't the one going out: launch it to place the corners on the outputs.")
                                } else {
                                    tr!("The corners show on every output: drag them there, looking at the thing itself. Arrows nudge the picked one a pixel (Shift: ten), Tab picks the next, Esc ends.")
                                },
                            );
                        });
                    });
                });
            });
        self.canvas.mapping_outputs = on_outputs;
        self.set_surfaces(&node, sets, ends);
        let key = format!("surfaces {node}");
        let set = |app: &mut Self, param: String, value: [f32; 4]| app.run_merge("node.set_param", json!({ "node": node, "param": param, "value": value }), &key);
        if let Some(triangle) = add {
            self.run_merge("surface.add", json!({ "node": node, "triangle": triangle }), &key);
            // the one that wasn't there, picked; a triangle's top in the middle of where a
            // quad's top edge would be
            if let Some(s) = self.surfaces(&node).and_then(|now| now.into_iter().find(|s| list.iter().all(|o| o.n != s.n))) {
                if triangle {
                    set(self, format!("top_{}", s.n + 1), [(s.top[0] + s.top[2]) / 2.0, (s.top[1] + s.top[3]) / 2.0, s.top[2], s.top[3]]);
                }
                self.canvas.mapping = (s.n, None);
            }
            self.session.close_merge();
        }
        if let Some(s) = remove {
            self.run("surface.remove", json!({ "node": node, "surface": s + 1 }));
        }
        let picked = list.iter().find(|s| s.n == self.canvas.mapping.0);
        if let (Some(triangle), Some(s)) = (shape, picked) {
            // a triangle's top goes to the middle of the quad's top edge; back to a quad, the
            // top-left comes out as far beyond it as the top-right is
            let top = s.top;
            let left = if triangle { [(top[0] + top[2]) / 2.0, (top[1] + top[3]) / 2.0] } else { [2.0 * top[0] - top[2], 2.0 * top[1] - top[3]] };
            set(self, format!("shape_{}", s.n + 1), [if triangle { 2.0 } else { 1.0 }, 0.0, 0.0, 0.0]);
            set(self, format!("top_{}", s.n + 1), [left[0].clamp(0.0, 1.0), left[1].clamp(0.0, 1.0), top[2], top[3]]);
            self.canvas.mapping.1 = None;
            self.session.close_merge();
        }
        if let (true, Some(s), Some(shader)) = (reset, picked, live::shader(velo_core::MAPPING, None)) {
            // where it starts, in the shape it has
            for id in [format!("top_{}", s.n + 1), format!("bottom_{}", s.n + 1)] {
                let mut v = shader.controls.iter().find(|(p, _)| p.id == id).map_or([0.0; 4], |(p, _)| p.default);
                if s.triangle && id.starts_with("top") {
                    (v[0], v[1]) = ((v[0] + v[2]) / 2.0, (v[1] + v[3]) / 2.0);
                }
                set(self, id, v);
            }
            self.session.close_merge();
        }
        if close {
            self.canvas.mapping_editor = None;
        }
    }

    /// A Mapping's corners on the outputs, while its editor has them there (`node`; None takes
    /// them off): what the mouse and keys did to them on an output's window since the last
    /// frame goes through the operator the editor's own drags use, so it undoes; then the
    /// corners as they are now are listed for the event loop, and the engine outlines them on
    /// the outputs, the picked one larger.
    fn corners_on_outputs(&mut self, ctx: &egui::Context, node: Option<&str>) {
        let Some(shared) = self.live.as_ref().map(|l| l.shared.clone()) else { return };
        let Some(node) = node else {
            // closed most of the time: nothing to take off
            if shared.borrow().corners.is_some() {
                shared.borrow_mut().corners = None;
            }
            if let Some(live) = &mut self.live {
                live.show_corners(None);
            }
            return;
        };
        let (moves, picked, dropped, ended, dragging) = {
            let mut s = shared.borrow_mut();
            let c = s.corners.get_or_insert_default();
            (std::mem::take(&mut c.moves), c.picked.take(), std::mem::take(&mut c.dropped), std::mem::take(&mut c.ended), c.dragging)
        };
        // a drag starting is an undo step of its own, apart from the nudges before it
        if dragging && !self.canvas.corner_drag {
            self.session.close_merge();
        }
        self.canvas.corner_drag = dragging;
        // the corners in the order the event loop has them: each surface's, going round
        let handles = |list: &[Surface]| list.iter().flat_map(|s| (0..s.corners.len()).map(move |c| (s.n, c))).collect::<Vec<_>>();
        for (i, q) in moves {
            // read again for each move: two corners of one surface share a parameter
            let Some(list) = self.surfaces(node) else { return };
            if let Some(&(surface, c)) = handles(&list).get(i)
                && let Some(s) = list.iter().find(|s| s.n == surface)
            {
                let (param, value) = s.moved(c, q);
                self.run_merge("node.set_param", json!({ "node": node, "param": param, "value": value }), &format!("param {node} {param}"));
            }
        }
        let Some(list) = self.surfaces(node) else { return };
        let all = handles(&list);
        if let Some(&at) = picked.and_then(|i| all.get(i)) {
            self.canvas.mapping = (at.0, Some(at.1));
        }
        let (surface, corner) = self.canvas.mapping;
        let canvas = self.session.project.canvas;
        if dropped {
            // let go by another surface's corner (six pixels of a 1080 picture): on it exactly
            let far = |a: [f32; 2], b: [f32; 2]| ((a[0] - b[0]) * canvas.width as f32).hypot((a[1] - b[1]) * canvas.height as f32);
            if let Some(s) = list.iter().find(|s| s.n == surface)
                && let Some(c) = corner.filter(|&c| c < s.corners.len())
                && let Some(o) = list.iter().filter(|o| o.n != s.n).flat_map(|o| &o.corners).find(|o| far(**o, s.corners[c]) < 6.0 * canvas.height as f32 / 1080.0)
            {
                let (param, value) = s.moved(c, *o);
                self.run_merge("node.set_param", json!({ "node": node, "param": param, "value": value }), &format!("param {node} {param}"));
            }
            self.session.close_merge();
        }
        if ended {
            self.canvas.mapping_outputs = false;
            return self.corners_on_outputs(ctx, None);
        }
        {
            let mut s = shared.borrow_mut();
            let c = s.corners.get_or_insert_default();
            c.points.clear();
            c.points.extend(list.iter().flat_map(|s| s.corners.iter().copied()));
            (c.picture, c.selected) = ([canvas.width, canvas.height], corner.and_then(|c| all.iter().position(|h| *h == (surface, c))));
        }
        // the picked corner as the shader counts it: four to a surface, from 1
        let lit = corner.filter(|_| all.iter().any(|h| h.0 == surface)).map_or(0.0, |c| (4 * surface + c + 1) as f32);
        if let Some(live) = &mut self.live {
            live.show_corners(Some((node.to_string(), lit)));
        }
        // a drag on an output is seen here: at the engine's pace, not the idle interface's
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    /// An Image node's file: its name, what the engine made of it, a file or a folder to pick.
    fn media_section(&mut self, ui: &mut egui::Ui, t: &Theme, node: &str, first: bool) {
        let path = self.session.active().and_then(|s| s.node(node)).and_then(|n| n.media.clone());
        let video = self.session.active().and_then(|s| s.node(node)).is_some_and(|n| n.kind == velo_core::VIDEO);
        let loading = path.as_ref().and_then(|_| self.live.as_ref()?.media(node));
        let mut pick = None;
        let param = |id: &str, or: f32| self.session.active().and_then(|s| s.node(node)).and_then(|n| n.params.get(id)).map_or(or, |v| v[0]);
        let window = (param("loop_start", 0.0), param("loop_end", 1.0));
        let (mut looped, mut loop_done) = (None, false);
        kit::section(ui, t, icons::IMAGE, tr!("FILE"), first, |ui| {
            let Some(path) = &path else {
                // ProRes plays on macOS only
                let (icon, title, detail) = if video {
                    (icons::FILM_STRIP, tr!("Choose a movie"), if cfg!(target_os = "macos") { tr!("HAP, H.264, HEVC or ProRes, in .mov or .mp4") } else { tr!("HAP, H.264 or HEVC, in .mov or .mp4") })
                } else {
                    (icons::IMAGE, tr!("Choose a picture or a movie"), tr!("A still, an animated GIF or a HAP movie"))
                };
                if kit::drop_zone(ui, t, icon, title, detail).clicked() {
                    pick = Some(false);
                }
                if !video && kit::actions(ui, t, &[(kit::Variant::Ghost, Some(icons::FOLDER_OPEN), tr!("A folder of frames…"))])[0].clone().on_hover_text(tr!("A folder of numbered frames, played at 30 fps")).clicked() {
                    pick = Some(true);
                }
                return;
            };
            file_row(ui, t, if video { icons::FILM_STRIP } else { icons::IMAGE }, path);
            match loading.as_ref().map(|l| l.get()) {
                None | Some(None) => kit::hint(ui, t, tr!("Loading…")),
                Some(Some(Ok(m))) if m.movie.is_some() => {
                    let codec = m.movie.as_ref().map_or("", |mv| mv.format.label());
                    kit::hint(ui, t, &tr!("{} · {} frames · {}×{} · {} s loop", codec, m.count(), m.size[0], m.size[1], format!("{:.1}", m.length())))
                }
                Some(Some(Ok(m))) if m.count() > 1 => kit::hint(ui, t, &tr!("{} frames · {}×{} · {} s loop", m.count(), m.size[0], m.size[1], format!("{:.1}", m.length()))),
                Some(Some(Ok(m))) => kit::hint(ui, t, &tr!("One image · {}×{}", m.size[0], m.size[1])),
                Some(Some(Err(e))) => kit::warning(ui, t, e),
            };
            // a movie, a GIF, a sequence: which part of it loops, on its timeline
            if let Some(Some(Ok(m))) = loading.as_ref().map(|l| l.get())
                && m.count() > 1
            {
                ui.add_space(t.gap);
                kit::label(ui, t, tr!("Loop"));
                let (r, picked) = widgets::loop_range(ui, t, m.length(), window.0, window.1);
                looped = picked;
                loop_done = r.drag_stopped() || r.double_clicked();
            }
            ui.add_space(t.gap);
            let mut buttons = vec![(kit::Variant::Outline, Some(icons::ARROWS_CLOCKWISE), tr!("Replace…"))];
            if !video {
                buttons.push((kit::Variant::Outline, Some(icons::FOLDER_OPEN), tr!("Folder…")));
            }
            let shown = kit::actions(ui, t, &buttons);
            if shown[0].clone().on_hover_text(if video { tr!("A movie: .mov or .mp4") } else { tr!("An image, an animated GIF or a movie") }).clicked() {
                pick = Some(false);
            }
            if shown.get(1).is_some_and(|r| r.clone().on_hover_text(tr!("A folder of numbered frames, played at 30 fps")).clicked()) {
                pick = Some(true);
            }
        });
        let picked = match pick {
            Some(false) if video => rfd::FileDialog::new().add_filter(tr!("Movies"), &velo_engine::media::MOVIES).pick_file(),
            Some(false) => rfd::FileDialog::new().add_filter(tr!("Images"), &velo_engine::media::EXTENSIONS).pick_file(),
            Some(true) => rfd::FileDialog::new().pick_folder(),
            None => None,
        };
        if let Some(picked) = picked {
            self.run("node.set_media", json!({ "node": node, "media": picked.to_string_lossy() }));
        }
        // both ends of the loop, one undo step a drag
        if let Some((a, b)) = looped {
            let key = format!("loop {node}");
            self.run_merge("node.set_param", json!({ "node": node, "param": "loop_start", "value": a }), &key);
            self.run_merge("node.set_param", json!({ "node": node, "param": "loop_end", "value": b }), &key);
        }
        if loop_done {
            self.session.close_merge();
        }
    }

    /// A Media List's files in the order it plays them: each to move up or take out, more to
    /// add (up to [`velo_core::MEDIA_LIST_FILES`]), or all of them to take out.
    fn media_list_section(&mut self, ui: &mut egui::Ui, t: &Theme, node: &str) {
        let Some(n) = self.session.active().and_then(|s| s.node(node)) else { return };
        let files: Vec<String> = velo_core::media_list(n).into_iter().map(String::from).collect();
        // each file the engine couldn't play on its last turn, and why
        let failed: Vec<Option<String>> = files.iter().map(|f| velo_engine::media::failed(f)).collect();
        let (mut act, mut add, mut clear) = (None, false, false);
        let max = velo_core::list_room(n);
        let made = n.kind == velo_core::AI_IMAGE;
        kit::section(ui, t, icons::IMAGES, tr!("FILES"), false, |ui| {
            // an AI Image's come from its prompt, not from a file dialog
            if files.is_empty() && made {
                kit::hint(ui, t, &tr!("The pictures come here as they're made, the newest {} kept.", max));
                return;
            }
            if files.is_empty() {
                add = kit::drop_zone(ui, t, icons::IMAGES, tr!("Add pictures or movies"), &tr!("Up to {}, streamed in turn", max)).clicked();
                return;
            }
            for (k, path) in files.iter().enumerate() {
                let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), t.control_h), egui::Sense::hover());
                // inside the row: one past its edge widens the panel, and each row after it
                let button = |i: f32| egui::Rect::from_center_size(egui::pos2(row.right() - t.control_h / 2.0 - i * (t.control_h + 2.0), row.center().y), egui::vec2(t.control_h, t.control_h));
                if ui.put(button(0.0), |ui: &mut egui::Ui| kit::icon_button(ui, t, icons::X, tr!("Take it out"), false)).clicked() {
                    act = Some((k, false));
                }
                if k > 0 && ui.put(button(1.0), |ui: &mut egui::Ui| kit::icon_button_turned(ui, t, icons::CARET_DOWN, std::f32::consts::PI, tr!("Earlier"), false)).clicked() {
                    act = Some((k, true));
                }
                let name = std::path::Path::new(path).file_name().map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
                kit::fit_text(ui.painter(), egui::pos2(row.left(), row.center().y), egui::Align2::LEFT_CENTER, format!("{}", k + 1), Theme::mono(t.text_xs), t.fg_muted, 16.0);
                let color = if failed[k].is_some() { t.warn } else { t.fg_text };
                let (named, _) = kit::fit_text(ui.painter(), egui::pos2(row.left() + 18.0, row.center().y), egui::Align2::LEFT_CENTER, name, t.body(), color, button(1.0).left() - row.left() - 24.0);
                // why one doesn't show (its turn is black)
                if let Some(e) = &failed[k] {
                    ui.interact(named, egui::Id::unique(("list file", node, k)), egui::Sense::hover()).on_hover_text(e.as_str());
                }
            }
            ui.add_space(t.gap);
            // more files while there's room, or none at all (one step to undo)
            let w = ((ui.available_width() - t.gap) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = t.gap;
                add = ui.add_enabled_ui(files.len() < max, |ui| kit::action_sized(ui, t, kit::Variant::Outline, Some(icons::FILE_PLUS), tr!("Add files…"), Some(w))).inner.clicked();
                clear = kit::action_sized(ui, t, kit::Variant::Outline, Some(icons::TRASH), tr!("Remove all"), Some(w)).clicked();
            });
            kit::hint(ui, t, &tr!("{} of {} files", files.len(), max));
        });
        let mut list = files.clone();
        match act {
            Some((k, true)) => list.swap(k, k - 1),
            Some((k, false)) => {
                list.remove(k);
            }
            None => {}
        }
        if clear {
            list.clear();
        }
        if add && let Some(picked) = rfd::FileDialog::new().add_filter(tr!("Pictures and movies"), &velo_engine::media::EXTENSIONS).pick_files() {
            list.extend(picked.iter().map(|p| p.to_string_lossy().into_owned()));
            list.truncate(max);
        }
        if list != files {
            self.run("node.set_media", json!({ "node": node, "media": list.join("\n") }));
        }
    }

    /// A Mesh node's model: the .obj or .ply it draws or the shape picked from a menu beside it,
    /// and why it can't draw it (no faces, or more triangles than it takes).
    fn mesh_section(&mut self, ui: &mut egui::Ui, t: &Theme, node: &str) {
        let path = self.session.active().and_then(|s| s.node(node)).and_then(|n| n.media.clone());
        let loading = path.as_ref().and_then(|_| self.live.as_ref()?.media(node));
        let failed = loading.as_ref().and_then(|l| l.get()?.as_ref().err().cloned());
        // how many triangles the file has, and how many corners the mesh got of them
        let faces = loading.as_ref().and_then(|l| l.get()?.as_ref().ok()?.model.as_ref().map(|m| (m.faces, m.mesh.len())));
        let (mut pick, mut shape) = (false, None);
        kit::section(ui, t, icons::POLYGON, tr!("MODEL"), false, |ui| {
            // a file to pick, or a shape made in Velo from a menu beside it
            let shapes = match &path {
                None => {
                    pick = kit::drop_zone(ui, t, icons::POLYGON, tr!("Choose a 3D model"), tr!("An .obj or .ply with faces")).clicked();
                    ui.add_space(t.gap);
                    kit::actions(ui, t, &[(kit::Variant::Ghost, Some(icons::SHAPES), tr!("Shape"))]).remove(0)
                }
                Some(path) => {
                    file_row(ui, t, icons::POLYGON, path);
                    match (&failed, faces) {
                        (Some(e), _) => kit::warning(ui, t, e),
                        (None, Some((0, _))) => kit::warning(ui, t, tr!("It has no faces, only points: a Particles node can be born on them.")),
                        (None, Some((n, 0))) => kit::warning(ui, t, &tr!("{} triangles: a Mesh draws {} at most.", n, velo_engine::model::MAX_TRIANGLES)),
                        (None, _) => kit::hint(ui, t, tr!("Drawn solid and lit by a light; the camera settings turn it round. A picture wired into skin covers it. One mesh: no shadows or animation.")),
                    };
                    ui.add_space(t.gap);
                    let mut shown = kit::actions(ui, t, &[(kit::Variant::Outline, Some(icons::ARROWS_CLOCKWISE), tr!("Replace…")), (kit::Variant::Outline, Some(icons::SHAPES), tr!("Shape"))]);
                    pick = shown[0].clicked();
                    shown.remove(1)
                }
            };
            let shapes = shapes.on_hover_text(tr!("A cube, a sphere, a torus… made in Velo: no file needed"));
            shape = kit::choice_menu(ui, t, &shapes, path.as_deref().and_then(shape_of), shape_names);
        });
        if let Some(picked) = pick.then(|| rfd::FileDialog::new().add_filter(tr!("3D models"), &velo_engine::model::EXTENSIONS).pick_file()).flatten() {
            self.run("node.set_media", json!({ "node": node, "media": picked.to_string_lossy() }));
        }
        if let Some(i) = shape {
            self.run("node.set_media", json!({ "node": node, "media": format!("{}{}", velo_engine::model::SHAPE, velo_engine::model::SHAPES[i]) }));
        }
    }

    /// A Live node's source: what plays under the layer its scene is, or one of the NDI sources
    /// and Spout senders there are right now (the list looks again by itself every few
    /// seconds), and why one can't be reached.
    fn live_section(&mut self, ui: &mut egui::Ui, t: &Theme, node: &str) {
        let current = self.session.active().and_then(|s| s.node(node)).and_then(|n| n.media.clone());
        // the program is always there to pick, and shown in words: it is no feed with a name
        let program = current.as_deref() == Some(velo_core::LIVE_PROGRAM);
        let on_top = self.session.active().is_some_and(|s| s.layer == Layer::Top);
        let named = |source: &str| if source == velo_core::LIVE_PROGRAM { tr!("What plays under this layer").to_string() } else { source.to_string() };
        let failed = current.as_ref().and_then(|_| self.live.as_ref()?.media(node)).and_then(|l| l.get()?.as_ref().err().cloned());
        let mut sources = velo_engine::input::sources();
        // the one chosen stays in the list, found or not
        if let Some(chosen) = current.as_ref().filter(|c| !sources.contains(c) && !program) {
            sources.insert(0, chosen.clone());
        }
        sources.insert(0, velo_core::LIVE_PROGRAM.to_string());
        let mut pick = None;
        kit::section(ui, t, icons::BROADCAST, tr!("LIVE SOURCE"), false, |ui| {
            match (&failed, program) {
                (Some(e), _) => kit::warning(ui, t, e),
                (None, true) if on_top => kit::hint(ui, t, tr!("The picture under this layer, a frame late: wire it through effects into the Output and set the layer's blend to Over, and the layer changes everything under it.")),
                (None, true) => kit::warning(ui, t, tr!("Black until this scene is a layer on top (the scene's menu, Layer): only then is something under it.")),
                // (the program is always listed: alone, nothing else was found yet)
                (None, false) if sources.len() == 1 => kit::hint(ui, t, tr!("Looking for sources…")),
                (None, false) => kit::hint(ui, t, tr!("Pick an NDI source, a Spout sender or a camera: what it sends, as it sends it.")),
            };
            ui.add_space(t.gap);
            // one list to choose from: none, what plays under the layer, then what's there
            let r = kit::select(ui, t, Some(icons::BROADCAST), &current.as_deref().map_or(tr!("None").to_string(), named));
            let chosen = current.as_ref().and_then(|c| sources.iter().position(|s| s == c)).map_or(0, |i| i + 1);
            if let Some(i) = kit::choice_menu(ui, t, &r, Some(chosen), || std::iter::once(tr!("None").to_string()).chain(sources.iter().map(|s| named(s)))) {
                pick = Some(if i == 0 { String::new() } else { sources[i - 1].clone() });
            }
        });
        if let Some(source) = pick {
            self.run("node.set_media", json!({ "node": node, "media": source }));
        }
        // the list fills in as the look finishes
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }

    /// A Particles node's sprite: the picture each particle is (a still, a GIF, a movie), or
    /// soft dots without one; or a 3D model (.obj, .ply) they are born on, shape Model.
    fn sprite_section(&mut self, ui: &mut egui::Ui, t: &Theme, node: &str) {
        let path = self.session.active().and_then(|s| s.node(node)).and_then(|n| n.media.clone());
        let failed = path.as_ref().and_then(|_| self.live.as_ref()?.media(node)).and_then(|l| l.get()?.as_ref().err().cloned());
        let (mut pick, mut clear) = (false, false);
        kit::section(ui, t, icons::SPARKLE, tr!("SPRITE"), false, |ui| {
            let Some(path) = &path else {
                pick = kit::drop_zone(ui, t, icons::IMAGE, tr!("Choose a picture or a 3D model"), tr!("Each particle becomes a picture, tinted by Tint; a .obj or .ply is what they're born on")).clicked();
                return;
            };
            file_row(ui, t, icons::IMAGE, path);
            match (&failed, velo_engine::model::is_model(std::path::Path::new(path))) {
                (Some(e), _) => kit::warning(ui, t, e),
                (None, true) => kit::hint(ui, t, tr!("The particles are born on its points: set Shape to Model, and View to Orbit to turn a camera round it.")),
                (None, false) => kit::hint(ui, t, tr!("Each particle draws it, tinted by Tint. Stills, GIFs and movies work.")),
            };
            ui.add_space(t.gap);
            let shown = kit::actions(ui, t, &[(kit::Variant::Outline, Some(icons::ARROWS_CLOCKWISE), tr!("Replace…")), (kit::Variant::Ghost, Some(icons::SPARKLE), tr!("Soft dots"))]);
            pick = shown[0].clicked();
            clear = shown[1].clicked();
        });
        if let Some(picked) = pick.then(|| rfd::FileDialog::new().add_filter(tr!("Images"), &velo_engine::media::EXTENSIONS).add_filter(tr!("3D models"), &velo_engine::model::EXTENSIONS).pick_file()).flatten() {
            self.run("node.set_media", json!({ "node": node, "media": picked.to_string_lossy() }));
        }
        if clear {
            self.run("node.set_media", json!({ "node": node, "media": "" }));
        }
    }

    /// A Text node's own font file: its name, why it doesn't set if it can't, a file to pick
    /// (and Font set to File, in the same undo step).
    fn font_section(&mut self, ui: &mut egui::Ui, t: &Theme, node: &str, path: Option<&str>) {
        let failed = path.and_then(|_| self.live.as_ref()?.media(node)).and_then(|l| l.get()?.as_ref().err().cloned());
        let mut pick = false;
        kit::section(ui, t, icons::TEXT_AA, tr!("FONT FILE"), false, |ui| {
            let Some(path) = path else {
                pick = kit::drop_zone(ui, t, icons::TEXT_AA, tr!("Choose a font"), tr!("A .ttf or .otf file")).clicked();
                return;
            };
            file_row(ui, t, icons::TEXT_AA, path);
            if let Some(e) = &failed {
                kit::warning(ui, t, e);
            }
            ui.add_space(t.gap);
            pick = kit::actions(ui, t, &[(kit::Variant::Outline, Some(icons::ARROWS_CLOCKWISE), tr!("Replace…"))])[0].clicked();
        });
        if let Some(picked) = pick.then(|| rfd::FileDialog::new().add_filter(tr!("Fonts"), &["ttf", "otf"]).pick_file()).flatten() {
            let key = format!("font {node}");
            self.run_merge("node.set_media", json!({ "node": node, "media": picked.to_string_lossy() }), &key);
            self.run_merge("node.set_param", json!({ "node": node, "param": "font", "value": 2.0 }), &key);
            self.session.close_merge();
        }
    }

    /// A node's parameters, from its shader's header: sliders, switches, colors. Values go
    /// through `node.set_param`; a drag is one undo step. A source dropped on a slider maps it
    /// (`mapping.add`); its badges open the mapping's settings; the band and the live dot show
    /// what the engine does with it.
    fn node_params(&mut self, ui: &mut egui::Ui, t: &Theme, node: &str, first: bool) {
        let Some(n) = self.session.project.graphs().find_map(|s| s.node(node)).cloned() else { return };
        // an Audio In: its input first, the top bar's own (one input for now)
        let audio = n.kind == velo_core::AUDIO;
        if audio {
            kit::section(ui, t, icons::MICROPHONE, tr!("INPUT"), first, |ui| self.audio_source(ui, t));
        }
        // a Text node: its words first (each line set again when they change), its own font
        // file; the rest are its parameters. A Text List's items, one for each turn.
        let text = velo_core::sets_text(&n.kind);
        if n.kind == velo_core::TEXT_LIST {
            self.items_section(ui, t, node, n.text.as_deref().unwrap_or_default(), first);
        } else if text {
            let mut words = n.text.clone().unwrap_or_default();
            kit::section(ui, t, icons::TEXT_T, tr!("TEXT"), first, |ui| {
                let r = ui.add(egui::TextEdit::multiline(&mut words).desired_rows(2).desired_width(f32::INFINITY).font(t.body()));
                if r.changed() {
                    self.run_merge("node.set_text", json!({ "node": node, "text": words }), &format!("text {node}"));
                }
                if r.lost_focus() {
                    self.session.close_merge();
                }
            });
            // its own font file, once Font is set to File (or one is chosen)
            if n.media.is_some() || n.params.get("font").is_some_and(|v| v[0].round() == 2.0) {
                self.font_section(ui, t, node, n.media.as_deref());
            }
        }
        self.shader_params(ui, t, node, first && !audio && !text);
        let signal = self.session.active().and_then(|s| s.node(node)).and_then(|n| node_kind(&n.kind)).is_some_and(|k| k.category == Category::Signal);
        if signal {
            self.signal_links(ui, t, node);
        }
    }

    /// A Text List's items, one for each turn: a field each (Enter starts another line of the same
    /// item), × to take one out, + to add one, or all of them from a file. Typing in one is one
    /// undo step, as in a Text.
    fn items_section(&mut self, ui: &mut egui::Ui, t: &Theme, node: &str, words: &str, first: bool) {
        let mut items: Vec<String> = velo_core::text_items(words).into_iter().map(String::from).collect();
        let (mut typed, mut done, mut remove, mut add, mut import) = (false, false, None, false, false);
        kit::section(ui, t, icons::LIST_BULLETS, tr!("ITEMS"), first, |ui| {
            let count = items.len();
            for (k, item) in items.iter_mut().enumerate() {
                ui.horizontal_top(|ui| {
                    // its number, its field, x on the right
                    let (number, _) = ui.allocate_exact_size(egui::vec2(16.0, t.control_h), egui::Sense::hover());
                    ui.painter().text(number.center(), egui::Align2::CENTER_CENTER, (k + 1).to_string(), Theme::mono(t.text_xs), t.fg_muted);
                    let width = ui.available_width() - t.control_h - t.gap;
                    let field = egui::TextEdit::multiline(item).desired_rows(1).desired_width(width).font(t.body()).margin(egui::Margin::symmetric(8, 6)).hint_text(tr!("Words for this turn"));
                    let r = ui.add(field);
                    (typed, done) = (typed || r.changed(), done || r.lost_focus());
                    let x = ui.add_enabled_ui(count > 1, |ui| kit::icon_button(ui, t, icons::X, tr!("Take this item out"), false)).inner;
                    if x.clicked() {
                        remove = Some(k);
                    }
                });
            }
            ui.horizontal(|ui| {
                add = kit::button(ui, t, Some(icons::PLUS), tr!("Add an item"), false).on_hover_text(tr!("Another turn of words: it shows them one at a time, as its Order, Clock and Every say")).clicked();
                import = kit::button(ui, t, Some(icons::FILE_PLUS), tr!("From a file…"), false)
                    .on_hover_text(tr!("Items from a .txt (a line each, or a block between empty lines) or a .csv (a row each, its cells on lines): they replace these"))
                    .clicked();
            });
        });
        if import {
            return self.import_items_dialog(node);
        }
        if let Some(k) = remove {
            items.remove(k);
        }
        if add {
            items.push(String::new());
        }
        let props = json!({ "node": node, "text": velo_core::join_items(&items) });
        if remove.is_some() || add {
            // taking one out or adding one: its own undo step
            self.session.close_merge();
            self.run("node.set_text", props);
        } else if typed {
            self.run_merge("node.set_text", props, &format!("text {node}"));
        }
        if done {
            self.session.close_merge();
        }
    }

    /// A generator's settings thrown somewhere new, as one undo step: each number most of the
    /// way to a random place along its slider, a choice or a switch picked anew. Colors (the
    /// background stays as it is), Automagic, opacity, how many particles and what a macro
    /// drives keep their values.
    fn randomize(&mut self, node: &str, shader: &live::Shader, set: &std::collections::BTreeMap<String, [f32; 4]>, scene: &Scene) {
        use velo_engine::ParamType;
        let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 40) as f32 / (1u64 << 24) as f32
        };
        let key = format!("random {node}");
        for (param, infos) in &shader.controls {
            if matches!(param.ty, ParamType::Color | ParamType::Vec4) || live::automagic(&param.id) || ["opacity", "count", "font", "inputs"].contains(&param.id.as_str()) {
                continue;
            }
            let mut value = set.get(&param.id).copied().unwrap_or(param.default);
            for (axis, info) in infos.iter().enumerate() {
                let key = if param.ty == ParamType::Vec2 { format!("{}.{}", param.id, ["x", "y"][axis]) } else { param.id.clone() };
                if scene.driver(node, &key).is_some() {
                    continue;
                }
                value[axis] = match param.ty {
                    ParamType::Bool => f32::from(u8::from(next() < 0.5)),
                    ParamType::Int if !param.names.is_empty() => (next() * param.names.len() as f32).floor().min(param.names.len() as f32 - 1.0),
                    _ => info.from_norm(info.to_norm(value[axis]) + (next() - info.to_norm(value[axis])) * 0.7),
                };
            }
            self.run_merge("node.set_param", json!({ "node": node, "param": param.id, "value": value }), &key);
        }
        self.session.close_merge();
    }

    /// What a signal node's outputs move, each mapping with its settings as the moved
    /// parameter's badge has them: changed from either end.
    fn signal_links(&mut self, ui: &mut egui::Ui, t: &Theme, node: &str) {
        let Some(scene) = self.session.active_shared() else { return };
        let Some(outputs) = scene.node(node).and_then(|n| node_kind(&n.kind)).map(|k| k.outputs) else { return };
        // what it moves: in its scene; a shared signal's, in every scene (named with its scene)
        let shared = scene.id == velo_core::SHARED;
        let graphs: Vec<Arc<Scene>> = self.session.project.scenes.iter().filter(|s| shared || s.id == scene.id).cloned().collect();
        let links: Vec<(&str, String, &velo_core::Node, &Mapping, u8)> = graphs
            .iter()
            .flat_map(|g| g.nodes.iter().flat_map(move |n| n.mappings.iter().map(move |m| (g, n, m))))
            .filter_map(|(g, n, m)| {
                let from = if shared { velo_core::shared_output(&m.source) } else { velo_core::signal_output(&m.source) };
                from.filter(|(id, _)| *id == node).map(|(_, port)| (g.id.as_str(), if shared { format!("{} · {}", g.name, n.name) } else { n.name.clone() }, n, m, port))
            })
            .collect();
        let mut ops = Vec::new();
        let mut close = false;
        // which outputs its card lists (one in use always shows)
        if outputs.len() > 1 {
            let hidden = scene.node(node).and_then(|n| n.params.get("hidden")).map_or(0, |v| v[0] as u32);
            kit::section(ui, t, icons::EYE, tr!("ON ITS CARD"), false, |ui| {
                for (p, name) in outputs.iter().enumerate() {
                    let used = canvas::output_used(&scene, node, p as u8);
                    let info = ParamInfo { name: source_label(name), min: 0.0, max: 1.0, default: 1.0, curve: velo_core::Curve::Linear, unit: "onoff" };
                    let on = hidden & (1 << p) == 0 || used;
                    let shown = ui.add_enabled_ui(!used, |ui| widgets::toggle(ui, t, &info, f32::from(u8::from(on))).1).inner;
                    if let Some(v) = shown {
                        let mask = if v >= 0.5 { hidden & !(1 << p) } else { hidden | (1 << p) };
                        ops.push(("node.set_param", json!({ "scene": scene.id, "node": node, "param": "hidden", "value": mask as f32 }), None));
                    }
                }
            });
        }
        kit::section(ui, t, icons::PATH, tr!("MOVES"), false, |ui| {
            if links.is_empty() {
                kit::hint(ui, t, if shared { tr!("Nothing yet. Drag one of its outputs from the deck's sources onto a slider, in any scene.") } else { tr!("Nothing yet. Drag from one of its outputs onto a node to choose what it moves.") });
            }
            // under the output each comes from: its name once, then a row for each thing it moves
            let mut by_output = links.clone();
            by_output.sort_by_key(|l| l.4);
            let mut heading = None;
            ui.spacing_mut().item_spacing.y = 3.0;
            for (at, name, target, m, port) in &by_output {
                // "Kick → Kaleido · Zoom", the parameter as its inspector names it
                let param_name = param_name(target, &m.param);
                let from = if outputs.len() > 1 { outputs.get(usize::from(*port)).map_or("?", |o| source_label(o)) } else { tr!("Out") };
                if heading != Some(*port) {
                    if heading.is_some() {
                        ui.add_space(t.gap);
                    }
                    heading = Some(*port);
                    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), egui::Sense::hover());
                    ui.painter().circle_filled(row.left_center() + egui::vec2(6.0, 0.0), 3.0, t.cat_signal);
                    ui.painter().text(row.left_center() + egui::vec2(16.0, 0.0), egui::Align2::LEFT_CENTER, from.to_uppercase(), Theme::mono(t.text_xs), t.fg_text);
                    let count = by_output.iter().filter(|l| l.4 == *port).count();
                    ui.painter().text(row.right_center() - egui::vec2(4.0, 0.0), egui::Align2::RIGHT_CENTER, count.to_string(), Theme::mono(t.text_xs), t.fg_muted);
                }
                let r = widgets::move_row(ui, t, name, &param_name, m.amount);
                if let Some(edit) = widgets::mapping_popup(t, &r, &format!("{from} → {name} · {param_name}"), m) {
                    let before = ops.len();
                    map_ops(&edit, &target.id, m, &mut ops);
                    // each in the scene of what it moves
                    for op in &mut ops[before..] {
                        op.1["scene"] = json!(at);
                    }
                    close |= edit.done;
                }
            }
        });
        self.run_ops(ops);
        if close {
            self.session.close_merge();
        }
    }

    fn shader_params(&mut self, ui: &mut egui::Ui, t: &Theme, node: &str, first: bool) {
        let Some(n) = self.session.project.graphs().find_map(|s| s.node(node)).cloned() else { return };
        let (kind, set, mappings, code) = (n.kind.as_str(), &n.params, n.mappings.as_slice(), n.code.as_deref());
        let Some(shader) = live::shader(kind, code) else {
            let text = if velo_core::is_shader(kind) {
                tr!("Its parameters appear once the code's header is valid.")
            } else if kind == velo_core::CLOCK {
                tr!("Follows the tempo in the top bar: a hit on every beat and a ramp through each bar. Drag an output onto a node to choose what it moves.")
            } else if kind == velo_core::SECTION {
                tr!("Hears where the music is in the track, bar by bar on the beat clock, and a drop within a beat. Drag an output onto a node to choose what it moves.")
            } else {
                tr!("Coming soon: this node doesn't render yet, so what it feeds sees black.")
            };
            kit::section(ui, t, icons::SLIDERS_HORIZONTAL, tr!("PARAMETERS"), first, |ui| {
                kit::hint(ui, t, text);
            });
            return;
        };
        use velo_engine::ParamType;
        // an Audio In: what each detector watches, drawn over its sliders against this node's
        // thresholds; in Model mode the model's, and no band sliders
        let now = ui.input(|i| i.time);
        let audio = (kind == velo_core::AUDIO).then(|| {
            let graphs = self.live.as_mut().map(|l| {
                l.audio.sample_graphs(now);
                (l.audio.graphs.clone(), l.audio.gated)
            });
            let (graphs, gated) = graphs.unwrap_or_default();
            (graphs, live::detection(Some(&n)), gated)
        });
        // a still picture doesn't play: no speed for it
        let still = velo_core::shows_media(kind) && self.live.as_ref().and_then(|l| l.media(node)).is_some_and(|l| l.get().is_some_and(|r| r.as_ref().is_ok_and(|m| m.movie.is_none() && m.count() <= 1)));
        let (mut edits, mut slides, mut close, mut maps_ops) = (Vec::new(), Vec::new(), false, Vec::new());
        // what the sources read now (the badges glow with them), and the values the engine
        // computed for this node (the live dots)
        let level = |source: &str| self.live.as_ref().map_or(0.0, |l| l.level(source));
        let modulated = if mappings.is_empty() { None } else { self.live.as_ref().and_then(|l| l.modulated(node)) };
        // the scene's macros (a driven slider shows its macro's doing) and what MIDI drives
        let Some(scene) = self.session.active_shared() else { return };
        let names: Vec<String> = scene.macros.iter().enumerate().map(|(i, m)| midi::macro_name(m, i)).collect();
        let (learn_on, waiting) = (self.learn.on, self.learn.target.clone());
        // an empty macro waiting for a value: the first one touched is given to it
        let (assigning, mut assigned) = (self.assigning.as_ref().filter(|a| a.0 == scene.id).map(|a| a.1), None);
        let bound = |key: &str| self.binding_label(&Target::Param { node: node.to_string(), param: key.to_string() });
        let bound: Vec<(String, String)> =
            shader.controls.iter().flat_map(|(p, infos)| (0..infos.len()).map(move |a| if p.ty == ParamType::Vec2 { format!("{}.{}", p.id, ["x", "y"][a]) } else { p.id.clone() })).filter_map(|k| Some((k.clone(), bound(&k)?))).collect();
        let (mut learn, mut forget, mut asks) = (None, None, Vec::new());
        // what makes or changes a picture (not a file's) can be thrown somewhere new
        let random = node_kind(kind).is_some_and(|k| matches!(k.category, Category::Generator | Category::Effect | Category::Composite)) && !velo_core::shows_media(kind) && kind != velo_core::MEDIA_LIST;
        let (mut shuffle, mut reset) = (false, false);
        // what's set apart from how the node came
        // a Mapping's own sections set its surfaces, background and outlines: here, what its
        // surfaces do on the beat (and Reset leaves the surfaces where they are)
        let listed = |id: &str| kind != velo_core::MAPPING || ["chase", "flash", "trace"].iter().any(|p| id.starts_with(p));
        let changed = shader.controls.iter().any(|(p, _)| listed(&p.id) && set.get(&p.id).is_some_and(|v| *v != p.default));
        kit::section(ui, t, icons::SLIDERS_HORIZONTAL, tr!("PARAMETERS"), first, |ui| {
            ui.horizontal(|ui| {
                if random {
                    let r = kit::button(ui, t, Some(icons::SHUFFLE), tr!("Random"), false);
                    shuffle = r.clone().on_hover_text(tr!("Its settings somewhere new, colors and Automagic aside: click again for another, Ctrl+Z goes back")).clicked();
                }
                let r = ui.add_enabled_ui(changed, |ui| kit::button(ui, t, Some(icons::ARROW_CLOCKWISE), tr!("Reset"), false)).inner;
                reset = r.on_hover_text(tr!("Every setting back to how the node came: Ctrl+Z goes back")).clicked();
            });
            ui.add_space(t.gap);
            if kind == velo_core::BEAT_KICK {
                kit::hint(ui, t, tr!("Each rising trigger starts a pulse. Strength sets its volume. Attack and release shape the pulse."));
                for (port, title, default) in [(0, tr!("Strength"), "bass"), (1, tr!("Trigger"), "beat")] {
                    let wire = scene.wire_into(node, port);
                    let source = wire.map_or_else(|| source_label(default).to_owned(), |e| output_name(&scene, &e.from.0, e.from.1));
                    let value = self.live.as_ref().map_or(0., |l| wire.map_or_else(|| l.level(default), |e| l.signal(&e.from.0, e.from.1).unwrap_or_default()));
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(title).font(t.small()).color(t.fg_muted));
                        kit::right(ui, |ui| {
                            ui.label(RichText::new(format!("{:.0}%", value * 100.)).font(t.readout()).color(t.cat_signal));
                            ui.add(egui::Label::new(source).truncate());
                        });
                    });
                    let limit = if port == 0 { set.get("threshold").map_or(0.3, |v| v[0]) } else { set.get("trigger_level").map_or(0.5, |v| v[0]) };
                    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 5.), egui::Sense::hover());
                    ui.painter().rect_filled(r, 3, t.bg_field);
                    let mut bar = r;
                    bar.set_width(r.width() * value.clamp(0., 1.));
                    ui.painter().rect_filled(bar, 3, if value >= limit { t.cat_signal } else { t.fg_muted });
                    ui.painter().vline(r.left() + limit * r.width(), r.expand(1.).y_range(), egui::Stroke::new(1.5, t.fg_text));
                }
                ui.add_space(t.gap);
            } else if node_kind(kind).is_some_and(|k| k.category == Category::Signal && k.id != velo_core::AUDIO)
                && let Some((_, description)) = canvas::node_presentation(kind)
            {
                kit::hint(ui, t, i18n::t(description));
                ui.add_space(t.gap);
            }
            let mut switches = Vec::new();
            // Automagic first: what the node does with the music on its own
            let magic = shader.controls.iter().position(|(p, _)| live::automagic(&p.id));
            // then what kind of thing it does (a mode, a shape: its choices), then how much
            let choice = |i: &usize| shader.controls[*i].0.ty == ParamType::Int && !shader.controls[*i].0.names.is_empty();
            let rest = (0..shader.controls.len()).filter(|&i| Some(i) != magic);
            let order = magic.into_iter().chain(rest.clone().filter(choice)).chain(rest.filter(|i| !choice(i)));
            for index in order {
                let (param, infos) = &shader.controls[index];
                if !listed(&param.id) {
                    continue;
                }
                // the loop's part is the file's timeline, not two sliders
                if (still && matches!(param.id.as_str(), "speed" | "direction" | "cue" | "scrub" | "length" | "at_the_end")) || param.id == "loop_start" || param.id == "loop_end" {
                    continue;
                }
                // a Sequencer's steps past the ones it plays
                if kind == velo_core::SEQUENCER && param.id.strip_prefix("step_").and_then(|i| i.parse::<f32>().ok()).is_some_and(|i| i > set.get("steps").map_or(8.0, |v| v[0])) {
                    continue;
                }
                if let Some((graphs, detection, gated)) = &audio {
                    let model = detection.mode == velo_audio::Mode::Model;
                    if let Some(hit) = velo_audio::HITS.iter().position(|name| param.id.split_once('_').is_some_and(|(prefix, _)| prefix == *name)) {
                        let name = velo_audio::HITS[hit];
                        let fold = ui.make_persistent_id((node, name, "detector fold"));
                        let mut folded = ui.data(|d| d.get_temp::<bool>(fold)).unwrap_or_default();
                        if param.id.ends_with("_threshold") {
                            let low = detection.thresholds()[hit];
                            let high = detection.upper[hit];
                            let range = if model {
                                format!("{:.0}–{:.0}%", low * 100., high.min(1.) * 100.)
                            } else if high.is_finite() {
                                format!("{low:.1}–{high:.1} dB")
                            } else {
                                format!("{low:.1}+ dB")
                            };
                            let title = format!("{}  ·  {range}", source_label(name));
                            if kit::section_title(ui, t, icons::WAVEFORM, &title, if folded { 0. } else { 1. }).clicked() {
                                folded = !folded;
                                ui.data_mut(|d| d.insert_temp(fold, folded));
                            }
                            if !folded {
                                let (ended, moved) = hit_graph(ui, t, hit, &graphs[hit], detection, *gated, now);
                                close |= ended;
                                if let Some((upper, v)) = moved {
                                    let suffix = match (model, upper) {
                                        (true, true) => "prob_max",
                                        (true, false) => "confidence",
                                        (false, true) => "ceiling",
                                        (false, false) => "threshold",
                                    };
                                    let key = format!("{name}_{suffix}");
                                    if let Some((_, infos)) = shader.controls.iter().find(|(p, _)| p.id == key) {
                                        slides.push((key, infos[0].clamp(v)));
                                    }
                                }
                            }
                        }
                        if folded || param.id.ends_with("_prob_max") || param.id.ends_with("_ceiling") || model != param.id.ends_with("_confidence") {
                            continue;
                        }
                    }
                }
                let value = set.get(&param.id).copied().unwrap_or(param.default);
                match param.ty {
                    ParamType::Bool => switches.push((param, &infos[0], value)),
                    // an int with named values: a segmented control, or a menu past three
                    ParamType::Int if !param.names.is_empty() => {
                        // driven by a macro: where the macro has it
                        let driver = scene.driver(node, &param.id).map(|(i, x)| (i, x.at(scene.macros[i].value)));
                        let value = driver.map_or(value, |(_, v)| [v, 0.0, 0.0, 0.0]);
                        let choices: Vec<&str> = param.names.iter().map(|n| i18n::t(n)).collect();
                        let at = (value[0].round().max(0.0) as usize).min(choices.len() - 1);
                        let (picked, r) = if kind == velo_core::AUDIO && param.id == "mode" {
                            // how it hears the drums: each way said, not two words on a switch
                            kit::label(ui, t, tr!("How it hears the drums"));
                            let says = [
                                (icons::SLIDERS_HORIZONTAL, tr!("A hit is a band rising past its threshold: you set each band and its line.")),
                                (icons::ROBOT, tr!("A drum model trained on full mixes hears kick, snare and hat by itself.")),
                            ];
                            let items: Vec<(&str, &str, &str)> = choices.iter().zip(says).map(|(name, (icon, what))| (icon, *name, what)).collect();
                            widgets::options(ui, t, at, &items)
                        } else if choices.len() <= 3 {
                            kit::label(ui, t, i18n::t(infos[0].name));
                            kit::segmented_with(ui, t, at, &choices)
                        } else {
                            let r = kit::select_named(ui, t, i18n::t(infos[0].name), choices[at]);
                            let picked = if learn_on { None } else { kit::choice_menu(ui, t, &r, Some(at), || choices) };
                            (picked, r)
                        };
                        if param.id == "length" && velo_core::shows_media(kind) {
                            r.clone().on_hover_text(tr!("A pass through the loop in this many bars of the beat clock, starting on a bar: Speed waits while it's set"));
                        }
                        let target = Target::Param { node: node.to_string(), param: param.id.clone() };
                        if learn_on || waiting.as_ref() == Some(&target) {
                            widgets::learn_ring(ui, t, r.rect, waiting.as_ref() == Some(&target));
                        }
                        if learn_on {
                            if r.clicked() || picked.is_some() {
                                learn = Some(target.clone());
                            }
                        } else if let Some(i) = picked {
                            // a driven choice moves its macro there, as a driven slider does
                            match driver {
                                Some(_) => slides.push((param.id.clone(), i as f32)),
                                None => edits.push((param.id.clone(), [i as f32, 0.0, 0.0, 0.0], false)),
                            }
                        }
                        if let Some((i, _)) = driver {
                            kit::hint(ui, t, &tr!("{} drives it", names[i]));
                        }
                        let binding = bound.iter().find(|(k, _)| *k == param.id).map(|(_, b)| b.as_str());
                        let reset = driver.is_none() && value[0] != param.default[0];
                        if let Some(ask) = param_menu(t, &r, reset, Some((waiting.as_ref() == Some(&target), binding)), Some((&names, driver.map(|d| d.0)))) {
                            asks.push((ask, param.id.clone(), param.default, [infos[0].min, infos[0].max]));
                        }
                        ui.add_space(t.gap);
                    }
                    ParamType::Color => {
                        let name = i18n::t(infos[0].name);
                        let (r, picked) = widgets::color(ui, t, name, value);
                        if let Some(c) = picked {
                            edits.push((param.id.clone(), c, true));
                        }
                        close |= r.clicked();
                        // (a macro's range is a number: it never drives a color)
                        if let Some(ask) = param_menu(t, &r, value != param.default, None, None) {
                            asks.push((ask, param.id.clone(), param.default, [0.0, 1.0]));
                        }
                        // what turns its hue (a signal dropped on the node's card, picked as "Tint (hue)")
                        for m in mappings.iter().filter(|m| m.param == param.id) {
                            let title = format!("{} → {}", mapping_source(&self.session.project, &scene, &m.source), tr!("{} (hue)", i18n::t(infos[0].name)));
                            let r = kit::button(ui, t, None, &format!("{title}   {:+.0}%", m.amount * 100.0), false);
                            if let Some(edit) = widgets::mapping_popup(t, &r, &title, m) {
                                map_ops(&edit, node, m, &mut maps_ops);
                                close |= edit.done;
                            }
                        }
                        ui.add_space(t.gap);
                    }
                    _ => {
                        // a small whole number nothing moves (how many inputs a Blend takes):
                        // picked from a row of cells, one a value
                        let moved = mappings.iter().any(|m| m.param == param.id) || scene.driver(node, &param.id).is_some() || bound.iter().any(|(k, _)| *k == param.id);
                        if param.ty == ParamType::Int && infos[0].max - infos[0].min <= 15.0 && !moved && !learn_on && assigning.is_none() {
                            let (r, picked) = widgets::count(ui, t, &infos[0], value[0]);
                            if let Some(v) = picked {
                                edits.push((param.id.clone(), [v, 0.0, 0.0, 0.0], false));
                            }
                            let target = Target::Param { node: node.to_string(), param: param.id.clone() };
                            if let Some(ask) = param_menu(t, &r, value[0] != param.default[0], Some((waiting.as_ref() == Some(&target), None)), Some((&names, None))) {
                                asks.push((ask, param.id.clone(), param.default, [infos[0].min, infos[0].max]));
                            }
                            continue;
                        }
                        for (axis, info) in infos.iter().enumerate() {
                            // what mappings call it: a vec2's axes are "offset.x" and "offset.y"
                            let key = if param.ty == ParamType::Vec2 { format!("{}.{}", param.id, ["x", "y"][axis]) } else { param.id.clone() };
                            let maps: Vec<&Mapping> = mappings.iter().filter(|m| m.param == key).collect();
                            let labels: Vec<String> = maps.iter().map(|m| mapping_source(&self.session.project, &scene, &m.source)).collect();
                            let views: Vec<ModView> = maps.iter().zip(&labels).map(|(m, name)| ModView { source: name, amount: m.amount, level: level(&m.source) }).collect();
                            let live = modulated.filter(|_| !maps.is_empty()).and_then(|v| v.get(index * 2 + axis).copied());
                            // driven by a macro: where the macro has it, the range it takes it through
                            let driver = scene.driver(node, &key).map(|(i, x)| (i, x.clone()));
                            let shown = driver.as_ref().map_or(value[axis], |(i, x)| info.clamp(x.at(scene.macros[*i].value)));
                            let label = driver.as_ref().map(|(i, _)| names[*i].clone());
                            let drawn = driver.as_ref().zip(label.as_deref()).map(|((_, x), label)| widgets::Driver { label, range: [x.min, x.max] });
                            let binding = bound.iter().find(|(k, _)| *k == key).map(|(_, b)| b.as_str());
                            let magic = live::automagic(&param.id);
                            let out = widgets::slider(ui, t, info, shown, &widgets::Marks { mods: &views, live, driver: drawn, binding, icon: magic.then_some(icons::SPEAKER_HIGH), tint: None });
                            if magic {
                                out.response.clone().on_hover_text(tr!("Automagic: how much this node plays along with the music by itself, no mapping needed. At 0 it keeps still"));
                            }
                            let target = Target::Param { node: node.to_string(), param: key.clone() };
                            if learn_on || waiting.as_ref() == Some(&target) || assigning.is_some() {
                                widgets::learn_ring(ui, t, out.response.rect, waiting.as_ref() == Some(&target));
                            }
                            if learn_on {
                                if out.response.clicked() || out.response.drag_started() {
                                    learn = Some(target.clone());
                                }
                            } else if let Some(i) = assigning.filter(|_| out.response.clicked() || out.response.drag_started()) {
                                // from where it is to its top, as Assign to macro does; the rest
                                // of this drag leaves it there
                                maps_ops.push(("macro.assign", json!({ "index": i, "node": node, "param": key, "min": shown, "max": info.max }), None));
                                assigned = Some((i, i18n::t(info.name).to_string()));
                                ui.data_mut(|d| d.insert_temp(out.response.id.with("given"), true));
                            } else if let Some(v) = out.value.filter(|_| !ui.data(|d| d.get_temp::<bool>(out.response.id.with("given"))).unwrap_or(false)) {
                                let v = if let Some((_, d, _)) = &audio
                                    && let Some((name, "threshold" | "confidence")) = key.split_once('_')
                                    && let Some(hit) = velo_audio::HITS.iter().position(|h| *h == name)
                                {
                                    v.min(d.upper[hit])
                                } else {
                                    v
                                };
                                slides.push((key.clone(), v));
                            }
                            if out.response.drag_stopped() {
                                ui.data_mut(|d| d.remove::<bool>(out.response.id.with("given")));
                            }
                            close |= out.response.drag_stopped() || out.response.lost_focus();
                            if let (Some(amount), Some(first)) = (out.amount, maps.first()) {
                                maps_ops.push(("mapping.set", json!({ "node": node, "param": key, "source": first.source, "amount": amount }), Some(format!("map {node} {key} {} amount", first.source))));
                            }
                            // a source dropped again: its settings open instead of a second mapping
                            if let Some(source) = out.dropped {
                                let stored = scene.signal_key(&source).unwrap_or_else(|| source.to_string());
                                match maps.iter().position(|m| m.source == stored) {
                                    Some(i) => egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&out.badges[i])),
                                    None => maps_ops.push(("mapping.add", json!({ "node": node, "param": key, "source": source }), None)),
                                }
                            }
                            for (badge, m) in out.badges.iter().zip(&maps) {
                                if let Some(edit) = widgets::mapping_popup(t, badge, &format!("{} → {}", mapping_source(&self.session.project, &scene, &m.source), i18n::t(info.name)), m) {
                                    map_ops(&edit, node, m, &mut maps_ops);
                                    close |= edit.done;
                                }
                            }
                            // the macro's badge: its range, or let go
                            if let (Some((i, x)), Some(badge)) = (&driver, out.badges.get(maps.len())) {
                                let popup = egui::Popup::from_toggle_button_response(badge).frame(kit::popover_frame(ui.ctx(), t)).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(260.0);
                                popup.show(|ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(t.gap * 2.0, t.gap * 2.0);
                                    ui.label(RichText::new(format!("{} → {}", names[*i], i18n::t(info.name))).strong().color(t.fg_text));
                                    for (end, value, field) in [("Macro at 0", x.min, "min"), ("Macro at 1", x.max, "max")] {
                                        let range = ParamInfo { name: end, min: info.min, max: info.max, default: value, curve: info.curve, unit: info.unit };
                                        let out = widgets::slider(ui, t, &range, value, &widgets::Marks::default());
                                        if let Some(v) = out.value {
                                            maps_ops.push(("macro.target", json!({ "index": i, "node": node, "param": key, field: info.clamp(v) }), Some(format!("macro range {node} {key} {field}"))));
                                        }
                                        close |= out.response.drag_stopped() || out.response.lost_focus();
                                    }
                                    if kit::action(ui, t, kit::Variant::Ghost, Some(icons::X), &tr!("Unassign from {}", names[*i])).clicked() {
                                        maps_ops.push(("macro.unassign", json!({ "index": i, "node": node, "param": key }), None));
                                        ui.close();
                                    }
                                });
                            }
                            // right-click: a macro, MIDI
                            kit::context_menu(t, &out.response).show(|ui| {
                                let reset = ui.add_enabled(driver.is_none() && shown != info.default, egui::Button::new(format!("{}  {}", icons::ARROW_U_UP_LEFT, tr!("Reset"))));
                                if reset.on_disabled_hover_text(if driver.is_some() { tr!("A macro drives it: unassign it to reset it") } else { "" }).clicked() {
                                    slides.push((key.clone(), info.default));
                                    ui.close();
                                }
                                ui.separator();
                                ui.menu_button(tr!("Assign to macro"), |ui| {
                                    for (i, name) in names.iter().enumerate() {
                                        if ui.selectable_label(driver.as_ref().is_some_and(|d| d.0 == i), format!("{}  {name}", i + 1)).clicked() {
                                            maps_ops.push(("macro.assign", json!({ "index": i, "node": node, "param": key, "min": shown, "max": info.max }), None));
                                            ui.close();
                                        }
                                    }
                                });
                                if let Some((i, _)) = &driver
                                    && ui.button(tr!("Unassign from {}", names[*i])).clicked()
                                {
                                    maps_ops.push(("macro.unassign", json!({ "index": i, "node": node, "param": key }), None));
                                    ui.close();
                                }
                                ui.separator();
                                let label = if waiting.as_ref() == Some(&target) { tr!("Waiting for a controller or a key…") } else { tr!("Learn MIDI or a key") };
                                if ui.button(format!("{}  {label}", icons::CROSSHAIR)).clicked() {
                                    learn = Some(target.clone());
                                    ui.close();
                                }
                                if let Some(b) = binding
                                    && ui.button(format!("{}  {}", icons::X, tr!("Forget {}", b))).clicked()
                                {
                                    forget = Some(target.clone());
                                    ui.close();
                                }
                            });
                        }
                    }
                }
            }
            for (param, info, value) in switches {
                let driver = scene.driver(node, &param.id).map(|(i, x)| (i, x.at(scene.macros[i].value)));
                let value = driver.map_or(value, |(_, v)| [v, 0.0, 0.0, 0.0]);
                let (r, v) = widgets::toggle(ui, t, info, value[0]);
                let target = Target::Param { node: node.to_string(), param: param.id.clone() };
                if learn_on || waiting.as_ref() == Some(&target) {
                    widgets::learn_ring(ui, t, r.rect, waiting.as_ref() == Some(&target));
                }
                if learn_on {
                    if r.clicked() {
                        learn = Some(target.clone());
                    }
                } else if let Some(v) = v {
                    match driver {
                        Some(_) => slides.push((param.id.clone(), v)),
                        None => edits.push((param.id.clone(), [v, 0.0, 0.0, 0.0], false)),
                    }
                }
                if let Some((i, _)) = driver {
                    kit::hint(ui, t, &tr!("{} drives it", names[i]));
                }
                let binding = bound.iter().find(|(k, _)| *k == param.id).map(|(_, b)| b.as_str());
                let reset = driver.is_none() && value[0] != param.default[0];
                if let Some(ask) = param_menu(t, &r, reset, Some((waiting.as_ref() == Some(&target), binding)), Some((&names, driver.map(|d| d.0)))) {
                    asks.push((ask, param.id.clone(), param.default, [info.min, info.max]));
                }
            }
        });
        if shuffle {
            self.randomize(node, shader, set, &scene);
        }
        // one undo step
        if reset {
            let key = format!("reset {node}");
            for (param, _) in shader.controls.iter().filter(|(p, _)| listed(&p.id) && set.get(&p.id).is_some_and(|v| *v != p.default)) {
                self.run_merge("node.set_param", json!({ "node": node, "param": param.id, "value": param.default }), &key);
            }
            self.session.close_merge();
        }
        // what the right-click menus of switches, choices and colors asked for
        for (ask, id, default, [min, max]) in asks {
            let target = Target::Param { node: node.to_string(), param: id.clone() };
            match ask {
                Ask::Reset => edits.push((id, default, false)),
                Ask::Learn => learn = Some(target),
                Ask::Forget => forget = Some(target),
                // the macro takes it through every choice, or from off to on
                Ask::Assign(i) => maps_ops.push(("macro.assign", json!({ "index": i, "node": node, "param": id, "min": min, "max": max }), None)),
                Ask::Unassign(i) => maps_ops.push(("macro.unassign", json!({ "index": i, "node": node, "param": id }), None)),
            }
        }
        self.set_surfaces(node, edits, false);
        for (key, v) in slides {
            self.set_param(node, &key, v, &format!("param {node} {key}"));
        }
        for op in &mut maps_ops {
            op.1["scene"] = json!(scene.id);
        }
        self.run_ops(maps_ops);
        if let Some((i, param)) = assigned {
            self.assigning = None;
            self.say(Tone::Done, tr!("{} drives {} now: turn it", names[i], param));
        }
        if let Some(target) = learn {
            if !self.learn.on {
                self.say(Tone::Action, tr!("Move a knob or hit a pad on your controller, or press a key (Esc cancels)"));
            }
            self.learn.wait(target);
        }
        if let Some(target) = forget {
            self.run("binding.remove", json!({ "target": target }));
        }
        if close {
            self.session.close_merge();
        }
    }
}

/// What a right-click on a switch, a choice or a color asked for.
enum Ask {
    Reset,
    Learn,
    Forget,
    Assign(usize),
    Unassign(usize),
}

/// The right-click menu of a parameter that isn't a slider, as a slider has it: Reset (when
/// `reset`), then given `macros` (their names, the one driving it) a macro to assign, and given
/// `learn` (waiting for a controller, the one bound) MIDI learn.
fn param_menu(t: &Theme, r: &Response, reset: bool, learn: Option<(bool, Option<&str>)>, macros: Option<(&[String], Option<usize>)>) -> Option<Ask> {
    let mut ask = None;
    // an id of its own: a choice's menu and a color's picker already open from `r`
    kit::context_menu(t, r).id(r.id.with("param menu")).show(|ui| {
        if ui.add_enabled(reset, egui::Button::new(format!("{}  {}", icons::ARROW_U_UP_LEFT, tr!("Reset")))).clicked() {
            ask = Some(Ask::Reset);
            ui.close();
        }
        if let Some((names, driver)) = macros {
            ui.separator();
            ui.menu_button(tr!("Assign to macro"), |ui| {
                for (i, name) in names.iter().enumerate() {
                    if ui.selectable_label(driver == Some(i), format!("{}  {name}", i + 1)).clicked() {
                        ask = Some(Ask::Assign(i));
                        ui.close();
                    }
                }
            });
            if let Some(i) = driver
                && ui.button(tr!("Unassign from {}", names[i])).clicked()
            {
                ask = Some(Ask::Unassign(i));
                ui.close();
            }
        }
        if let Some((waiting, binding)) = learn {
            ui.separator();
            let label = if waiting { tr!("Waiting for a controller or a key…") } else { tr!("Learn MIDI or a key") };
            if ui.button(format!("{}  {label}", icons::CROSSHAIR)).clicked() {
                ask = Some(Ask::Learn);
                ui.close();
            }
            if let Some(b) = binding
                && ui.button(format!("{}  {}", icons::X, tr!("Forget {}", b))).clicked()
            {
                ask = Some(Ask::Forget);
                ui.close();
            }
        }
    });
    ask
}

/// A macro's knob: 0..1, shown in percent.
const MACRO: ParamInfo = ParamInfo { name: "Macro", min: 0.0, max: 1.0, default: 0.0, curve: Curve::Linear, unit: "%" };
/// How long a Shift+click on a variation morphs, in beats: a bar.
const MORPH_BEATS: f32 = 4.0;
/// A macro's number over its knob (widgets::DECK_KNOB_H), what the deck is built around.
const MACROS_H: f32 = 76.0;
/// A deck block's title row, and how wide the variations' block is (four keys a row).
const VARIATIONS_W: f32 = 152.0;
/// The narrowest a macro's slot in the deck gets: its knob and a gap.
const MACRO_SLOT: f32 = 64.0;
/// In the deck's Modulations: how wide a parameter's bar is, and a lane that moves nothing.
const ROUTE_W: f32 = 168.0;
const LANE_IDLE: f32 = 84.0;

/// A source as the deck shows it: what mappings call it, its name, how far up it is now, how
/// it's metered, and which kind it's of (levels, hits, clock, LFOs, shared, a node's output).
struct Source {
    key: String,
    name: String,
    level: f32,
    kind: widgets::Meter,
    group: u8,
}

/// A node the deck's Connect offers: its id, its name, and its parameters a source can move
/// (each its key and its name).
type Mappable = (String, String, Vec<(String, String)>);

/// A lane's head: the source moving live, and its own + (the parameter is all there is to
/// choose there).
fn lane_head(ui: &mut egui::Ui, t: &Theme, source: &Source, width: f32, params: impl FnOnce() -> Vec<Mappable>, ops: &mut Vec<(&'static str, Value, Option<String>)>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let what = tr!("{}: drag it onto any slider and the music moves it", source.name);
        widgets::source_strip(ui, t, &source.key, &source.name, source.level, source.kind, width - 20.0).on_hover_text(what);
        let (plus, add) = ui.allocate_exact_size(egui::vec2(18.0, widgets::STRIP_H), egui::Sense::click());
        let label = tr!("Connect {}", source.name);
        add.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        kit::icon_at(ui.painter(), plus.center(), icons::PLUS, 12.0, Theme::mix(t.fg_muted, t.fg_text, kit::hover(ui, t, &add)));
        let add = add.on_hover_text(label.as_str()).on_hover_cursor(egui::CursorIcon::PointingHand);
        kit::menu(t, &add).show(|ui| connect_menu(ui, &params(), std::slice::from_ref(&(source.key.clone(), source.name.clone())), ops));
    });
}

/// Connect's menu: a node, then one of its parameters, then (with more than one to choose
/// from) the source that moves it.
fn connect_menu(ui: &mut egui::Ui, params: &[Mappable], sources: &[(String, String)], ops: &mut Vec<(&'static str, Value, Option<String>)>) {
    if params.is_empty() {
        ui.label(tr!("No parameters to connect"));
    }
    for (node, name, params) in params {
        ui.push_id(node, |ui| {
            ui.menu_button(name, |ui| {
                for (param, label) in params {
                    let mut add = |ui: &mut egui::Ui, source: &str| {
                        ops.push(("mapping.add", json!({"node": node, "param": param, "source": source}), None));
                        ui.close();
                    };
                    if let [(only, _)] = sources {
                        if ui.button(label).clicked() {
                            add(ui, only);
                        }
                    } else {
                        ui.menu_button(label, |ui| {
                            for (key, from) in sources {
                                if ui.button(from).clicked() {
                                    add(ui, key);
                                }
                            }
                        });
                    }
                }
            })
        });
    }
}

/// A variation's key: a quarter of its block's row.
fn variation_key(t: &Theme) -> egui::Vec2 {
    egui::vec2((VARIATIONS_W - 3.0 * t.gap) / 4.0, 26.0)
}

/// An Audio In's threshold sliders' top (dB): the top of its graphs in Simple mode.
const RISE_TOP_DB: f32 = 30.0;

/// The two limits share a graph. Keep a drag in one undo step.
fn hit_graph(ui: &mut egui::Ui, t: &Theme, hit: usize, graph: &std::collections::VecDeque<(f64, f32, bool)>, detection: &velo_audio::Settings, gated: bool, now: f64) -> (bool, Option<(bool, f32)>) {
    let model = detection.mode == velo_audio::Mode::Model;
    let top = if model { 1. } else { RISE_TOP_DB };
    let limits = [detection.thresholds()[hit], detection.upper[hit].min(top)];
    let (r, moved) = widgets::detector_graph(ui, t, graph, limits, top, now, live::GRAPH_S);
    if gated {
        ui.painter().text(r.rect.left_top() + egui::vec2(8.0, 6.0), egui::Align2::LEFT_TOP, tr!("Under the gate: no hits"), egui::FontId::proportional(t.text_xs), t.fg_muted);
    }
    let ended = r.drag_stopped();
    r.on_hover_text(tr!("Drag either line to set the hit range. Move the top line all the way up to remove the upper limit."));
    ui.add_space(t.gap);
    (ended, moved)
}

/// A source's name as the interface says it ("kick" → "Kick").
pub(crate) fn source_label(id: &str) -> &'static str {
    match id {
        "level" => tr!("Level"),
        "bass" => tr!("Bass"),
        "mid" => tr!("Mid"),
        "high" => tr!("High"),
        "kick" => tr!("Kick"),
        "snare" => tr!("Snare"),
        "hat" => tr!("Hat"),
        "beat" => tr!("Beat"),
        "bar_phase" | "bar" => tr!("Bar"),
        "melody" => tr!("Melody"),
        "drop" => tr!("Drop"),
        "build" => tr!("Build"),
        "breakdown" => tr!("Breakdown"),
        "chill" => tr!("Chill"),
        _ => tr!("Unknown source"),
    }
}

/// What a mapping's popover changed, as operations on it (a drag merged into one step).
fn map_ops(edit: &widgets::MapEdit, node: &str, m: &Mapping, ops: &mut Vec<(&'static str, Value, Option<String>)>) {
    let props = json!({ "node": node, "param": m.param, "source": m.source });
    let merge = |what: &str| Some(format!("map {node} {} {} {what}", m.param, m.source));
    let mut set = |field: &str, value: Value, merge: Option<String>| {
        let mut p = props.clone();
        p[field] = value;
        ops.push(("mapping.set", p, merge));
    };
    if let Some(a) = edit.amount {
        set("amount", json!(a), merge("amount"));
    }
    if let Some(ms) = edit.attack_ms {
        set("attack_ms", json!(ms), merge("attack"));
    }
    if let Some(ms) = edit.release_ms {
        set("release_ms", json!(ms), merge("release"));
    }
    if let Some(on) = edit.invert {
        set("invert", json!(on), None);
    }
    if edit.remove {
        ops.push(("mapping.remove", props, None));
    }
}

/// A parameter as its inspector names it, by a mapping's key ("zoom", a vec2's "offset.y").
/// A file in use: its icon and its name, the whole path on hover.
fn file_row(ui: &mut egui::Ui, t: &Theme, icon: &str, path: &str) {
    let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), t.control_h), egui::Sense::hover());
    ui.painter().rect_filled(row, t.radius_sm, t.bg_field);
    kit::icon_at(ui.painter(), egui::pos2(row.left() + t.pad + 7.0, row.center().y), icon, 15.0, t.accent);
    let file = || std::path::Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
    let name = shape_of(path).map_or_else(file, |i| shape_names()[i].to_string());
    kit::fit_text(ui.painter(), egui::pos2(row.left() + t.pad + 22.0, row.center().y), egui::Align2::LEFT_CENTER, name, t.body(), t.fg_text, row.width() - 2.0 * t.pad - 22.0);
    resp.on_hover_text(path);
}

/// The shapes a Mesh or Particles node takes instead of a file, in
/// [`velo_engine::model::SHAPES`]' order, as the interface names them.
fn shape_names() -> [&'static str; velo_engine::model::SHAPES.len()] {
    [tr!("Cube"), tr!("Sphere"), tr!("Torus"), tr!("Cylinder"), tr!("Cone"), tr!("Icosahedron"), tr!("Plane")]
}

/// Which of [`shape_names`] a node's file is, if it's a shape.
fn shape_of(path: &str) -> Option<usize> {
    path.strip_prefix(velo_engine::model::SHAPE).and_then(|s| velo_engine::model::SHAPES.iter().position(|n| *n == s))
}

/// What a node is, in a word: a generator, an effect, a signal…
pub fn role_of(k: &velo_core::NodeKind) -> &'static str {
    match k.category {
        Category::Generator => "Generator",
        Category::Effect => "Effect",
        Category::Signal if k.group() == "Logic" => "Logic",
        Category::Signal => "Signal",
        c => c.label(),
    }
}

fn param_name(node: &velo_core::Node, key: &str) -> String {
    let (param, axis) = key.split_once('.').map_or((key, None), |(p, a)| (p, Some(a)));
    let info = live::shader(&node.kind, node.code.as_deref()).and_then(|s| s.controls.iter().find(|(p, _)| p.id == param)).and_then(|(_, infos)| infos.get(usize::from(axis == Some("y"))));
    info.map_or_else(|| key.to_string(), |i| i18n::t(i.name).to_string())
}

/// One of a Mapping's surfaces that are there, as its editors draw and move it.
struct Surface {
    /// Its number, from 0: its input's, and its parameters' less one.
    n: usize,
    triangle: bool,
    /// Its `top_n` and `bottom_n`, as the shader reads them.
    top: [f32; 4],
    bottom: [f32; 4],
    /// Its corners going round, in 0..1 of the picture: a quad's top-left, top-right,
    /// bottom-right and bottom-left; a triangle's top, bottom-right and bottom-left.
    corners: Vec<[f32; 2]>,
    /// The node wired into its input: its id and its name.
    feed: Option<(String, String)>,
}

impl Surface {
    /// The parameter that holds corner `c`, and its value with the corner at `q` (kept on the
    /// picture).
    fn moved(&self, c: usize, q: [f32; 2]) -> (String, [f32; 4]) {
        // the corner among a quad's four: top_n holds the first two, bottom_n the bottom-left
        // then the bottom-right
        let slot = if self.triangle { [0, 2, 3][c] } else { c };
        let (name, mut v) = if slot < 2 { ("top", self.top) } else { ("bottom", self.bottom) };
        let at = if slot == 1 || slot == 2 { 2 } else { 0 };
        (v[at], v[at + 1]) = (q[0].clamp(0.0, 1.0), q[1].clamp(0.0, 1.0));
        (format!("{name}_{}", self.n + 1), v)
    }
}

/// A Mapping node's parameter: as set, else as its shader starts it.
fn mapping_param(n: &velo_core::Node, id: &str) -> [f32; 4] {
    let start = || live::shader(velo_core::MAPPING, None).and_then(|s| s.controls.iter().find(|(p, _)| p.id == id).map(|(p, _)| p.default));
    n.params.get(id).copied().or_else(start).unwrap_or_default()
}

/// A mapping's source by name: a shared one's, or a signal node's ("Audio In · Kick").
fn mapping_source(project: &Project, scene: &velo_core::Scene, source: &str) -> String {
    // a shared signal says so, before its name
    if let Some((id, port)) = velo_core::shared_output(source) {
        return format!("{} {}", icons::BROADCAST, output_name(&project.shared, id, port));
    }
    let Some((id, port)) = velo_core::signal_output(source) else { return source_label(source).to_string() };
    output_name(scene, id, port)
}

/// The shared signals' outputs a scene can map ("shared:n_ab12/0") with their names: each node
/// that's on (each has one output). Not an Audio In or a Beat: those read what the deck's own
/// sources already show, and are there to feed the other shared nodes.
/// A group's one output, the node of it that feeds no other of its nodes, goes by the group's name.
fn shared_sources(project: &Project) -> Vec<(String, String)> {
    let g = &project.shared;
    let listed = |n: &&velo_core::Node| !n.off && velo_core::shareable(&n.kind) && n.kind != velo_core::AUDIO && n.kind != velo_core::CLOCK;
    let ends = |group: &velo_core::Group| group.nodes.iter().filter(|id| !g.edges.iter().any(|e| e.from.0 == **id && group.nodes.contains(&e.to.0))).cloned().collect::<Vec<_>>();
    let name = |n: &velo_core::Node| g.groups.iter().find(|group| ends(group) == [n.id.clone()]).map_or_else(|| n.name.clone(), |group| group.name.clone());
    g.nodes.iter().filter(listed).map(|n| (velo_core::shared_key(&n.id, 0), name(n))).collect()
}

/// A signal node's output as a mapping shows it: its node's name, and the output's when it has several.
fn output_name(graph: &velo_core::Scene, id: &str, port: u8) -> String {
    let Some(n) = graph.node(id) else { return tr!("Unknown source").to_string() };
    match node_kind(&n.kind).map(|k| k.outputs).filter(|o| o.len() > 1) {
        Some(outputs) => format!("{} · {}", n.name, outputs.get(usize::from(port)).map_or("?", |o| source_label(o))),
        None => n.name.clone(),
    }
}

impl App {
    /// The editing workspace keeps its own panels and canvas camera.
    fn studio_ui(&mut self, ui: &mut egui::Ui, t: &Theme) {
        let ctx = ui.ctx().clone();
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(full, 0, t.bg_base);
        // the picture as the canvas' backdrop, whole (letterboxed), under the grid and the nodes
        // (alone while the nodes are hidden)
        let backdrop = if (self.settings.preview_background || self.canvas.hidden)
            && self.settings.split == Split::Off
            && let Some(id) = self.live.as_ref().and_then(live::Live::picture)
        {
            let area = self.canvas.view.unwrap_or(full);
            let c = self.session.project.canvas;
            let aspect = c.width.max(1) as f32 / c.height.max(1) as f32;
            let size = if area.width() / area.height().max(1.0) > aspect { egui::vec2(area.height() * aspect, area.height()) } else { egui::vec2(area.width(), area.width() / aspect) };
            let picture = egui::Rect::from_center_size(area.center(), size);
            egui::Image::new((id, size)).tint(self.theme.picture_tint()).paint_at(ui, picture);
            Some((id, picture))
        } else {
            None
        };
        // split: the nodes keep the canvas but the picture's side (as the center was last frame)
        let nodes = match (self.split_panes(), self.settings.split) {
            (Some((_, picture)), Split::Right) => egui::Rect::from_min_max(full.min, egui::pos2(picture.left(), full.bottom())),
            (Some((_, picture)), Split::Bottom) => egui::Rect::from_min_max(full.min, egui::pos2(full.right(), picture.top())),
            _ => full,
        };
        if self.session.active().is_some() {
            self.node_canvas(&mut ui.new_child(egui::UiBuilder::new().max_rect(nodes)), backdrop);
        }
        self.dock_ui(ui, t);
        // the inspector in a window of its own: drag it by its bar, size it by its edges
        if self.settings.inspector_floating && self.settings.panels.inspector {
            let frame = kit::window_frame(&ctx, t).fill(t.bg_panel);
            // first under the preview card, at the right
            let at = self.center_rect.map_or(egui::pos2(900.0, 80.0), |r| r.right_top() + egui::vec2(-300.0 - t.pad, 240.0));
            egui::Window::new("inspector")
                .id(Id::unique(("inspector", &self.file)))
                .title_bar(false)
                .frame(frame)
                .default_pos(at)
                .default_size([300.0, 520.0])
                .min_size([240.0, 200.0])
                .resizable(true)
                .constrain(true)
                .show(&ctx, |ui| self.inspector(ui));
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.info = std::mem::take(&mut self.info_next);
        self.handle_keys(&ctx);
        if let Some(names) = self.canvas.copied.take() {
            ctx.copy_text(names);
        }
        // the toast's Find on a project opened with files missing
        if self.toast.as_mut().is_some_and(|t| t.acted.take_if(|a| *a == "missing").is_some()) {
            self.find_missing_dialog();
        }
        self.midi_frame(ctx.input(|i| i.time));
        self.follow_music();
        // pictures dropped on the AI panel go with its next message; ISF shaders dropped on the
        // window come in as Shader nodes
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        let dropped = self.chat_take_drop(&ctx, dropped);
        for path in dropped.iter().filter(|p| p.extension().is_some_and(|e| ["fs", "frag", "glsl"].iter().any(|x| e.eq_ignore_ascii_case(x)))) {
            self.import_isf(path);
        }
        // another show, or a scene someone shared: its scenes, after these
        for path in dropped.iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(files::EXTENSION))) {
            self.import_scenes(path, false);
        }
        // pictures, GIFs and folders of frames as Image nodes; several files at once, an array
        let media: Vec<PathBuf> = dropped.iter().filter(|p| p.is_dir() || p.extension().is_some_and(|e| velo_engine::media::EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))).cloned().collect();
        let (folders, files): (Vec<PathBuf>, Vec<PathBuf>) = media.into_iter().partition(|p| p.is_dir());
        if files.len() > 1 {
            self.import_media_set(&files);
        }
        for path in folders.iter().chain(files.iter().filter(|_| files.len() == 1)) {
            self.import_media(path);
        }
        // words: a Text List of each file's lines or rows
        for path in dropped.iter().filter(|p| p.extension().is_some_and(|e| velo_core::TEXT_FILES.iter().any(|x| e.eq_ignore_ascii_case(x)))) {
            self.import_text_list(path);
        }
        self.sync_live(&ctx);

        // The bars touch the window's edges with 1-px dividers. Between them, Figma UI3's
        // layout: the canvas fills the window and the panels float on it as rounded cards.
        let t = self.theme.clone();
        let fill = |c| Frame::new().fill(c);
        egui::Panel::top("top").frame(fill(t.bg_panel)).exact_size(t.bar_h).show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("status").frame(fill(t.bg_panel)).exact_size(24.0).show(ui, |ui| self.status_bar(ui));
        match self.workspace {
            Workspace::Studio => self.studio_ui(ui, &t),
            Workspace::Chat => self.dock_ui(ui, &t),
            Workspace::Live => {
                // Live's deck where Studio's is, as tall: the macros stay under the same hand
                egui::Panel::bottom("live deck").frame(fill(t.bg_panel)).exact_size(t.control_h + MACROS_H + t.text_xs + 4.0 + 2.0 * t.pad).show(ui, |ui| kit::docked(ui, |ui| self.live_deck(ui)));
                egui::CentralPanel::default().frame(fill(t.bg_panel)).show(ui, |ui| self.performance_ui(ui, &t));
            }
            Workspace::Timeline => self.timeline_ui(ui, &t),
        }
        self.output_setup(&ctx);
        self.lights_ui(&ctx);
        self.layers_ui(&ctx);
        self.start_ui(&ctx);
        if self.workspace == Workspace::Studio {
            self.node_menu(&ctx);
        }
        self.preferences(&ctx);
        self.code_editor(&ctx);
        self.mapping_editor(&ctx);
        self.shortcut_sheet(&ctx);
        self.check_dialog(&ctx);
        self.rename_dialog(&ctx);
        self.palette_ui(&ctx);
        self.file_modals(&ctx);
        self.ffmpeg_modal(&ctx);
        self.toast_ui(&ctx);
        self.splash_ui(&ctx);
        // learn mode says what it waits for, over whatever the mouse is on
        if let Some(target) = &self.learn.target {
            self.info_next = tr!("Waiting for {}: move a knob, hit a pad or press a key · Esc cancels", self.target_name(target));
        } else if self.learn.on {
            self.info_next = tr!("MIDI learn: click a control, then move a knob, hit a pad or press a key · L or Esc leaves").into();
        }
        if let Some(board) = &mut self.specimen
            && !board.show(&ctx, &t, self.cpu.stats(), self.cpu.layout())
        {
            self.specimen = None;
        }
    }
}

#[cfg(test)]
mod projection_tests {
    use super::Settings;

    #[test]
    fn an_outputs_projection_is_kept_with_the_preferences() {
        let mut pin = velo_engine::Projection {
            corners: [[0.1, 0.0], [0.9, 0.05], [1.0, 1.0], [0.0, 0.95]],
            masks: vec![vec![[0.0, 0.0], [0.2, 0.0], [0.0, 0.3]]],
            soft: 0.02,
            crop: [0.5, 0.0, 0.5, 1.0],
            turn: 3,
            blend: [0.0, 0.15, 0.0, 0.0],
            gamma: 2.4,
            ..Default::default()
        };
        pin.grid[4] = [0.5, 0.42];
        let mut settings = Settings::default();
        settings.projections.insert("EPSON PJ".into(), pin.clone());
        // a stage window on the projector and a plain window open as Velo quit
        settings.outputs = vec!["EPSON PJ".into(), String::new()];
        let back: Settings = ron::from_str(&ron::to_string(&settings).expect("saves")).expect("reads back");
        assert_eq!(back.projections.get("EPSON PJ"), Some(&pin));
        assert_eq!(back.outputs.iter().map(|k| crate::host::target(k)).collect::<Vec<_>>(), [crate::host::Target::Display("EPSON PJ".into()), crate::host::Target::Window]);
        // preferences from before projections: none, every output drawn straight, and none opens
        let old = ron::from_str::<Settings>("(lead_ms: 40.0)").expect("reads");
        assert!(old.projections.is_empty() && old.outputs.is_empty());
    }
}

#[cfg(test)]
mod heavy_tests {
    use super::heavy;

    #[test]
    fn a_scene_is_heavy_past_three_quarters_of_a_frame_at_the_outputs_rate() {
        // 60 Hz: 16.7 ms a frame, 12.5 of it the scene's
        assert!(!heavy(12.0, 60.0) && heavy(13.0, 60.0));
        // the same scene on a 120 Hz output: 6.25 ms
        assert!(heavy(7.0, 120.0) && !heavy(6.0, 120.0));
        assert!(!heavy(0.0, 0.0), "a rate of 0 divides nothing by zero");
    }
}

#[cfg(test)]
mod stamp_tests {
    #[test]
    fn a_files_time_is_its_date_and_clock() {
        assert_eq!(super::civil(0), "1970-01-01 00.00.00");
        assert_eq!(super::civil(946_684_799), "1999-12-31 23.59.59");
        assert_eq!(super::civil(1_709_210_096), "2024-02-29 12.34.56", "a leap day");
        assert_eq!(super::civil(1_796_420_467), "2026-12-04 21.41.07");
    }
}

#[cfg(test)]
mod pilot_tests {
    use super::{Arc, Hush, Layer, Measure, Measuring, Pilot, Scene, next_turn};
    use std::collections::BTreeMap;

    #[test]
    fn the_autopilot_takes_turns_among_the_scenes_left_in() {
        let scene = |id: &str, layer: Layer, manual: bool| Scene { id: id.into(), layer, manual, ..Default::default() };
        let scenes = [scene("a", Layer::Scene, false), scene("t", Layer::Top, false), scene("b", Layer::Scene, false), scene("m", Layer::Scene, true), scene("c", Layer::Scene, false)].map(Arc::new);
        let none = BTreeMap::new();
        let next = |scenes: &[Arc<Scene>], now, random| next_turn(scenes, now, random, &none, 60.0);
        assert_eq!(next(&scenes, Some("a"), None).as_deref(), Some("b"), "past the layer");
        assert_eq!(next(&scenes, Some("c"), None).as_deref(), Some("a"), "past the one left out, round to the first");
        assert_eq!(next(&scenes, Some("m"), None).as_deref(), Some("a"), "from a scene out of the turns: the first");
        for r in [0.0, 0.3, 0.6, 0.99] {
            let n = next(&scenes, Some("b"), Some(r)).unwrap();
            assert!(n != "b" && ["a", "c"].contains(&n.as_str()), "{r}: {n}");
        }
        assert_eq!(next(&scenes[..2], Some("a"), None), None, "one scene and a layer: nothing to turn to");
        let quiet = [scene("a", Layer::Scene, false), Scene { silence: true, ..scene("q", Layer::Scene, false) }, scene("b", Layer::Scene, false)].map(Arc::new);
        assert_eq!(next(&quiet, Some("a"), None).as_deref(), Some("b"), "the silence scene takes no turn");
    }

    #[test]
    fn measuring_walks_the_editor_through_every_scene_and_averages_a_settled_second() {
        let mut m = Measure::new(vec!["a".into(), "b".into(), "c".into()], Some("b".into()));
        assert_eq!(m.step(Some("b"), None, 0.0), Measuring::Edit("a".into()), "the first scene first");
        assert_eq!(m.step(Some("a"), None, 0.1), Measuring::Wait, "not timed yet");
        // timed from 1.0: the first quarter second is left out, then a second averaged
        assert_eq!(m.step(Some("a"), Some(("a", 99.0)), 1.0), Measuring::Wait);
        assert_eq!(m.step(Some("a"), Some(("a", 4.0)), 1.5), Measuring::Wait);
        assert_eq!(m.step(Some("a"), Some(("a", 6.0)), 2.25), Measuring::Measured("a".into(), 5.0));
        assert_eq!(m.step(Some("a"), Some(("a", 6.0)), 2.3), Measuring::Edit("b".into()));
        // b never builds: passed over after a while, unmeasured
        assert_eq!(m.step(Some("b"), None, 5.0), Measuring::Wait);
        assert_eq!(m.step(Some("b"), None, 2.3 + Measure::GIVE_UP + 0.1), Measuring::Wait);
        assert_eq!(m.step(Some("b"), None, 13.0), Measuring::Edit("c".into()));
        // the editor moved away by hand: put back
        assert_eq!(m.step(Some("a"), None, 13.1), Measuring::Edit("c".into()));
        assert_eq!(m.step(Some("c"), Some(("c", 2.0)), 14.0), Measuring::Wait);
        assert_eq!(m.step(Some("c"), Some(("c", 2.0)), 15.3), Measuring::Measured("c".into(), 2.0));
        assert_eq!(m.step(Some("c"), None, 15.4), Measuring::Done);
        assert_eq!((m.done, m.total, m.back.as_deref()), (vec!["a".to_string(), "c".to_string()], 3, Some("b")));
        // a gap in the timings (built again once its files loaded) starts them over
        let mut m = Measure::new(vec!["x".into()], None);
        m.step(None, None, 0.0);
        m.step(Some("x"), Some(("x", 1.0)), 1.0);
        m.step(Some("x"), Some(("x", 1.0)), 1.5);
        assert_eq!(m.step(Some("x"), None, 1.6), Measuring::Wait, "built again");
        m.step(Some("x"), Some(("x", 9.0)), 2.0);
        m.step(Some("x"), Some(("x", 9.0)), 2.3);
        assert_eq!(m.step(Some("x"), Some(("x", 9.0)), 3.3), Measuring::Measured("x".into(), 9.0), "only the graph timed after it");
    }

    #[test]
    fn the_autopilot_passes_over_scenes_heavy_here_unless_all_are() {
        let scenes = ["a", "b", "c", "d"].map(|id| Arc::new(Scene { id: id.into(), ..Default::default() }));
        // at 60 Hz a scene may take 12.5 ms; c was measured at 20, b at 5, d never
        let costs = BTreeMap::from([("b".to_string(), 5.0), ("c".to_string(), 20.0)]);
        assert_eq!(next_turn(&scenes, Some("b"), None, &costs, 60.0).as_deref(), Some("d"), "past the heavy one");
        assert_eq!(next_turn(&scenes, Some("b"), None, &costs, 30.0).as_deref(), Some("c"), "at 30 Hz it isn't heavy");
        for r in [0.0, 0.3, 0.6, 0.99] {
            let n = next_turn(&scenes, Some("a"), Some(r), &costs, 60.0).unwrap();
            assert!(["b", "d"].contains(&n.as_str()), "{r}: {n}");
        }
        // every other one heavy: as if none were
        let costs = BTreeMap::from([("b".to_string(), 20.0), ("c".to_string(), 20.0), ("d".to_string(), 20.0)]);
        assert_eq!(next_turn(&scenes, Some("a"), None, &costs, 60.0).as_deref(), Some("b"));
        assert_eq!(next_turn(&scenes, Some("a"), Some(0.99), &costs, 60.0).as_deref(), Some("d"));
        // only the one going out light: still a turn, to a heavy one
        assert_eq!(next_turn(&scenes[..2], Some("a"), None, &costs, 60.0).as_deref(), Some("b"));
    }

    #[test]
    fn the_silence_scene_goes_out_after_its_seconds_and_the_one_before_comes_back() {
        // frames of a quarter second, 8 s to wait; "a" is out, "q" the silence scene
        let frame = |p: &mut Pilot, silent: bool, on_it: bool| p.hush(silent, 0.25, 8.0, Some("q"), Some("a"), on_it);
        let mut p = Pilot::default();
        assert_eq!(frame(&mut p, false, false), Hush::Turns, "music");
        // a gap shorter than the wait (a break, a fill) counts from nothing again after it
        for _ in 0..20 {
            assert_eq!(frame(&mut p, true, false), Hush::Turns);
        }
        frame(&mut p, false, false);
        for _ in 0..31 {
            assert_eq!(frame(&mut p, true, false), Hush::Turns, "under 8 s");
        }
        assert_eq!(frame(&mut p, true, false), Hush::Go("q".into()), "8 s of silence");
        for _ in 0..100 {
            assert_eq!(frame(&mut p, true, true), Hush::Hold, "no turns while it's silent");
        }
        assert_eq!(frame(&mut p, false, true), Hush::Back(Some("a".into())), "the music back: where it was");
        assert_eq!(frame(&mut p, false, false), Hush::Turns);
        // another scene launched by hand meanwhile: the music back leaves it
        let mut p = Pilot::default();
        for _ in 0..32 {
            frame(&mut p, true, false);
        }
        assert_eq!(frame(&mut p, false, false), Hush::Turns);
        // no silence scene, or the autopilot off (the app passes none then): never
        let mut p = Pilot::default();
        assert!((0..1000).all(|_| p.hush(true, 0.25, 8.0, None, Some("a"), false) == Hush::Turns));
    }

    const BPM: f64 = 120.0;

    /// The bass of four-on-the-floor at 120 BPM, `gain` at its loudest: full on each kick,
    /// falling to a tenth before the next.
    fn kicks(seconds: f64, gain: f32) -> f32 {
        gain * (0.1 + 0.9 * (-5.0 * (seconds * BPM / 60.0).fract() as f32).exp())
    }

    /// When (in seconds) a pilot fresh at `from` drops, hearing `bass` (a function of the time
    /// in seconds) at 60 frames a second until `to`.
    fn drops(p: &mut Pilot, from: f64, to: f64, bass: impl Fn(f64) -> f32) -> Vec<f64> {
        let frames = (from * 60.0) as usize..(to * 60.0) as usize;
        frames.map(|i| i as f64 / 60.0).filter(|&s| p.dropped(bass(s), 1.0 / 60.0, s * BPM / 60.0)).collect()
    }

    #[test]
    fn steady_kicks_never_drop() {
        for gain in [1.0, 0.25] {
            let mut p = Pilot::default();
            // the first bars are the bass coming in from nothing (the 4 bars after beat 0 never drop)
            assert_eq!(drops(&mut p, 0.0, 8.0, |s| kicks(s, gain)), [0.0; 0]);
            assert_eq!(drops(&mut p, 8.0, 240.0, |s| kicks(s, gain)), [0.0; 0], "gain {gain}");
            assert!(p.fast - p.slow <= 0.0, "the fast bass stays under the slow one: {} {}", p.fast, p.slow);
        }
    }

    #[test]
    fn the_bass_back_after_a_breakdown_drops_once() {
        // 16 s without the kick (pads, a twelfth of its bass), whatever the input gain
        for gain in [1.0, 0.25] {
            let music = |s: f64| if (30.0..46.0).contains(&s) { gain * 0.08 } else { kicks(s, gain) };
            let mut p = Pilot::default();
            assert_eq!(drops(&mut p, 0.0, 46.0, music), [0.0; 0], "none before or in the breakdown (gain {gain})");
            let back = drops(&mut p, 46.0, 120.0, music);
            assert_eq!(back.len(), 1, "one drop when the bass returns (gain {gain}): {back:?}");
            assert!((46.0..48.0).contains(&back[0]), "within its first bar: {back:?}");
        }
        // a bar without the kick is a fill, not a breakdown
        let fill = |s: f64| if (30.0..32.0).contains(&s) { 0.08 } else { kicks(s, 1.0) };
        assert_eq!(drops(&mut Pilot::default(), 0.0, 60.0, fill), [0.0; 0]);
    }

    #[test]
    fn quiet_input_never_drops() {
        // hiss with the same shape: kicks, a breakdown, kicks again, all under the quiet floor
        let hiss = |s: f64| if (30.0..46.0).contains(&s) { 0.0 } else { kicks(s, 0.04) };
        assert_eq!(drops(&mut Pilot::default(), 0.0, 120.0, hiss), [0.0; 0]);
        assert_eq!(drops(&mut Pilot::default(), 0.0, 120.0, |_| 0.0), [0.0; 0], "silence");
    }

    #[test]
    fn two_drops_are_4_bars_apart() {
        // the bass in from nothing at beat 20: a drop
        let mut p = Pilot::default();
        let first = drops(&mut p, 10.0, 12.0, |_| 1.0);
        assert_eq!(first, [10.0]);
        // from nothing again 2 bars later: it would be one, were the last not so near
        (p.fast, p.slow) = (0.0, 0.0);
        assert_eq!(drops(&mut p, 14.0, 16.0, |_| 1.0), [0.0; 0]);
        // and past 4 bars (8 s) it is, once it's well over how strong the bass has been
        (p.fast, p.slow) = (0.0, 0.0);
        let again = drops(&mut p, 18.5, 20.0, |_| 1.0);
        assert!(again.len() == 1 && again[0] < 19.0, "{again:?}");
    }

    /// The same through the analyzer the app listens with: the test loop for a minute, its
    /// low end filtered out from 24 s to 40 s as a DJ's filter does (the level stays, the
    /// bass goes).
    #[test]
    fn the_analyzers_bass_drops_once_after_a_filtered_breakdown() {
        use velo_audio::{Analyzer, HOP, Tracker, synth};
        const RATE: f32 = 48_000.0;
        let mut samples = synth::techno(RATE, BPM as f32, 60.0, 7).samples;
        // two one-pole high-passes at 800 Hz: the kick and the bass line 30 dB down
        let k = 1.0 - (-std::f32::consts::TAU * 800.0 / RATE).exp();
        let mut low = [0.0f32; 2];
        for s in &mut samples[(24.0 * RATE) as usize..(40.0 * RATE) as usize] {
            for l in &mut low {
                *l += (*s - *l) * k;
                *s -= *l;
            }
        }
        let (mut analyzer, mut tracker, mut p) = (Analyzer::new(RATE), Tracker::new(), Pilot::default());
        let dt = HOP as f32 / RATE;
        let (mut hops, mut drops, mut levels) = (0usize, Vec::new(), [Vec::new(), Vec::new()]);
        analyzer.push(&samples, |hop| {
            tracker.hop(hop, dt);
            let (f, seconds) = (tracker.features(), hops as f64 * f64::from(dt));
            if p.dropped(f.bass, dt, seconds * BPM / 60.0) {
                drops.push(seconds);
            }
            // the level and the bass over the last 8 s of the breakdown
            if (32.0..40.0).contains(&seconds) {
                levels[0].push(f.level);
                levels[1].push(f.bass);
            }
            hops += 1;
        });
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
        assert!(mean(&levels[0]) > 3.0 * mean(&levels[1]), "the breakdown keeps its level, not its bass: {} {}", mean(&levels[0]), mean(&levels[1]));
        assert_eq!(drops.len(), 1, "{drops:?}");
        assert!((40.0..42.0).contains(&drops[0]), "when the bass returns: {drops:?}");
    }
}

#[cfg(test)]
fn test_node(id: &str, kind: &str, name: &str) -> velo_core::Node {
    velo_core::Node { id: id.into(), kind: kind.into(), name: name.into(), ..Default::default() }
}

#[cfg(test)]
impl App {
    /// An app with no window and nothing on disk, motion off: for the headless UI tests.
    pub fn for_tests() -> Self {
        let settings = Settings { reduce_motion: true, ..Default::default() };
        let theme = settings.effective_theme();
        Self::base(settings, theme, midi::Midi::default, None)
    }
}

impl App {
    /// The projections as adjusted on the output, and the outputs open, kept with the preferences.
    fn keep_outputs(&mut self) {
        // the projections as adjusted on the output, kept with the preferences once a drag ends
        if let Some(live) = &self.live {
            let mut shared = live.shared.borrow_mut();
            if shared.adjust.is_none_or(|a| !a.dragging) && shared.projections != self.settings.projections {
                self.settings.projections.clone_from(&shared.projections);
            }
            // and the outputs open, to open again at the next start: one closed by hand is
            // forgotten, one whose display went (unplugged, or not there at the start) is kept
            if shared.outputs != self.outputs_seen || !shared.closed.is_empty() {
                self.outputs_seen.clone_from(&shared.outputs);
                let closed = std::mem::take(&mut shared.closed);
                self.settings.outputs.retain(|k| !closed.contains(k));
                for key in shared.outputs.iter().map(host::key) {
                    if !self.settings.outputs.iter().any(|k| k == key) {
                        self.settings.outputs.push(key.to_string());
                    }
                }
            }
        }
    }
}

impl eframe::App for App {
    /// Housekeeping that must also run while the window is minimized.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if std::mem::take(&mut self.restyle) {
            self.theme.apply(ctx);
        }
        let now = ctx.input(|i| i.time);
        // minimized or covered with the engine running: eframe would run only this, and MIDI,
        // the autopilot and the engine's sync live in the ui, so the show would stop. The ui
        // goes on, unpainted
        if self.live.is_some() && !ctx.input(|i| i.viewport().visible().unwrap_or(true)) {
            // at the engine's pace: each command brings a pass at once
            if self.hidden_pass.is_none_or(|at| at.elapsed() >= Duration::from_millis(16)) {
                self.hidden_pass = Some(std::time::Instant::now());
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            }
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        self.autosave(now);
        self.watch_shaders(now);
        self.poll_agent(ctx, now);
        self.poll_osc(ctx, now);
        self.poll_remote(ctx, now);
        self.poll_shelf();
        self.poll_lights();
        self.chat_poll();
        self.poll_generations(ctx);
        self.poll_updates(ctx);
        self.keep_outputs();
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        // never faster than a display shows: a window macOS isn't showing (covered, on another
        // Space) gets no vsync, and anything that asks for a repaint every frame (a card beating
        // with the music) would spin a core. 120 a second in front, 60 behind another app.
        let least = Duration::from_micros(if ctx.input(|i| i.focused) { 8_000 } else { 16_000 });
        let waited = std::mem::take(&mut self.waited);
        if std::env::var_os("VELO_CAPTURE_TO").is_none()
            && let Some(wait) = least.checked_sub(self.painted.elapsed())
        {
            let before = Instant::now();
            std::thread::sleep(wait);
            self.waited = before.elapsed().as_secs_f32();
        }
        self.painted = Instant::now();
        let started = Instant::now();
        // the frame before this one, without what it waited
        if let Some(cpu) = frame.info().cpu_usage {
            self.cpu.push(now, (cpu - waited).max(0.0), self.cpu.last_layout);
        }
        if std::env::var_os("VELO_CAPTURE_TO").is_some() && now > 4.8 && !self.cpu.reported {
            self.cpu.reported = true;
            let ((avg, worst), (layout, layout_worst)) = (self.cpu.stats(), self.cpu.layout());
            eprintln!("velo: UI frame {:.2} ms average, {:.2} ms worst; our ui() {:.2} ms average, {:.2} ms worst; {} frames (last 2 s)", avg * 1000.0, worst * 1000.0, layout * 1000.0, layout_worst * 1000.0, self.cpu.samples.len());
            if let Some(live) = &self.live {
                let s = &live.engine.status;
                let output = format!("{:?}", self.live_outputs());
                eprintln!("velo: engine {:.1} fps, last frame {} µs on the render thread, {} frames, {} late; output {output}", live.fps, s.frame_us.load(Relaxed), s.frames.load(Relaxed), s.late.load(Relaxed));
                if let Some(scene) = self.session.active() {
                    let costs: Vec<String> = scene.nodes.iter().filter_map(|n| live.cost(&n.id).map(|c| format!("{} {c:.2}", n.kind))).collect();
                    eprintln!("velo: GPU ms per node of {}: {}", scene.name, costs.join(", "));
                    let rates: Vec<_> = scene
                        .nodes
                        .iter()
                        .filter_map(|n| {
                            let rate = live.node_rate(&n.id, node_kind(&n.kind)?.category == Category::Signal)?;
                            let tag = if rate.cached {
                                " cached"
                            } else if rate.limited {
                                " limited"
                            } else {
                                ""
                            };
                            Some(format!("{} {:.1}{tag}", n.kind, rate.fps))
                        })
                        .collect();
                    eprintln!("velo: node fps: {}", rates.join(", "));
                }
            }
        }
        // VELO_DEMO_PERF: the engine's rate on stderr every 2 s, in a normal run (measuring)
        if std::env::var_os("VELO_DEMO_PERF").is_some()
            && let Some(live) = &self.live
        {
            static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            if LAST.swap(now as u64 / 2, Relaxed) != now as u64 / 2 {
                let s = &live.engine.status;
                let (avg, worst) = self.cpu.stats();
                eprintln!(
                    "velo: t {now:.0} s, engine {:.1} fps, frame {} µs, {} late, {} stalls; UI {:.2} ms average, {:.2} ms worst, {} frames",
                    live.fps,
                    s.frame_us.load(Relaxed),
                    s.late.load(Relaxed),
                    s.stalls.load(Relaxed),
                    avg * 1000.0,
                    worst * 1000.0,
                    self.cpu.samples.len()
                );
            }
        }
        // VELO_DEMO_TOAST=done|error|action: a toast fully out when the 5-s capture is taken
        if now > 4.0
            && let Ok(tone) = std::env::var("VELO_DEMO_TOAST")
        {
            static SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SHOWN.swap(true, Relaxed) {
                match tone.as_str() {
                    "error" => self.say(Tone::Error, tr!("A node couldn't be built: {}", "line 12: no identifier `tim` (did you mean `time`?)")),
                    "action" => self.say(Tone::Action, tr!("Move a knob or hit a pad on your controller, or press a key (Esc cancels)")),
                    _ => self.say(Tone::Done, tr!("Saved {}", "Friday set.velo")),
                }
            }
        }
        files::capture_to_file(&ctx);
        self.draw(ui);
        // (a film's output window shows what goes out: the live scene, by its card's picture
        // while another one is being edited)
        let on_air = self.live.as_ref().and_then(|l| l.live_scene().map(String::from));
        let picture = match (&self.live, &on_air) {
            (Some(live), Some(scene)) if self.session.active_scene.as_ref() != Some(scene) => live.shot(scene),
            (Some(live), _) => live.picture(),
            _ => None,
        };
        let output = self.live.as_ref().is_some_and(|l| !l.shared.borrow().outputs.is_empty());
        if let Some(reel) = &mut self.reel {
            reel.frame(&ctx, picture, output);
        }
        // live: at the preview's rate (it comes at most every 16 ms) while it shows, always while the
        // autopilot (or Beat 1 on drops) hears every frame for drops, a performance is written down
        // or Link leads the beat; else a
        // few frames a second (the cards' pictures, the beat dot), fewer behind another app. At rest
        // a frame a second, for the autosave check. MIDI, OSC and the agent wake it at once.
        let focused = ctx.input(|i| i.focused);
        match &self.live {
            Some(live) if self.settings.autopilot.on || self.sequence.take.is_some() || (self.settings.beat_one_on_drops && self.settings.auto_bpm) || live.link_peers().is_some() => ctx.request_repaint_after(Duration::from_millis(16)),
            Some(live) if live.picture().is_some() && self.preview_wanted() => kit::animate(&ctx),
            Some(_) => ctx.request_repaint_after(Duration::from_millis(if focused { 100 } else { 250 })),
            None => ctx.request_repaint_after(Duration::from_secs(1)),
        }
        self.cpu.last_layout = started.elapsed().as_secs_f32();
    }

    /// Screenshot runs take no input: macOS still focuses the off-screen capture window, and
    /// keys, scrolls and pinches meant for other apps would edit or move what's captured.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        // VELO_REEL: the film's script is the mouse and the keys
        if let Some(reel) = &mut self.reel {
            return reel.input(raw_input);
        }
        if std::env::var_os("VELO_CAPTURE_TO").is_some() {
            raw_input.events.clear();
            let at = |var: &str| std::env::var(var).ok().and_then(|v| v.split_once(',').and_then(|(x, y)| Some(egui::pos2(x.parse().ok()?, y.parse().ok()?))));
            // VELO_DEMO_POINTER=x,y: the pointer held there, to capture hover states
            if let Some(egui::Pos2 { x, y }) = at("VELO_DEMO_POINTER") {
                // VELO_DEMO_DRAG=x,y: the button pressed there 3 s in and held, so the pointer drags
                // from there (a wire mid-drag); VELO_DEMO_DROP=seconds: let go then
                static PRESSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                static DROPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                let time = raw_input.time.unwrap_or(0.0);
                match at("VELO_DEMO_DRAG") {
                    Some(from) if time > 3.0 && !PRESSED.swap(true, Relaxed) => {
                        raw_input.events.push(Event::PointerMoved(from));
                        raw_input.events.push(Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
                    }
                    _ => raw_input.events.push(Event::PointerMoved(egui::pos2(x, y))),
                }
                if PRESSED.load(Relaxed) && std::env::var("VELO_DEMO_DROP").ok().and_then(|s| s.parse::<f64>().ok()).is_some_and(|s| time > s) && !DROPPED.swap(true, Relaxed) {
                    raw_input.events.push(Event::PointerButton { pos: egui::pos2(x, y), button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
                }
                // VELO_DEMO_CLICK: and one click there 3 s in (an open menu)
                static CLICKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                // (VELO_DEMO_CLICK=right: the right button)
                if let Some(which) = std::env::var_os("VELO_DEMO_CLICK")
                    && raw_input.time.unwrap_or(0.0) > 3.0
                    && !CLICKED.swap(true, Relaxed)
                {
                    let button = if which == "right" { egui::PointerButton::Secondary } else { egui::PointerButton::Primary };
                    for pressed in [true, false] {
                        raw_input.events.push(Event::PointerButton { pos: egui::pos2(x, y), button, pressed, modifiers: Default::default() });
                    }
                }
            }
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        // a screenshot run dresses the preferences up (VELO_DEMO_PIN's leaning projection, the
        // compact scenes): kept, they would be the user's own at the next start
        if std::env::vars_os().any(|(name, _)| name.to_string_lossy().starts_with("VELO_DEMO_")) {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| eprintln!("velo: a VELO_DEMO_ run, the preferences aren't saved"));
            return;
        }
        self.remember_layout();
        eframe::set_value(storage, "settings", &self.settings);
    }

    fn on_exit(&mut self) {
        if let Some(reel) = &mut self.reel {
            reel.finish();
        }
        // a movie being recorded is finished before Velo goes (half-written, it wouldn't play)
        if self.recording.take().is_some()
            && let Some(live) = &mut self.live
        {
            live.record(None);
            let asked = std::time::Instant::now();
            while live.engine.status.recorded.lock().is_ok_and(|r| r.is_none()) && asked.elapsed() < std::time::Duration::from_secs(60) {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        // a replay's segments go with it, once its ffmpeg (and a save under way) let go of them
        if let Some(replay) = self.replay.take() {
            let dir = replay.dir.clone();
            if let Some(live) = &mut self.live {
                live.record(None);
            }
            drop(replay);
            let asked = std::time::Instant::now();
            while dir.exists() && asked.elapsed() < std::time::Duration::from_secs(10) {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        self.exit_cleanup();
        self.finish_update();
    }
}

/// What the UI costs per frame over the last two seconds: eframe's whole frame (our ui(),
/// tessellation, painting; its docs say without the vsync wait) and our ui() alone.
#[derive(Default)]
struct Cpu {
    /// (when, frame, ui()) in seconds.
    samples: std::collections::VecDeque<(f64, f32, f32)>,
    last_layout: f32,
    /// `VELO_CAPTURE_TO` runs print it once.
    reported: bool,
}

impl Cpu {
    fn push(&mut self, now: f64, frame: f32, layout: f32) {
        self.samples.push_back((now, frame, layout));
        while self.samples.front().is_some_and(|s| now - s.0 > 2.0) {
            self.samples.pop_front();
        }
    }

    fn summary(&self, pick: impl Fn(&(f64, f32, f32)) -> f32) -> (f32, f32) {
        let n = self.samples.len().max(1) as f32;
        (self.samples.iter().map(&pick).sum::<f32>() / n, self.samples.iter().map(&pick).fold(0.0, f32::max))
    }

    /// Average and worst whole frame, in seconds.
    fn stats(&self) -> (f32, f32) {
        self.summary(|s| s.1)
    }

    /// Average and worst of our ui() alone.
    fn layout(&self) -> (f32, f32) {
        self.summary(|s| s.2)
    }
}
