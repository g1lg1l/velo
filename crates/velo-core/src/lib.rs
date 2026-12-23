//! Velo core: the project model and the operator system.
//! From Ravune (bd10814), trimmed for Velo.
//!
//! Pure data: no GPU, no audio, no UI. Every edit goes through an [`Operator`], so the
//! UI, keymaps, the command palette and (later) MIDI, scripts and agents share one undoable API.

mod lights;
mod ops;
mod sequence;
#[cfg(test)]
mod tests;

pub use lights::{Channel, LAST_UNIVERSE, LIGHTS, Light, UNIVERSE, channels};
pub use ops::{OPERATORS, Operator, find};
pub use sequence::{REPEATS, Repeat, STEP_BARS, STEPS, Sequence, Soundtrack, Step};

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

// ---------------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    Linear,
    /// Knob travel is logarithmic (sizes, frequencies, times).
    Log,
    /// Integer steps.
    Steps,
}

/// A parameter's range and how a knob shows it.
#[derive(Debug)]
pub struct ParamInfo {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub curve: Curve,
    pub unit: &'static str,
}

impl ParamInfo {
    pub fn clamp(&self, v: f32) -> f32 {
        let v = v.clamp(self.min, self.max);
        if self.curve == Curve::Steps { v.round() } else { v }
    }

    /// Value → 0..1 knob position.
    pub fn to_norm(&self, v: f32) -> f32 {
        match self.curve {
            Curve::Log => (v / self.min).ln() / (self.max / self.min).ln(),
            _ => (v - self.min) / (self.max - self.min),
        }
        .clamp(0.0, 1.0)
    }

    /// 0..1 knob position → value.
    pub fn from_norm(&self, n: f32) -> f32 {
        let n = n.clamp(0.0, 1.0);
        self.clamp(match self.curve {
            Curve::Log => self.min * (self.max / self.min).powf(n),
            _ => self.min + n * (self.max - self.min),
        })
    }

    pub fn format(&self, v: f32) -> String {
        match self.unit {
            "onoff" => if v >= 0.5 { "On" } else { "Off" }.into(),
            // an int with named values: "|Normal|Add|Screen"
            unit if unit.starts_with('|') => unit[1..].split('|').nth(v.round().max(0.0) as usize).unwrap_or("?").into(),
            // an LFO's length: whole beats, or a fraction of one
            "beats" if v < 1.0 => format!("1/{:.0} beat", 1.0 / v.max(0.01)),
            "beats" => format!("{v:.1} beats"),
            // a count (segments, sides): whole numbers
            "" if self.curve == Curve::Steps => format!("{v:.0}"),
            // a plain amount (speed, zoom): two decimals
            "" => format!("{v:.2}"),
            "%" => format!("{:.0} %", v * 100.0),
            // an angle: its range is a whole turn, so 360° across it
            "°" => format!("{:.0}°", v * 360.0 / (self.max - self.min)),
            unit => format!("{v:.0} {unit}"),
        }
    }
}

const fn canvas_param(name: &'static str, (min, max, default): (f32, f32, f32), curve: Curve, unit: &'static str) -> ParamInfo {
    ParamInfo { name, min, max, default, curve, unit }
}

/// The most pixels a canvas takes (4096 × 2304, a little over 4K): every node of every scene
/// held draws a picture this big, in half floats.
pub const CANVAS_PIXELS: u64 = 4096 * 2304;

/// `width` × `height` brought down to [`CANVAS_PIXELS`] if it's more, its shape kept.
pub fn fit_canvas(width: u32, height: u32) -> (u32, u32) {
    let pixels = u64::from(width) * u64::from(height);
    if pixels <= CANVAS_PIXELS {
        return (width, height);
    }
    let k = (CANVAS_PIXELS as f64 / pixels as f64).sqrt();
    (((f64::from(width) * k) as u32).max(16), ((f64::from(height) * k) as u32).max(16))
}

/// The canvas' width, height and frame rate, in that order (`project.set_canvas` clamps to them).
pub const CANVAS: [ParamInfo; 3] = [canvas_param("Width", (16.0, 8192.0, 1920.0), Curve::Log, "px"), canvas_param("Height", (16.0, 8192.0, 1080.0), Curve::Log, "px"), canvas_param("Frame rate", (1.0, 240.0, 60.0), Curve::Steps, "fps")];

// ---------------------------------------------------------------------------
// Project
// ---------------------------------------------------------------------------

/// The project file format: bumped, with a migration, whenever saved files change shape.
pub const FORMAT: u32 = 9;

/// The shared signal graph's id (docs/graph.md §3): what operators name in `scene` to edit it, and
/// what a mapping's source starts with when it reads one of its outputs ("shared:n_ab12/0").
pub const SHARED: &str = "shared";

/// Everything that is saved and undoable.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub format: u32,
    pub name: String,
    pub canvas: Canvas,
    /// Shared between copies (an undo step, the saved project, a frame's snapshot): an operator
    /// copies only the scene it changes ([`Arc::make_mut`]), so a copy costs pointers and
    /// comparing copies looks inside only the scenes that differ. Saved as plain scenes.
    pub scenes: Vec<Arc<Scene>>,
    /// What controllers do (docs/control.md §2): the same for every scene.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<Binding>,
    /// Signal nodes that run once a frame for the whole show, whichever scenes render: any
    /// scene's mappings read their outputs as "shared:n_ab12/0". Kept as a scene (id [`SHARED`])
    /// so its canvas, groups and notes work as a scene's do; only its signal nodes run.
    #[serde(skip_serializing_if = "Scene::bare")]
    pub shared: Scene,
    /// The scenes as blocks played in order (docs/scenes.md §4), shared between copies as they are.
    #[serde(skip_serializing_if = "is_default")]
    pub sequence: Arc<Sequence>,
    /// The show's other timelines in their order, and the place `sequence` has among them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub timelines: Vec<Arc<Sequence>>,
    #[serde(skip_serializing_if = "is_default")]
    pub timeline: usize,
    /// The lights played with the pictures (docs/control.md §8).
    #[serde(skip_serializing_if = "is_default")]
    pub lights: Arc<Vec<Light>>,
}

impl PartialEq for Project {
    fn eq(&self, other: &Self) -> bool {
        // every field (a new one fails to compile here until it's compared)
        let Project { format, name, canvas, scenes, bindings, shared, sequence, timelines, timeline, lights } = self;
        let same = |(a, b): (&Arc<Scene>, &Arc<Scene>)| Arc::ptr_eq(a, b) || a == b;
        let scenes_same = scenes.len() == other.scenes.len() && scenes.iter().zip(&other.scenes).all(same);
        let show_same = *sequence == other.sequence && *timelines == other.timelines && *timeline == other.timeline && *lights == other.lights;
        *format == other.format && *name == other.name && *canvas == other.canvas && scenes_same && *bindings == other.bindings && *shared == other.shared && show_same
    }
}

impl Default for Project {
    fn default() -> Self {
        Self { format: FORMAT, name: "Untitled".into(), canvas: Canvas::default(), scenes: Vec::new(), bindings: Vec::new(), shared: shared_graph(), sequence: Arc::default(), timelines: Vec::new(), timeline: 0, lights: Arc::default() }
    }
}

/// An empty shared signal graph.
fn shared_graph() -> Scene {
    Scene { id: SHARED.into(), name: "Shared signals".into(), ..Default::default() }
}

/// Timelines a show holds at most.
pub const TIMELINES: usize = 64;

impl Project {
    /// The show's timelines in their order, the one open among them.
    pub fn all_timelines(&self) -> impl Iterator<Item = &Arc<Sequence>> {
        let (before, after) = self.timelines.split_at(self.timeline.min(self.timelines.len()));
        before.iter().chain([&self.sequence]).chain(after)
    }

    /// The timelines in their order as given, `open` the one open.
    fn set_timelines(&mut self, mut all: Vec<Arc<Sequence>>, open: usize) {
        self.timeline = open.min(all.len().saturating_sub(1));
        self.sequence = if all.is_empty() { Arc::default() } else { all.remove(self.timeline) };
        self.timelines = all;
    }

