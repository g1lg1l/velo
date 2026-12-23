//! The render thread (ARCHITECTURE.md §4, spike S1): its own GPU device, a frame loop paced by
//! the output's vsync (or the canvas rate without one), graphs installed whole at a frame boundary, the
//! preview read back for the UI, which has its own device (S1: sharing one with eframe crashes on
//! resize). The loop never allocates pixels, compiles or waits for another thread. Each frame it
//! also runs the beat clock and the mappings (docs/graph.md §5): the UI sends base values and
//! routes, the modulated values are computed here.
//!
//! It keeps a few scene graphs, by the keys the UI gave them (docs/scenes.md §3): the live one
//! goes out (the program); a launch waits for its quantize boundary, then cuts or crossfades;
//! the graph being edited renders too when it isn't live, for the preview only. The rest wait,
//! built, so launching them is instant.

use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use velo_core::{Layer, LayerBlend, MACROS, Quantize, Transition};

use crate::gpu::{Program, Runner};
use crate::launch::Show;
use crate::modulate::{Clock, MacroRoute, Macros, Modulator, Route};

/// The preview the UI gets: small, and at most this often.
pub const PREVIEW: [u32; 2] = [640, 360];
const PREVIEW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const PREVIEW_EVERY: Duration = Duration::from_millis(16);
/// Each node's picture for the canvas' cards: this small, in a grid of this many, this often.
pub const THUMB: [u32; 2] = [128, 72];

/// How large a scene's card's picture is taken ([`Command::Peek`]): [`THUMB`]. Larger while a
/// film of the app is made (`VELO_REEL`): its output window shows the live scene by this picture
/// while another scene is edited, and a card's size would be a blur there.
pub fn shot_size() -> [u32; 2] {
    if std::env::var_os("VELO_REEL").is_some() { [640, 360] } else { THUMB }
}
pub const THUMBS: [u32; 2] = [12, 8];
/// What goes out, small, for the lights that take its colours: this often, about as fast as a
/// DMX wire is refreshed.
pub const GLANCE: [u32; 2] = [128, 72];
const GLANCE_EVERY: Duration = Duration::from_millis(22);
const THUMBS_EVERY: Duration = Duration::from_millis(100);
/// How many frames a graph renders before its card's picture is taken: its feedback and its
/// files' first frames in.
const PEEK: u32 = 30;

/// Audio features as atomics: the analysis thread stores, the render thread loads, nobody waits.
/// In the order of `velo_audio::Features::globals`.
#[derive(Default)]
pub struct SharedFeatures([AtomicU32; 12]);

impl SharedFeatures {
    pub fn store(&self, values: [f32; 12]) {
        for (slot, v) in self.0.iter().zip(values) {
            slot.store(v.to_bits(), Relaxed);
        }
    }

    /// The latest values (what the UI's meters show, too).
    pub fn load(&self) -> [f32; 12] {
        std::array::from_fn(|i| f32::from_bits(self.0[i].load(Relaxed)))
    }
}

/// Hops of history in the audio texture (~2.7 s at 48 kHz), raw samples in its scope row, and
/// bands in its spectrum row.
pub const WAVE_COLUMNS: usize = 512;
/// The audio texture's rows: the hops' levels, the scope, the spectrum.
pub const WAVE_ROWS: usize = 3;
/// The spectrum row's range, its bands spaced evenly in octaves.
const LOWEST_HZ: f32 = 30.0;
const HIGHEST_HZ: f32 = 16_000.0;
/// Under this the spectrum row reads the long FFT (~12 Hz a bin over 85 ms), over it the short
/// one (~94 Hz a bin over 11 ms): up there a short bin spans under a third of an octave, and a
/// hat's or a snare's band answers as fast as before.
const LONG_UNDER_HZ: f32 = 500.0;

/// The live audio for shaders that read `wave`: the last hops' levels, the last samples and the
/// spectrum. One audio writer, any number of readers. A load may overlap the next hop, but
/// never waits.
pub struct SharedWave {
    columns: [[AtomicU32; 4]; WAVE_COLUMNS],
    // twice the scope's width: room to start it where the wave rises through zero
    samples: [AtomicU32; 2 * WAVE_COLUMNS],
    spectrum: [AtomicU32; WAVE_COLUMNS],
    written: AtomicUsize,
    sampled: AtomicUsize,
}

impl Default for SharedWave {
    fn default() -> Self {
        Self {
            columns: std::array::from_fn(|_| std::array::from_fn(|_| AtomicU32::new(0))),
            samples: std::array::from_fn(|_| AtomicU32::new(0)),
            spectrum: std::array::from_fn(|_| AtomicU32::new(0)),
            written: AtomicUsize::new(0),
            sampled: AtomicUsize::new(0),
        }
    }
}

impl SharedWave {
    pub fn push_column(&self, values: [f32; 4]) {
        let at = self.written.load(Relaxed);
        for (slot, value) in self.columns[at % WAVE_COLUMNS].iter().zip(values) {
            slot.store(value.to_bits(), Relaxed);
        }
        self.written.store(at.wrapping_add(1), Release);
    }

    pub fn push_samples(&self, samples: &[f32]) {
        let (at, ring) = (self.sampled.load(Relaxed), self.samples.len());
        // Only the last window survives a large capture chunk.
        for (i, value) in samples.iter().enumerate().skip(samples.len().saturating_sub(ring)) {
            self.samples[at.wrapping_add(i) % ring].store(value.to_bits(), Relaxed);
        }
        self.sampled.store(at.wrapping_add(samples.len()), Release);
    }

    /// The latest spectrum (`power` per bin of an FFT `2 × (bins − 1)` points long, at `rate`) as
    /// bands from 30 Hz to 16 kHz evenly in octaves, 0..1: each band's loudest bin (two bins'
    /// blend where a band is narrower than a bin) in dB, tilted up 4.5 dB an octave as music falls
    /// off, rising at once and falling slowly, so bars dance rather than flicker. Under
    /// 500 Hz (`LONG_UNDER_HZ`) the bands read `long`, a longer FFT's (finer bins, a slower window),
    /// scaled so a steady tone reads the same in both.
    /// `hops`: how many analysis hops the audio came in since the last (the smoothing is by
    /// time, not by how often the audio thread gets its samples).
    pub fn push_spectrum(&self, power: &[f32], long: &[f32], rate: f32, hops: f32) {
        // a band's power in one spectrum, from `lo` to `hi` Hz
        let read = |power: &[f32], lo: f32, hi: f32| {
            let last = power.len() - 1;
            let (lo, hi) = (lo * 2.0 * last as f32 / rate, hi * 2.0 * last as f32 / rate);
            if hi - lo < 1.0 {
                let k = (lo + hi) * 0.5;
                let i = (k.floor() as usize).min(last);
                power[i] + (power[(i + 1).min(last)] - power[i]) * k.fract()
            } else {
                power[(lo.ceil() as usize).min(last)..=(hi.floor() as usize).min(last)].iter().copied().fold(0.0, f32::max)
            }
        };
        // a tone's peak grows with the FFT's length (the power is per point), noise's doesn't
        let scale = (power.len() - 1) as f32 / (long.len() - 1) as f32;
        // each band's edges in Hz and its tilt: the same every time, worked out once
        static BANDS: std::sync::LazyLock<Vec<(f32, f32, f32)>> = std::sync::LazyLock::new(|| {
            let octaves = (HIGHEST_HZ / LOWEST_HZ).log2();
            let hz = |x: f32| LOWEST_HZ * 2f32.powf(octaves * x / WAVE_COLUMNS as f32);
            (0..WAVE_COLUMNS).map(|b| (hz(b as f32), hz(b as f32 + 1.0), 4.5 * (hz(b as f32 + 0.5) / 1000.0).log2())).collect()
        });
        // quick up, slow down: 0.6 and 0.12 of the way a hop
        let (up, down) = (1.0 - 0.4f32.powf(hops), 1.0 - 0.88f32.powf(hops));
        for (slot, &(lo, hi, tilt)) in self.spectrum.iter().zip(BANDS.iter()) {
            let p = if hi <= LONG_UNDER_HZ { scale * read(long, lo, hi) } else { read(power, lo, hi) };
            let v = ((10.0 * p.max(1e-12).log10() + tilt + 48.0) / 60.0).clamp(0.0, 1.0);
            let was = f32::from_bits(slot.load(Relaxed));
            let now = was + (v - was) * if v > was { up } else { down };
            slot.store(now.to_bits(), Relaxed);
        }
    }

    /// How loud the spectrum is from `low` to `high` Hz: the mean of its bands there (at least
    /// the one band `low` falls in), each 0..1 over 60 dB as the spectrum row has them.
    pub fn band(&self, low: f32, high: f32) -> f32 {
        let octaves = (HIGHEST_HZ / LOWEST_HZ).log2();
        let column = |hz: f32| (WAVE_COLUMNS as f32 * (hz.max(LOWEST_HZ) / LOWEST_HZ).log2() / octaves) as usize;
        let first = column(low.min(high)).min(WAVE_COLUMNS - 1);
        let last = column(low.max(high)).clamp(first + 1, WAVE_COLUMNS);
        self.spectrum[first..last].iter().map(|v| f32::from_bits(v.load(Relaxed))).sum::<f32>() / (last - first) as f32
    }

    /// Texture rows, oldest first: RGBA bands, then raw mono in R, then the spectrum in R, low
    /// to high. Unfilled history is zero. The scope row starts where the wave last rose through
    /// zero, so a steady tone stands still.
    pub fn load(&self, pixels: &mut [[f32; 4]; WAVE_COLUMNS * WAVE_ROWS]) {
        let column = self.written.load(Acquire) % WAVE_COLUMNS;
        let ring = self.samples.len();
        let sample = self.sampled.load(Acquire) % ring;
        let s = |i: usize| f32::from_bits(self.samples[(sample + i) % ring].load(Relaxed));
        let start = (1..=ring - WAVE_COLUMNS).rev().find(|&i| s(i - 1) <= 0.0 && s(i) > 0.0).unwrap_or(ring - WAVE_COLUMNS);
        for i in 0..WAVE_COLUMNS {
            pixels[i] = self.columns[(column + i) % WAVE_COLUMNS].each_ref().map(|v| f32::from_bits(v.load(Relaxed)));
            pixels[WAVE_COLUMNS + i] = [s(start + i), 0.0, 0.0, 0.0];
            pixels[2 * WAVE_COLUMNS + i] = [f32::from_bits(self.spectrum[i].load(Relaxed)), 0.0, 0.0, 0.0];
        }
    }
}

/// A graph ready to install: compiled (on any thread, with [`Engine::device`]) and allocated.
pub struct Graph {
    /// Each node's id in the scene, by index: what carries over to the graph that replaces it.
    pub ids: Vec<String>,
    pub programs: Vec<Program>,
    pub runner: Runner,
    /// The node whose picture goes out, if any.
    pub output: Option<usize>,
    /// Each node's values and mappings (by node index; a graph without them runs on its
    /// parameter buffers as set).
    pub mods: Vec<Modulator>,
    /// The scene's macros: their values, a morph, what they drive.
    pub macros: Macros,
    /// Its signal nodes, whose outputs follow the audio and clock sources.
    pub signals: Vec<crate::signal::Signal>,
    /// Its Probe nodes' picture sides.
    pub probes: Vec<crate::gpu::Probe>,
    /// Its Image nodes' files, each frame uploaded as it comes due.
    pub media: Vec<crate::media::Playing>,
    /// Its Media Lists, each streaming its files through its slots.
    pub lists: Vec<crate::media::Reel>,
    /// Its Text Lists, each told which of its lines shows.
    pub lines: Vec<crate::media::Lines>,
    /// Its nodes that read only some of their inputs (Switches, Blends), by node index.
    pub lazy: Vec<(usize, crate::gpu::Lazy)>,
    /// What plays under it, for a layer on top whose Live nodes show the program: the render
    /// thread fills it when it puts the layers together ([`Under`]), the nodes read it a frame later.
    pub under: Option<wgpu::TextureView>,
}

/// The key [`Command::Signals`] names the shared signal graph by (no scene graph has it).
pub const SHARED_KEY: u64 = u64::MAX;

/// A layer switched on: its graph's key, whether it goes over or under the program, how the two
/// go together, and its opacity.
pub type LayerOn = (u64, Layer, LayerBlend, f32);

/// UI → render thread. Fire and forget. Graphs go by the key the UI installs them with (one
/// per scene graph it keeps; 0 is none).
pub enum Command {
    /// A scene's graph, new or rebuilt: a rebuilt live graph goes out from the next frame.
    Install {
        key: u64,
        graph: Box<Graph>,
    },
    /// A graph no longer kept warm (the UI never evicts the live one, a launch's or the edited one).
    Evict(u64),
    /// A node's base values (one vec4 per parameter, in header order).
    Params {
        key: u64,
        node: usize,
        values: Vec<[f32; 4]>,
    },
    /// A node's mappings, all of them ([`crate::routes`]).
    Mappings {
        key: u64,
        node: usize,
        routes: Vec<Route>,
    },
    /// A macro's value (0..1), at once: a knob, a controller.
    Macro {
        key: u64,
        index: usize,
        value: f32,
    },
    /// All eight macros glide to new values over some beats of the clock (a variation's morph).
    Morph {
        key: u64,
        to: [f32; MACROS],
        beats: f32,
    },
    /// What the macros drive, all of it ([`crate::macro_routes`]).
    MacroTargets {
        key: u64,
        routes: Vec<MacroRoute>,
    },
    /// Puts a scene's graph on the output (docs/scenes.md §3): once it's installed, at the next
    /// `quantize` boundary of the beat clock, cut or crossfaded over `duration_beats`.
    Launch {
        scene: u64,
        transition: Transition,
        duration_beats: f32,
        quantize: Quantize,
    },
    /// The graph being edited: its node is the watched one, and the preview shows it alone
    /// (rendering it too) while it isn't the live one.
    Edit(u64),
    Cue(Option<Cue>),
    /// What goes out read back small, or no longer ([`Engine::glance`]).
    Glance(Option<Glance>),
    Mix {
        from: u64,
        to: u64,
        amount: f32,
        style: Transition,
    },
    /// A graph's picture for its scene's card: rendered for [`PEEK`] frames (alone, if it isn't
    /// rendering already), then what it shows goes to [`Engine::take_shot`]. One at a time.
    Peek(u64),
    /// The layer scenes switched on, in scene order: each rendered every frame and put over or
    /// under the program the way its blend says.
    Layers(Vec<LayerOn>),
    /// Tap tempo, a new tempo, a downbeat now: the beat clock (docs/control.md §4). Taps carry
    /// when they happened, so the time the command waits in the queue doesn't count.
    Tap(Instant),
    Tempo(f32),
    Resync(Instant),
    /// How far ahead of the music the pictures are drawn (seconds, 0 to [`MAX_LEAD`]): a
    /// projector shows them that much late, so they land on the beat. Taps, resyncs and a
    /// followed beat stay where they happened; only what the clock shows moves ahead.
    Lead(f32),
    /// The master speed: how fast the looks' `time` runs, 0 (still) to [`velo_core::MAX_SPEED`].
    /// The beat clock, the music and `delta` keep the real time.
    Speed(f32),
    /// The beat count moved by whole beats, the phase kept (a drop heard as a bar's first beat).
    Shift(f64),
    /// An outside clock's beat (MIDI clock): its tempo, and which beat since its Start it was
    /// (None: joined while running, only the beat's phase is known), at the time it came.
    Follow {
        bpm: f32,
        beat: Option<f64>,
        at: Instant,
    },
    /// The project's shared signal graph, new or rewired ([`crate::signal::plan_shared`]): its
    /// signals and their outputs' names. What each node kept carries over to the new plan.
    Shared {
        signals: Vec<crate::signal::Signal>,
        keys: Vec<String>,
    },
    /// A graph's LFOs changed (a shape, a length): their new settings, in the graph's order
    /// (key [`SHARED_KEY`]: the shared signal graph's).
    Signals {
        key: u64,
        kinds: Vec<crate::signal::Kind>,
    },
    /// An output to draw to, under an id of the UI's: there can be several, each on a display
    /// of its own.
    Attach {
        id: u64,
        surface: wgpu::Surface<'static>,
        config: wgpu::SurfaceConfiguration,
        period: Duration,
    },
    Resize {
        id: u64,
        size: [u32; 2],
    },
    /// The output let go of: its id comes back on [`Engine::detached`] once it is.
    Detach(u64),
    /// The output goes black (the graph and the preview keep running, so lifting it is seamless).
    Blackout(bool),
    /// The program held on the frame it shows now (outputs, shares and the preview), or let go.
    Freeze(bool),
    /// The outputs and shares show a test pattern instead (lining up a projector), or not.
    Pattern(bool),
    /// An output's crop, turn, corner pin and masks ([`crate::Projection`]), and while they're
    /// being adjusted the handles drawn over it and the preview, the picked one lit.
    Projection {
        id: u64,
        projection: crate::Projection,
        guides: Option<Option<usize>>,
    },
    /// An output window is covered or off-screen: don't wait for it to take frames.
    Occluded {
        id: u64,
        hidden: bool,
    },
    /// The program shared with other apps (Spout) or over the network (NDI) too, or no longer.
    Share(Option<crate::share::Share>),
    /// The program recorded to a movie, or the recording stopped (its file finished on a
    /// thread of its own: [`Status::recorded`] says when, and how it went).
    Record(Option<crate::record::Spec>),
    /// The program's next frame saved full size as a PNG at `path`, the part `framing` keeps
    /// ([`Status::saved`] says when, and how it went).
    Still {
        path: std::path::PathBuf,
        framing: crate::record::Framing,
    },
    Quit,
}

/// What the UI can read without asking.
#[derive(Default)]
pub struct Status {
    pub frames: AtomicU64,
    /// Zero until the UI supplies the project rate (default 60).
    pub canvas_fps: AtomicU32,
    pub adaptive: std::sync::atomic::AtomicBool,
    /// Edited graph key, actual draws per second by index, signal updates/s, throttled index.
    pub rates: Mutex<Arc<NodeRates>>,
    /// Output frames that came later than 1.5 refresh periods.
    pub late: AtomicU64,
    /// Times the output didn't hand out a frame in time (a covered or stuck display): the engine
    /// went on without it.
    pub stalls: AtomicU64,
    /// Last frame's CPU time on the render thread, in µs.
    pub frame_us: AtomicU64,
    /// The beat clock, as f32 bits: bpm, the beat's hit, the ramp through the bar.
    pub clock: [AtomicU32; 3],
    /// Beats since the clock's beat 0, as f64 bits (the UI draws LFOs on it).
    pub beats: AtomicU64,
    /// The node whose modulated values the UI shows: its index + 1 (0: none), as the UI asks…
    pub watch: AtomicUsize,
    /// …and as the engine last published them, with the values: x and y of the first 16
    /// parameters (what a slider can map), as f32 bits.
    pub watched: AtomicUsize,
    pub values: [AtomicU32; 32],
    /// The edited graph's signal outputs, by slot (signal::plan's order), as f32 bits.
    pub signals: Signals,
    /// The shared signal graph's outputs, every frame, by slot (signal::plan_shared's order).
    pub shared: Signals,
    /// What goes out, by graph key (0: none): the live graph, the one fading out under it,
    /// the launch waiting for its boundary and how far along the wait is (f32 bits).
    pub live: AtomicU64,
    pub fading: AtomicU64,
    pub armed: AtomicU64,
    pub countdown: AtomicU32,
    /// The GPU's last complaint no one caught (it's logged, never a panic), for the UI to say.
    pub gpu_error: Mutex<Option<String>>,
    /// The GPU device is gone (a driver reset, a shader past the system's time limit): nothing
    /// renders until the engine starts again.
    pub lost: std::sync::atomic::AtomicBool,
    /// What each node of the edited graph cost the GPU lately, in ms (f32 bits), by its index in
    /// the graph; the graph's key they're for (0: none yet, or no timestamps on this GPU).
    pub costs: Costs,
    pub costed: AtomicU64,
    /// The edited graph's nodes nothing shows now (a Switch's other inputs…), one bit each for
    /// the first 64: they keep their last picture.
    pub asleep: AtomicU64,
    /// Why sharing stopped (no NDI runtime, no DirectX 11), for the UI to say.
    pub share_error: Mutex<Option<String>>,
    /// A recording finished: its movie, or why it failed.
    pub recorded: Arc<Mutex<Option<Result<std::path::PathBuf, String>>>>,
    /// A still or a replay saved: its file, or why not.
    pub saved: Arc<Mutex<Option<Result<std::path::PathBuf, String>>>>,
}