    /// A file of an older format brought to this one. 1 → 2: a mapping of a shared source
    /// ("kick") comes from the scene's Audio In or Beat node, added where there's none. 2 → 3:
    /// a Grid isn't an output any more, so where one went out it now feeds the Output node.
    /// 4 → 5: nothing to change. A binding's control may now be a key, which a format-4 Velo
    /// has no name for: it refuses the file (by its number, or at the key) and never misreads it.
    /// 5 → 6: nothing to change either. A project may now hold a shared signal graph and mappings
    /// reading it ("shared:n_ab12/0"): a format-5 Velo refuses the file by its number.
    /// 6 → 7: nothing to change. A scene may now hold Shared nodes, each linked to an output of
    /// the shared signal graph ([`Node::link`]): a format-6 Velo refuses the file by its number.
    /// 7 → 8: nothing to change. A binding may now be Momentary, or have an OSC address for its
    /// control: a format-7 Velo refuses the file by its number.
    pub fn migrate(&mut self) {
        // whatever a hand-edited file calls it, the shared graph is the shared graph
        (self.shared.id, self.shared.name) = (SHARED.into(), shared_graph().name);
        // a hand-edited canvas inside what the GPU can draw
        let c = &mut self.canvas;
        for (field, info) in [(&mut c.width, &CANVAS[0]), (&mut c.height, &CANVAS[1]), (&mut c.fps, &CANVAS[2])] {
            *field = info.clamp(*field as f32).round() as u32;
        }
        (c.width, c.height) = fit_canvas(c.width, c.height);
        for q in self.timelines.iter_mut().chain([&mut self.sequence]) {
            if **q != Sequence::default() {
                *q = Arc::new((**q).clone().mended(&self.scenes));
            }
        }
        self.timelines.truncate(TIMELINES - 1);
        self.timeline = self.timeline.min(self.timelines.len());
        if !self.lights.is_empty() {
            self.lights = Arc::new(self.lights.iter().cloned().filter_map(|l| l.check().ok()).take(LIGHTS).collect());
        }
        if self.format < 2 {
            for c in 0..self.scenes.len() {
                for n in 0..self.scenes[c].nodes.len() {
                    for m in 0..self.scenes[c].nodes[n].mappings.len() {
                        let source = self.scenes[c].nodes[n].mappings[m].source.clone();
                        if let Some(key) = ops::signal_source(self, c, &source) {
                            Arc::make_mut(&mut self.scenes[c]).nodes[n].mappings[m].source = key;
                        }
                    }
                }
            }
        }
        if self.format < 3 {
            for scene in &mut self.scenes {
                ops::grid_out(Arc::make_mut(scene));
            }
        }
        if self.format < 4 {
            for scene in &mut self.scenes {
                ops::shader_fx(Arc::make_mut(scene));
            }
        }
        self.format = self.format.max(FORMAT);
    }

    /// A scene by its id; [`SHARED`] names the shared signal graph.
    pub fn scene(&self, id: &str) -> Option<&Scene> {
        if id == SHARED {
            return Some(&self.shared);
        }
        self.scenes.iter().find(|s| s.id == id).map(Arc::as_ref)
    }

    /// Every graph of the project: the scenes, then the shared signal graph (node ids are unique
    /// across all of them).
    pub fn graphs(&self) -> impl Iterator<Item = &Scene> {
        self.scenes.iter().map(Arc::as_ref).chain(std::iter::once(&self.shared))
    }

    /// The binding that moves or fires `target`, if any.
    pub fn binding(&self, target: &Target) -> Option<&Binding> {
        self.bindings.iter().find(|b| b.target == *target)
    }
}

/// What every output renders: its size in pixels and frames per second.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Default for Canvas {
    fn default() -> Self {
        Self { width: 1920, height: 1080, fps: 60 }
    }
}

/// One look you can launch: one graph of nodes (docs/graph.md), its eight macros and their
/// variations (docs/scenes.md §2).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    /// Stable id ("s_7Kq2"): what mappings, bindings and OSC point at, so renaming and
    /// reordering never break them.
    pub id: String,
    pub name: String,
    /// Files from before the node canvas have neither: they load as empty graphs.
    #[serde(default)]
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub edges: Vec<Edge>,
    /// How it goes out when launched (files from before launching load with the defaults).
    #[serde(default)]
    pub launch: Launch,
    /// What a controller's eight knobs drive in this scene (files from before macros load
    /// with eight unnamed ones at 0, driving nothing).
    #[serde(default, skip_serializing_if = "untouched")]
    pub macros: [Macro; MACROS],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variations: Vec<Variation>,
    /// An emoji shown before its name (none: its number alone).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// Cables tied into bundles on its canvas.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ties: Vec<Tie>,
    /// Nodes framed together under a name on its canvas, and the words written on it: nothing
    /// to the picture, a way to keep a big graph in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    /// A layer shows over or under whichever scene goes out, combined with it as `blend` says;
    /// launching one switches it on or off.
    #[serde(default, skip_serializing_if = "is_default")]
    pub layer: Layer,
    #[serde(default, skip_serializing_if = "is_default")]
    pub blend: LayerBlend,
    /// How much of a layer shows, 0 to 1; none, all of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    /// Left out of the autopilot's turns (a layer always is).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual: bool,
    /// What the autopilot puts out while the music is silent (one scene at most), back to where
    /// it was when the music returns; it takes no turns of its own. An older Velo skips it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub silence: bool,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// What a scene is to the show (docs/scenes.md §3, Layers): one launched like the others, or a layer
/// always over or under whichever of them goes out (a title, a logo, a background).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layer {
    #[default]
    Scene,
    Top,
    Bottom,
}

/// How a layer and what's under it go together: the upper one over the lower through its
/// transparency, or added, screened (lights on black) or multiplied (darks on white).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayerBlend {
    Over,
    Add,
    #[default]
    Screen,
    Multiply,
}

impl LayerBlend {
    pub const ALL: [LayerBlend; 4] = [LayerBlend::Over, LayerBlend::Add, LayerBlend::Screen, LayerBlend::Multiply];
}

// ---------------------------------------------------------------------------
// Macros and variations (docs/scenes.md §2): the controller surface that stays put across
// scenes; each scene decides what its macros move. From Ravune (03cb268), adapted for Velo.
// ---------------------------------------------------------------------------

/// Macros per scene: what a controller's eight knobs drive.
pub const MACROS: usize = 8;
/// Variations a scene keeps at most (A to H).
pub const VARIATIONS: usize = 8;

/// One of a scene's macro knobs: at `value` (0..1) each target sits that far from its `min`
/// to its `max`. The engine applies it as the parameter's base; mappings add on top.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Macro {
    /// Empty: the interface calls it "Macro n".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub value: f32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<MacroTarget>,
}

/// A parameter a macro moves, between two values in the parameter's own units (`min` above
/// `max` turns it down as the macro goes up).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MacroTarget {
    pub node: String,
    /// The shader parameter's id; a vec2's axis as "offset.x" (as mappings name them).
    pub param: String,
    pub min: f32,
    pub max: f32,
}

impl MacroTarget {
    /// The parameter's value with the macro at `v` (0..1).
    pub fn at(&self, v: f32) -> f32 {
        self.min + (self.max - self.min) * v.clamp(0.0, 1.0)
    }
}

fn untouched(macros: &[Macro; MACROS]) -> bool {
    macros.iter().all(|m| *m == Macro::default())
}

/// A snapshot of the eight macros, to recall at once or morph to over some beats.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Variation {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub macros: [f32; MACROS],
}

impl Scene {
    /// Nothing on its canvas (how an unused shared signal graph is left out of the file).
    pub fn bare(&self) -> bool {
        self.nodes.is_empty() && self.notes.is_empty() && self.groups.is_empty()
    }

    /// The macro driving a parameter (by its mapping name, "zoom" or "offset.x"), and how.
    pub fn driver(&self, node: &str, param: &str) -> Option<(usize, &MacroTarget)> {
        self.macros.iter().enumerate().find_map(|(i, m)| m.targets.iter().find(|t| t.node == node && t.param == param).map(|t| (i, t)))
    }
}

// ---------------------------------------------------------------------------
// Bindings (docs/control.md §2): a controller's knob or pad doing something. Project data, the
// same in every scene.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub control: Control,
    pub target: Target,
    pub behavior: Behavior,
}

/// Which physical control: a MIDI message on a port (by name; `None` is any port, so a
/// project moves between machines) and a channel (0..15), a key of the computer's keyboard, or
/// an OSC address of the sender's own.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Control {
    Midi {
        port: Option<String>,
        channel: u8,
        msg: MidiMsg,
    },
    /// A key pressed alone, by the name on it: "A" to "Z", "0" to "9", "F1" to "F12". It only
    /// presses, so its behavior is Trigger or Toggle.
    Key(String),
    /// An OSC address outside Velo's own `/velo/` ("/1/fader1"): its first argument is the value,
    /// 0 to 1; rising past a half is a press, falling under it a release.
    Osc(String),
}

impl Control {
    /// Whether `name` is a key a binding can have. Letters, digits and function keys only: the
    /// rest (Esc, Space, Tab, Enter, the arrows, Delete) moves around the interface.
    pub fn key_name(name: &str) -> bool {
        matches!(name.as_bytes(), [b'A'..=b'Z' | b'0'..=b'9'] | [b'F', b'1'..=b'9'] | [b'F', b'1', b'0'..=b'2'])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MidiMsg {
    /// A controller (knob, fader, a pad sending CCs).
    Cc(u8),
    /// A key or pad: note-on fires, the velocity is the value.
    Note(u8),
    /// Any program change on the channel: program n launches scene n (counted from a
    /// `LaunchScene` target's index, so `LaunchScene(0)` makes program 0 the first scene).
    ProgramChange,
    /// A 14-bit controller: CC n (0..31) the coarse half, CC n + 32 the fine one.
    Cc14(u8),
}

/// What a control does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Target {
    /// Macro n (0..7) of the scene on the output.
    Macro(u8),
    /// A node's parameter (node ids are unique in the project), by its mapping name.
    Param {
        node: String,
        param: String,
    },
    /// The scene at this index (0 is the first).
    LaunchScene(usize),
    /// The scene selected in the editor.
    LaunchSelected,
    /// Variation n (0 is A) of the scene on the output.
    Variation(usize),
    Blackout,
    Freeze,
    TapTempo,
    /// The master speed: how fast every look's time runs, 0 (still) to [`MAX_SPEED`], 1 as
    /// made. The beat clock and the music keep theirs.
    Speed,
    /// How much of a layer shows ([`Scene::opacity`]), by its scene's id.
    Layer(String),
}

/// The fastest the master speed ([`Target::Speed`]) runs the looks' time.
pub const MAX_SPEED: f32 = 4.0;

/// How a control's values become actions.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Behavior {
    /// A knob or fader sets the value along its travel.
    Absolute { takeover: Takeover },
    /// An endless encoder: each message turns the value by `step` of its travel a click, the
    /// clicks encoded as `mode` says.
    Relative { mode: RelMode, step: f32 },
    /// A press (note-on, a CC going past the middle) fires once.
    Trigger,
    /// Each press flips it (a value between its ends, blackout on and off).
    Toggle,
    /// At its top end while held, at its bottom once let go (a note-off, a note-on at 0, a CC
    /// under the middle).
    Momentary,
}

/// How an endless encoder says how far it turned (the three dialects controllers use).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelMode {
    /// 1, 2… clockwise; 127, 126… counter-clockwise.
    TwosComplement,
    /// 65, 66… clockwise; 63, 62… counter-clockwise.
    BinaryOffset,
    /// 1, 2… clockwise; 65, 66… counter-clockwise.
    SignMagnitude,
}

impl RelMode {
    pub const ALL: [RelMode; 3] = [RelMode::TwosComplement, RelMode::BinaryOffset, RelMode::SignMagnitude];

    /// The clicks a value means: positive clockwise.
    pub fn clicks(self, value: u8) -> i32 {
        let v = i32::from(value & 127);
        match self {
            RelMode::TwosComplement => {
                if v < 64 {
                    v
                } else {
                    v - 128
                }
            }
            RelMode::BinaryOffset => v - 64,
            RelMode::SignMagnitude => {
                if v < 64 {
                    v
                } else {
                    -(v - 64)
                }
            }
        }
    }

    /// The dialect a few messages from one encoder speak, if they can only be an encoder's:
    /// small steps around 0, or around 64, never a knob's travel.
    pub fn guess(values: &[u8]) -> Option<RelMode> {
        let near = |v: u8, c: i32| (i32::from(v) - c).abs() <= 4 && i32::from(v) != c;
        if values.len() < 3 {
            return None;
        }
        if values.iter().all(|&v| near(v, 0) || near(v, 128)) {
            Some(RelMode::TwosComplement)
        } else if values.iter().all(|&v| near(v, 64)) {
            Some(RelMode::BinaryOffset)
        } else {
            None
        }
    }
}

/// What a knob does when it doesn't match the value it moves (after a scene launch changed
/// the macros): `Jump` sets it at once, `Pickup` waits until the knob crosses the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Takeover {
    Jump,
    Pickup,
}

// ---------------------------------------------------------------------------
// Launching (docs/scenes.md §3). Which scene is live is the engine's state, not the document.
// ---------------------------------------------------------------------------

/// A scene's launch settings: how it replaces the live scene, and on which boundary.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Launch {
    pub transition: Transition,
    /// The crossfade's length, in beats.
    pub duration: f32,
    pub quantize: Quantize,
}

impl Default for Launch {
    fn default() -> Self {
        Self { transition: Transition::Crossfade, duration: LAUNCH_BEATS.default, quantize: Quantize::Bar }
    }
}

/// A crossfade's length: whole beats, 1 to 32.
pub const LAUNCH_BEATS: ParamInfo = canvas_param("Beats", (1.0, 32.0, 4.0), Curve::Steps, "");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Transition {
    /// The new scene replaces the old one at once.
    Cut,
    /// Both render, blended over the launch's duration.
    Crossfade,
    /// The new one sweeps in from the left, a soft edge ahead of it.
    Wipe,
    /// The old one rushes past (zooming in, fading) as the new one settles from further away.
    Zoom,
    /// Blocks of the new one break in at random, colors split, until it's whole.
    Glitch,
    /// Through white: the old one burns out, the new one comes up out of the light.
    Flash,
    /// The new one's light parts come first, its darkest last, each over a soft edge.
    Luma,
    /// Pixel by pixel, each at a moment of its own, picked by a grain that holds still.
    Dissolve,
}

impl Transition {
    /// Every one, in the order the inspector lists them.
    pub const ALL: [Transition; 8] = [Transition::Cut, Transition::Crossfade, Transition::Wipe, Transition::Zoom, Transition::Glitch, Transition::Flash, Transition::Luma, Transition::Dissolve];

    /// Its name, as the inspector shows it.
    pub fn label(self) -> &'static str {
        match self {
            Transition::Cut => "Cut",
            Transition::Crossfade => "Crossfade",
            Transition::Wipe => "Wipe",
            Transition::Zoom => "Zoom",
            Transition::Glitch => "Glitch",
            Transition::Flash => "Flash",
            Transition::Luma => "Luma",
            Transition::Dissolve => "Dissolve",
        }
    }
}

/// The boundary a launch waits for on the beat clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quantize {
    /// The next frame.
    Off,
    Beat,
    Bar,
    Bars4,
}

impl Quantize {
    pub const ALL: [Quantize; 4] = [Quantize::Off, Quantize::Beat, Quantize::Bar, Quantize::Bars4];

    /// The grid it snaps to, in beats (4/4): 0 for none.
    pub fn beats(self) -> f64 {
        match self {
            Quantize::Off => 0.0,
            Quantize::Beat => 1.0,
            Quantize::Bar => 4.0,
            Quantize::Bars4 => 16.0,
        }
    }
}

// ---------------------------------------------------------------------------
// Graph: nodes and wires (docs/graph.md). Texture ports only for now.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    /// Makes an image from nothing.
    Generator,
    /// Changes one image.
    Effect,
    /// Combines images.
    Composite,
    /// Where a scene's image leaves the graph.
    /// Routes pictures: which shows (Switch), where (Grid), in what order (Layer Stack).
    Control,
    Output,
    /// Makes a number, not an image: a source for mappings (an LFO).
    Signal,
}

impl Category {
    pub const ALL: [Category; 6] = [Category::Generator, Category::Effect, Category::Composite, Category::Control, Category::Output, Category::Signal];