#[derive(Default, Clone)]
pub struct NodeRates {
    pub key: u64,
    pub fps: Vec<f32>,
    /// A complete output was reused for this entire measurement window.
    pub cached: bool,
    /// Needed throughout the window but served by retained branch results.
    pub cached_nodes: Vec<bool>,
    pub signals: f32,
    pub limited: Option<usize>,
}

/// Node costs, published (arrays past 32 have no Default).
pub struct Costs(pub [AtomicU32; crate::gpu::MAX_TIMED]);

impl Default for Costs {
    fn default() -> Self {
        Self(std::array::from_fn(|_| AtomicU32::new(0)))
    }
}

/// A graph's signal outputs, published (arrays past 32 have no Default).
pub struct Signals(pub [AtomicU32; crate::signal::MAX_SIGNALS]);

impl Default for Signals {
    fn default() -> Self {
        Self(std::array::from_fn(|_| AtomicU32::new(0)))
    }
}

impl Status {
    /// The edited graph's signal output in `slot` (signal::plan's order).
    pub fn signal(&self, slot: usize) -> f32 {
        self.signals.0.get(slot).map_or(0.0, |v| f32::from_bits(v.load(Relaxed)))
    }

    /// The shared signal graph's output in `slot` (signal::plan_shared's order).
    pub fn shared(&self, slot: usize) -> f32 {
        self.shared.0.get(slot).map_or(0.0, |v| f32::from_bits(v.load(Relaxed)))
    }

    /// bpm, the beat's hit (0..1), the ramp through the bar (0..1).
    pub fn clock(&self) -> [f32; 3] {
        self.clock.each_ref().map(|v| f32::from_bits(v.load(Relaxed)))
    }

    /// Shows `node`'s modulated values from the next frame on; returns them if the engine has
    /// published them for it (x and y per parameter, only while the node is mapped).
    pub fn watch(&self, node: usize) -> Option<[f32; 32]> {
        self.watch.store(node + 1, Relaxed);
        (self.watched.load(Relaxed) == node + 1).then(|| self.values.each_ref().map(|v| f32::from_bits(v.load(Relaxed))))
    }

    /// The launch waiting for its boundary, by graph key, and how far along the wait is (0..1).
    pub fn armed(&self) -> Option<(u64, f32)> {
        let key = self.armed.load(Relaxed);
        (key != 0).then(|| (key, f32::from_bits(self.countdown.load(Relaxed))))
    }
}

/// The engine, from the UI's side.
pub struct Engine {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    commands: mpsc::Sender<Command>,
    /// Detached outputs' ids come back here, so their windows are dropped on the main thread.
    pub detached: mpsc::Receiver<u64>,
    pub status: Arc<Status>,
    pub features: Arc<SharedFeatures>,
    pub wave: Arc<SharedWave>,
    wave_texture: wgpu::TextureView,
    preview: Arc<Preview>,
    thumbs: Arc<Preview>,
    shots: Arc<Preview>,
}

impl Engine {
    /// Opens the GPU and starts the render thread. `display` is the event loop's display handle
    /// (needed on Wayland/GL; harmless elsewhere).
    pub fn start(display: Option<Box<dyn wgpu::wgt::WgpuHasDisplayHandle>>) -> Result<Engine, String> {
        let descriptor = match display {
            Some(d) => wgpu::InstanceDescriptor::new_with_display_handle_from_env(d),
            None => wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
        };
        let instance = wgpu::Instance::new(descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() })).map_err(|e| e.to_string())?;
        // BC textures where the GPU has them (every desktop one): HAP movies' frames
        let features = adapter.features() & wgpu::Features::TEXTURE_COMPRESSION_BC;
        // and timestamps where it has them: what each node costs
        let features = features | (adapter.features() & wgpu::Features::TIMESTAMP_QUERY);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_features: features, ..Default::default() })).map_err(|e| e.to_string())?;
        let (commands, rx) = mpsc::channel();
        let (detached_tx, detached) = mpsc::channel();
        let status = Arc::new(Status::default());
        // wgpu's default panics on any error nobody caught: here it's logged and told the UI
        let told = status.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            let text = crate::gpu_error(&e);
            eprintln!("velo: GPU error: {text}");
            if let Ok(mut last) = told.gpu_error.lock() {
                *last = Some(text);
            }
        }));
        let told = status.clone();
        device.set_device_lost_callback(move |reason, message| {
            eprintln!("velo: GPU device lost ({reason:?}): {message}");
            told.lost.store(true, Relaxed);
        });
        let features = Arc::new(SharedFeatures::default());
        let wave = Arc::new(SharedWave::default());
        let wave_texture = crate::gpu::wave_texture(&device);
        let preview = Arc::new(Preview::new(&device, PREVIEW, PREVIEW_FORMAT));
        let thumbs = Arc::new(Preview::new(&device, [THUMB[0] * THUMBS[0], THUMB[1] * THUMBS[1]], PREVIEW_FORMAT));
        let shots = Arc::new(Preview::new(&device, shot_size(), PREVIEW_FORMAT));
        let thread = Thread {
            device: device.clone(),
            queue: queue.clone(),
            commands: rx,
            detached: detached_tx,
            status: status.clone(),
            features: features.clone(),
            wave: wave.clone(),
            wave_texture: wave_texture.clone(),
            preview: preview.clone(),
            thumbs: thumbs.clone(),
            shots: shots.clone(),
        };
        std::thread::Builder::new().name("velo render".into()).spawn(move || thread.run()).map_err(|e| e.to_string())?;
        Ok(Engine { instance, adapter, device, queue, commands, detached, status, features, wave, wave_texture, preview, thumbs, shots })
    }

    /// The engine's device, for compiling programs and building graphs on a worker.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Shared by every graph's audio bindings.
    pub fn wave_texture(&self) -> &wgpu::TextureView {
        &self.wave_texture
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// Separate readback per cue: late frames from a previous choice cannot leak into this one.
    pub fn cue(&self, key: u64) -> Cue {
        let frames = Arc::new(Preview::new(&self.device, PREVIEW, PREVIEW_FORMAT));
        let cue = Cue { key, frames };
        self.send(Command::Cue(Some(cue.clone())));
        cue
    }

    /// What goes out from here on, small: to be taken on any thread, however busy the UI's is.
    /// [`Command::Glance`] with none ends it.
    pub fn glance(&self) -> Glance {
        let glance = Glance(Arc::new(Preview::new(&self.device, GLANCE, PREVIEW_FORMAT)));
        self.send(Command::Glance(Some(glance.clone())));
        glance
    }

    /// Hands the newest preview frame (RGBA8, sRGB, [`PREVIEW`] sized) to `show`, if one is ready.
    /// The copy happens here, on the caller's thread, never on the render thread.
    pub fn take_preview(&self, show: impl FnOnce(&[u8])) -> bool {
        self.preview.take(show)
    }

    /// Hands the newest pictures of the edited graph's nodes to `show`: RGBA8, sRGB, the populated rows of
    /// [`THUMBS`] cells of [`THUMB`] each, node n in cell n (left to right, then down).
    pub fn take_thumbs(&self, show: impl FnOnce(&[u8])) -> bool {
        self.thumbs.take(show)
    }

    /// Hands the picture a [`Command::Peek`] asked for to `show`, once it's there: RGBA8, sRGB,
    /// [`THUMB`] sized.
    pub fn take_shot(&self, show: impl FnOnce(&[u8])) -> bool {
        self.shots.take(show)
    }
}

#[derive(Clone)]
pub struct Cue {
    key: u64,
    frames: Arc<Preview>,
}

impl Cue {
    pub fn take(&self, show: impl FnOnce(&[u8])) -> bool {
        self.frames.take(show)
    }
}

/// What goes out, small ([`GLANCE`], RGBA8, sRGB): black in a blackout, still in a freeze.
#[derive(Clone)]
pub struct Glance(Arc<Preview>);

impl Glance {
    /// Hands the newest one to `show`, if one came since the last.
    pub fn take(&self, show: impl FnOnce(&[u8])) -> bool {
        self.0.take(show)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Quit);
    }
}

// ---------------------------------------------------------------------------------------------

const FREE: u8 = 0;
const PENDING: u8 = 1;
const MAPPED: u8 = 2;
// a timed frame submitted, and the GPU done with it
const STAMPED: u8 = 3;
const DONE: u8 = 4;

/// A small picture of the output for the UI: drawn small, copied to mappable buffers; the UI
/// copies a mapped one out and frees it.
struct Preview {
    size: [u32; 2],
    /// Bytes a row in its buffers: the width's, padded to what a copy takes (256).
    stride: u32,
    texture: wgpu::Texture,
    staging: [(wgpu::Buffer, Arc<AtomicU8>); 3],
    /// Which buffer the newest mapped picture is in.
    newest: Mutex<Option<usize>>,
    rows: [AtomicU32; 3],
}

impl Preview {
    fn new(device: &wgpu::Device, size: [u32; 2], format: wgpu::TextureFormat) -> Self {
        let texture = crate::gpu::texture2d(device, Some("preview"), size, format, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, 1);
        let stride = (size[0] * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let bytes = u64::from(stride * size[1]);
        let staging = std::array::from_fn(|_| {
            (device.create_buffer(&wgpu::BufferDescriptor { label: Some("preview readback"), size: bytes, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false }), Arc::new(AtomicU8::new(FREE)))
        });
        Self { size, stride, texture, staging, newest: Mutex::new(None), rows: Default::default() }
    }

    /// A free buffer to copy the next picture into, if one is.
    fn free(&self) -> Option<usize> {
        self.staging.iter().position(|(_, s)| s.load(Relaxed) == FREE)
    }

    /// Records the copy of the drawn picture into buffer `i`.
    fn copy(&self, encoder: &mut wgpu::CommandEncoder, i: usize) {
        self.copy_rows(encoder, i, self.size[1]);
    }

    fn copy_rows(&self, encoder: &mut wgpu::CommandEncoder, i: usize, height: u32) {
        let width = self.size[0];
        self.rows[i].store(height, Release);
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.stride), rows_per_image: None };
        encoder.copy_texture_to_buffer(self.texture.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &self.staging[i].0, layout }, wgpu::Extent3d { width, height, depth_or_array_layers: 1 });
    }

    /// After the submit: buffer `i` maps, then it's the newest (an older one untaken goes back).
    fn mapped(self: &Arc<Self>, i: usize) {
        let (buffer, state) = &self.staging[i];
        state.store(PENDING, Relaxed);
        let (state, preview) = (state.clone(), self.clone());
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            if result.is_ok() {
                state.store(MAPPED, Relaxed);
                match preview.newest.try_lock() {
                    Ok(mut newest) => {
                        if let Some(old) = newest.replace(i) {
                            let (buffer, state) = &preview.staging[old];
                            buffer.unmap();
                            state.store(FREE, Relaxed);
                        }
                    }
                    // the UI is taking one right now: this one goes back, never left mapped
                    Err(_) => {
                        preview.staging[i].0.unmap();
                        state.store(FREE, Relaxed);
                    }
                }
            } else {
                state.store(FREE, Relaxed);
            }
        });
    }

    fn take(&self, show: impl FnOnce(&[u8])) -> bool {
        // ponytail: a Mutex the render thread only try_locks; a lock-free slot if it ever shows in profiles
        let Some(i) = self.newest.lock().ok().and_then(|mut n| n.take()) else { return false };
        let (buffer, state) = &self.staging[i];
        if let Ok(view) = buffer.slice(..).get_mapped_range() {
            show(&view[..(self.rows[i].load(Acquire) * self.stride) as usize]);
        }
        buffer.unmap();
        state.store(FREE, Relaxed);
        true
    }
}

/// What a shared program is read back in: what Spout and NDI take.
const SHARE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// Where the program read back full size goes.
enum Taker {
    Share(crate::share::Share),
    Record(crate::record::Spec),
    /// One picture: its thread ends once it has it.
    Still(std::path::PathBuf, crate::record::Framing),
}

/// The program read back full size for a sender's thread.
struct Sharing {
    preview: Arc<Preview>,
    view: wgpu::TextureView,
    blit: Blit,
    /// A new picture size for the sender's thread, and its stop.
    swap: mpsc::Sender<Arc<Preview>>,
    /// A recording keeps the size it started at (the program drawn to it), a share follows the live graph's.
    fixed: bool,
    /// Set to end the sender's thread; the thread sets it itself once it's done (a still has its
    /// picture) or failed.
    stop: Arc<std::sync::atomic::AtomicBool>,
}

impl Sharing {
    fn start(device: &wgpu::Device, taker: Taker, size: [u32; 2], status: Arc<Status>) -> Self {
        let fixed = !matches!(taker, Taker::Share(_));
        let preview = Arc::new(Preview::new(device, size, SHARE_FORMAT));
        let view = preview.texture.create_view(&Default::default());
        let (swap, swaps) = mpsc::channel();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (first, quit) = (preview.clone(), stop.clone());
        let _ = std::thread::Builder::new().name("velo share".into()).spawn(move || send_shared(taker, first, &swaps, &quit, &status));
        Self { preview, view, blit: Blit::new(device, SHARE_FORMAT), swap, fixed, stop }
    }
}

impl Drop for Sharing {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// The sender's thread: each picture read back goes out as it comes; a failure is told and ends it.
fn send_shared(taker: Taker, mut preview: Arc<Preview>, swaps: &mpsc::Receiver<Arc<Preview>>, stop: &std::sync::atomic::AtomicBool, status: &Status) {
    let (recording, once) = (matches!(taker, Taker::Record(_)), matches!(taker, Taker::Still(..)));
    let fail = |e: String| {
        // the render thread lets go of the read-back no one takes any more
        stop.store(true, Relaxed);
        if recording {
            if let Ok(mut told) = status.recorded.lock() {
                *told = Some(Err(e));
            }
        } else if let Ok(mut last) = status.share_error.lock() {
            *last = Some(e);
        }
    };
    let opened = match taker {
        Taker::Share(kind) => crate::share::open(kind, "Velo"),
        Taker::Record(spec) => crate::record::Recorder::new(spec, status.recorded.clone()).map(|r| Box::new(r) as Box<dyn crate::share::Sender>),
        Taker::Still(path, framing) => Ok(Box::new(crate::record::Still::new(path, framing, status.saved.clone())) as Box<dyn crate::share::Sender>),
    };
    let mut sender = match opened {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    while !stop.load(Relaxed) {
        if let Some(p) = swaps.try_iter().last() {
            preview = p;
        }
        let (size, stride) = (preview.size, preview.stride);
        let mut failed = None;
        if !preview.take(|bytes| failed = sender.send(bytes, size, stride).err()) {
            std::thread::sleep(Duration::from_millis(2));
        } else if once {
            // the render thread lets go of it; the PNG is written as the sender goes, after that
            stop.store(true, Relaxed);
        }
        if let Some(e) = failed {
            return fail(e);
        }
    }
}

/// How often the edited graph's nodes are timed.
const TIMING_EVERY: Duration = Duration::from_millis(250);

/// The edited graph's nodes timed on the GPU: a timestamp before and after each one's pass,
/// resolved once the GPU is done with the frame that took them and read back like the preview,
/// published in ms. Resolved any sooner, in the same command buffer or the next, Metal doesn't
/// wait for the last passes' end stamps and reads what the frame before left there.
struct Timing {
    key: u64,
    nodes: usize,
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    state: Arc<AtomicU8>,
}

impl Timing {
    fn new(device: &wgpu::Device, key: u64, nodes: usize) -> Self {
        let nodes = nodes.clamp(1, crate::gpu::MAX_TIMED);
        let count = 2 * nodes as u32;
        let set = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("node costs"), ty: wgpu::QueryType::Timestamp, count });
        let bytes = u64::from(count) * 8;
        let buffer = |label, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: bytes, usage, mapped_at_creation: false });
        let resolve = buffer("node costs", wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
        let readback = buffer("node costs readback", wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        Self { key, nodes, set, resolve, readback, state: Arc::new(AtomicU8::new(FREE)) }
    }

    /// After the timed frame's submit: its stamps can be resolved once the GPU is done with it.
    fn stamped(&self, queue: &wgpu::Queue) {
        self.state.store(STAMPED, Relaxed);
        let state = self.state.clone();
        queue.on_submitted_work_done(move || state.store(DONE, Relaxed));
    }

    /// The stamps resolved and copied out, if the GPU is done with the frame that took them.
    fn copy(&self, encoder: &mut wgpu::CommandEncoder) -> bool {
        if self.state.load(Relaxed) != DONE {
            return false;
        }
        encoder.resolve_query_set(&self.set, 0..2 * self.nodes as u32, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, self.resolve.size());
        true
    }

    /// After the submit: the timestamps read back, each node's cost published (`period`: ns a tick).
    fn read(&self, status: Arc<Status>, period: f32) {
        self.state.store(PENDING, Relaxed);
        let (buffer, state, key, nodes) = (self.readback.clone(), self.state.clone(), self.key, self.nodes);
        self.readback.map_async(wgpu::MapMode::Read, .., move |result| {
            if result.is_ok() {
                if let Ok(view) = buffer.slice(..).get_mapped_range() {
                    let at = |k: usize| view.get(k * 8..k * 8 + 8).and_then(|b| <[u8; 8]>::try_from(b).ok()).map_or(0, u64::from_le_bytes);
                    let spans: Vec<(u64, u64)> = (0..nodes).map(|n| (at(2 * n), at(2 * n + 1))).collect();
                    for (slot, ticks) in status.costs.0.iter().zip(costs(&spans, (1e8 / period.max(1e-6)) as u64)) {
                        slot.store((ticks as f32 * period / 1e6).to_bits(), Relaxed);
                    }
                }
                buffer.unmap();
                status.costed.store(key, Relaxed);
            }
            state.store(FREE, Relaxed);
        });
    }
}

/// Each node's share of the time the GPU was busy with them, in ticks. `spans` are each node's
/// first tick and last. A GPU that runs passes side by side gives spans that overlap, Apple's
/// all the more as it stamps a pass's start when its vertices start, long before its pixels: so
/// each is given the time from its end back to the end before it (or its start, if later), the
/// spans laid end to end, adding up to the time the GPU was busy. One pass after the other,
/// that's each one's span. One that ended more than `stale` ticks before the latest wasn't drawn
/// this frame (asleep), and one never stamped is all 0: both cost nothing.
pub fn costs(spans: &[(u64, u64)], stale: u64) -> Vec<u64> {
    let latest = spans.iter().map(|s| s.1).max().unwrap_or(0);
    let mut fresh: Vec<usize> = (0..spans.len()).filter(|&n| spans[n].1 > spans[n].0 && spans[n].1.saturating_add(stale) >= latest).collect();
    fresh.sort_unstable_by_key(|&n| spans[n].1);
    let (mut costs, mut end) = (vec![0; spans.len()], 0);
    for n in fresh {
        costs[n] = spans[n].1 - spans[n].0.max(end);
        end = spans[n].1;
    }
    costs
}

struct Output {
    id: u64,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    blit: Blit,
    /// The corner pin and masks, made the first time they're used.
    warp: Option<Warp>,
    /// Its crop, turn, corner pin and masks, and the handles while they're adjusted.
    projection: crate::Projection,
    guides: Option<Option<usize>>,
    period: Duration,
    occluded: bool,
    /// After a frame it didn't hand out, the next time to ask: until then the engine runs on its
    /// own timer, so the preview never waits for a display that isn't taking frames.
    retry_at: Instant,
}

impl Output {
    /// Pinned, masked or adjusted: drawn into a frame of its own first, then through the warp.
    fn warped(&self) -> bool {
        !self.projection.is_identity() || self.guides.is_some()
    }
}

/// How long to leave an output alone after it didn't hand out a frame.
const RETRY: Duration = Duration::from_millis(250);
/// Frames on the GPU at once: the render thread waits for the one before last before it sends
/// another, so a scene heavier than the GPU slows down instead of piling frames (and their
/// buffers) up in memory.
const IN_FLIGHT: usize = 2;
/// The longest the render thread waits for one: past it, it counts a stall and goes on.
const GPU_WAIT: Duration = Duration::from_millis(250);

/// The edited scene while it isn't going out: it renders for its preview and its cards only.
/// Every frame while the frames keep to their budget; once one doesn't, the show comes first:
/// it gets a frame at a time, about a tenth of the time.
#[derive(Default)]
struct Aside {
    /// When its last frame went.
    at: Option<Instant>,
    /// The longest frame since, and how many: a frame's cost shows up to [`IN_FLIGHT`] frames later.
    peak: Duration,
    since: usize,
    slow: bool,
    /// What its skipped frames took, in seconds: its next frame steps by all of it.
    owed: f32,
}

impl Aside {
    fn due(&self, now: Instant) -> bool {
        !self.slow || (self.since > IN_FLIGHT && self.at.is_none_or(|at| now >= at + self.peak * 10))
    }