    pub fn label(self) -> &'static str {
        match self {
            Category::Generator => "Generators",
            Category::Effect => "Effects",
            Category::Composite => "Composite",
            Category::Control => "Control",
            Category::Output => "Output",
            Category::Signal => "Signals",
        }
    }
}

/// What a node is: its ports, by name. The catalog is static data so the UI, files and tests
/// can reason about graphs without a GPU.
#[derive(Debug)]
pub struct NodeKind {
    /// Stable id saved in files ("velo.noise"; user shaders will be "user.…").
    pub id: &'static str,
    pub label: &'static str,
    pub category: Category,
    pub inputs: &'static [&'static str],
    pub outputs: &'static [&'static str],
}

impl NodeKind {
    /// Its group in the node menu: its category's, except that the signal nodes working on
    /// other signals (remap, count, hold, compare…) sit apart, as Logic, from the ones that
    /// make them (audio, a band of it, the section, the beat, LFOs, time, random values, a picture read).
    pub fn group(&self) -> &'static str {
        if self.id == SHARED_IN {
            return "Shared";
        }
        if self.category == Category::Signal && ![AUDIO, CLOCK, BEAT_KICK, BAND, SECTION, LFO, TIME, RANDOM, PROBE].contains(&self.id) { "Logic" } else { self.category.label() }
    }
}

const fn kind(id: &'static str, label: &'static str, category: Category, inputs: &'static [&'static str], outputs: &'static [&'static str]) -> NodeKind {
    NodeKind { id, label, category, inputs, outputs }
}

const IN: &[&str] = &["in"];
const OUT: &[&str] = &["out"];

/// Every built-in node, in the order the node menu lists them.
pub const NODE_KINDS: &[NodeKind] = &[
    kind("velo.noise", "Noise", Category::Generator, &[], OUT),
    kind("velo.gradient", "Gradient", Category::Generator, &[], OUT),
    kind("velo.shapes", "Shapes", Category::Generator, &[], OUT),
    kind("velo.waveform", "Waveform", Category::Generator, &[], OUT),
    kind(SHADER, "Shader", Category::Generator, &[], OUT),
    kind(IMAGE, "Image", Category::Generator, &[], OUT),
    kind(VIDEO, "Video", Category::Generator, &[], OUT),
    kind(LIVE, "Live", Category::Generator, &[], OUT),
    kind(MEDIA_LIST, "Media List", Category::Generator, &[], OUT),
    kind(AI_IMAGE, "AI Image", Category::Generator, &[], OUT),
    kind(TEXT, "Text", Category::Generator, &[], OUT),
    kind(TEXT_LIST, "Text List", Category::Generator, &[], OUT),
    kind(PARTICLES, "Particles", Category::Generator, &["emit", "sprite"], OUT),
    kind(MESH, "Mesh", Category::Generator, &["skin"], OUT),
    kind("velo.transform", "Transform", Category::Effect, &["in", "map"], OUT),
    kind("velo.kaleido", "Kaleido", Category::Effect, &["in", "map"], OUT),
    kind("velo.color", "Color", Category::Effect, IN, OUT),
    kind("velo.blur", "Blur", Category::Effect, IN, OUT),
    kind(FEEDBACK, "Feedback", Category::Effect, IN, OUT),
    kind("velo.displace", "Displace", Category::Effect, &["in", "map"], OUT),
    kind("velo.opacity", "Opacity", Category::Effect, IN, OUT),
    kind("velo.levels", "Levels", Category::Effect, IN, OUT),
    kind("velo.threshold", "Threshold", Category::Effect, IN, OUT),
    kind("velo.edges", "Edges", Category::Effect, IN, OUT),
    kind("velo.channels", "Channels", Category::Effect, IN, OUT),
    kind("velo.crop", "Crop", Category::Effect, IN, OUT),
    kind("velo.polar", "Polar", Category::Effect, IN, OUT),
    kind("velo.uvmap", "UV Map", Category::Effect, &["in", "map"], OUT),
    kind("velo.lookup", "Lookup", Category::Effect, &["in", "palette"], OUT),
    kind("velo.freeze", "Freeze", Category::Effect, IN, OUT),
    kind("velo.timemachine", "Time Machine", Category::Effect, &["in", "map"], OUT),
    kind("velo.key", "Key", Category::Effect, IN, OUT),
    kind("velo.lumablur", "Luma Blur", Category::Effect, &["in", "map"], OUT),
    kind(SHADER_FX, "Shader FX", Category::Effect, &["src", "map"], OUT),
    kind(BLEND, "Blend", Category::Composite, &["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p"], OUT),
    kind("velo.mask", "Mask", Category::Composite, &["in", "mask"], OUT),
    kind("velo.merge", "Merge", Category::Composite, &["r", "g", "b", "a"], OUT),
    kind(SWITCH, "Switch", Category::Control, &["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16"], OUT),
    kind(GRID, "Grid", Category::Control, &["1", "2", "3", "4", "5", "6", "7", "8"], OUT),
    kind(MAPPING, "Mapping", Category::Control, &["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16"], OUT),
    kind("velo.layers", "Layer Stack", Category::Control, &["1", "2", "3", "4", "5", "6", "7", "8"], OUT),
    kind("velo.output", "Output", Category::Output, IN, &[]),
    kind(SHARED_IN, "Shared", Category::Signal, &[], OUT),
    kind(AUDIO, "Audio In", Category::Signal, &[], &["level", "bass", "mid", "high", "kick", "snare", "hat", "melody"]),
    kind(CLOCK, "Beat", Category::Signal, &[], &["beat", "bar"]),
    kind(BEAT_KICK, "Beat Kick", Category::Signal, &["in", "trigger"], OUT),
    kind(BAND, "Band", Category::Signal, &[], OUT),
    kind(SECTION, "Section", Category::Signal, &[], &["drop", "build", "breakdown", "chill"]),
    kind(LFO, "LFO", Category::Signal, &[], OUT),
    kind(TIME, "Time", Category::Signal, &[], OUT),
    kind(RANDOM, "Random", Category::Signal, &["trigger"], OUT),
    kind(PROBE, "Probe", Category::Signal, IN, OUT),
    kind(REMAP, "Remap", Category::Signal, IN, OUT),
    kind(MATH, "Math", Category::Signal, &["a", "b"], OUT),
    kind(GAIN, "Gain", Category::Signal, IN, OUT),
    kind(ENVELOPE, "Envelope", Category::Signal, IN, OUT),
    kind(COUNTER, "Counter", Category::Signal, &["in", "reset"], OUT),
    kind(SEQUENCER, "Sequencer", Category::Signal, &[], OUT),
    kind(HOLD, "Sample & Hold", Category::Signal, &["in", "trigger"], OUT),
    kind(TOGGLE, "Toggle", Category::Signal, IN, OUT),
    kind(COMPARE, "Compare", Category::Signal, &["a", "b"], OUT),
    kind(TIMER, "Timer", Category::Signal, &["reset"], OUT),
    kind(SMOOTH, "Smooth", Category::Signal, IN, OUT),
    kind(QUANTIZE, "Quantize", Category::Signal, IN, OUT),
    kind(SPEED, "Speed", Category::Signal, &["in", "reset"], OUT),
    kind(DELAY, "Delay", Category::Signal, IN, OUT),
    kind(SPRING, "Spring", Category::Signal, IN, OUT),
    kind(SLOPE, "Slope", Category::Signal, IN, OUT),
];

/// Up to sixteen pictures merged in one, as many inputs shown as its `inputs` parameter says.
pub const BLEND: &str = "velo.blend";

/// How many inputs a node's card shows: a Blend as many as its `inputs` parameter asks, a
/// Switch its `count` (2 to 16), a Shader FX its map only when its code declares a second
/// input, never fewer than are wired; any other kind all it has.
pub fn inputs_shown(scene: &Scene, n: &Node) -> usize {
    let Some(k) = node_kind(&n.kind) else { return 0 };
    // (only the kinds that ask look through the wires: this runs for every card, several times a frame)
    let wired = || scene.edges.iter().filter(|e| e.to.0 == n.id).map(|e| usize::from(e.to.1) + 1).max().unwrap_or(0);
    let param = match n.kind.as_str() {
        BLEND => "inputs",
        SWITCH => "count",
        SHADER_FX => return code_inputs(n.code.as_deref()).max(wired()).clamp(1, k.inputs.len()),
        _ => return k.inputs.len(),
    };
    let asked = n.params.get(param).map_or(2, |v| v[0].round().max(0.0) as usize);
    asked.max(wired()).clamp(2, k.inputs.len())
}

/// How many inputs a shader's /*{ JSON }*/ header declares (0 if it has no header to read).
/// Read once per header: the canvas asks for every card several times a frame.
fn code_inputs(code: Option<&str>) -> usize {
    // shortcut: one entry per distinct header, kept (a few bytes each, more only while a header
    // is being edited); a bounded cache if anyone ever edits headers for hours
    static READ: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, usize>>> = std::sync::LazyLock::new(Default::default);
    let header = code.and_then(|c| c.trim_start().strip_prefix("/*")).and_then(|c| c.split_once("*/")).map_or("", |(h, _)| h);
    let read = |header: &str| serde_json::from_str::<serde_json::Value>(header).ok().and_then(|h| h.get("inputs").and_then(|i| i.as_array()).map(Vec::len)).unwrap_or(0);
    let Ok(mut known) = READ.lock() else { return read(header) };
    if let Some(&n) = known.get(header) {
        return n;
    }
    let n = read(header);
    known.insert(header.to_string(), n);
    n
}

/// A parameter as the engine runs it: as set, but a Blend's `inputs` counts every wired one
/// too (its shader reads only that many), and a Mapping's `shape_n` says what its surface is
/// with the wires counted ([`surface`]: 0 not there, 1 a quad, 2 a triangle), then 1 when
/// something is wired into it, so its shader asks no input whether it is wired.
pub fn engine_param(scene: &Scene, n: &Node, id: &str) -> Option<[f32; 4]> {
    if n.kind == BLEND && id == "inputs" {
        return Some([inputs_shown(scene, n) as f32, 0.0, 0.0, 0.0]);
    }
    if n.kind == MAPPING
        && let Some(s) = id.strip_prefix("shape_").and_then(|s| s.parse::<usize>().ok()).filter(|s| (1..=SURFACES).contains(s))
    {
        let shape = surface(scene, n, s - 1).map_or(0.0, |shape| if shape == Surface::Triangle { 2.0 } else { 1.0 });
        return Some([shape, f32::from(u8::from(scene.wire_into(&n.id, (s - 1) as u8).is_some())), 0.0, 0.0]);
    }
    n.params.get(id).copied()
}

/// Reads its input as it was last frame: the one node that may close a loop.
pub const FEEDBACK: &str = "velo.feedback";
/// A picture from a file ([`Node::media`]): a still, an animated GIF, or a folder of frames.
pub const IMAGE: &str = "velo.image";
/// A movie from a file ([`Node::media`]): HAP, or (macOS) H.264, HEVC, ProRes.
pub const VIDEO: &str = "velo.video";
/// A live picture from outside, named in [`Node::media`] as `ndi:<source>`, `spout:<sender>` or
/// `camera:<device>` (Spout on Windows, cameras on Windows and macOS): the Image shader on frames as they arrive. Not
/// a file, so nothing is exported or warned about missing.
pub const LIVE: &str = "velo.live";
/// A Live node's source that is no feed from outside: what plays under the layer its scene is
/// (docs/scenes.md §3, Layers), so a layer on top can process the picture instead of covering it.
pub const LIVE_PROGRAM: &str = "program";

/// Up to 4 × 4 cells of eight inputs, one picture out (it was an output node until format 3).
pub const GRID: &str = "velo.grid";
/// Up to sixteen pictures, each on a surface of four or three corners placed by hand: projection
/// mapping.
pub const MAPPING: &str = "velo.mapping";
/// The surfaces a Mapping has at most: one for each input.
pub const SURFACES: usize = 16;

/// What a Mapping's surface (from 0) is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Quad,
    Triangle,
}

/// A Mapping's surface `s` (from 0), if it is there: added by hand (its `shape_n` 1 a quad, 2 a
/// triangle), or, as before surfaces were added by hand, a quad once something is wired into
/// its input.
pub fn surface(scene: &Scene, n: &Node, s: usize) -> Option<Surface> {
    // (the names as they are: this runs for every surface of every Mapping, every frame)
    const SHAPES: [&str; SURFACES] = ["shape_1", "shape_2", "shape_3", "shape_4", "shape_5", "shape_6", "shape_7", "shape_8", "shape_9", "shape_10", "shape_11", "shape_12", "shape_13", "shape_14", "shape_15", "shape_16"];
    match SHAPES.get(s).and_then(|id| n.params.get(*id)).map_or(0, |v| v[0].round() as i32) {
        2 => Some(Surface::Triangle),
        1 => Some(Surface::Quad),
        _ => scene.wire_into(&n.id, s as u8).map(|_| Surface::Quad),
    }
}
/// Where a scene's picture leaves the graph.
pub const OUTPUT: &str = "velo.output";
/// One of up to eight inputs, as its `value` picks, with a cut or a transition between them.
pub const SWITCH: &str = "velo.switch";

/// Words ([`Node::text`]) set in a font, colored, sized and placed by its parameters.
pub const TEXT: &str = "velo.text";
/// A Text whose lines ([`Node::text`]) show one at a time, on the beat or the seconds.
pub const TEXT_LIST: &str = "velo.textlist";

/// The nodes that set words: a Text or a Text List.
pub fn sets_text(kind: &str) -> bool {
    kind == TEXT || kind == TEXT_LIST
}

/// The words a new node of this kind starts with.
pub fn first_text(kind: &str) -> Option<String> {
    match kind {
        TEXT => Some("Text".into()),
        TEXT_LIST => Some(join_items(&["One", "Two", "Three"])),
        _ => None,
    }
}

/// A Text's words as they show at `now` (local seconds since midnight) and `bpm`: `{time}` the
/// time (21:05), `{bpm}` the tempo (128), `{to 23:00}` the time left until then (4:59, 1:04:59
/// over an hour), 0:00 for six hours after it, then the next day's. Anything else in braces stays
/// as typed; words with no braces come back as they are, nothing made.
pub fn live_text(text: &str, now: u32, bpm: f32) -> std::borrow::Cow<'_, str> {
    if !text.contains('{') {
        return text.into();
    }
    let field = |f: &str| -> Option<String> {
        match f {
            "time" => Some(format!("{:02}:{:02}", now / 3600, now / 60 % 60)),
            "bpm" => Some(format!("{}", bpm.round() as i64)),
            _ => {
                let (h, m) = f.strip_prefix("to ")?.trim().split_once(':')?;
                let (h, m) = (h.parse::<u32>().ok().filter(|h| *h < 24)?, m.parse::<u32>().ok().filter(|m| *m < 60)?);
                let day = 86_400;
                let past = (now + day - (h * 3600 + m * 60)) % day;
                // a countdown passed a moment ago is over; one passed long ago is tomorrow's
                let left = if past < 6 * 3600 { 0 } else { day - past };
                Some(if left >= 3600 { format!("{}:{:02}:{:02}", left / 3600, left / 60 % 60, left % 60) } else { format!("{}:{:02}", left / 60, left % 60) })
            }
        }
    };
    let (mut words, mut rest) = (String::with_capacity(text.len()), text);
    while let Some((before, after)) = rest.split_once('{') {
        words.push_str(before);
        match after.split_once('}').and_then(|(f, next)| Some((field(f)?, next))) {
            Some((shown, next)) => {
                words.push_str(&shown);
                rest = next;
            }
            None => {
                words.push('{');
                rest = after;
            }
        }
    }
    words.push_str(rest);
    words.into()
}

/// What starts each of a Text List's items in its words ([`Node::text`]), so an item can run
/// over several lines: the record separator.
pub const ITEM: char = '\u{1E}';

/// A Text List's items: its words split where each one starts ([`ITEM`]). Words without one
/// (a list from before items could run over lines, a Text's) are an item a line.
pub fn text_items(text: &str) -> Vec<&str> {
    if text.contains(ITEM) { text.split(ITEM).skip(usize::from(text.starts_with(ITEM))).collect() } else { text.lines().collect() }
}

/// A Text List's items as its words.
pub fn join_items<S: AsRef<str>>(items: &[S]) -> String {
    items.iter().map(|i| format!("{ITEM}{}", i.as_ref())).collect()
}