    fn rendered(&mut self, now: Instant) {
        (self.at, self.peak, self.since) = (Some(now), Duration::ZERO, 0);
    }

    /// After every frame, with what it took of the render thread.
    fn frame(&mut self, work: Duration, budget: Duration) {
        self.since += 1;
        self.peak = self.peak.max(work);
        if self.peak > budget {
            self.slow = true;
        } else if self.since > IN_FLIGHT {
            self.slow = false;
        }
    }
}

struct Thread {
    device: wgpu::Device,
    queue: wgpu::Queue,
    commands: mpsc::Receiver<Command>,
    detached: mpsc::Sender<u64>,
    status: Arc<Status>,
    features: Arc<SharedFeatures>,
    wave: Arc<SharedWave>,
    wave_texture: wgpu::TextureView,
    preview: Arc<Preview>,
    thumbs: Arc<Preview>,
    shots: Arc<Preview>,
}

impl Thread {
    fn run(self) {
        let preview_blit = Blit::new(&self.device, PREVIEW_FORMAT);
        let preview_view = self.preview.texture.create_view(&Default::default());
        let thumb_blit = Blit::new(&self.device, PREVIEW_FORMAT);
        let thumbs_view = self.thumbs.texture.create_view(&Default::default());
        let shot_view = self.shots.texture.create_view(&Default::default());
        // the graph rendering for its card's picture, and the frames it has left
        let mut peek: Option<(u64, u32)> = None;
        // what a crossfade shows for a graph with nothing to show
        let black = crate::gpu::texture(&self.device, [1, 1]);
        // Freeze: the program copied once, shown until it's let go
        let held_blit = Blit::new(&self.device, crate::gpu::FORMAT);
        // the layers: the program drawn on a stage, then each layer onto the other side of it
        let (stage_blit, mut compose) = (Blit::new(&self.device, crate::gpu::FORMAT), Compose::new(&self.device));
        let mut stage: Option<([u32; 2], [wgpu::TextureView; 2])> = None;
        // the layers switched on, and every layer showing with how far it is in (0..1): one
        // switched on fades in over LAYER_FADE, one switched off fades out and is then let go
        let mut layers: Vec<LayerOn> = Vec::new();
        let mut showing: Vec<(LayerOn, f32)> = Vec::new();
        let mut faded_at = Instant::now();
        let (mut freeze, mut held, mut pattern) = (false, None, false);
        // the preview shows an output's projection landing while it's adjusted
        let mut preview_warp: Option<Warp> = None;
        let start = Instant::now();
        let mut rates = RateWindow::new(start);
        // when the next tick is due, without an output's vsync to pace the frames
        let mut deadline = Instant::now();
        // the scene graphs it keeps (a dozen at most: the UI evicts), the live one and the launches
        let mut graphs: Vec<(u64, Box<Graph>)> = Vec::with_capacity(16);
        // the shared signal graph: run once a frame before any scene's, whatever renders
        let (mut shared, mut shared_keys): (Vec<crate::signal::Signal>, Vec<String>) = (Vec::new(), Vec::new());
        let (mut show, mut edit) = (Show::default(), 0u64);
        let mut outputs: Vec<Output> = Vec::new();
        let mut blackout = false;
        let mut clock = Clock::default();
        // how far ahead of the music the pictures are drawn, seconds (Command::Lead)
        let mut lead = 0.0f64;
        // the looks' time, run at the master speed (Command::Speed) a frame at a time
        let (mut speed, mut time) = (1.0f32, 0.0f64);
        let mut wave = [[0.0f32; 4]; WAVE_COLUMNS * WAVE_ROWS];
        let mut wave_bytes = [0u8; WAVE_COLUMNS * WAVE_ROWS * 16];
        let secs = |at: Instant| at.saturating_duration_since(start).as_secs_f64();
        let (mut last, mut last_preview, mut last_thumbs, mut frame) = (start, start, start, 0u64);
        let mut card_turn = 0u64;
        let mut in_flight = std::collections::VecDeque::with_capacity(IN_FLIGHT + 1);
        // the edited graph's nodes timed, where the GPU has timestamps
        let timed = self.device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let period = self.queue.get_timestamp_period();
        let (mut timing, mut last_timing): (Option<Timing>, Instant) = (None, start);
        let (mut sharing, mut recording, mut still): (Option<Sharing>, Option<Sharing>, Option<Sharing>) = (None, None, None);
        let mut aside = Aside::default();
        let mut cue: Option<(Cue, wgpu::TextureView)> = None;
        let mut cue_blit = None;
        let mut last_cue = Instant::now();
        let mut glance: Option<(Glance, wgpu::TextureView, Blit)> = None;
        let mut last_glance = start;
        loop {
            for command in self.commands.try_iter() {
                if matches!(&command, Command::Install { key, .. } if *key == edit) {
                    rates = RateWindow::new(Instant::now());
                    timing = None;
                    self.status.costed.store(0, Relaxed);
                }
                match command {
                    Command::Install { key, mut graph } => match graphs.iter_mut().find(|g| g.0 == key) {
                        Some(slot) => {
                            // a Media List's files in (or loading) carry over: a rebuild doesn't show them black
                            for new in &mut graph.lists {
                                for old in &mut slot.1.lists {
                                    new.adopt(old);
                                }
                            }
                            // and what each node had built up (trails, particles, the past), and
                            // where its movie was: an edit on the live scene doesn't start it over
                            let old = &slot.1;
                            let pairs: Vec<(usize, usize)> = graph.ids.iter().enumerate().filter_map(|(n, id)| Some((n, old.ids.iter().position(|o| o == id)?))).collect();
                            let mut encoder = self.device.create_command_encoder(&Default::default());
                            graph.runner.adopt(&mut encoder, &old.runner, pairs.iter().copied());
                            for new in &mut graph.media {
                                if let Some(was) = pairs.iter().find(|p| p.0 == new.node).and_then(|p| old.media.iter().find(|m| m.node == p.1)) {
                                    new.adopt(&mut encoder, was);
                                }
                            }
                            self.queue.submit([encoder.finish()]);
                            drop_later(std::mem::replace(&mut slot.1, graph))
                        }
                        None => graphs.push((key, graph)),
                    },
                    Command::Evict(key) => {
                        if let Some(i) = graphs.iter().position(|g| g.0 == key) {
                            drop_later(graphs.swap_remove(i).1);
                        }
                    }
                    Command::Params { key, node, values } => {
                        if let Some(g) = find(&mut graphs, key)
                            && node < g.runner.len()
                        {
                            match g.mods.get_mut(node) {
                                // a mapped node is written every frame below
                                Some(m) => {
                                    m.set_base(&values);
                                    if !m.active() {
                                        g.runner.write_params(&self.queue, node, m.base_bytes());
                                    }
                                }
                                None => g.runner.set_params(&self.queue, &g.programs, node, &values),
                            }
                        }
                    }
                    Command::Mappings { key, node, routes } => {
                        if let Some(g) = find(&mut graphs, key)
                            && let Some(m) = g.mods.get_mut(node)
                        {
                            m.set_routes(routes);
                            // nothing mapped any more: back to the base values
                            if !m.active() {
                                g.runner.write_params(&self.queue, node, m.base_bytes());
                            }
                        }
                    }
                    Command::Macro { key, index, value } => {
                        if let Some(g) = find(&mut graphs, key) {
                            g.macros.set(index, value);
                        }
                    }
                    Command::Morph { key, to, beats } => {
                        if let Some(g) = find(&mut graphs, key) {
                            g.macros.morph(clock.beats(secs(Instant::now()) + lead), to, beats);
                        }
                    }
                    Command::MacroTargets { key, routes } => {
                        if let Some(g) = find(&mut graphs, key) {
                            // the old list is dropped here: a few bytes, on an edit, not per frame
                            g.macros.routes = routes;
                            g.macros.drive(&mut g.mods);
                            // a node no longer driven: its base values again (the UI resends them next)
                            for (n, m) in g.mods.iter_mut().enumerate().filter(|(_, m)| !m.active()) {
                                g.runner.write_params(&self.queue, n, m.base_bytes());
                            }
                        }
                    }
                    Command::Launch { scene, transition, duration_beats, quantize } => show.launch(scene, transition, duration_beats, quantize),
                    Command::Edit(key) => {
                        edit = key;
                        rates = RateWindow::new(Instant::now());
                    }
                    Command::Glance(next) => {
                        glance = next.map(|g| {
                            let view = g.0.texture.create_view(&Default::default());
                            (g, view, Blit::new(&self.device, PREVIEW_FORMAT))
                        });
                    }
                    Command::Cue(next) => {
                        aside = Aside::default();
                        cue = next.map(|c| {
                            let view = c.frames.texture.create_view(&Default::default());
                            (c, view)
                        });
                    }
                    Command::Mix { from, to, amount, style } => {
                        if amount <= 0. || graphs.iter().any(|(key, g)| *key == to && g.output.is_some()) {
                            show.mix(from, to, amount, style);
                        }
                    }
                    Command::Peek(key) => peek = Some((key, PEEK)),
                    Command::Layers(on) => layers = on,
                    Command::Tap(at) => clock.tap(secs(at)),
                    Command::Tempo(bpm) => clock.set_bpm(start.elapsed().as_secs_f64(), bpm),
                    Command::Resync(at) => clock.resync(secs(at)),
                    Command::Lead(seconds) => lead = f64::from(seconds.clamp(0.0, MAX_LEAD)),
                    Command::Speed(s) => speed = s,
                    Command::Follow { bpm, beat, at } => clock.follow(secs(at), bpm, beat),
                    Command::Shift(beats) => clock.shift(beats),
                    Command::Shared { mut signals, keys } => {
                        crate::signal::carry(&mut signals, &keys, &mut shared, &shared_keys);
                        // the old plan is dropped here: a few bytes, on an edit, not per frame
                        (shared, shared_keys) = (signals, keys);
                    }
                    Command::Signals { key: SHARED_KEY, kinds } => crate::signal::retune(&mut shared, &kinds),
                    Command::Signals { key, kinds } => {
                        if let Some((_, g)) = graphs.iter_mut().find(|(k, _)| *k == key) {
                            crate::signal::retune(&mut g.signals, &kinds);
                        }
                    }
                    Command::Attach { id, surface, config, period } => {
                        surface.configure(&self.device, &config);
                        let o = Output { id, blit: Blit::new(&self.device, config.format), warp: None, projection: crate::Projection::default(), guides: None, surface, config, period, occluded: false, retry_at: Instant::now() };
                        outputs.retain(|o| o.id != id);
                        outputs.push(o);
                    }
                    Command::Resize { id, size: [w, h] } => {
                        if let Some(o) = outputs.iter_mut().find(|o| o.id == id)
                            && w > 0
                            && h > 0
                        {
                            // a window dragged wider than the GPU's largest texture stays as large as it takes
                            let max = self.device.limits().max_texture_dimension_2d;
                            (o.config.width, o.config.height) = (w.min(max), h.min(max));
                            o.surface.configure(&self.device, &o.config);
                        }
                    }
                    Command::Detach(id) => {
                        outputs.retain(|o| o.id != id);
                        let _ = self.detached.send(id);
                    }
                    Command::Blackout(on) => blackout = on,
                    Command::Freeze(on) => {
                        freeze = on;
                        held = None;
                    }
                    Command::Pattern(on) => pattern = on,
                    Command::Projection { id, projection, guides } => {
                        if let Some(o) = outputs.iter_mut().find(|o| o.id == id) {
                            (o.projection, o.guides) = (projection, guides);
                            o.blit.place = o.projection.place();
                            // back to straight: its frame lets go
                            if !o.warped() {
                                o.warp = None;
                            }
                        }
                    }
                    Command::Occluded { id, hidden } => {
                        if let Some(o) = outputs.iter_mut().find(|o| o.id == id) {
                            o.occluded = hidden;
                        }
                    }
                    Command::Share(kind) => {
                        let size = graphs.iter().find(|g| g.0 == show.live).map_or([1920, 1080], |(_, g)| g.runner.size());
                        sharing = kind.map(|k| Sharing::start(&self.device, Taker::Share(k), size, self.status.clone()));
                    }
                    Command::Record(spec) => recording = spec.map(|s| Sharing::start(&self.device, Taker::Record(s.clone()), s.size, self.status.clone())),
                    // one still at a time: a second press before the first has its picture is the same still
                    Command::Still { .. } if still.is_some() => {}
                    Command::Still { path, framing } => {
                        let size = graphs.iter().find(|g| g.0 == show.live).map_or([1920, 1080], |(_, g)| g.runner.size());
                        still = Some(Sharing::start(&self.device, Taker::Still(path, framing), size, self.status.clone()));
                    }
                    Command::Quit => return,
                }
            }
            // a sender's thread that ended (a still has its picture, a share or a recording failed)
            for s in [&mut sharing, &mut recording, &mut still] {
                if s.as_ref().is_some_and(|s| s.stop.load(Relaxed)) {
                    *s = None;
                }
            }
            // no output adjusted (it ended, or its output closed): the preview's warp lets go
            if outputs.iter().all(|o| o.guides.is_none()) {
                preview_warp = None;
            }
            let tick = canvas_tick(self.status.canvas_fps.load(Relaxed));
            // pace: the outputs' vsync when they take frames, else the project rate. A display that
            // doesn't (covered, off-screen, stuck) never stops the graph or the preview (ARCHITECTURE.md §5).
            // shortcut: every output is drawn each frame, so the slowest display sets the pace
            // (a 30 Hz one holds a 60 Hz one to 30); a present thread per output would free them
            let targets: Vec<Option<wgpu::SurfaceTexture>> = outputs
                .iter_mut()
                .map(|o| {
                    if o.occluded || Instant::now() < o.retry_at {
                        return None;
                    }
                    match o.surface.get_current_texture() {
                        wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => Some(t),
                        wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                            o.surface.configure(&self.device, &o.config);
                            None
                        }
                        _ => {
                            // ponytail: one acquire can still block (Metal waits up to 1 s for a
                            // drawable); a present thread per output would hide even that
                            o.retry_at = Instant::now() + RETRY;
                            self.status.stalls.fetch_add(1, Relaxed);
                            None
                        }
                    }
                })
                .collect();
            // the output that paces this frame: the first that handed one out
            let pacer = outputs.iter().zip(&targets).find(|(_, t)| t.is_some()).map(|(o, _)| o.period);
            if pacer.is_none() {
                // to the next tick on a fixed beat, not a tick after waking: a wake that comes
                // late is made up on the next frame instead of slowing every one (a deadline
                // missed by more than a tick starts the beat again from now)
                let now = Instant::now();
                deadline = if deadline + tick < now { now } else { deadline + tick };
                std::thread::sleep(deadline.saturating_duration_since(now));
            }
            let now = Instant::now();
            if let Some(period) = pacer
                && now - last > period * 3 / 2
            {
                self.status.late.fetch_add(1, Relaxed);
            }
            let delta = (now - last).as_secs_f32();
            last = now;
            // g.step: how far the looks' time moved, for a shader that ticks on it
            let was = time;
            time = advance(time, delta, speed);
            let step = (time - was) as f32;
            // what a frame may take: the output's period while it paces the frames, else the tick
            let budget = pacer.unwrap_or(tick);

            // launches: a waiting one lands on its boundary once its graph is built. Everything the
            // clock drives (launches, transitions, the beat, the bar, signals, media turns) is
            // drawn `lead` ahead, so a projector that shows it late shows it on the beat
            let t = secs(now) + lead;
            show.step(t, clock.beats(t), clock.bpm(), |key| graphs.iter().any(|g| g.0 == key));
            let fade = show.fade(t);
            let manual = show.manual();
            let fading = manual.map(|m| m.0).or_else(|| fade.map(|f| f.0)).unwrap_or(0);
            let armed = show.armed(clock.beats(t));
            for (slot, key) in [(&self.status.live, show.live), (&self.status.fading, fading), (&self.status.armed, armed.map_or(0, |a| a.0))] {
                slot.store(key, Relaxed);
            }
            self.status.countdown.store(armed.map_or(0.0, |a| a.1).to_bits(), Relaxed);

            // sources: the audio features, then the clock (velo_core::SOURCES' order)
            let [beat_phase, bar_phase, beat] = clock.at(t);
            let features = self.features.load();
            let mut sources = [0.0f32; crate::signal::SLOTS];
            sources[..7].copy_from_slice(&features[..7]);
            sources[7..velo_core::SOURCES.len()].copy_from_slice(&[beat, bar_phase, features[11]]);
            for (slot, v) in self.status.clock.iter().zip([clock.bpm(), beat, bar_phase]) {
                slot.store(v.to_bits(), Relaxed);
            }
            // the shared signals, once for every graph this frame: live, fading, layered, edited
            // all read the same values (a slot no node writes any more reads 0)
            crate::signal::hear(&mut shared, &self.wave);
            crate::signal::run(&mut shared, &mut sources, clock.beats(t), delta);
            for (slot, v) in self.status.shared.0.iter().zip(&sources[crate::signal::SHARED..]) {
                slot.store(v.to_bits(), Relaxed);
            }
            let mut encoder = self.device.create_command_encoder(&Default::default());
            // the edited scene that isn't going out rests while the show needs the frames
            let side = cue.as_ref().map_or(edit, |(c, _)| c.key);
            let apart = side != 0 && side != show.live && side != fading && !showing.iter().any(|l| l.0.0 == side);
            if !apart {
                aside = Aside::default();
            }
            let resting = apart && !aside.due(now);
            if resting {
                aside.owed += delta;
            } else if apart {
                aside.rendered(now);
            }
            // a graph going out is pictured as it is, at once
            if let Some((key, left)) = &mut peek
                && (*key == show.live || *key == fading)
            {
                *left = 1;
            }
            let peeked = peek.map_or(0, |p| p.0);
            let renders = |key: &u64| !(resting && *key == side) && ([show.live, fading, side].contains(key) || showing.iter().any(|l| l.0.0 == *key)) || (*key == peeked && peeked != 0);
            if graphs.iter().any(|(key, g)| renders(key) && g.programs.iter().any(|p| p.node.audio)) {
                self.wave.load(&mut wave);
                for (bytes, value) in wave_bytes.as_chunks_mut::<4>().0.iter_mut().zip(wave.iter().flatten()) {
                    *bytes = value.to_ne_bytes();
                }
                self.queue.write_texture(
                    self.wave_texture.texture().as_image_copy(),
                    &wave_bytes,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(WAVE_COLUMNS as u32 * 16), rows_per_image: None },
                    wgpu::Extent3d { width: WAVE_COLUMNS as u32, height: WAVE_ROWS as u32, depth_or_array_layers: 1 },
                );
            }
            // the edited graph timed now and then (a set for it as it is: rebuilt, a new one)
            if timed && let Some((_, g)) = graphs.iter().find(|g| g.0 == edit && edit != 0) {
                let nodes = g.runner.len().min(crate::gpu::MAX_TIMED);
                if nodes > 0 && timing.as_ref().is_none_or(|x| x.key != edit || x.nodes != nodes) {
                    timing = Some(Timing::new(&self.device, edit, nodes));
                }
            }
            let mut time_now = timed && !resting && now - last_timing >= TIMING_EVERY && timing.as_ref().is_some_and(|x| x.key == edit && x.state.load(Relaxed) == FREE);
            // what renders, each graph once: the program (two graphs in a crossfade) and the
            // edited graph; the warm ones wait
            let watch = self.status.watch.load(Relaxed);
            let beats = clock.beats(t);
            self.status.beats.store(beats.to_bits(), Relaxed);
            for (key, g) in graphs.iter_mut().filter(|(k, _)| renders(k)) {
                // after a rest, the time it rested too: its motion keeps its speed
                let delta = if apart && *key == side { delta + std::mem::take(&mut aside.owed) } else { delta };
                // this graph's LFOs after the shared sources; its Probes with what they last read
                for p in &g.probes {
                    g.signals[p.signal].feed(p.color());
                }
                crate::signal::hear(&mut g.signals, &self.wave);
                crate::signal::run(&mut g.signals, &mut sources, beats, delta);
                if *key == edit {
                    for (slot, v) in self.status.signals.0.iter().zip(&sources[velo_core::SOURCES.len()..]) {
                        slot.store(v.to_bits(), Relaxed);
                    }
                }
                // the macros first: a driven parameter's base, then the mappings on top
                g.macros.apply(beats, &mut g.mods);
                for (n, m) in g.mods.iter_mut().enumerate().filter(|(_, m)| m.active()) {
                    g.runner.write_params(&self.queue, n, m.step(&sources, delta));
                    if *key == edit && watch == n + 1 {
                        for (slot, v) in self.status.values.iter().zip(m.values().iter().flat_map(|v| [v[0], v[1]])) {
                            slot.store(v.to_bits(), Relaxed);
                        }
                        self.status.watched.store(watch, Relaxed);
                    }
                }
                let [w, h] = g.runner.size();
                let mut globals = [0.0f32; 21];
                globals[..7].copy_from_slice(&[time as f32, delta, frame as f32, w as f32 / h.max(1) as f32, clock.bpm(), beat_phase, bar_phase]);
                globals[7..19].copy_from_slice(&features);
                // the beats counted so far (a Media List steps on them)
                globals[19] = clock.beats(t) as f32;
                globals[20] = step;
                // a Media List's turn: its file in, the next loading
                for r in &mut g.lists {
                    let node = r.node;
                    r.step(&self.device, &self.queue, &mut g.runner, &g.programs, |p| g.mods.get(node).map_or(0.0, |m| m.value(p)), globals[19], globals[0], delta);
                }
                // a Text List's turn: its line
                for l in &g.lines {
                    l.step(&self.queue, &g.runner, |p| g.mods.get(l.node).map_or(0.0, |m| m.value(p)), globals[19], globals[0]);
                }
                let set = timing.as_ref().filter(|x| time_now && *key == edit && x.key == edit).map(|x| &x.set);
                // what nobody sees sleeps: a Switch's other inputs, a Blend's at no opacity, what
                // doesn't reach the output. The edited graph's sleepers wake every eighth thumbnail update for
                // their cards, unless it's going out: a heavy one waking must never drop a frame
                // of the show.
                let mut awake = g.output.map(|out| {
                    let reads = |n: usize, i: usize| {
                        g.lazy.iter().find(|l| l.0 == n).is_none_or(|(_, l)| l.reads(|p| g.mods.get(n).map_or(0.0, |m| m.value(p)), i))
                            // a Media List's slots that aren't showing or fading
                            && g.lists.iter().find(|r| r.node == n).is_none_or(|r| r.reads(i))
                    };
                    let mut awake = g.runner.needed(std::iter::once(out).chain(g.probes.iter().map(|p| p.node)), reads);
                    if *key == edit {
                        self.status.asleep.store(awake.iter().take(64).enumerate().filter(|(_, a)| !**a).fold(0, |bits, (n, _)| bits | 1 << n), Relaxed);
                        // Refresh dormant cards with their dependencies, since those
                        // inputs may now share storage with another branch.
                        if apart && now - last_thumbs >= THUMBS_EVERY {
                            let roots = (0..awake.len()).filter(|&n| !awake[n] && (card_turn + n as u64).is_multiple_of(8));
                            let extra = g.runner.needed(roots, reads);
                            for (a, refresh) in awake.iter_mut().zip(extra) {
                                *a |= refresh;
                            }
                        }
                    }
                    awake
                });
                if *key == edit && awake.is_none() {
                    self.status.asleep.store(0, Relaxed);
                }
                use crate::compile::FramePlan;
                let adaptive = *key == edit && self.status.adaptive.load(Relaxed) && *key == show.live && fading == 0 && timed;
                if *key == edit && (!adaptive || rates.limited.is_some_and(|n| !awake.as_ref().is_some_and(|a| a.get(n) == Some(&true)))) {
                    rates.pressure = 0;
                    rates.limited = None;
                }
                let mut hold = if *key == edit { rates.limited } else { None };
                let plan = g.runner.reuse.as_mut().map_or(FramePlan::Draw, |r| r.check(&g.mods, awake.as_ref().is_some_and(|mask| mask.iter().all(|&a| a)), hold));
                if *key == edit
                    && let Some(mask) = &awake
                {
                    rates.required.resize(mask.len(), true);
                    for (needed, &active) in rates.required.iter_mut().zip(mask) {
                        *needed &= active;
                    }
                }
                let branches = plan == FramePlan::Draw && hold.is_none();
                let prime_cards = g.runner.prune_branches(&g.mods, awake.as_deref_mut().filter(|_| branches));
                let mut repeat = plan == FramePlan::Ready && hold.is_none();
                if *key == edit {
                    if let (Some(n), Some(mask)) = (hold, &mut awake) {
                        // Timed frames still measure the full graph. When only the
                        // limited pass moves, its entire result can stay in place.
                        let skip = rates.skip && set.is_none() && (plan == FramePlan::Ready || (plan == FramePlan::Draw && g.runner.can_skip(n)));
                        if skip {
                            mask[n] = false;
                            repeat = plan == FramePlan::Ready;
                        }
                        rates.skip = !skip;
                    }
                    if repeat && let Some(mask) = &mut awake {
                        mask.fill(false);
                        if time_now {
                            // No passes wrote timestamps. A static frame costs no node time.
                            time_now = false;
                            last_timing = now;
                            for cost in &self.status.costs.0 {
                                cost.store(0, Relaxed);
                            }
                            self.status.costed.store(edit, Relaxed);
                        }
                    }
                    rates.count(g.runner.len(), awake.as_deref());
                    if now.duration_since(rates.since) >= Duration::from_millis(500) {
                        let elapsed = now.duration_since(rates.since);
                        if adaptive && awake.is_some() && self.status.costed.load(Relaxed) == edit {
                            let ms = |n: usize| f32::from_bits(self.status.costs.0[n].load(Relaxed));
                            let candidate = (0..g.runner.len().min(crate::gpu::MAX_TIMED))
                                .filter(|&n| {
                                    Some(n) != g.output
                                        && awake.as_ref().is_some_and(|mask| mask[n])
                                        && g.runner.repeatable(n)
                                        && !g.media.iter().any(|m| m.node == n)
                                        && !g.probes.iter().any(|p| p.node == n)
                                        && !g.lists.iter().any(|l| l.node == n)
                                })
                                .max_by(|&a, &b| ms(a).total_cmp(&ms(b)));
                            let total: f32 = (0..g.runner.len().min(crate::gpu::MAX_TIMED)).map(ms).sum();
                            rates.adjust(elapsed, budget, total, candidate.map(|n| (n, ms(n))));
                            // Save the pass the frame before its first skip, and restore it
                            // on the final skipped frame even if the limit just ended.
                            hold = hold.or(rates.limited);
                        }
                        rates.publish(&self.status, edit, now);
                    }
                }
                // the files' frames due, at each node's speed (or in bars) and direction, in the part
                // it loops, cued and scrubbed, held or stopped at the end (mappable like any parameter)
                for p in &mut g.media {
                    let value = |i: usize, or: f32| g.mods.get(p.node).map_or(or, |m| m.value(i));
                    // at the master speed too: a breakdown at half time slows the films with the looks
                    let speed = p.speed.map_or(1.0, |i| value(i, 1.0)) * speed.clamp(0.0, velo_core::MAX_SPEED);
                    let window = p.range.map_or((0.0, 1.0), |(a, b)| (value(a, 0.0), value(b, 1.0)));
                    let [direction, cue, scrub, length, end] = p.transport.map(|i| i.map_or(0.0, |i| value(i, 0.0)));
                    let [direction, length, end] = [direction, length, end].map(|x| x.round() as i32);
                    let stopped = p.step_visible(&self.queue, delta, crate::media::Transport { speed, window, direction, cue, scrub, length, end, beats, bpm: clock.bpm() }, awake.as_ref().is_none_or(|a| a[p.node]));
                    // every frame, over what the mappings wrote: image.wgsl shows nothing once stopped
                    if let Some(i) = p.stop {
                        g.runner.write_param(&self.queue, p.node, i, [f32::from(u8::from(stopped)), 0.0, 0.0, 0.0]);
                    }
                }
                if !repeat {
                    let cards = prime_cards || plan == FramePlan::Prime || (*key == edit && now - last_thumbs >= THUMBS_EVERY);
                    g.runner.prepare_frame(&self.device, cards, hold.filter(|_| plan == FramePlan::Draw));
                    g.runner.render_timed(&self.queue, &mut encoder, &g.programs, &globals, set, awake.as_deref());
                }
                for p in &g.probes {
                    if let Some(crate::signal::Kind::Probe(s)) = g.signals.get(p.signal).map(|s| s.kind) {
                        p.encode(&self.queue, &mut encoder, &g.runner, s.position, s.size);
                    }
                }
            }
            if time_now {
                last_timing = now;
            }
            // a timed frame's stamps, once the GPU is done with it
            let resolved = timing.as_ref().is_some_and(|x| x.copy(&mut encoder));
            let picture = |key: u64| graphs.iter().find(|g| g.0 == key).and_then(|(_, g)| g.output.map(|n| g.runner.output(n)));
            // the program: the live graph, or the crossfade into it (black for a side with
            // nothing to show); the preview shows it while the live graph is the edited one
            let transition = manual.map_or_else(|| show.transition(), |m| m.2);
            let style = Transition::ALL.iter().position(|x| *x == transition).unwrap_or(1) as f32;
            let program = if let Some((to, p, _)) = manual {
                Some((picture(show.live).unwrap_or(&black), picture(to).unwrap_or(&black), p))
            } else {
                match fade {
                    Some((from, p)) => match (picture(from), picture(show.live)) {
                        (None, None) => None,
                        (a, b) => Some((a.unwrap_or(&black), b.unwrap_or(&black), p)),
                    },
                    None => picture(show.live).map(|v| (v, v, 0.0)),
                }
            };
            let size = graphs.iter().find(|g| g.0 == show.live).map(|(_, g)| g.runner.size());
            // each layer a step nearer where it's going: in if it's switched on, out if not. One
            // switched off keeps its place among those still fading, after those that are on
            // (only Over cares which is drawn first)
            let step = faded_at.elapsed().as_secs_f32() / LAYER_FADE;
            faded_at = Instant::now();
            let was = std::mem::take(&mut showing);
            showing.extend(layers.iter().map(|&on| (on, (was.iter().find(|l| l.0.0 == on.0).map_or(0.0, |l| l.1) + step).min(1.0))));
            showing.extend(was.iter().filter(|l| !layers.iter().any(|on| on.0 == l.0.0)).map(|&(off, fade)| (off, fade - step)).filter(|l| l.1 > 0.0));
            // the layers switched on: those under the program, then those over it (one that is
            // the live scene shows once, as the scene)
            let shown: Vec<_> = showing.iter().filter(|l| ![show.live, fading].contains(&l.0.0)).filter_map(|&((key, layer, blend, opacity), fade)| Some((picture(key)?, layer, blend, fade * opacity, key))).collect();
            let size = size.or_else(|| showing.iter().find_map(|l| graphs.iter().find(|g| g.0 == l.0.0).map(|(_, g)| g.runner.size())));
            // the graphs that read what plays under them (a layer on top with a Live node on the
            // program), and what each is given this frame; with none built, nothing here costs
            let given = |key: u64| under(key, [show.live, fading], &showing, [side, peeked]);
            let reading = |want: Under| graphs.iter().filter_map(move |(key, g)| g.under.as_ref().filter(|_| given(*key) == Some(want)));
            // one that isn't on yet still shows what it would do (its preview, its card): the
            // program is staged for it even with no layer on
            let program = match size.filter(|_| !shown.is_empty() || reading(Under::Program).next().is_some()) {
                Some(size) => {
                    if stage.as_ref().is_none_or(|s| s.0 != size) {
                        stage = Some((size, [crate::gpu::texture(&self.device, size), crate::gpu::texture(&self.device, size)]));
                    }
                    let views = &stage.as_ref().expect("made above").1;
                    let (a, b, p) = program.unwrap_or((&black, &black, 0.0));
                    stage_blit.draw(&self.device, &self.queue, &mut encoder, [a, b], (p, style), &views[0], None);
                    let mut at = 0;
                    for (pass, &(view, layer, blend, fade, key)) in shown.iter().filter(|l| l.1 == Layer::Bottom).chain(shown.iter().filter(|l| l.1 == Layer::Top)).enumerate() {
                        // what is under a layer on top, kept before the layer goes on: its graph
                        // reads it next frame. Never its own picture, so nothing feeds back
                        if let Some((_, g)) = graphs.iter().find(|g| g.0 == key && layer == Layer::Top)
                            && let Some(to) = &g.under
                        {
                            keep(&mut encoder, &views[at], to);
                        }
                        let (under, over) = if layer == Layer::Top { (&views[at], view) } else { (view, &views[at]) };
                        compose.draw(&self.device, &self.queue, &mut encoder, [under, over], blend, (fade, layer == Layer::Bottom), pass, &views[1 - at]);
                        at = 1 - at;
                    }
                    for to in reading(Under::Program) {
                        keep(&mut encoder, &views[at], to);
                    }
                    Some((&views[at], &views[at], 0.0))
                }
                None => program,
            };
            for to in reading(Under::Black) {
                clear(&mut encoder, to);
            }
            if freeze
                && held.is_none()
                && let (Some((a, b, p)), Some(size)) = (program, size)
            {
                let view = crate::gpu::texture(&self.device, size);
                held_blit.draw(&self.device, &self.queue, &mut encoder, [a, b], (p, style), &view, None);
                held = Some(view);
            }
            let program = held.as_ref().map(|v| (v, v, 0.0)).or(program);
            let preview = if edit == 0 || edit == show.live { program } else { picture(edit).map(|v| (v, v, 0.0)) };
            let mut copy_into = None;
            for (o, t) in outputs.iter_mut().zip(&targets) {
                let Some(t) = t else { continue };
                let view = t.texture.create_view(&Default::default());
                o.blit.dither = eight_bit(o.config.format).then_some(frame);
                // pinned or masked: what the output would show drawn into a frame of its own,
                // then that through the corner pin and the masks (the test pattern too)
                let warped = o.warped() && !blackout;
                if warped {
                    let w = o.warp.get_or_insert_with(|| Warp::new(&self.device, o.config.format));
                    w.fit(&self.device, [o.config.width, o.config.height]);
                    (w.blit.place, w.dither) = (o.blit.place, o.blit.dither);
                }
                let warp = o.warp.as_ref().filter(|_| warped);
                let dst = warp.and_then(|w| w.frame.as_ref()).unwrap_or(&view);
                let blit = warp.map_or(&o.blit, |w| &w.blit);
                match program {
                    _ if pattern && !blackout => blit.draw(&self.device, &self.queue, &mut encoder, [&black, &black], (0.0, PATTERN), dst, None),
                    Some((a, b, p)) if !blackout => {
                        // its shape (cropped and turned) kept on a display of another: bars, never stretched
                        let cell = size.and_then(|s| fit([o.config.width, o.config.height], o.projection.placed(s)));
                        blit.draw(&self.device, &self.queue, &mut encoder, [a, b], (p, style), dst, cell);
                    }
                    // blackout, or nothing to show: a cleared frame, never whatever the drawable held
                    _ => clear(&mut encoder, dst),
                }
                if let Some(w) = warp {
                    w.draw(&self.device, &self.queue, &mut encoder, &o.projection, o.guides, &view);
                }
            }
            // shared, recorded and stills: the program full size, read back for the sender (black
            // in a blackout), at the live graph's size as it is
            let mut share_into = [None; 3];
            for (s, into) in [&mut sharing, &mut recording, &mut still].into_iter().zip(&mut share_into) {
                let Some(s) = s else { continue };
                if !s.fixed
                    && let Some(size) = graphs.iter().find(|g| g.0 == show.live).map(|(_, g)| g.runner.size())
                    && size != s.preview.size
                {
                    let fresh = Arc::new(Preview::new(&self.device, size, SHARE_FORMAT));
                    s.view = fresh.texture.create_view(&Default::default());
                    let _ = s.swap.send(fresh.clone());
                    s.preview = fresh;
                }
                *into = s.preview.free();
                if let Some(i) = *into {
                    match program {
                        _ if pattern && !blackout => s.blit.draw(&self.device, &self.queue, &mut encoder, [&black, &black], (0.0, PATTERN), &s.view, None),
                        Some((a, b, p)) if !blackout => s.blit.draw(&self.device, &self.queue, &mut encoder, [a, b], (p, style), &s.view, None),
                        _ => clear(&mut encoder, &s.view),
                    }
                    s.preview.copy(&mut encoder, i);
                }
            }
            if let Some((a, b, p)) = preview
                && now - last_preview >= PREVIEW_EVERY
            {
                copy_into = self.preview.free();
                if let Some(i) = copy_into {
                    last_preview = now;
                    match outputs.iter().find(|o| o.guides.is_some()) {
                        // adjusting an output's projection: the preview shows it landing, cropped,
                        // turned, handles and all
                        Some(o) => {
                            let w = preview_warp.get_or_insert_with(|| Warp::new(&self.device, PREVIEW_FORMAT));
                            w.fit(&self.device, PREVIEW);
                            w.blit.place = o.blit.place;
                            let frame = w.frame.as_ref().expect("fitted above");
                            let cell = size.and_then(|s| fit(PREVIEW, o.projection.placed(s)));
                            w.blit.draw(&self.device, &self.queue, &mut encoder, [a, b], (p, style), frame, cell);
                            w.draw(&self.device, &self.queue, &mut encoder, &o.projection, o.guides, &preview_view);
                        }
                        _ => preview_blit.draw(&self.device, &self.queue, &mut encoder, [a, b], (p, style), &preview_view, None),
                    }
                    self.preview.copy(&mut encoder, i);
                }
            }
            let mut glance_into = None;
            if let Some((g, view, blit)) = &mut glance
                && now - last_glance >= GLANCE_EVERY
                && let Some(i) = g.0.free()
            {
                last_glance = now;
                match program {
                    Some((a, b, p)) if !blackout => blit.draw(&self.device, &self.queue, &mut encoder, [a, b], (p, style), view, None),
                    _ => clear(&mut encoder, view),
                }
                g.0.copy(&mut encoder, i);
                glance_into = Some((&g.0, i));
            }
            let mut cue_into = None;
            if let Some((c, target)) = &cue
                && !resting
                && now - last_cue >= Duration::from_millis(32)
                && let Some(src) = picture(c.key)
                && let Some(i) = c.frames.free()
            {
                let blit = cue_blit.get_or_insert_with(|| Blit::new(&self.device, PREVIEW_FORMAT));
                blit.draw(&self.device, &self.queue, &mut encoder, [src, src], (0., 1.), target, None);
                c.frames.copy(&mut encoder, i);
                cue_into = Some((&c.frames, i));
                last_cue = now;
            }
            // the edited graph's nodes, each in its cell, for the canvas' cards
            let mut thumbs_into = None;
            if now - last_thumbs >= THUMBS_EVERY
                && let Some((_, g)) = graphs.iter().find(|g| g.0 == edit)
            {
                thumbs_into = self.thumbs.free();
                if let Some(i) = thumbs_into {
                    card_turn += 1;
                    last_thumbs = now;
                    let drawn = g.runner.len().min((THUMBS[0] * THUMBS[1]) as usize);
                    let cells = (0..drawn).map(|n| {
                        let (col, row) = (n as u32 % THUMBS[0], n as u32 / THUMBS[0]);
                        (g.runner.card(n), [(col * THUMB[0]) as f32, (row * THUMB[1]) as f32, THUMB[0] as f32, THUMB[1] as f32])
                    });
                    thumb_blit.draw_cells(&self.device, &self.queue, &mut encoder, cells, &thumbs_view);
                    self.thumbs.copy_rows(&mut encoder, i, thumb_rows(drawn));
                }
            }
            // a card's picture, once its graph has rendered long enough (one gone meanwhile: none)
            let mut shot_into = None;
            if let Some((key, left)) = &mut peek {
                *left = left.saturating_sub(1);
                if *left == 0 {
                    shot_into = picture(*key).and_then(|view| Some((view, self.shots.free()?)));
                    if let Some((view, i)) = shot_into {
                        thumb_blit.draw(&self.device, &self.queue, &mut encoder, [view, view], (0.0, 1.0), &shot_view, None);
                        self.shots.copy(&mut encoder, i);
                    }
                    // no buffer free yet (the UI hasn't taken the last): next frame
                    if shot_into.is_some() || picture(*key).is_none() {
                        peek = None;
                    }
                }
            }
            let shot_into = shot_into.map(|s| s.1);
            in_flight.push_back(self.queue.submit([encoder.finish()]));
            for p in graphs.iter().flat_map(|(_, g)| &g.probes) {
                p.read();
            }
            for (s, into) in [&sharing, &recording, &still].into_iter().zip(share_into) {
                if let (Some(i), Some(s)) = (into, s) {
                    s.preview.mapped(i);
                }
            }
            if time_now && let Some(x) = &timing {
                x.stamped(&self.queue);
            } else if resolved && let Some(x) = &timing {
                x.read(self.status.clone(), period);
            }
            for t in targets.into_iter().flatten() {
                self.queue.present(t);
            }
            // no more than IN_FLIGHT frames queued: the GPU sets the pace once it's the slower
            if in_flight.len() > IN_FLIGHT
                && let Some(oldest) = in_flight.pop_front()
                && self.device.poll(wgpu::PollType::Wait { submission_index: Some(oldest), timeout: Some(GPU_WAIT) }).is_err()
            {
                self.status.stalls.fetch_add(1, Relaxed);
            }
            // a newer picture replaces the one the UI hasn't taken; the old one goes back
            if let Some(i) = copy_into {
                self.preview.mapped(i);
            }
            for (frames, i) in cue_into.into_iter().chain(glance_into) {
                frames.mapped(i);
            }
            if let Some(i) = thumbs_into {
                self.thumbs.mapped(i);
            }
            if let Some(i) = shot_into {
                self.shots.mapped(i);
            }
            let _ = self.device.poll(wgpu::PollType::Poll);
            frame += 1;
            self.status.frames.fetch_add(1, Relaxed);
            self.status.frame_us.store(now.elapsed().as_micros() as u64, Relaxed);
            if apart {
                aside.frame(now.elapsed(), budget);
            }
        }
    }
}