/// The files a Text List takes its items from.
pub const TEXT_FILES: [&str; 3] = ["txt", "csv", "tsv"];
/// How many items a Text List takes from a file: the inspector has a field for each, and the
/// engine lays out all of them in one picture.
pub const TEXT_LIST_ITEMS: usize = 256;

/// A text file's items for a Text List. A table (`ext` csv or tsv) gives a row an item, its cells
/// on lines of their own; any other file a line an item, or a block an item when empty lines
/// part it. UTF-8, UTF-16 with its mark, or else Windows' Western code page (Excel's CSV).
pub fn file_items(bytes: &[u8], ext: &str) -> Vec<String> {
    let text = decode(bytes).replace("\r\n", "\n").replace(ITEM, "");
    let ext = ext.to_ascii_lowercase();
    if ext == "csv" || ext == "tsv" {
        // Excel saves `;` where the comma is the decimal point
        let first = text.lines().next().unwrap_or_default();
        let sep = if ext == "tsv" { '\t' } else { ['\t', ';', ','].into_iter().max_by_key(|&c| (first.matches(c).count(), c == ',')).unwrap_or(',') };
        return table(&text, sep).iter().map(|row| row.iter().map(|c| c.trim()).filter(|c| !c.is_empty()).collect::<Vec<_>>().join("\n")).filter(|i| !i.is_empty()).collect();
    }
    let (mut blocks, mut open): (Vec<Vec<&str>>, bool) = (Vec::new(), false);
    for line in text.lines().map(str::trim) {
        match blocks.last_mut() {
            Some(b) if open && !line.is_empty() => b.push(line),
            _ if !line.is_empty() => blocks.push(vec![line]),
            _ => {}
        }
        open = !line.is_empty();
    }
    match blocks.as_slice() {
        [one] => one.iter().map(|l| l.to_string()).collect(),
        _ => blocks.iter().map(|b| b.join("\n")).collect(),
    }
}

fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        return String::from_utf16_lossy(&rest.as_chunks::<2>().0.iter().map(|&p| u16::from_le_bytes(p)).collect::<Vec<_>>());
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    // Windows-1252: Latin-1 but for 0x80..0x9F (the euro, curly quotes, dashes)
    const HIGH: [u16; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D,
        0x017E, 0x0178,
    ];
    bytes.iter().map(|&b| if (0x80..0xA0).contains(&b) { char::from_u32(u32::from(HIGH[usize::from(b - 0x80)])).unwrap_or('?') } else { char::from(b) }).collect()
}

/// A CSV's rows of cells (RFC 4180: a quoted cell may hold the separator, newlines and `""`).
fn table(text: &str, sep: char) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut cell, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' if quoted => quoted = false,
            '"' if cell.trim().is_empty() => {
                cell.clear();
                quoted = true;
            }
            c if quoted => cell.push(c),
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c if c == sep => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// Up to [`MEDIA_LIST_FILES`] pictures and movies played in turn ([`Node::media`], a path a line).
pub const MEDIA_LIST: &str = "velo.medialist";
/// How many files a Media List holds: the engine streams them, three in memory at a time.
pub const MEDIA_LIST_FILES: usize = 256;

/// Pictures a model made from its prompt ([`Node::text`]), played as a Media List plays its
/// files ([`Node::media`], a path a line, the newest last). The app asks a local model for them
/// and adds each as it comes (`node.add_media`); the engine only plays files (docs/local-ai-plan.md).
pub const AI_IMAGE: &str = "velo.ai_image";
/// How many pictures an AI Image keeps when its `pool` parameter isn't set: the shader
/// header's default.
pub const AI_IMAGE_POOL: usize = 8;

/// A list's `clock` on Hits (its header's third choice): a turn lasts until `hit` rises again.
pub const LIST_CLOCK_HITS: f32 = 2.0;

/// The nodes that play a list of files in turn: a Media List, an AI Image.
pub fn plays_list(kind: &str) -> bool {
    kind == MEDIA_LIST || kind == AI_IMAGE
}

/// How many files a node playing a list keeps: an AI Image its `pool`, a Media List
/// [`MEDIA_LIST_FILES`].
pub fn list_room(n: &Node) -> usize {
    if n.kind == AI_IMAGE { n.params.get("pool").map_or(AI_IMAGE_POOL, |v| v[0].round().max(1.0) as usize).min(MEDIA_LIST_FILES) } else { MEDIA_LIST_FILES }
}

/// A Media List's files, in the order it plays them (an AI Image's too).
pub fn media_list(n: &Node) -> Vec<&str> {
    n.media.as_deref().map_or_else(Vec::new, |m| m.lines().map(str::trim).filter(|l| !l.is_empty()).take(MEDIA_LIST_FILES).collect())
}

/// Sprites thrown from an emitter: soft dots, or the picture of its file ([`Node::media`]).
pub const PARTICLES: &str = "velo.particles";
/// A 3D model ([`Node::media`], an .obj or .ply with faces) drawn solid, lit, from a camera
/// that turns round it, wearing the picture wired into `skin`.
pub const MESH: &str = "velo.mesh";

/// The nodes that show a file: an Image or a Video node.
pub fn shows_media(kind: &str) -> bool {
    kind == IMAGE || kind == VIDEO
}
/// The node that runs its own WGSL ([`Node::code`]): a picture.
pub const SHADER: &str = "velo.shader";
/// Its own WGSL on what's wired in (until format 4, a Shader node with an input).
pub const SHADER_FX: &str = "velo.shader_fx";

/// A node that runs its own code: a Shader or a Shader FX.
pub fn is_shader(kind: &str) -> bool {
    kind == SHADER || kind == SHADER_FX
}
/// A low-frequency oscillator on the beat clock: a signal node, a mapping's source by its id.
pub const LFO: &str = "velo.lfo";
/// What the audio input hears, as a signal node: one output per feature.
pub const AUDIO: &str = "velo.audio";
/// The beat clock as a signal node: a hit on every beat, the ramp through the bar.
pub const CLOCK: &str = "velo.clock";
/// A kick on the beat clock (or its trigger), as strong as the bass (or its input), none while
/// that's under a threshold: steady where a heard kick misses or doubles.
pub const BEAT_KICK: &str = "velo.beatkick";
/// How loud the music is between two frequencies of its spectrum (the acid line, the sub, the
/// vocals), as a number.
pub const BAND: &str = "velo.band";
/// Where the music is in a track, from its bands: a drop, a build, a breakdown or a chill
/// stretch, each an output that is 1 while it lasts (all 0 while it isn't known).
pub const SECTION: &str = "velo.section";
/// Time going on: 0 to 1 over a number of seconds, again and again (colors that drift).
pub const TIME: &str = "velo.time";
/// A signal brought into the range you want: auto range, curve, smoothing, gate, invert.
pub const REMAP: &str = "velo.remap";
/// Two signals into one: add, subtract, multiply, min, max, average, difference.
pub const MATH: &str = "velo.math";
/// A shape played on each hit of its input: attack, release, curve.
pub const ENVELOPE: &str = "velo.envelope";
/// A step on each hit of its input, through a number of values; a reset input.
pub const COUNTER: &str = "velo.counter";
/// A value a step, 2 to 16 steps, on the beat clock: a pattern of its own.
pub const SEQUENCER: &str = "velo.sequencer";
/// On each hit of its trigger, its input's value (or a random one) until the next.
pub const HOLD: &str = "velo.hold";
/// 0 or 1, the other one on each hit of its input.
pub const TOGGLE: &str = "velo.toggle";
/// 1 while a is above (or below) b or a fixed value, else 0.
pub const COMPARE: &str = "velo.compare";
/// A hit each time its seconds have gone by, again and again; a hit on `reset` starts it over.
pub const TIMER: &str = "velo.timer";
/// A new random value every so many beats, or on each hit of its input; gliding to it or not.
pub const RANDOM: &str = "velo.random";
/// Its input followed at a steady speed (glide) or slowing as it nears (lag), up and down apart.
pub const SMOOTH: &str = "velo.smooth";
/// Its input snapped to a number of even steps.
pub const QUANTIZE: &str = "velo.quantize";
/// A cycle its input drives: how fast it goes, not where it is, so motion never jumps.
pub const SPEED: &str = "velo.speed";
/// Its input as it was a number of beats ago.
pub const DELAY: &str = "velo.delay";
/// Its input followed on a spring: it overshoots and swings back.
pub const SPRING: &str = "velo.spring";
/// How fast its input changes, rising, falling or either way.
pub const SLOPE: &str = "velo.slope";
/// Its input times a gain of up to 16, kept within 0 and 1: what makes a faint signal strong.
pub const GAIN: &str = "velo.gain";
/// A picture read as a number: its brightness (or a channel) over a region, or at a point. The
/// one signal node a picture goes into.
pub const PROBE: &str = "velo.probe";