fn canvas_tick(fps: u32) -> Duration {
    Duration::from_secs_f64(1.0 / f64::from(if fps == 0 { 60 } else { fps.min(240) }))
}

fn thumb_rows(nodes: usize) -> u32 {
    (nodes as u32).div_ceil(THUMBS[0]).clamp(1, THUMBS[1]) * THUMB[1]
}

struct RateWindow {
    since: Instant,
    draws: Vec<u32>,
    required: Vec<bool>,
    frames: u32,
    pressure: i8,
    limited: Option<usize>,
    skip: bool,
}

impl RateWindow {
    fn new(since: Instant) -> Self {
        Self { since, draws: Vec::new(), required: Vec::new(), frames: 0, pressure: 0, limited: None, skip: false }
    }

    fn count(&mut self, nodes: usize, awake: Option<&[bool]>) {
        self.frames += 1;
        self.draws.resize(nodes, 0);
        for (i, count) in self.draws.iter_mut().enumerate() {
            *count += u32::from(awake.is_none_or(|a| a[i]));
        }
    }

    // Only react to sustained missed deadlines with a substantial GPU pass. Leave
    // headroom on recovery so the pass doesn't keep switching on and off.
    fn adjust(&mut self, elapsed: Duration, budget: Duration, total: f32, candidate: Option<(usize, f32)>) {
        let ms = budget.as_secs_f32() * 1000.0;
        let slow = self.frames as f32 * budget.as_secs_f32() < elapsed.as_secs_f32() * 0.92;
        if self.limited.is_some() {
            self.pressure = if total < ms * 0.8 { self.pressure - 1 } else { 0 };
            if self.pressure <= -4 {
                self.limited = None;
                self.pressure = 0;
            }
        } else if let Some((n, _)) = candidate.filter(|(_, cost)| slow && total >= ms * 0.9 && *cost >= ms * 0.15) {
            self.pressure += 1;
            if self.pressure >= 2 {
                self.limited = Some(n);
                self.skip = true;
                self.pressure = 0;
            }
        } else {
            self.pressure = 0;
        }
    }