/// An output of the shared signal graph on a scene's canvas ([`Node::link`] says which): a card
/// with a wire, where a mapping of "shared:n_ab12/0" has a jack alone. It runs nothing of its
/// own: the shared node does, once for every scene.
pub const SHARED_IN: &str = "velo.shared";

/// A mapping's source when it's a signal node's output: "n_ab12/4" (or "n_ab12", its first),
/// as the node's id and the output's index.
pub fn signal_output(source: &str) -> Option<(&str, u8)> {
    if !source.starts_with("n_") {
        return None;
    }
    match source.split_once('/') {
        Some((id, port)) => Some((id, port.parse().ok()?)),
        None => Some((source, 0)),
    }
}
/// A mapping's source when it's an output of the shared signal graph: "shared:n_ab12/0" (or
/// "shared:n_ab12", its first), as the node's id and the output's index.
pub fn shared_output(source: &str) -> Option<(&str, u8)> {
    signal_output(source.strip_prefix(SHARED)?.strip_prefix(':')?)
}

/// How a mapping names output `port` of the shared graph's node `id`.
pub fn shared_key(id: &str, port: u8) -> String {
    format!("{SHARED}:{id}/{port}")
}

/// Whether a node of this kind may sit in the shared signal graph: a signal node, but not a
/// Probe (there is no picture there to read) nor a Shared (it reads that graph from a scene).
pub fn shareable(kind: &str) -> bool {
    node_kind(kind).is_some_and(|k| k.category == Category::Signal) && kind != PROBE && kind != SHARED_IN
}

/// A shared source ("kick", "bar_phase") as a signal node's output: an Audio In's, a Beat's.
pub fn shared_signal(source: &str) -> Option<(&'static str, u8)> {
    let i = SOURCES.iter().position(|s| *s == source)?;
    Some(match i {
        0..7 => (AUDIO, i as u8),
        7 | 8 => (CLOCK, (i - 7) as u8),
        // the melody came later: the Audio In's eighth output
        _ => (AUDIO, 7),
    })
}
/// The LFO's shapes, in its `shape` parameter's order.
pub const LFO_SHAPES: [&str; 5] = ["Sine", "Triangle", "Saw", "Square", "Random"];

pub fn node_kind(id: &str) -> Option<&'static NodeKind> {
    NODE_KINDS.iter().find(|k| k.id == id)
}

/// A node on the canvas.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Node {
    /// Stable id ("n_ab12"), unique in the project: what wires point at.
    pub id: String,
    /// A [`NodeKind`] id. Unknown kinds (a newer file) load and keep their wires.
    pub kind: String,
    pub name: String,
    /// Turned off: an effect passes its first input through, anything else gives black, a
    /// signal node gives nothing (docs/graph.md).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    /// Top-left corner on the canvas, in canvas units.
    pub pos: [f32; 2],
    /// Parameter values the user changed, by the shader's parameter id; the rest keep the
    /// shader header's defaults. One vec4 each, as the GPU takes them (a float uses `x`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, [f32; 4]>,
    /// Sources driving its parameters (docs/graph.md §3), in the order they were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mappings: Vec<Mapping>,
    /// A Shader node's WGSL, header and all (docs/plugins.md §2). A project bundle keeps it in
    /// `shaders/` as [`Self::file`] (project-format.md §2); a single-file project, inline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// A Shader node's file in the bundle's `shaders/` ("tunnel.wgsl"): named after the node
    /// when it's added, unique in the project, kept when the node is renamed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// An Image node's picture: an image file, an animated GIF, or a folder of numbered frames
    /// (an image sequence); a Video node's movie; a Text node's own font file. An absolute path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    /// A Text node's words; a newline starts another line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// An emoji shown before its name (none: its category's dot).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// A Shared node's output of the shared signal graph, as a mapping names it
    /// ("shared:n_ab12/0"); one that's gone reads 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// A file name for a new Shader node called `name`, not used by any node in `project`:
/// "Tunnel 2" → "tunnel-2.wgsl", "tunnel-2-2.wgsl" if that's taken; `ext` "fs" for an ISF one.
pub fn shader_file(project: &Project, name: &str, ext: &str) -> String {
    let slug: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let slug = slug.split('-').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-");
    let base = if slug.is_empty() { "shader".to_string() } else { slug };
    let taken = |f: &str| project.scenes.iter().flat_map(|s| &s.nodes).any(|n| n.file.as_deref() == Some(f));
    std::iter::once(format!("{base}.{ext}")).chain((2..).map(|i| format!("{base}-{i}.{ext}"))).find(|f| !taken(f)).expect("a free name")
}

/// What a mapping can listen to, in the order the engine samples them each frame: the audio
/// features (0..1), then the beat clock (a hit on every beat, the ramp through the bar).
pub const SOURCES: [&str; 10] = ["level", "bass", "mid", "high", "kick", "snare", "hat", "beat", "bar_phase", "melody"];

/// A source moving a parameter: each frame the engine smooths the source (one-pole, its own
/// attack and release, so one Kick can punch the zoom and nudge the hue softly) and adds
/// `amount` × the parameter's range × that level to the base value, clamped to the range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mapping {
    /// The shader parameter's id ("zoom"); a vec2's axis as "offset.x" / "offset.y".
    pub param: String,
    /// A signal node's output in its scene ([`signal_output`]) or in the shared signal graph
    /// ([`shared_output`]).
    pub source: String,
    /// -1..1 of the parameter's range: 0.5 moves it half its travel at full level.
    pub amount: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    /// The source is read upside down: 1 in silence, 0 on a hit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub invert: bool,
}

impl Mapping {
    pub const AMOUNT: f32 = 0.5;
    pub const ATTACK_MS: f32 = 5.0;
    pub const RELEASE_MS: f32 = 150.0;
    /// The longest smoothing a mapping takes, in ms.
    pub const MAX_MS: f32 = 5000.0;
}

/// A wire from an output to an input, each as (node id, port index). An input takes one wire.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub from: (String, u8),
    pub to: (String, u8),
}

/// A tie gathering cables into a bundle where it sits on the canvas (canvas units). Each cable
/// by where it ends: a wire by its input ("n_ab12/0"), a signal's line by the node it moves and
/// its source ("n_cd34 n_ef56/2"). A cable that's gone is left out of the bundle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tie {
    pub id: String,
    pub pos: [f32; 2],
    pub cables: Vec<String>,
}

/// Nodes framed together on the canvas under a name. The frame is drawn round its nodes wherever
/// they are (it has no place or size of its own); a node that's gone is left out of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub nodes: Vec<String>,
}

/// Words written on the canvas (canvas units, their top left corner): a title over a part of
/// the graph, a note to self. `size` scales them (1: a heading); `mono`, `bold` and `italic`
/// are how they are set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub pos: [f32; 2],
    pub text: String,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub size: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mono: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
}

fn one() -> f32 {
    1.0
}

fn is_one(v: &f32) -> bool {
    *v == 1.0
}

impl Tie {
    /// How a tie names a wire: by its input.
    pub fn wire(to: &(String, u8)) -> String {
        format!("{}/{}", to.0, to.1)
    }

    /// How a tie names a signal's line: by the node it moves and its source.
    pub fn line(node: &str, source: &str) -> String {
        format!("{node} {source}")
    }
}

impl Scene {
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// A shared source ("kick") as this scene's signal node output ("n_ab12/4"), when the
    /// scene has the node (its first Audio In or Beat).
    pub fn signal_key(&self, source: &str) -> Option<String> {
        let (kind, port) = shared_signal(source)?;
        self.nodes.iter().find(|n| n.kind == kind).map(|n| format!("{}/{port}", n.id))
    }