    fn publish(&mut self, status: &Status, key: u64, now: Instant) {
        let seconds = (now - self.since).as_secs_f32();
        if let Ok(mut rates) = status.rates.try_lock() {
            let rates = Arc::make_mut(&mut rates);
            rates.key = key;
            rates.signals = self.frames as f32 / seconds;
            rates.limited = self.limited;
            rates.cached = self.frames > 0 && !self.draws.is_empty() && self.draws.iter().all(|&n| n == 0);
            rates.cached_nodes.clear();
            rates.cached_nodes.extend(self.required.iter().zip(&self.draws).map(|(&needed, &count)| needed && count == 0));
            rates.fps.clear();
            rates.fps.extend(self.draws.iter().map(|&n| n as f32 / seconds));
        }
        self.since = now;
        self.draws.fill(0);
        self.required.fill(true);
        self.frames = 0;
    }
}

fn find(graphs: &mut [(u64, Box<Graph>)], key: u64) -> Option<&mut Graph> {
    graphs.iter_mut().find(|g| g.0 == key).map(|g| &mut *g.1)
}

/// Drops a graph on a worker, not here: freeing GPU memory can take a while.
fn drop_later(graph: Box<Graph>) {
    std::thread::spawn(move || drop(graph));
}

/// The most the pictures can be drawn ahead of the music (Command::Lead), in seconds: more than
/// any projector's lag, little enough not to lose the beat.
pub const MAX_LEAD: f32 = 0.25;

/// The looks' time a frame on: `delta` seconds at `speed` (0 to [`velo_core::MAX_SPEED`]). It
/// only bends: a new speed never moves it back or jumps it.
fn advance(time: f64, delta: f32, speed: f32) -> f64 {
    time + f64::from(delta * speed.clamp(0.0, velo_core::MAX_SPEED))
}

/// How long a layer takes to come in or go out when it's switched, in seconds.
const LAYER_FADE: f32 = 0.5;

/// What a graph that reads what plays under it ([`Graph::under`]) is given in a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Under {
    /// The stage as it is when the layer is about to go on it: the program and every layer
    /// before this one. Each layer on top gets its own, so several effects stack.
    Stage,
    /// The program as it goes out, every layer on it: for a layer that is off but renders (it
    /// is the edited scene, or its card is being pictured), so its preview shows what switching
    /// it on would do.
    Program,
    /// Nothing: the scene going out has only itself to read, which would feed back.
    Black,
}

/// What the graph `key` is given: `on_air` are the live scene and the one fading out, `showing`
/// the layers on or fading, `aside` the edited scene and the one being pictured. None for a
/// graph that only waits (warm): nothing reads its picture.
fn under(key: u64, on_air: [u64; 2], showing: &[(LayerOn, f32)], aside: [u64; 2]) -> Option<Under> {
    if on_air.contains(&key) {
        return Some(Under::Black);
    }
    match showing.iter().map(|l| l.0).find(|l| l.0 == key) {
        Some(l) if l.1 == Layer::Top => Some(Under::Stage),
        // (a layer just moved underneath, until its graph is built again without the picture)
        Some(_) => Some(Under::Black),
        None => aside.contains(&key).then_some(Under::Program),
    }
}

/// Copies the picture `from` into `to`: what a layer's graph reads next frame. A copy, so only
/// between pictures of one size (a canvas resized shows the old one for a frame or two).
fn keep(encoder: &mut wgpu::CommandEncoder, from: &wgpu::TextureView, to: &wgpu::TextureView) {
    if from.texture().size() == to.texture().size() {
        encoder.copy_texture_to_texture(from.texture().as_image_copy(), to.texture().as_image_copy(), to.texture().size());
    }
}

/// Puts a layer and what's under it together, a [`LayerBlend`] each: one pipeline per blend, its
/// constant set when built, so the passes of a frame share no uniform.
struct Compose {
    pipelines: Vec<wgpu::RenderPipeline>,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Each pass of a frame's own fade, so one pass's never reaches another: as many as the
    /// most layers a frame has had.
    fades: Vec<wgpu::Buffer>,
}

impl Compose {
    fn new(device: &wgpu::Device) -> Self {
        const SHADER: &str = "
struct V { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> }
@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return V(vec4<f32>(p * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0), p);
}
@group(0) @binding(0) var under: texture_2d<f32>;
@group(0) @binding(1) var over: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;
// how far the layer is in: 0 leaves the other picture alone (the one under it, or with
// `layer_under` the one over it), 1 is the layer whole
struct U { fade: f32, layer_under: f32 }
@group(0) @binding(3) var<uniform> u: U;
// LayerBlend::ALL's index: over (premultiplied), add, screen, multiply
override BLEND: u32 = 0u;
@fragment fn fs(v: V) -> @location(0) vec4<f32> {
    let a = textureSample(under, smp, v.uv);
    let b = textureSample(over, smp, v.uv);
    var c = b.rgb + a.rgb * (1.0 - b.a);
    if BLEND == 1u {
        c = a.rgb + b.rgb;
    } else if BLEND == 2u {
        c = 1.0 - (1.0 - clamp(a.rgb, vec3<f32>(0.0), vec3<f32>(1.0))) * (1.0 - clamp(b.rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
    } else if BLEND == 3u {
        // where the upper one is clear it changes nothing
        c = a.rgb * (b.rgb + 1.0 - b.a);
    }
    return mix(mix(a, b, u.layer_under), vec4<f32>(c, 1.0 - (1.0 - a.a) * (1.0 - b.a)), u.fade);
}";
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("compose"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let texture = wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("compose"),
            entries: &[
                entry(0, texture),
                entry(1, texture),
                entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                entry(3, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("compose"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipelines = (0..LayerBlend::ALL.len())
            .map(|blend| {
                let constants = [("BLEND", blend as f64)];
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("compose"),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some("fs"),
                        compilation_options: wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() },
                        targets: &[Some(wgpu::ColorTargetState { format: crate::gpu::FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                })
            })
            .collect();
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        Self { pipelines, layout, sampler, fades: Vec::new() }
    }

    /// Draws `[under, over]` put together the way `blend` says over all of `dst`, the layer of
    /// the two (the upper one, or with `layer_under` the lower) `fade` of the way in; `pass` is
    /// which of the frame's passes this is.
    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, [under, over]: [&wgpu::TextureView; 2], blend: LayerBlend, (fade, layer_under): (f32, bool), pass: usize, dst: &wgpu::TextureView) {
        while self.fades.len() <= pass {
            self.fades.push(device.create_buffer(&wgpu::BufferDescriptor { label: Some("compose fade"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }));
        }
        let uniform: Vec<u8> = [fade, f32::from(u8::from(layer_under))].iter().flat_map(|v| v.to_ne_bytes()).collect();
        queue.write_buffer(&self.fades[pass], 0, &uniform);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("compose"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(under) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(over) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: self.fades[pass].as_entire_binding() },
            ],
        });
        let mut pass = crate::gpu::pass(encoder, Some("compose"), dst, wgpu::LoadOp::Clear(wgpu::Color::BLACK));
        let blend = LayerBlend::ALL.iter().position(|b| *b == blend).unwrap_or(0);
        pass.set_pipeline(&self.pipelines[blend]);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// A render pass that only clears `view` to black.
fn clear(encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
    crate::gpu::pass(encoder, Some("black"), view, wgpu::LoadOp::Clear(wgpu::Color::BLACK));
}

/// Where a picture of `size` goes in a target of `into` pixels with its shape kept (bars on two
/// sides), or None when the shapes already match.
pub(crate) fn fit(into: [u32; 2], size: [u32; 2]) -> Option<[f32; 4]> {
    let ([iw, ih], [w, h]) = (into.map(|v| v as f32), size.map(|v| v.max(1) as f32));
    let scale = (iw / w).min(ih / h);
    let (fw, fh) = ((w * scale).round(), (h * scale).round());
    (iw - fw >= 1.0 || ih - fh >= 1.0).then(|| [((iw - fw) / 2.0).floor(), ((ih - fh) / 2.0).floor(), fw, fh])
}

/// The blit's style for the test pattern, past every transition's.
const PATTERN: f32 = 10.0;

/// Copies a picture into a target of any format (or into a cell of it), or a crossfade of two
/// pictures: the program's blend is this one pass. Also draws the test pattern.
/// A surface with 8 bits a channel: a fade in the dark shows its steps there, so the output
/// passes dither it.
fn eight_bit(format: wgpu::TextureFormat) -> bool {
    use wgpu::TextureFormat as F;
    matches!(format, F::Rgba8Unorm | F::Rgba8UnormSrgb | F::Bgra8Unorm | F::Bgra8UnormSrgb)
}

/// The dither's size, a step of 8 bits, and its seed, a new one each frame so it never stands
/// still as a pattern; none (zeros) without a frame.
fn dither(frame: Option<u64>) -> [f32; 2] {
    // kept small: an f32 holds every whole number up to 2^24
    frame.map_or([0.0; 2], |f| [1.0 / 255.0, (f % 65_536) as f32])
}

/// What the output passes add before an 8-bit surface: noise of a step either way, triangular,
/// the same on each channel, so dark fades don't band. Black stays black (masks, bars).
const DITHER: &str = "
// PCG (Jarzynski and Olano, 2020): a hash of a GPU's integers good enough to look random
fn pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}
fn dither(c: vec3<f32>, px: vec2<f32>, size: f32, seed: f32) -> vec3<f32> {
    if size <= 0.0 { return c; }
    let h = pcg(u32(px.x) + pcg(u32(px.y) + pcg(u32(seed))));
    // two uniform halves of the hash added: triangular, -1 to 1
    let n = (f32(h & 0xffffu) + f32(h >> 16u)) / 65535.0 - 1.0;
    return select(c + n * size, c, c <= vec3<f32>(0.0));
}";

struct Blit {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// x: 1 when the target is sRGB (our pictures hold display values, so decode before it
    /// encodes); y: how much of the second picture. Written by each draw: a blit draws once a frame.
    uniform: wgpu::Buffer,
    decode: f32,
    /// The part of the picture drawn and how it's turned ([`crate::Projection::place`]): an
    /// output's own, all of it square anywhere else.
    place: [f32; 8],
    /// Over an output's 8-bit surface, the frame it is: dithered (none anywhere else).
    dither: Option<u64>,
}

impl Blit {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        const SHADER: &str = "
struct V { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> }
@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return V(vec4<f32>(p * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0), p);
}
@group(0) @binding(0) var a: texture_2d<f32>;
@group(0) @binding(1) var b: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;
struct U {
    // decode for an sRGB target, how far from a to b, which transition (Transition::ALL's index,
    // or PATTERN), the target's width over its height
    u: vec4<f32>,
    // the part of the picture drawn: x, y, width, height
    crop: vec4<f32>,
    // x: quarter turns clockwise; y, z: the dither's size and seed
    turn: vec4<f32>,
}
@group(0) @binding(3) var<uniform> k: U;
// where the target's point reads the picture: turned, then cropped
fn place(q: vec2<f32>) -> vec2<f32> {
    let n = u32(k.turn.x + 0.5) % 4u;
    var p = q;
    if n == 1u { p = vec2<f32>(q.y, 1.0 - q.x); } else if n == 2u { p = 1.0 - q; } else if n == 3u { p = vec2<f32>(1.0 - q.y, q.x); }
    return k.crop.xy + p * k.crop.zw;
}
fn hash(p: vec2<f32>) -> f32 { return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453); }
// a pixel's grain, 0..1: integer bits, which sin() of a 4K pixel's coordinates is too coarse for
fn grain(p: vec2<u32>) -> f32 {
    var h = (p.x * 73856093u) ^ (p.y * 19349663u);
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    h = (h ^ (h >> 15u)) * 0x846ca68bu;
    return f32(h ^ (h >> 16u)) / 4294967295.0;
}
fn finish(color: vec3<f32>, px: vec2<f32>) -> vec4<f32> {
    let c = dither(color, px, k.turn.y, k.turn.z);
    if k.u.x > 0.5 { return vec4<f32>(pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2)), 1.0); }
    return vec4<f32>(c, 1.0);
}
// within `w` pixels of a line where `d` is 0 (1 on it, 0 past it)
fn line(d: f32, w: f32) -> f32 { return 1.0 - smoothstep(w - 0.5, w + 0.5, abs(d) / max(fwidth(d), 1e-6)); }
// for lining up a projector: square cells, the middle crossed, a circle that shows any stretch,
// the edge (anything cut off shows), color bars and a gray ramp
fn pattern(uv: vec2<f32>, aspect: f32) -> vec3<f32> {
    let p = (uv - 0.5) * vec2<f32>(aspect, 1.0);
    let cells = p * 9.0;
    var c = vec3<f32>(0.04) + 0.3 * max(line(fract(cells.x + 0.5) - 0.5, 0.5), line(fract(cells.y + 0.5) - 0.5, 0.5));
    var bars = array<vec3<f32>, 8>(vec3<f32>(1.0), vec3<f32>(1.0, 1.0, 0.0), vec3<f32>(0.0, 1.0, 1.0), vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0));
    if abs(p.x) < 0.36 && p.y > 0.1 && p.y < 0.22 { c = bars[min(u32((p.x + 0.36) / 0.09), 7u)]; }
    if abs(p.x) < 0.36 && p.y > 0.24 && p.y < 0.3 { c = vec3<f32>(floor((p.x + 0.36) / 0.72 * 11.0) / 10.0); }
    let accent = vec3<f32>(0.13, 0.83, 0.93);
    c = mix(c, vec3<f32>(1.0), line(length(p) - 0.45, 1.0));
    c = mix(c, accent, max(line(p.x, 1.0), line(p.y, 1.0)) * step(length(p), 0.08));
    c = mix(c, accent, max(line(min(uv.x, 1.0 - uv.x), 2.0), line(min(uv.y, 1.0 - uv.y), 2.0)));
    return c;
}
// the test pattern fills the target as it is: it lines up the projector, not the picture
@fragment fn fs(v: V) -> @location(0) vec4<f32> {
    let u = k.u;
    if u.z > 9.5 { return finish(pattern(v.uv, u.w), v.pos.xy); }
    let uv = place(v.uv);
    let t = clamp(u.y, 0.0, 1.0);
    let style = u.z;
    // The usual case: no transition, including all node thumbnails.
    if t == 0.0 && (style < 3.5 || style > 4.5) {
        return finish(textureSampleLevel(a, smp, uv, 0.0).rgb, v.pos.xy);
    }
    let s = smoothstep(0.0, 1.0, t);
    // where each is read: Zoom pushes the old one in and brings the new one from further away
    var ua = uv;
    var ub = uv;
    if style > 2.5 && style < 3.5 {
        ua = (uv - 0.5) / (1.0 + 1.5 * s) + 0.5;
        ub = (uv - 0.5) * (1.0 + 0.6 * (1.0 - s)) + 0.5;
    }
    // Glitch: 16 x 9 blocks turn over at random, colors split most in the middle of it
    let glitch = style > 3.5 && style < 4.5;
    let block = floor(uv * vec2<f32>(16.0, 9.0));
    let split = select(0.0, sin(t * 3.14159) * 0.03 * (hash(block + 7.0) - 0.5), glitch);
    let ca = textureSample(a, smp, ua).rgb;
    let cb = textureSample(b, smp, ub).rgb;
    let red = textureSample(b, smp, ub + vec2<f32>(split, 0.0)).r;
    let blue = textureSample(b, smp, ub - vec2<f32>(split, 0.0)).b;
    var c = mix(ca, cb, t);
    if style > 1.5 && style < 2.5 {
        c = mix(ca, cb, smoothstep(uv.x - 0.06, uv.x + 0.06, t * 1.12 - 0.06));
    } else if style > 2.5 && style < 3.5 {
        c = mix(ca, cb, s);
    } else if glitch {
        c = mix(ca, vec3<f32>(red, cb.g, blue), step(hash(block), t));
    } else if style > 5.5 {
        // when each pixel turns, on a soft edge: Luma by the new one's light (the brightest
        // first), Dissolve by its grain in the new picture, so the pattern holds still
        let light = clamp(dot(cb, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
        let at = select(1.0 - light, grain(vec2<u32>(uv * vec2<f32>(textureDimensions(b)))), style > 6.5);
        c = mix(ca, cb, smoothstep(at, at + 0.15, t * 1.15));
    } else if style > 4.5 {
        // Flash: the old one burns out to white, the new one comes up out of it
        let white = pow(1.0 - abs(t * 2.0 - 1.0), 1.5);
        c = mix(select(ca, cb, t >= 0.5), vec3<f32>(1.0), white);
    }
    return finish(c, v.pos.xy);
}";
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("blit"), source: wgpu::ShaderSource::Wgsl(format!("{SHADER}{DITHER}").into()) });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let texture = wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blit"),
            entries: &[
                entry(0, texture),
                entry(1, texture),
                entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                entry(3, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("blit"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blit"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("blit"), size: 48, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        Self { pipeline, layout, sampler, uniform, decode: if format.is_srgb() { 1.0 } else { 0.0 }, place: crate::Projection::default().place(), dither: None }
    }

    /// Draws `src` (the first going over to the second by `mix`, 0..1, the way `style` says:
    /// [`Transition::ALL`]'s index) over all of `dst`, or into one `cell` of it (x, y, width,
    /// height in pixels), the rest black: bars, in the same pass.
    #[allow(clippy::too_many_arguments)]
    fn draw(&self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, src: [&wgpu::TextureView; 2], (mix, style): (f32, f32), dst: &wgpu::TextureView, cell: Option<[f32; 4]>) {
        let [w, h] = cell.map_or_else(|| [dst.texture().width() as f32, dst.texture().height() as f32], |c| [c[2], c[3]]);
        self.uniform(queue, (mix, style), w / h.max(1.0));
        let group = self.group(device, src);
        let mut pass = crate::gpu::pass(encoder, Some("blit"), dst, wgpu::LoadOp::Clear(wgpu::Color::BLACK));
        if let Some([x, y, w, h]) = cell {
            pass.set_viewport(x, y, w, h, 0.0, 1.0);
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Pictures each into its cell of `dst` (cleared first), all the same size: one pass, so a
    /// tile-based GPU loads and stores the sheet once, not once a cell.
    fn draw_cells<'a>(&self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, cells: impl Iterator<Item = (&'a wgpu::TextureView, [f32; 4])>, dst: &wgpu::TextureView) {
        let cells: Vec<_> = cells.map(|(src, cell)| (self.group(device, [src, src]), cell)).collect();
        if let Some((_, [_, _, w, h])) = cells.first() {
            self.uniform(queue, (0.0, 1.0), w / h.max(1.0));
        }
        let mut pass = crate::gpu::pass(encoder, Some("blit"), dst, wgpu::LoadOp::Clear(wgpu::Color::BLACK));
        pass.set_pipeline(&self.pipeline);
        for (group, [x, y, w, h]) in &cells {
            pass.set_viewport(*x, *y, *w, *h, 0.0, 1.0);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    fn uniform(&self, queue: &wgpu::Queue, (mix, style): (f32, f32), aspect: f32) {
        let mut bytes = [0u8; 48];
        let mut place = self.place;
        // the turn's spare slots
        [place[5], place[6]] = dither(self.dither);
        for (b, v) in bytes.as_chunks_mut::<4>().0.iter_mut().zip([self.decode, mix, style, aspect].into_iter().chain(place)) {
            *b = v.to_ne_bytes();
        }
        queue.write_buffer(&self.uniform, 0, &bytes);
    }

    // ponytail: one small bind group per draw; cache per source view if it ever shows in profiles
    fn group(&self, device: &wgpu::Device, src: [&wgpu::TextureView; 2]) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blit"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(src[0]) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(src[1]) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: self.uniform.as_entire_binding() },
            ],
        })
    }
}

/// Draws a frame through an output's projection ([`crate::projection`]): a mesh over the
/// picture, bent through the grid and taken through the corners' homography, black around it,
/// its edges faded for an overlap, and the masks black over it. While they're adjusted, the
/// grid's lines, the masks' edges and every handle on top, in a triangle over it all.
struct Warp {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
    decode: bool,
    /// Draws what the output would show into `frame`, as large as the target, first.
    blit: Blit,
    frame: Option<wgpu::TextureView>,
    /// As [`Blit`]'s: the frame it is, over an output's 8-bit surface.
    dither: Option<u64>,
}

impl Warp {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        const SHADER: &str = "
struct V { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) @interpolate(flat) guides: u32 }
struct U {
    // the picture's point (0..1) to the output's: the corner pin's homography
    pin: mat3x3<f32>,
    // x: decode for an sRGB target, y: the masks' soft edge in pixels, z: how many masks,
    // w: the picked handle (-1: none)
    info: vec4<f32>,
    // x, y: the target's size in pixels, z: 1 with the guides drawn, w: how many handles
    size: vec4<f32>,
    // how far in from the left, right, top and bottom edge the picture fades out, as parts of it
    blend: vec4<f32>,
    // x: 1 / the projectors' gamma, y: the mesh's cells a side, z, w: the dither's size and seed
    more: vec4<f32>,
    // the grid's 3 x 3 points, rows first, two to a vec4, on the picture before the corner pin
    grid: array<vec4<f32>, 5>,
    // x: a mask's first handle, y: how many it has
    masks: array<vec4<f32>, 8>,
    // the handles, two to a vec4: the four corners, the grid's five between them, then the
    // masks' points
    points: array<vec4<f32>, 35>,
}
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var<uniform> u: U;
fn knot(k: u32) -> vec2<f32> {
    let p = u.grid[k / 2u];
    return select(p.xy, p.zw, (k & 1u) == 1u);
}
// Catmull-Rom from p1 to p2
fn spline(p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>, p3: vec2<f32>, t: f32) -> vec2<f32> {
    return p1 + 0.5 * t * (p2 - p0 + t * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3 + t * (3.0 * (p1 - p2) + p3 - p0)));
}
// along the grid's row j at x (0..2), the row carried on in a straight line past its ends
fn row(j: u32, x: f32) -> vec2<f32> {
    let c = min(u32(x), 1u);
    let p1 = knot(j * 3u + c);
    let p2 = knot(j * 3u + c + 1u);
    var p0 = 2.0 * p1 - p2;
    var p3 = 2.0 * p2 - p1;
    if c == 1u { p0 = knot(j * 3u); } else { p3 = knot(j * 3u + 2u); }
    return spline(p0, p1, p2, p3, x - f32(c));
}
// where the mesh's point uv lands on the picture before the corner pin: through the grid, along
// its rows then down its columns (a flat grid gives uv back)
fn bend(uv: vec2<f32>) -> vec2<f32> {
    let x = uv.x * 2.0;
    let y = uv.y * 2.0;
    let r = min(u32(y), 1u);
    let q1 = row(r, x);
    let q2 = row(r + 1u, x);
    var q0 = 2.0 * q1 - q2;
    var q3 = 2.0 * q2 - q1;
    if r == 1u { q0 = row(0u, x); } else { q3 = row(2u, x); }
    return spline(q0, q1, q2, q3, y - f32(r));
}
@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
    let n = u32(u.more.y);
    let mesh = 6u * n * n;
    // after the mesh, one triangle over the whole output for the guides
    if i >= mesh {
        let p = vec2<f32>(f32(((i - mesh) << 1u) & 2u), f32((i - mesh) & 2u));
        return V(vec4<f32>(p * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0), p, 1u);
    }
    // two triangles a cell
    var corner = array<vec2<u32>, 6>(vec2<u32>(0u, 0u), vec2<u32>(1u, 0u), vec2<u32>(0u, 1u), vec2<u32>(1u, 0u), vec2<u32>(1u, 1u), vec2<u32>(0u, 1u));
    let cell = i / 6u;
    let uv = vec2<f32>(vec2<u32>(cell % n, cell / n) + corner[i % 6u]) / f32(n);
    let q = u.pin * vec3<f32>(bend(uv), 1.0);
    // kept homogeneous, so the picture is read in perspective across each triangle, as the pin makes it
    return V(vec4<f32>(2.0 * q.x - q.z, q.z - 2.0 * q.y, 0.0, q.z), uv, 0u);
}
// handle i, in pixels
fn handle(i: u32) -> vec2<f32> {
    let p = u.points[i / 2u];
    return select(p.xy, p.zw, (i & 1u) == 1u) * u.size.xy;
}
// how far p is from the segment a b
fn seg(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ab = b - a;
    let t = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-6), 0.0, 1.0);
    return length(p - a - ab * t);
}
// the picture faded in from an edge over a part w of it
fn ramp(x: f32, w: f32) -> f32 {
    if w <= 0.0 { return 1.0; }
    return smoothstep(0.0, w, x);
}
// the masks, even-odd, at px: x is what they leave of it, the black fading in over the soft edge
// inside the mask's edge; y how far it is from their nearest edge, in pixels
fn masks(px: vec2<f32>, guides: bool) -> vec2<f32> {
    var keep = 1.0;
    var edge = 1e9;
    for (var m = 0u; m < u32(u.info.z); m++) {
        let first = u32(u.masks[m].x);
        let n = u32(u.masks[m].y);
        var inside = false;
        var d = 1e9;
        for (var k = 0u; k < n; k++) {
            let a = handle(first + k);
            let b = handle(first + (k + 1u) % n);
            if ((a.y > px.y) != (b.y > px.y)) && (px.x < (b.x - a.x) * (px.y - a.y) / (b.y - a.y) + a.x) { inside = !inside; }
            d = min(d, seg(px, a, b));
        }
        if inside {
            let cover = select(1.0, clamp(d / u.info.y, 0.0, 1.0), u.info.y > 0.5);
            // adjusting, a little shows through, so what's under a mask can still be seen
            keep *= 1.0 - cover * select(1.0, 0.75, guides);
        }
        edge = min(edge, d);
    }
    return vec2<f32>(keep, edge);
}
// c as much as a covers, premultiplied, decoded for an sRGB target
fn out(c: vec3<f32>, a: f32) -> vec4<f32> {
    if u.info.x > 0.5 { return vec4<f32>(pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2)) * a, a); }
    return vec4<f32>(c * a, a);
}
@fragment fn fs(v: V) -> @location(0) vec4<f32> {
    let px = v.pos.xy;
    let guides = u.size.z > 0.5;
    let accent = vec3<f32>(0.13, 0.83, 0.93);
    let r = max(4.0, 10.0 * u.size.y / 1080.0);
    // the grid's halves in pixels here, taken before any branch, as derivatives must be
    let across = fwidth(v.uv * 2.0);
    let m = masks(px, guides);
    if v.guides == 1u {
        // the masks' edges and every handle, over what the mesh drew
        var a = 1.0 - smoothstep(r * 0.1, r * 0.1 + 1.0, m.y);
        var c = accent * a;
        for (var i = 0u; i < u32(u.size.w); i++) {
            let d = length(px - handle(i));
            let rim = 1.0 - smoothstep(r, r + 1.0, d);
            let fill = 1.0 - smoothstep(r * 0.65, r * 0.65 + 1.0, d);
            c *= 1.0 - rim;
            a = rim + a * (1.0 - rim);
            c = select(vec3<f32>(1.0), accent, f32(i) == u.info.w) * fill + c * (1.0 - fill);
            a = fill + a * (1.0 - fill);
        }
        return out(c / max(a, 1e-4), a);
    }
    var c = textureSampleLevel(src, smp, v.uv, 0.0).rgb;
    // the edges fade where projectors overlap, shaped for their gamma so the light of two adds up
    // to one
    let fade = ramp(v.uv.x, u.blend.x) * ramp(1.0 - v.uv.x, u.blend.y) * ramp(v.uv.y, u.blend.z) * ramp(1.0 - v.uv.y, u.blend.w);
    if fade < 1.0 { c *= pow(fade, u.more.x); }
    c *= m.x;
    if guides {
        // the grid's lines, the picture's edges among them, bent as it is
        let d = abs(fract(v.uv * 2.0 + 0.5) - 0.5) / max(across, vec2<f32>(1e-6));
        c = mix(c, accent, 1.0 - smoothstep(r * 0.1, r * 0.1 + 1.0, min(d.x, d.y)));
    }
    return out(dither(c, px, u.more.z, u.more.w), 1.0);
}";
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("warp"), source: wgpu::ShaderSource::Wgsl(format!("{SHADER}{DITHER}").into()) });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty, count: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("warp"),
            entries: &[
                entry(0, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
                entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                entry(2, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("warp"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("warp"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            // the guides over the picture; the mesh covers what it draws
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let size = 4 * crate::Projection::default().uniform([1.0, 1.0], false, [0.0; 2], None).len() as u64;
        let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("warp"), size, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        Self { pipeline, layout, sampler, uniform, decode: format.is_srgb(), blit: Blit::new(device, crate::gpu::FORMAT), frame: None, dither: None }
    }

    /// `frame` made `size` large, if it isn't.
    fn fit(&mut self, device: &wgpu::Device, [w, h]: [u32; 2]) {
        if self.frame.as_ref().is_none_or(|f| [f.texture().width(), f.texture().height()] != [w, h]) {
            self.frame = Some(crate::gpu::texture(device, [w.max(1), h.max(1)]));
        }
    }

    /// Draws `frame` through `projection` over all of `dst`, with the handles if `guides`.
    fn draw(&self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, projection: &crate::Projection, guides: Option<Option<usize>>, dst: &wgpu::TextureView) {
        let Some(frame) = &self.frame else { return };
        let values = projection.uniform([dst.texture().width() as f32, dst.texture().height() as f32], self.decode, dither(self.dither), guides);
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_ne_bytes()).collect();
        queue.write_buffer(&self.uniform, 0, &bytes);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("warp"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(frame) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: self.uniform.as_entire_binding() },
            ],
        });
        let mut pass = crate::gpu::pass(encoder, Some("warp"), dst, wgpu::LoadOp::Clear(wgpu::Color::BLACK));
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        // the mesh, two triangles a cell, then the guides' triangle
        let mesh = 6 * crate::projection::MESH * crate::projection::MESH;
        pass.draw(0..mesh + if guides.is_some() { 3 } else { 0 }, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BUILTINS, NodeSpec, ShaderNode};

    #[test]
    fn rates_count_rendered_passes_and_recover_with_headroom() {
        let start = Instant::now();
        let mut r = RateWindow::new(start);
        let status = Status::default();
        for i in 0..30 {
            r.count(3, Some(&[true, i % 2 == 0, false]));
        }
        let window = Duration::from_millis(500);
        r.publish(&status, 7, start + window);
        let sample = status.rates.lock().unwrap();
        assert_eq!(sample.key, 7);
        assert_eq!(sample.fps, [60.0, 30.0, 0.0]);
        assert_eq!(sample.signals, 60.0);
        r.frames = 24;
        r.adjust(window, canvas_tick(60), 19.0, Some((1, 8.0)));
        assert_eq!(r.limited, None);
        r.adjust(window, canvas_tick(60), 19.0, Some((1, 8.0)));
        assert_eq!(r.limited, Some(1));
        r.frames = 30;
        for _ in 0..3 {
            r.adjust(window, canvas_tick(60), 10.0, Some((1, 4.0)));
            assert_eq!(r.limited, Some(1));
        }
        r.adjust(window, canvas_tick(60), 10.0, Some((1, 4.0)));
        assert_eq!(r.limited, None);
    }

    #[test]
    fn canvas_pacing_and_thumbnail_bounds() {
        assert_eq!(canvas_tick(0), canvas_tick(60));
        assert_eq!(canvas_tick(30).as_micros(), 33333);
        assert_eq!(canvas_tick(120).as_micros(), 8333);
        assert_eq!(thumb_rows(3), 72);
        assert_eq!(thumb_rows(12), 72);
        assert_eq!(thumb_rows(13), 144);
        assert_eq!(thumb_rows(600), 576);
    }

    #[test]
    fn node_costs_add_up_to_the_busy_time() {
        // one after the other: each its span
        assert_eq!(costs(&[(0, 10), (10, 30)], 1000), [10, 20]);
        // all stamped at once, as their vertices start, then their pixels one after the other: a
        // cheap one ending last is given what it adds, not the wait behind the dear ones
        assert_eq!(costs(&[(0, 100), (5, 150), (10, 160)], 1000), [100, 50, 10]);
        // three side by side over the same 10 ticks, and one alone for 10: 20 busy
        assert_eq!(costs(&[(100, 110), (100, 110), (100, 110), (110, 120)], 1000).iter().sum::<u64>(), 20);
        // one asleep, its ticks from long ago, one never stamped, and one ending before it
        // started: nothing
        assert_eq!(costs(&[(5000, 5010), (0, 900), (0, 0), (5005, 4000)], 1000), [10, 0, 0, 0]);
        assert!(costs(&[], 1000).is_empty());
    }

    #[test]
    fn the_edited_scene_rests_once_a_frame_goes_over_budget() {
        let (ms, t0) = (Duration::from_millis, Instant::now());
        let mut a = Aside::default();
        // frames within the budget: every one
        for _ in 0..10 {
            assert!(a.due(t0));
            a.rendered(t0);
            a.frame(ms(5), ms(16));
        }
        // one of 100 ms: none for a second, then one alone
        a.rendered(t0);
        a.frame(ms(100), ms(16));
        assert!(!a.due(t0 + ms(900)));
        a.frame(ms(5), ms(16));
        a.frame(ms(5), ms(16));
        assert!(!a.due(t0 + ms(900)) && a.due(t0 + ms(1000)));
        // that one cheap, seen once the frames in flight are through: every frame again
        a.rendered(t0 + ms(1000));
        a.frame(ms(5), ms(16));
        assert!(!a.due(t0 + ms(1016)), "not judged yet");
        a.frame(ms(5), ms(16));
        a.frame(ms(5), ms(16));
        assert!(a.due(t0 + ms(1048)));
    }

    #[test]
    fn each_graph_is_given_what_plays_under_it() {
        let (live, fading, top, upper, bottom, edited, warm) = (1, 2, 3, 4, 5, 6, 7);
        // the upper one is fading out: still showing
        let showing = [((bottom, Layer::Bottom, LayerBlend::Screen, 1.0), 1.0), ((top, Layer::Top, LayerBlend::Over, 1.0), 1.0), ((upper, Layer::Top, LayerBlend::Over, 1.0), 0.3)];
        let given = |key| under(key, [live, fading], &showing, [edited, 0]);
        assert_eq!((given(top), given(upper)), (Some(Under::Stage), Some(Under::Stage)), "every layer on top, what is under itself");
        assert_eq!((given(live), given(fading)), (Some(Under::Black), Some(Under::Black)), "the scene going out never reads itself");
        assert_eq!(given(bottom), Some(Under::Black), "nothing is under a layer underneath");
        assert_eq!(given(edited), Some(Under::Program), "a layer that is off, edited: what it would change");
        assert_eq!(given(warm), None, "one that only waits is left alone");
        assert_eq!(under(top, [top, 0], &showing, [top, 0]), Some(Under::Black), "a layer launched as the scene is the program");
    }

    #[test]
    fn a_picture_keeps_its_shape_on_any_display() {
        assert_eq!(fit([1920, 1080], [1920, 1080]), None);
        assert_eq!(fit([3840, 2160], [1920, 1080]), None, "the same shape, larger");
        assert_eq!(fit([1024, 768], [1920, 1080]), Some([0.0, 96.0, 1024.0, 576.0]), "bars above and below");
        assert_eq!(fit([1920, 1080], [1080, 1080]), Some([420.0, 0.0, 1080.0, 1080.0]), "bars on the sides");
    }

    #[test]
    fn wave_columns_are_oldest_first_and_wrap() {
        let wave = SharedWave::default();
        let mut pixels = [[1.0; 4]; WAVE_COLUMNS * WAVE_ROWS];
        wave.load(&mut pixels);
        assert!(pixels.iter().all(|p| *p == [0.0; 4]));
        let column = |i: usize| [i as f32 / 2048.0, 0.2, 0.3, 0.4];
        wave.push_column(column(0));
        wave.push_column(column(1));
        wave.load(&mut pixels);
        assert!(pixels[..WAVE_COLUMNS - 2].iter().all(|p| *p == [0.0; 4]));
        assert_eq!(&pixels[WAVE_COLUMNS - 2..WAVE_COLUMNS], &[column(0), column(1)]);
        for i in 2..WAVE_COLUMNS * 3 + 7 {
            wave.push_column(column(i));
        }
        wave.load(&mut pixels);
        for (i, p) in pixels[..WAVE_COLUMNS].iter().enumerate() {
            assert_eq!(*p, column(WAVE_COLUMNS * 2 + 7 + i));
        }
        assert!(pixels[WAVE_COLUMNS..].iter().all(|p| *p == [0.0; 4]));
    }

    #[test]
    fn wave_samples_keep_the_latest_window_across_chunks() {
        let wave = SharedWave::default();
        let mut pixels = [[0.0; 4]; WAVE_COLUMNS * WAVE_ROWS];
        wave.push_samples(&[-1.0, 0.5]);
        wave.push_samples(&[]);
        wave.load(&mut pixels);
        assert!(pixels[..WAVE_COLUMNS * 2 - 2].iter().all(|p| *p == [0.0; 4]));
        assert_eq!(pixels[WAVE_COLUMNS * 2 - 2], [-1.0, 0.0, 0.0, 0.0]);
        assert_eq!(pixels[WAVE_COLUMNS * 2 - 1], [0.5, 0.0, 0.0, 0.0]);
        let samples: Vec<f32> = (0..WAVE_COLUMNS * 3 + 5).map(|i| (i as f32 * 0.1).sin()).collect();
        for chunk in samples.chunks(700) {
            wave.push_samples(chunk);
        }
        wave.load(&mut pixels);
        // the scope starts where the wave last rose through zero, within the last two windows
        let row: Vec<f32> = pixels[WAVE_COLUMNS..2 * WAVE_COLUMNS].iter().map(|p| p[0]).collect();
        let recent = &samples[samples.len() - 2 * WAVE_COLUMNS..];
        let start = (1..=WAVE_COLUMNS).rev().find(|&i| recent[i - 1] <= 0.0 && recent[i] > 0.0).unwrap();
        assert_eq!(row, &recent[start..start + WAVE_COLUMNS]);
        assert!(start > WAVE_COLUMNS - 70, "the latest rise: sin(i / 10) rises every 63 samples");
    }

    #[test]
    fn the_spectrum_row_lights_the_band_of_a_tone() {
        let wave = SharedWave::default();
        // a 1 kHz tone at 48 kHz, in the bins of a 512-point FFT
        let mut power = [1e-9f32; 257];
        power[11] = 1.0;
        for _ in 0..20 {
            wave.push_spectrum(&power, &[1e-9; 2049], 48_000.0, 1.0);
        }
        let mut pixels = [[0.0; 4]; WAVE_COLUMNS * WAVE_ROWS];
        wave.load(&mut pixels);
        let row: Vec<f32> = pixels[2 * WAVE_COLUMNS..].iter().map(|p| p[0]).collect();
        let loudest = (0..WAVE_COLUMNS).max_by(|&a, &b| row[a].total_cmp(&row[b])).unwrap();
        let hz = LOWEST_HZ * 2f32.powf((HIGHEST_HZ / LOWEST_HZ).log2() * loudest as f32 / WAVE_COLUMNS as f32);
        assert!((900.0..1200.0).contains(&hz), "the loudest band is the tone's: {hz} Hz");
        assert!(row[10] < 0.1 && row[500] < 0.1, "the rest stays dark");
        // and it falls back slowly once the tone stops
        wave.push_spectrum(&[1e-9; 257], &[1e-9; 2049], 48_000.0, 1.0);
        wave.load(&mut pixels);
        assert!(pixels[2 * WAVE_COLUMNS + loudest][0] > 0.5 * row[loudest]);
    }

    #[test]
    fn wave_counters_can_overflow() {
        let wave = SharedWave::default();
        wave.written.store(usize::MAX, Relaxed);
        wave.sampled.store(usize::MAX, Relaxed);
        wave.push_column([0.25; 4]);
        wave.push_column([0.5; 4]);
        wave.push_samples(&[-1.0, 1.0]);
        let mut pixels = [[0.0; 4]; WAVE_COLUMNS * WAVE_ROWS];
        wave.load(&mut pixels);
        assert_eq!(&pixels[WAVE_COLUMNS - 2..WAVE_COLUMNS], &[[0.25; 4], [0.5; 4]]);
        assert_eq!(pixels[WAVE_COLUMNS * 2 - 2][0], -1.0);
        assert_eq!(pixels[WAVE_COLUMNS * 2 - 1][0], 1.0);
    }

    #[test]
    fn a_cached_scene_keeps_its_preview_and_redraws_on_edits() {
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        let compiler = crate::Compiler::new(engine.device().clone(), engine.queue().clone(), engine.wave_texture().clone());
        let mut session = velo_core::Session::default();
        session.run("scene.add", serde_json::json!({})).unwrap();
        for kind in ["velo.gradient", "velo.blur", "velo.output"] {
            session.run("node.add", serde_json::json!({ "kind": kind })).unwrap();
        }
        let mut scene = session.active().unwrap().clone();
        scene.edges = scene.nodes.windows(2).map(|w| velo_core::Edge { from: (w[0].id.clone(), 0), to: (w[1].id.clone(), 0) }).collect();
        compiler.build(1, scene, [128, 72]);
        let graph = compiler.built.recv_timeout(Duration::from_secs(20)).unwrap().1.unwrap().graph;
        let color = |r, b| graph.programs[0].node.values(|p| p.starts_with("color").then_some([r, 0., b, 1.]));
        let (red, blue) = (color(1., 0.), color(0., 1.));
        engine.send(Command::Install { key: 1, graph });
        engine.send(Command::Edit(1));
        engine.send(Command::Launch { scene: 1, transition: Transition::Cut, duration_beats: 0., quantize: Quantize::Off });
        engine.send(Command::Params { key: 1, node: 0, values: red });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !engine.status.rates.lock().unwrap().cached {
            assert!(Instant::now() < deadline, "the static graph should stop drawing");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(red_blue(&engine).is_some_and(|[r, b]| r > 250. && b < 5.));
        engine.send(Command::Params { key: 1, node: 0, values: blue });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !red_blue(&engine).is_some_and(|[r, b]| b > 250. && r < 5.) {
            assert!(Instant::now() < deadline, "an edit should reach the preview");
        }
    }

    #[test]
    fn the_render_thread_draws_a_graph_into_the_preview() {
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        let device = engine.device();
        let program = |id: &str| Program::new(device, ShaderNode::parse(BUILTINS.iter().find(|b| b.0 == id).unwrap().1).unwrap()).unwrap();
        let programs = vec![program("gradient"), program("kaleido")];
        let nodes = [NodeSpec { program: 0, inputs: vec![] }, NodeSpec { program: 1, inputs: vec![Some(0)] }];
        let runner = Runner::new(device, &programs, &nodes, &[], [320, 180], engine.wave_texture()).unwrap();
        for n in 0..2 {
            runner.set_params(engine.queue(), &programs, n, &[]);
        }
        // kaleido's zoom (0.25..4, base 1) follows the kick
        let kaleido = &programs[1].node;
        let kick = velo_core::Mapping { param: "zoom".into(), source: "kick".into(), amount: 0.2, attack_ms: 5.0, release_ms: 150.0, invert: false };
        let mods = vec![Modulator::new(&programs[0].node, &[], Vec::new()), Modulator::new(kaleido, &kaleido.values(|_| None), crate::routes(kaleido, &[kick], &[], &[]))];
        engine.send(Command::Install {
            key: 1,
            graph: Box::new(Graph {
                ids: Vec::new(),
                programs,
                runner,
                output: Some(1),
                mods,
                macros: Macros::default(),
                signals: Vec::new(),
                probes: Vec::new(),
                media: Vec::new(),
                lists: Vec::new(),
                lines: Vec::new(),
                lazy: Vec::new(),
                under: None,
            }),
        });
        engine.send(Command::Launch { scene: 1, transition: Transition::Cut, duration_beats: 0.0, quantize: Quantize::Off });
        engine.send(Command::Edit(1));
        engine.send(Command::Tempo(140.0));
        engine.features.store([0.5; 12]);
        // the thread ticks at 60 Hz without an output: wait for a preview frame
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut lit = None;
        while lit.is_none() && Instant::now() < deadline {
            engine.take_preview(|pixels| lit = Some(pixels.as_chunks::<4>().0.iter().filter(|p| p[0] > 8 || p[1] > 8 || p[2] > 8).count()));
            std::thread::sleep(Duration::from_millis(10));
        }
        let lit = lit.expect("a preview frame within 5 s");
        assert!(lit > (PREVIEW[0] * PREVIEW[1] / 4) as usize, "the preview shows the picture: {lit} lit pixels");
        assert!(engine.status.frames.load(Relaxed) > 0);
        // the render thread modulates and publishes what it computed for the watched node
        let zoom = 2 * 2; // the third parameter's x
        let mut seen = None;
        while Instant::now() < deadline && seen.is_none_or(|v: [f32; 32]| (v[zoom] - 1.375).abs() > 1e-3) {
            seen = engine.status.watch(1);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(seen.is_some_and(|v| (v[zoom] - (1.0 + 0.2 * 3.75 * 0.5)).abs() < 1e-3), "zoom at base + amount × range × kick: {seen:?}");
        // macro 0 drives kaleido's spin from -1 to 1; at 0.75 it's 0.5, then a morph takes it to 1
        let spin = 2; // the second parameter's x
        engine.send(Command::MacroTargets { key: 1, routes: vec![crate::MacroRoute { index: 0, node: 1, param: 1, axis: 0, min: -1.0, max: 1.0 }] });
        engine.send(Command::Macro { key: 1, index: 0, value: 0.75 });
        let near = |want: f32| {
            let mut seen = None;
            while Instant::now() < deadline && seen.is_none_or(|v: [f32; 32]| (v[spin] - want).abs() > 1e-3) {
                seen = engine.status.watch(1);
                std::thread::sleep(Duration::from_millis(10));
            }
            seen.map(|v| v[spin])
        };
        assert!(near(0.5).is_some_and(|v| (v - 0.5).abs() < 1e-3), "the macro sets spin's base");
        engine.send(Command::Morph { key: 1, to: [1.0; MACROS], beats: 0.5 });
        assert!(near(1.0).is_some_and(|v| (v - 1.0).abs() < 1e-3), "a morph of half a beat at 140 BPM gets there");
        assert_eq!(engine.status.watch(0), None, "the generator isn't mapped: nothing published for it");
        assert_eq!(engine.status.clock()[0], 140.0);
    }

    #[test]
    fn the_edited_graphs_nodes_are_timed_once_the_gpu_is_done_with_them() {
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        let device = engine.device();
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            eprintln!("no timestamps on this GPU: skipped");
            return;
        }
        // a software GPU (a CI runner's WARP) stamps a frame's passes all at its end: no
        // node's own time to check
        if device.adapter_info().device_type == wgpu::DeviceType::Cpu {
            eprintln!("a software GPU: skipped");
            return;
        }
        // two dear pictures and a cheap one side by side, blended: the GPU draws them at once
        let program = |code: &str| Program::new(device, ShaderNode::parse(code).unwrap()).unwrap();
        let builtin = |id: &str| BUILTINS.iter().find(|b| b.0 == id).unwrap().1;
        let beams = crate::PRESETS.iter().find(|p| p.0 == "v_beams").unwrap().1;
        let nodes = [NodeSpec { program: 0, inputs: vec![] }, NodeSpec { program: 1, inputs: vec![] }, NodeSpec { program: 0, inputs: vec![] }, NodeSpec { program: 2, inputs: vec![Some(0), Some(1), Some(2)] }];
        let graph = |output| {
            let programs = vec![program(beams), program(builtin("gradient")), program(builtin("blend"))];
            let runner = Runner::new(device, &programs, &nodes, &[], [1920, 1080], engine.wave_texture()).unwrap();
            for (n, spec) in nodes.iter().enumerate() {
                runner.set_params(engine.queue(), &programs, n, &programs[spec.program].node.values(|_| None));
            }
            let mods = nodes.iter().map(|n| Modulator::new(&programs[n.program].node, &[], Vec::new())).collect();
            Box::new(Graph { ids: Vec::new(), programs, runner, output, mods, macros: Macros::default(), signals: Vec::new(), probes: Vec::new(), media: Vec::new(), lists: Vec::new(), lines: Vec::new(), lazy: Vec::new(), under: None })
        };
        // resolved in the frame that took them, Metal gave the blend's end as the frame before
        // left it, before its start (it cost nothing); and stamped as their vertices start, all
        // at once, the spans scaled down alike made the blend cost as much as a V Beams
        for (key, output) in [(1, None), (2, Some(3))] {
            engine.send(Command::Install { key, graph: graph(output) });
            engine.send(Command::Edit(key));
            let deadline = Instant::now() + Duration::from_secs(5);
            while engine.status.costed.load(Relaxed) != key && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(engine.status.costed.load(Relaxed), key, "the edited graph timed within 5 s");
            for _ in 0..3 {
                let ms: Vec<f32> = engine.status.costs.0[..4].iter().map(|c| f32::from_bits(c.load(Relaxed))).collect();
                assert!(ms.iter().all(|ms| *ms > 0.0 && *ms < 100.0), "each node costs something: {ms:?} ms");
                assert!(ms[1].max(ms[3]) < ms[0].min(ms[2]), "the gradient and the blend cost less than a V Beams: {ms:?} ms");
                std::thread::sleep(TIMING_EVERY);
            }
        }
    }

    /// A graph of one Gradient node in one flat color (display values).
    fn flat(engine: &Engine, rgb: [f32; 3]) -> Box<Graph> {
        let device = engine.device();
        let program = Program::new(device, ShaderNode::parse(BUILTINS.iter().find(|b| b.0 == "gradient").unwrap().1).unwrap()).unwrap();
        let values = program.node.values(|p| p.starts_with("color").then_some([rgb[0], rgb[1], rgb[2], 1.0]));
        let runner = Runner::new(device, std::slice::from_ref(&program), &[NodeSpec { program: 0, inputs: vec![] }], &[], [64, 36], engine.wave_texture()).unwrap();
        runner.set_params(engine.queue(), std::slice::from_ref(&program), 0, &values);
        let mods = vec![Modulator::new(&program.node, &values, Vec::new())];
        Box::new(Graph {
            ids: Vec::new(),
            programs: vec![program],
            runner,
            output: Some(0),
            mods,
            macros: Macros::default(),
            signals: Vec::new(),
            probes: Vec::new(),
            media: Vec::new(),
            lists: Vec::new(),
            lines: Vec::new(),
            lazy: Vec::new(),
            under: None,
        })
    }

    /// The newest preview's average red and blue (0..255), waiting up to 2 s for one.
    fn red_blue(engine: &Engine) -> Option<[f32; 2]> {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut seen = None;
        while seen.is_none() && Instant::now() < deadline {
            engine.take_preview(|px| {
                let n = (px.len() / 4) as f32;
                let sum = |c: usize| px.iter().skip(c).step_by(4).map(|&v| f32::from(v)).sum::<f32>() / n;
                seen = Some([sum(0), sum(2)]);
            });
            std::thread::sleep(Duration::from_millis(5));
        }
        seen
    }

    /// The bytes of `target` (8 bits a channel, its rows a multiple of 256 bytes as copies want) once `encoder`'s work is done.
    fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, mut encoder: wgpu::CommandEncoder, target: &wgpu::Texture) -> Vec<u8> {
        let (w, h) = (target.width(), target.height());
        let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(w * h * 4), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None };
        encoder.copy_texture_to_buffer(target.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout }, target.size());
        queue.submit([encoder.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |r| r.expect("map"));
        device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        buffer.slice(..).get_mapped_range().expect("mapped").to_vec()
    }

    #[test]
    fn the_test_pattern_marks_the_edge_and_the_middle_and_shows_its_bars() {
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        let (device, queue) = (engine.device(), engine.queue());
        let [w, h] = [320u32, 180];
        let target = crate::gpu::texture2d(device, None, [w, h], wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, 1);
        let black = crate::gpu::texture(device, [1, 1]);
        let mut encoder = device.create_command_encoder(&Default::default());
        Blit::new(device, wgpu::TextureFormat::Rgba8Unorm).draw(device, queue, &mut encoder, [&black, &black], (0.0, PATTERN), &target.create_view(&Default::default()), None);
        let data = read_back(device, queue, encoder, &target);
        let at = |x: u32, y: u32| -> [u8; 3] { data[((y * w + x) * 4) as usize..][..3].try_into().unwrap() };
        let cyan = |p: [u8; 3]| p[0] < 80 && p[1] > 180 && p[2] > 200;
        assert!(cyan(at(0, 90)) && cyan(at(319, 90)) && cyan(at(160, 0)), "the edge: {:?}", at(0, 90));
        assert!(cyan(at(160, 90)), "the middle: {:?}", at(160, 90));
        assert_eq!(at(103, 119), [255, 255, 255], "the first bar is white");
        assert_eq!(at(119, 119), [255, 255, 0], "the second is yellow");
    }

    #[test]
    fn the_master_speed_bends_the_looks_time_and_never_jumps_it() {
        let delta = 1.0 / 60.0;
        let mut time = 10.0;
        for speed in [1.0, 4.0, 0.0, 0.5, 9.0, -2.0, 1.0] {
            let next = advance(time, delta, speed);
            assert!(next >= time && next - time <= f64::from(delta * velo_core::MAX_SPEED), "speed {speed}: {time} to {next}");
            time = next;
        }
        assert_eq!(advance(time, delta, 0.0), time, "0 holds it");
        assert!((advance(0.0, delta, 0.5) - f64::from(delta) / 2.0).abs() < 1e-9, "half speed, half the step");
    }

    #[test]
    fn luma_brings_the_light_in_first_and_dissolve_turns_each_pixel_once() {
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        let (device, queue) = (engine.device(), engine.queue());
        // 64 px: a row copied out is 256 bytes, as copies want
        let [w, h] = [64u32, 16];
        let rgba = |usage| crate::gpu::texture2d(device, None, [w, h], wgpu::TextureFormat::Rgba8Unorm, usage, 1);
        // the old scene black, the new one white on its left half and a dark gray on its right
        let old = crate::gpu::texture(device, [1, 1]);
        let new = rgba(wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        let texels: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [255; 4] } else { [64, 64, 64, 255] }).collect();
        queue.write_texture(new.as_image_copy(), &texels, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None }, new.size());
        let new = new.create_view(&Default::default());
        // each pixel's red, `mix` of the way through `transition`
        let shown = |transition: Transition, mix: f32| {
            let target = rgba(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            let style = Transition::ALL.iter().position(|x| *x == transition).unwrap() as f32;
            let mut encoder = device.create_command_encoder(&Default::default());
            Blit::new(device, wgpu::TextureFormat::Rgba8Unorm).draw(device, queue, &mut encoder, [&old, &new], (mix, style), &target.create_view(&Default::default()), None);
            read_back(device, queue, encoder, &target).into_iter().step_by(4).collect::<Vec<u8>>()
        };
        let [white, gray] = [(8 * w + 8) as usize, (8 * w + 56) as usize];
        let half = shown(Transition::Luma, 0.5);
        assert_eq!((half[white], half[gray]), (255, 0), "halfway the white is in, the gray not yet");
        let end = shown(Transition::Luma, 1.0);
        assert_eq!((end[white], end[gray]), (255, 64), "at the end all of it");
        // Dissolve over the white half: about half of it in halfway, no pixel going back out
        let left: Vec<usize> = (0..h).flat_map(|y| (0..w / 2).map(move |x| (y * w + x) as usize)).collect();
        let [early, mid, late] = [0.4, 0.5, 0.6].map(|k| shown(Transition::Dissolve, k));
        let lit = left.iter().filter(|&&i| mid[i] >= 128).count();
        assert!((left.len() / 4..left.len() * 3 / 4).contains(&lit), "{lit} of {} in halfway", left.len());
        assert!(left.iter().all(|&i| early[i] <= mid[i] && mid[i] <= late[i]), "each pixel turns once");
        assert!(shown(Transition::Dissolve, 0.0).iter().all(|&r| r == 0) && shown(Transition::Dissolve, 1.0)[white] == 255, "from the old to the new");
    }

    #[test]
    fn an_output_shows_its_crop_turned() {
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        let (device, queue) = (engine.device(), engine.queue());
        // a picture white on its left half, black on its right
        let rgba = |format, [w, h]: [u32; 2], usage| crate::gpu::texture2d(device, None, [w, h], format, usage, 1);
        let picture = rgba(wgpu::TextureFormat::Rgba8Unorm, [8, 4], wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        let texels: Vec<u8> = (0..32).flat_map(|i| if i % 8 < 4 { [255; 4] } else { [0, 0, 0, 255] }).collect();
        queue.write_texture(picture.as_image_copy(), &texels, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(32), rows_per_image: None }, picture.size());
        let picture = picture.create_view(&Default::default());
        // 64 px: a row copied out is 256 bytes, as copies want
        let [w, h] = [64u32, 16];
        let shown = |crop: [f32; 4], turn: u8| {
            let target = rgba(wgpu::TextureFormat::Rgba8Unorm, [w, h], wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            let mut blit = Blit::new(device, wgpu::TextureFormat::Rgba8Unorm);
            blit.place = crate::Projection { crop, turn, ..Default::default() }.place();
            let mut encoder = device.create_command_encoder(&Default::default());
            blit.draw(device, queue, &mut encoder, [&picture, &picture], (0.0, 1.0), &target.create_view(&Default::default()), None);
            let data = read_back(device, queue, encoder, &target);
            move |x: u32, y: u32| data[((y * w + x) * 4) as usize]
        };
        let whole = crate::projection::WHOLE;
        assert_eq!(shown([0.5, 0.0, 0.5, 1.0], 0)(32, 8), 0, "the right half: black");
        assert_eq!(shown([0.0, 0.0, 0.5, 1.0], 0)(32, 8), 255, "the left half: white");
        let upside_down = shown(whole, 2);
        assert_eq!((upside_down(8, 8), upside_down(56, 8)), (0, 255), "half a turn: white on the right");
        let quarter = shown(whole, 1);
        assert_eq!((quarter(32, 2), quarter(32, 14)), (255, 0), "a quarter turn clockwise: the left on top");
    }

    #[test]
    fn an_eight_bit_output_is_dithered_anew_each_frame_its_level_kept_and_black_left_black() {
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        let (device, queue) = (engine.device(), engine.queue());
        // 64 px: a row copied out is 256 bytes, as copies want
        let [w, h] = [64u32, 16];
        let mut blit = Blit::new(device, wgpu::TextureFormat::Rgba8Unorm);
        // a flat picture `level` steps of 8 bits up (in the working format, between them), as shown
        let mut shown = |level: f64, frame: Option<u64>| {
            let picture = crate::gpu::texture(device, [w, h]);
            let target = crate::gpu::texture2d(device, None, [w, h], wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, 1);
            let mut encoder = device.create_command_encoder(&Default::default());
            let v = level / 255.0;
            crate::gpu::pass(&mut encoder, None, &picture, wgpu::LoadOp::Clear(wgpu::Color { r: v, g: v, b: v, a: 1.0 }));
            blit.dither = frame;
            blit.draw(device, queue, &mut encoder, [&picture, &picture], (0.0, 1.0), &target.create_view(&Default::default()), None);
            read_back(device, queue, encoder, &target).into_iter().step_by(4).collect::<Vec<u8>>()
        };
        assert!(shown(10.4, None).iter().all(|&v| v == 10), "undithered: all one step, the band");
        let dark = shown(10.4, Some(1));
        let mean = dark.iter().map(|&v| f64::from(v)).sum::<f64>() / dark.len() as f64;
        assert!(dark.iter().all(|v| (9..=12).contains(v)) && dark.iter().any(|&v| v != dark[0]), "a step either way: {dark:?}");
        assert!((mean - 10.4).abs() < 0.1, "on average the level between the steps: {mean}");
        assert_ne!(shown(10.4, Some(2)), dark, "a new pattern the next frame");
        assert!(shown(0.0, Some(1)).iter().all(|&v| v == 0), "black stays black");
    }

    #[test]
    fn a_pinned_output_lands_in_its_quad_with_its_masks_black() {
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        let (device, queue) = (engine.device(), engine.queue());
        let [w, h] = [256u32, 128];
        let target = crate::gpu::texture2d(device, None, [w, h], wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, 1);
        let mut warp = Warp::new(device, wgpu::TextureFormat::Rgba8Unorm);
        warp.fit(device, [w, h]);
        let mut encoder = device.create_command_encoder(&Default::default());
        // a white picture
        crate::gpu::pass(&mut encoder, None, warp.frame.as_ref().unwrap(), wgpu::LoadOp::Clear(wgpu::Color::WHITE));
        // its right edge pulled in to the middle, a square mask on its left
        let projection = crate::Projection { corners: [[0.0, 0.0], [0.5, 0.0], [0.5, 1.0], [0.0, 1.0]], masks: vec![vec![[0.1, 0.4], [0.2, 0.4], [0.2, 0.6], [0.1, 0.6]]], ..Default::default() };
        warp.draw(device, queue, &mut encoder, &projection, None, &target.create_view(&Default::default()));
        let data = read_back(device, queue, encoder, &target);
        let at = |x: u32, y: u32| data[((y * w + x) * 4) as usize];
        assert_eq!(at(90, 64), 255, "inside the quad");
        assert_eq!(at(192, 64), 0, "past it, black");
        assert_eq!(at(38, 64), 0, "under the mask, black");
    }

    #[test]
    fn a_flat_grid_draws_the_picture_as_it_is_and_overlapping_edges_add_up() {
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        let (device, queue) = (engine.device(), engine.queue());
        // 64 px: a row copied out is 256 bytes, as copies want
        let [w, h] = [64u32, 32];
        let rgba = |usage| crate::gpu::texture2d(device, None, [w, h], wgpu::TextureFormat::Rgba8Unorm, usage, 1);
        // a picture with a color of its own in every pixel
        let picture = rgba(wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        let texels: Vec<u8> = (0..w * h).flat_map(|i| [(i % w * 4) as u8, (i / w * 8) as u8, 255 - (i % 7 * 30) as u8, 255]).collect();
        queue.write_texture(picture.as_image_copy(), &texels, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None }, picture.size());
        let picture = picture.create_view(&Default::default());
        let white = rgba(wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        queue.write_texture(white.as_image_copy(), &vec![255; (w * h * 4) as usize], wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None }, white.size());
        let white = white.create_view(&Default::default());
        let mut warp = Warp::new(device, wgpu::TextureFormat::Rgba8Unorm);
        warp.fit(device, [w, h]);
        let blit = Blit::new(device, wgpu::TextureFormat::Rgba8Unorm);
        // the picture as the output shows it: straight, or through the warp
        let shown = |src: &wgpu::TextureView, projection: Option<crate::Projection>, guides: Option<Option<usize>>| {
            let target = rgba(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            let view = target.create_view(&Default::default());
            let mut encoder = device.create_command_encoder(&Default::default());
            match &projection {
                Some(p) => {
                    warp.blit.draw(device, queue, &mut encoder, [src, src], (0.0, 1.0), warp.frame.as_ref().unwrap(), None);
                    warp.draw(device, queue, &mut encoder, p, guides, &view);
                }
                None => blit.draw(device, queue, &mut encoder, [src, src], (0.0, 1.0), &view, None),
            }
            read_back(device, queue, encoder, &target)
        };
        let straight = shown(&picture, None, None);
        assert_eq!(shown(&picture, Some(crate::Projection::default()), None), straight, "a flat grid, square: the picture as it is, pixel for pixel");
        let mut bent = crate::Projection::default();
        bent.grid[4] = [0.6, 0.5];
        assert_ne!(shown(&picture, Some(bent), None), straight, "its middle pulled right");
        // adjusting: a handle on the grid's middle, the picture as it was away from the lines
        let adjusting = shown(&picture, Some(crate::Projection::default()), Some(None));
        let px = |data: &[u8], x: u32, y: u32| data[((y * w + x) * 4) as usize..][..4].to_vec();
        assert_eq!((px(&adjusting, 32, 16), px(&adjusting, 12, 8)), (vec![255; 4], px(&straight, 12, 8)));
        // two projectors overlapping by half: the left fades out over its right half as the right
        // fades in over its left half, and their light (gamma 2.2) adds up to one all across
        let left = shown(&white, Some(crate::Projection { blend: [0.0, 0.5, 0.0, 0.0], ..Default::default() }), None);
        let right = shown(&white, Some(crate::Projection { blend: [0.5, 0.0, 0.0, 0.0], ..Default::default() }), None);
        let light = |v: u8| (f32::from(v) / 255.0).powf(2.2);
        let at = |data: &[u8], x: u32| data[((16 * w + x) * 4) as usize];
        assert_eq!((at(&left, 0), at(&left, 31), at(&right, 63)), (255, 255, 255), "untouched outside the fade");
        for x in 32..64 {
            let sum = light(at(&left, x)) + light(at(&right, x - 32));
            assert!((sum - 1.0).abs() < 0.03, "at {x}: {sum}");
        }
        assert!(at(&left, 63) < 40 && at(&right, 0) < 40, "nearly black at the far edges");
    }

    /// A layer on top built from a scene: what plays under it, its red, green and blue each
    /// moved one on (red to blue, yellow to magenta), into the Output.
    fn turned(compiler: &crate::compile::Compiler, key: u64) -> Box<Graph> {
        use serde_json::json;
        let mut s = velo_core::Session::default();
        s.run("scene.add", json!({})).unwrap();
        for kind in [velo_core::LIVE, velo_core::SHADER_FX, velo_core::OUTPUT] {
            s.run("node.add", json!({ "kind": kind })).unwrap();
        }
        let mut scene = s.active().unwrap().clone();
        let ids: Vec<String> = scene.nodes.iter().map(|n| n.id.clone()).collect();
        scene.edges = vec![velo_core::Edge { from: (ids[0].clone(), 0), to: (ids[1].clone(), 0) }, velo_core::Edge { from: (ids[1].clone(), 0), to: (ids[2].clone(), 0) }];
        scene.nodes[0].media = Some(velo_core::LIVE_PROGRAM.into());
        scene.nodes[1].code =
            Some("/*{ \"name\": \"Turn\", \"category\": \"effect\", \"inputs\": [{ \"id\": \"src\", \"type\": \"texture\" }] }*/\nfn main_image(uv: vec2f, px: vec2f) -> vec4f { return vec4f(textureSample(src, smp, uv).gbr, 1.0); }".into());
        scene.layer = Layer::Top;
        compiler.build(key, scene, [64, 36]);
        let built = compiler.built.recv_timeout(Duration::from_secs(20)).expect("a build").1.expect("it compiles");
        assert!(built.errors.is_empty() && built.graph.under.is_some(), "built with the picture under it: {:?}", built.errors);
        built.graph
    }

    #[test]
    fn a_glance_is_what_goes_out_and_black_in_a_blackout() {
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        engine.send(Command::Install { key: 1, graph: flat(&engine, [1.0, 0.0, 0.0]) });
        engine.send(Command::Launch { scene: 1, transition: Transition::Cut, duration_beats: 0.0, quantize: Quantize::Off });
        let glance = engine.glance();
        let wait = |red: u8| {
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut seen = Vec::new();
            while !seen.as_chunks::<4>().0.first().is_some_and(|p: &[u8; 4]| p[0].abs_diff(red) < 3) {
                assert!(Instant::now() < deadline, "red {red} within 20 s: {:?}", seen.get(..4));
                glance.take(|rgba| seen = rgba.to_vec());
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(seen.len(), (GLANCE[0] * GLANCE[1] * 4) as usize);
            assert!(seen.as_chunks::<4>().0.iter().all(|p| p[0].abs_diff(red) < 3 && p[1] < 3 && p[2] < 3));
        };
        wait(255);
        engine.send(Command::Blackout(true));
        wait(0);
    }

    #[test]
    fn a_layer_on_top_processes_what_plays_under_it() {
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        let compiler = crate::compile::Compiler::new(engine.device().clone(), engine.queue().clone(), engine.wave_texture().clone());
        let (yellow, first, second) = (1, 2, 3);
        engine.send(Command::Install { key: yellow, graph: flat(&engine, [1.0, 1.0, 0.0]) });
        engine.send(Command::Install { key: first, graph: turned(&compiler, first) });
        engine.send(Command::Install { key: second, graph: turned(&compiler, second) });
        engine.send(Command::Launch { scene: yellow, transition: Transition::Cut, duration_beats: 0.0, quantize: Quantize::Off });
        let wait = |what: &str, ok: &dyn Fn([f32; 2]) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut seen = None;
            while !seen.is_some_and(ok) {
                assert!(Instant::now() < deadline, "{what} within 5 s: red and blue {seen:?}");
                seen = red_blue(&engine);
            }
        };
        wait("the program yellow", &|[r, b]| r > 250.0 && b < 5.0);
        // the layer on, blend Over: the picture under it turned, in its place, once its fade is through
        engine.send(Command::Layers(vec![(first, Layer::Top, LayerBlend::Over, 1.0)]));
        let part_way = std::cell::Cell::new(false);
        wait("yellow turned magenta", &|[r, b]| {
            part_way.set(part_way.get() || (b > 20.0 && b < 235.0));
            r > 250.0 && b > 250.0
        });
        assert!(part_way.get(), "it fades in: a picture part of the way was seen");
        // a second one over it reads the first's picture, not the scene's: turned twice
        engine.send(Command::Layers(vec![(first, Layer::Top, LayerBlend::Over, 1.0), (second, Layer::Top, LayerBlend::Over, 1.0)]));
        wait("magenta turned cyan", &|[r, b]| r < 5.0 && b > 250.0);
        // the second at nothing: what the first makes of it, alone
        engine.send(Command::Layers(vec![(first, Layer::Top, LayerBlend::Over, 1.0), (second, Layer::Top, LayerBlend::Over, 0.0)]));
        wait("magenta again", &|[r, b]| r > 250.0 && b > 250.0);
        // both off: the scene as it is, and nothing left of them
        engine.send(Command::Layers(Vec::new()));
        wait("yellow again", &|[r, b]| r > 250.0 && b < 5.0);
        // off but edited: its preview shows what it would do to the program, which stays as it is
        engine.send(Command::Edit(first));
        wait("the preview magenta", &|[r, b]| r > 250.0 && b > 250.0);
        engine.send(Command::Edit(0));
        wait("the program still yellow", &|[r, b]| r > 250.0 && b < 5.0);
        // launched as the scene it has nothing under it: black, not what it last read
        engine.send(Command::Launch { scene: first, transition: Transition::Cut, duration_beats: 0.0, quantize: Quantize::Off });
        wait("black", &|[r, b]| r < 5.0 && b < 5.0);
    }

    #[test]
    fn a_projectors_lag_draws_the_clock_ahead_and_leaves_the_downbeat_where_it_was() {
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        // 120 BPM, the downbeat now: two beats a second from here
        engine.send(Command::Tempo(120.0));
        let downbeat = Instant::now();
        engine.send(Command::Resync(downbeat));
        // what the last frame drew, against where the music is: a slow machine (a CI runner
        // drawing in software) is a frame or more behind, so only the change is measured
        let ahead_after = |wait: u64| {
            std::thread::sleep(Duration::from_millis(wait));
            f64::from_bits(engine.status.beats.load(Relaxed)) - downbeat.elapsed().as_secs_f64() * 2.0
        };
        let before = ahead_after(400);
        assert!(before < 0.05, "no lag: the clock never ahead of the music ({before:.3} beats)");
        // a quarter second of lag: half a beat ahead, the downbeat unmoved
        engine.send(Command::Lead(0.25));
        let ahead = ahead_after(400) - before;
        assert!((ahead - 0.5).abs() < 0.25, "a quarter second of lag: half a beat ahead ({ahead:.3} beats)");
        // more than the most is the most
        engine.send(Command::Lead(5.0));
        let most = ahead_after(300) - before;
        assert!((most - 2.0 * f64::from(MAX_LEAD)).abs() < 0.25 && most < 1.0, "held at the most ({most:.3} beats)");
    }

    #[test]
    fn a_shared_beat_kick_moves_the_live_scene_and_a_layer_in_the_same_frame() {
        use serde_json::json;
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        // the shared signals: a Beat Kick on the bass, falling over two seconds
        let mut s = velo_core::Session::default();
        s.run("scene.add", json!({})).unwrap();
        s.run("node.add", json!({ "scene": velo_core::SHARED, "kind": velo_core::BEAT_KICK })).unwrap();
        let kick = s.project.shared.nodes[0].id.clone();
        for (param, value) in [("release_ms", 2000.0), ("threshold", 0.0)] {
            s.run("node.set_param", json!({ "scene": velo_core::SHARED, "node": kick, "param": param, "value": value })).unwrap();
        }
        let (signals, keys) = crate::signal::plan_shared(&s.project.shared);
        // red going out, blue a layer added on top: each one's opacity pulled down by the kick
        let dip = velo_core::Mapping { param: "opacity".into(), source: velo_core::shared_key(&kick, 0), amount: -1.0, attack_ms: 0.0, release_ms: 0.0, invert: false };
        let (red, blue) = (1, 2);
        for (key, rgb) in [(red, [1.0, 0.0, 0.0]), (blue, [0.0, 0.0, 1.0])] {
            let mut graph = flat(&engine, rgb);
            let routes = crate::routes(&graph.programs[0].node, std::slice::from_ref(&dip), &[], &keys);
            assert_eq!(routes.len(), 1);
            graph.mods[0].set_routes(routes);
            engine.send(Command::Install { key, graph });
        }
        engine.send(Command::Shared { signals, keys });
        engine.send(Command::Launch { scene: red, transition: Transition::Cut, duration_beats: 0.0, quantize: Quantize::Off });
        engine.send(Command::Layers(vec![(blue, Layer::Top, LayerBlend::Add, 1.0)]));
        engine.send(Command::Tempo(30.0));
        engine.features.store([0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        // the layer faded in, then two beats of pictures: red is the program's, blue the layer's
        std::thread::sleep(Duration::from_millis(800));
        let (mut seen, deadline) = (Vec::new(), Instant::now() + Duration::from_secs(4));
        while Instant::now() < deadline {
            if let Some(rb) = red_blue(&engine) {
                seen.push(rb);
            }
        }
        assert!(seen.iter().all(|[r, b]| (r - b).abs() < 6.0), "the two scenes dip together, frame by frame: {seen:?}");
        assert!(seen.iter().any(|[r, _]| *r < 100.0) && seen.iter().any(|[r, _]| *r > 200.0), "and they do dip: {seen:?}");
        assert!(engine.status.shared(0) >= 0.0);
        // the kick deleted: nothing writes its slot, the mappings read 0, both full again
        engine.send(Command::Shared { signals: Vec::new(), keys: Vec::new() });
        let deadline = Instant::now() + Duration::from_secs(3);
        while !red_blue(&engine).is_some_and(|[r, b]| r > 250.0 && b > 250.0) {
            assert!(Instant::now() < deadline, "back to full red and blue within 3 s");
        }
        assert_eq!(engine.status.shared(0), 0.0);
    }

    #[test]
    fn cue_is_independent_and_the_fader_changes_program_pixels() {
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        for (key, color) in [(1, [1., 0., 0.]), (2, [0., 0., 1.])] {
            engine.send(Command::Install { key, graph: flat(&engine, color) });
        }
        engine.send(Command::Launch { scene: 1, transition: Transition::Cut, duration_beats: 0., quantize: Quantize::Off });
        let cue = engine.cue(2);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !cue.take(|rgba| {
            assert!(rgba[0] < 5 && rgba[2] > 250);
        }) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let wait = |test: fn([f32; 2]) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !red_blue(&engine).is_some_and(test) {
                assert!(Instant::now() < deadline);
            }
        };
        let mix = |amount| engine.send(Command::Mix { from: 1, to: 2, amount, style: Transition::Crossfade });
        wait(|[r, b]| r > 250. && b < 5.);
        mix(0.5);
        wait(|[r, b]| r > 80. && b > 80. && (r - b).abs() < 4.);
        assert_eq!(engine.status.live.load(Relaxed), 1);
        mix(0.);
        wait(|[r, b]| r > 250. && b < 5.);
        mix(1.);
        wait(|[r, b]| b > 250. && r < 5.);
        assert_eq!(engine.status.live.load(Relaxed), 2);
    }

    #[test]
    fn a_launch_crossfades_the_program_on_the_beat_while_the_preview_shows_the_edited_graph() {
        crate::gpu_or_skip!(Ok(engine) = Engine::start(None));
        let (red, blue, green) = (1, 2, 3);
        engine.send(Command::Install { key: red, graph: flat(&engine, [1.0, 0.0, 0.0]) });
        engine.send(Command::Install { key: blue, graph: flat(&engine, [0.0, 0.0, 1.0]) });
        engine.send(Command::Launch { scene: red, transition: Transition::Cut, duration_beats: 0.0, quantize: Quantize::Off });
        engine.send(Command::Tempo(120.0));
        let wait = |what: &str, ok: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !ok() {
                assert!(Instant::now() < deadline, "{what} within 5 s");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let status = &engine.status;
        wait("red live", &|| status.live.load(Relaxed) == red);
        // (waits on what the picture shows: a slow GPU hands frames back late)
        wait("the program red", &|| red_blue(&engine).is_some_and(|[r, b]| r > 250.0 && b < 5.0));
        // blue, crossfaded over 2 beats (1 s) from the next beat
        engine.send(Command::Launch { scene: blue, transition: Transition::Crossfade, duration_beats: 2.0, quantize: Quantize::Beat });
        wait("the launch armed or under way", &|| status.armed().is_some_and(|a| a.0 == blue) || status.fading.load(Relaxed) == red);
        wait("the crossfade", &|| status.fading.load(Relaxed) == red);
        assert_eq!(status.live.load(Relaxed), blue, "blue is live from the fade's start");
        // a picture from the middle of it: both at once
        std::thread::sleep(Duration::from_millis(400));
        let [r, b] = red_blue(&engine).unwrap();
        assert!(r > 40.0 && r < 215.0 && b > 40.0 && b < 215.0, "half red, half blue: {r} {b}");
        wait("the end of the fade", &|| status.fading.load(Relaxed) == 0);
        wait("the program blue", &|| red_blue(&engine).is_some_and(|[r, b]| r < 5.0 && b > 250.0));
        // editing another scene: the preview shows it, the program stays blue
        engine.send(Command::Install { key: green, graph: flat(&engine, [0.0, 1.0, 0.0]) });
        engine.send(Command::Edit(green));
        wait("the preview the edited (green) graph", &|| red_blue(&engine).is_some_and(|[r, b]| r < 5.0 && b < 5.0));
        assert_eq!(status.live.load(Relaxed), blue);
        // a launch of a graph that isn't built yet waits for it
        engine.send(Command::Launch { scene: 9, transition: Transition::Cut, duration_beats: 0.0, quantize: Quantize::Off });
        wait("armed, building", &|| status.armed() == Some((9, 0.0)));
        assert_eq!(status.live.load(Relaxed), blue, "still blue while it builds");
        engine.send(Command::Install { key: 9, graph: flat(&engine, [1.0, 1.0, 1.0]) });
        wait("the launch once built", &|| status.live.load(Relaxed) == 9);
    }
}