    /// The wire into an input, if any.
    pub fn wire_into(&self, node: &str, port: u8) -> Option<&Edge> {
        self.edges.iter().find(|e| e.to.0 == node && e.to.1 == port)
    }

    /// Whether an output may be wired into an input (replacing the input's wire, if it has one):
    /// both ports exist, no node feeds itself, and no loop closes except through a Feedback
    /// node, which reads the previous frame (so evaluation stays a topological sort).
    pub fn can_connect(&self, from: (&str, u8), to: (&str, u8)) -> Result<(), String> {
        let ports = |id: &str, output: bool| {
            let node = self.node(id).ok_or_else(|| format!("no node {id}"))?;
            let kind = node_kind(&node.kind).ok_or_else(|| format!("unknown node kind {}", node.kind))?;
            Ok::<_, String>((node, if output { kind.outputs.len() } else { kind.inputs.len() }))
        };
        let (_, outs) = ports(from.0, true)?;
        let (target, ins) = ports(to.0, false)?;
        if usize::from(from.1) >= outs || usize::from(to.1) >= ins {
            return Err("no such port".into());
        }
        if from.0 == to.0 {
            return Err("A node can't feed itself.".into());
        }
        // numbers go into numbers: a signal into a signal node (a parameter takes it as a mapping),
        // a picture into a picture node or a Probe, which reads it
        let signal = |id: &str| self.node(id).and_then(|n| node_kind(&n.kind)).is_some_and(|k| k.category == Category::Signal);
        if signal(from.0) != (signal(to.0) && target.kind != PROBE) {
            return Err(if signal(from.0) { "A signal goes into a signal node, or onto a node's card to move one of its parameters." } else { "A picture goes into a signal node through a Probe." }.into());
        }
        if target.kind == FEEDBACK {
            return Ok(());
        }
        // a loop: the source is downstream of the target, not counting wires into Feedback
        let mut stack = vec![to.0];
        let mut seen = vec![to.0];
        while let Some(at) = stack.pop() {
            for e in self.edges.iter().filter(|e| e.from.0 == at) {
                let next = e.to.0.as_str();
                if self.node(next).is_some_and(|n| n.kind == FEEDBACK) || seen.contains(&next) {
                    continue;
                }
                if next == from.0 {
                    return Err("That makes a loop: only a Feedback node can feed back.".into());
                }
                seen.push(next);
                stack.push(next);
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Session: project + undo
// ---------------------------------------------------------------------------

/// The project plus its undo history.
#[derive(Default)]
pub struct Session {
    pub project: Project,
    /// The scene being edited, by id. Session state, not the document: selecting a scene is
    /// neither an edit nor an undo step, and doesn't make the project unsaved.
    pub active_scene: Option<String>,
    /// The last variation recalled with a morph (scene id, beats), for the engine: the document
    /// jumps to the variation, the render thread glides there. Whoever drives the engine takes it.
    pub morph: Option<(String, f32)>,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    /// The top undo entry may still absorb edits with the same merge key (drags).
    merge_open: bool,
    /// Changes with every change of the project made here (an operator, undo, redo) and with
    /// every session: whoever keeps something made from the project (the engine's copy) skips
    /// the work while it's the same. Nothing else may change `project`.
    revision: u64,
}

/// A revision no session has had yet.
fn next_revision() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

struct Entry {
    label: &'static str,
    merge_key: Option<String>,
    project: Project,
}

const MAX_UNDO: usize = 500;

impl Session {
    /// Starts fresh from a loaded project (history cleared).
    pub fn with_project(project: Project) -> Self {
        let active_scene = project.scenes.first().map(|s| s.id.clone());
        Self { project, active_scene, revision: next_revision(), ..Default::default() }
    }

    /// See [`Self::revision`](#structfield.revision).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The scene being edited, if it (still) exists.
    pub fn active(&self) -> Option<&Scene> {
        self.project.scene(self.active_scene.as_deref()?)
    }

    /// [`Self::active`] to hold on to: a scene is only shared, not copied (the shared signal
    /// graph is, as the project holds it whole).
    pub fn active_shared(&self) -> Option<Arc<Scene>> {
        let id = self.active_scene.as_deref()?;
        if id == SHARED {
            return Some(Arc::new(self.project.shared.clone()));
        }
        self.project.scenes.iter().find(|s| s.id == id).cloned()
    }

    /// Runs an operator by id with JSON props.
    pub fn run(&mut self, id: &str, props: Value) -> Result<(), String> {
        self.exec(id, props, None)
    }

    /// Like [`Self::run`], but consecutive calls with the same `key` form one undo step,
    /// until [`Self::close_merge`]; used for continuous gestures like knob drags.
    pub fn run_merge(&mut self, id: &str, props: Value, key: &str) -> Result<(), String> {
        self.exec(id, props, Some(key.to_string()))
    }

    pub fn close_merge(&mut self) {
        self.merge_open = false;
    }

    /// A scene's macros moved by the show itself (the sequence), not by a hand: there over `beats`
    /// as a morph gets there, and no undo step, or a night of it would push every edit out.
    pub fn play_macros(&mut self, scene: &str, to: [f32; MACROS], beats: f32) {
        let Ok(scene) = self.scene_mut(Some(scene)) else { return };
        for (m, value) in scene.macros.iter_mut().zip(to) {
            m.value = value;
        }
        self.morph = (beats > 0.0).then(|| (scene.id.clone(), beats));
        self.revision = next_revision();
    }

    fn exec(&mut self, id: &str, props: Value, merge_key: Option<String>) -> Result<(), String> {
        let op = find(id).ok_or_else(|| format!("unknown operator '{id}'"))?;
        if !(op.poll)(self) {
            return Err(format!("{} isn't possible right now", op.label));
        }
        let before = op.undo.then(|| self.project.clone());
        let done = (op.exec)(self, props);
        if before.is_none() {
            self.revision = next_revision(); // nothing to tell: as if it changed
        }
        if let Err(e) = done {
            if let Some(b) = before {
                self.project = b;
            }
            return Err(e);
        }
        let Some(before) = before else { return Ok(()) };
        if before == self.project {
            return Ok(()); // no-op edits don't pollute history
        }
        self.revision = next_revision();
        let merging = merge_key.is_some() && self.merge_open && self.undo.last().is_some_and(|e| e.merge_key == merge_key);
        self.merge_open = merge_key.is_some();
        if !merging {
            self.undo.push(Entry { label: op.label, merge_key, project: before });
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        Ok(())
    }

    pub fn undo_label(&self) -> Option<&'static str> {
        self.undo.last().map(|e| e.label)
    }

    pub fn redo_label(&self) -> Option<&'static str> {
        self.redo.last().map(|e| e.label)
    }

    fn step(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(mut e) = from.pop() {
            std::mem::swap(&mut e.project, &mut self.project);
            e.merge_key = None;
            to.push(e);
            self.revision = next_revision();
        }
        self.merge_open = false;
        // the selected scene may be gone (undone add) or back (undone remove)
        if self.active().is_none() {
            self.active_scene = self.project.scenes.first().map(|s| s.id.clone());
        }
    }

    /// The scene named in props, or the active one (Blender-style "context"). The shared signal
    /// graph isn't a scene: it can't be launched, renamed, moved or given macros.
    pub(crate) fn scene_index(&self, id: Option<&str>) -> Result<usize, String> {
        let id = id.or(self.active_scene.as_deref()).ok_or("no scene is selected")?;
        if id == SHARED {
            return Err("the shared signals aren't a scene: they can't do that".into());
        }
        self.project.scenes.iter().position(|s| s.id == id).ok_or_else(|| format!("no scene {id}"))
    }

    fn scene_mut(&mut self, id: Option<&str>) -> Result<&mut Scene, String> {
        let i = self.scene_index(id)?;
        Ok(Arc::make_mut(&mut self.project.scenes[i]))
    }

    /// The graph named in props (a scene, or [`SHARED`]), or the active one: what node, wire,
    /// tie, group, note and mapping operators edit.
    fn graph_mut(&mut self, id: Option<&str>) -> Result<&mut Scene, String> {
        if id.or(self.active_scene.as_deref()) == Some(SHARED) {
            return Ok(&mut self.project.shared);
        }
        self.scene_mut(id)
    }
}
