//! The node canvas (spike S4): the active scene's graph on an endless plane, Velo's default
//! view. TouchDesigner's model in Velo's look: a viewer on every node, Tab for the node menu,
//! H to frame everything, wires dragged from outputs to inputs.
//! Figma's view on top (the user's ask): an endless plane, zoom eased about the pointer up to
//! 8×, never further out than the view that shows every node, Shift+1 / 2 / 0, Cmd/Ctrl+= / -,
//! and a zoom menu in the corner.
//! The plane is one egui widget. Nodes, ports and wires are hit-tested here, so a node costs
//! a few shapes instead of a widget per port, and every drag follows one state machine.
//! Ideas from FigCraft (storytold/figcraft, MIT OR Apache-2.0): Figma's zoom steps, the fit
//! margin, two-finger pan on touch screens.

mod dots;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use eframe::egui::{self, Align2, CornerRadius, CursorIcon, EventFilter, FontId, Frame, Id, Key, Margin, Mesh, Modifiers, Painter, PointerButton, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2};
use serde_json::{Value, json};
use velo_core::{NODE_KINDS, NodeKind, Scene, Session, node_kind};

use crate::shell::Tone;
use crate::theme::Theme;
use crate::{App, i18n, icons, keymap, kit, shell, widgets};

/// A node's card in canvas units: a header with its name over a 16:9 viewer (TouchDesigner
/// shows what every node makes).
pub const NODE_W: f32 = 160.0;
const HEADER_H: f32 = 28.0;
const VIEWER_H: f32 = NODE_W * 9.0 / 16.0;
/// The strip under the content: the kind, what moves it, the chevron that drops its
/// parameters down.
const FOOTER_H: f32 = 20.0;
pub const NODE_H: f32 = HEADER_H + VIEWER_H + FOOTER_H;
/// A signal node's card is taller than a picture's: its line of words, its curve and its foot
/// each need their room.
const SCOPE_H: f32 = 124.0;
/// An Audio In's meter panel, under its header.
const DECK_H: f32 = 84.0;
/// A line of the jacks under a card's footer: a signal plugged into it.
const JACK_H: f32 = 30.0;
/// An output's row in a card that lists them (an Audio In's Level, Bass…).
const ROW_H: f32 = 44.0;
/// Samples in a row's curve: a second and a half.
const TRAIL: usize = 45;
/// A signal card's inputs keep curves too, beside its outputs': input `p`'s is kept as this + p.
const INPUT_TRAIL: u8 = 128;
/// Room the canvas leaves between nodes it places itself (append, duplicate, the demo).
pub const SPACING: f32 = 56.0;
/// Zoom limits. Going out, the real limit is the view that shows every node ([`min_zoom`]).
const MIN_ZOOM: f32 = 0.02;
const MAX_ZOOM: f32 = 8.0;
/// However few the nodes, you can zoom out at least this far.
const ZOOM_FLOOR: f32 = 0.5;
/// Figma's zoom steps (Cmd/Ctrl+= and -), via FigCraft.
const STEPS: [f32; 10] = [0.02, 0.03, 0.06, 0.13, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0];
/// Screen room around the nodes when the view fits them.
const FIT_MARGIN: f32 = 64.0;
/// The strip along the canvas' bottom the floating toolbar and zoom menu take, kept free of
/// fitted nodes (FIT_MARGIN already leaves part of it).
const TOOLBAR_ROOM: f32 = 40.0;
/// How fast a wheel or pinch zoom catches up with the pointer (seconds; Figma-like easing).
const ZOOM_EASE: f32 = 0.05;
/// Below this, names would be too small to read: cards keep their color and viewer only.
const TEXT_ZOOM: f32 = 0.5;
/// A group's frame round its nodes: the room it leaves them, its title strip's height, and a
/// note's size at 1 (all canvas units).
const GROUP_PAD: f32 = 18.0;
const GROUP_TITLE: f32 = 26.0;
pub(crate) const NOTE_SIZE: f32 = 26.0;
/// Below this, ports would be specks: only the one under the pointer shows (wires still end
/// where they plug in).
const PORT_ZOOM: f32 = 0.4;
const GRID: f32 = 24.0;
/// How near (screen points) the pointer must be to grab a port or a wire.
const PORT_REACH: f32 = 9.0;
const WIRE_REACH: f32 = 5.0;
/// The bubble round a port a dragged wire is drawn to (screen points at 100 %): the wire snaps
/// from [`PULL`] times as far, a neck joining its end to the bubble.
const SNAP: f32 = 26.0;
const PULL: f32 = 1.7;
/// A wire end's own small bubble, which melts into the port's.
const TIP: f32 = 6.0;
/// The node menu: its width, its list's height and a line's (a name over what it does).
const MENU_W: f32 = 442.0;
const LIST_H: f32 = 364.0;
const MENU_ROW_H: f32 = 46.0;

/// The canvas widget's id: it holds the keyboard while you work on the graph.
pub fn id() -> Id {
    Id::unique("node-canvas")
}

/// What a fit depends on beside the nodes: the canvas' uncovered part, the card floating over
/// it, the canvas' center.
type FitRoom = (Rect, Option<Rect>, Pos2);

/// Where the canvas looks: the plane's origin sits `pan` from the canvas' center, scaled by
/// `zoom`. Centered, so panels opening and closing leave the graph where it was.
#[derive(Clone, Copy, PartialEq)]
struct Camera {
    pan: Vec2,
    zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self { pan: Vec2::ZERO, zoom: 1.0 }
    }
}

impl Camera {
    fn screen(&self, center: Pos2, p: Pos2) -> Pos2 {
        center + self.pan + p.to_vec2() * self.zoom
    }

    fn graph(&self, center: Pos2, s: Pos2) -> Pos2 {
        ((s - center - self.pan) / self.zoom).to_pos2()
    }

    /// At `zoom`, keeping the point under `at` where it is.
    fn zoomed(self, center: Pos2, at: Pos2, zoom: f32) -> Self {
        let g = self.graph(center, at);
        Self { zoom, pan: at - center - g.to_vec2() * zoom }
    }

    fn lerp(a: Self, b: Self, k: f32) -> Self {
        Self { pan: a.pan + (b.pan - a.pan) * k, zoom: a.zoom + (b.zoom - a.zoom) * k }
    }
}

/// What the pointer is over: a port (node index, port, is it an output), a node, a wire (edge
/// index), a signal's line to a card it moves (its index in the frame's lines).
#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Port(usize, u8, bool),
    Node(usize),
    Wire(usize),
    Map(usize),
    /// A cable tie (its index in the scene's), and the × over one that takes it off.
    Tie(usize),
    Untie(usize),
    Empty,
}

/// What a node's (or the canvas') right-button menu asked for.
enum Act {
    Props(String),
    /// Turn a node into another kind: the node menu opens at the pointer to pick it.
    Replace(String, Pos2),
    /// Turn a built-in node into a Shader or Shader FX running the built-in's code.
    AsShader(String),
    Rename(String, String),
    Duplicate,
    Toggle(bool),
    Disconnect(String),
    Delete,
    Add(Pos2),
    Fit,
    Arrange,
    /// Frame the selected nodes together under a name; write words on the canvas at a point.
    Group,
    /// Move the selected signal nodes into the shared signals, a linked node left in their place.
    Share,
    /// A Shared node turned into the scene's own copy of what it's linked to.
    Local(String),
    /// A bend put on a cable (as ties name it) at a point of the screen.
    Bend(String, Pos2),
    Note(Pos2),
}

/// A zoom asked for by a key or the zoom menu, done (eased) where the canvas knows its size.
#[derive(Clone, Copy, PartialEq)]
pub enum ZoomTo {
    /// Every node (H, Shift+1).
    Fit,
    /// The selected nodes (Shift+2).
    Selection,
    /// The node the search found, in the middle at 100% (nearer than that helps nobody).
    Found,
    /// A level, about the view's center (Shift+0 is 1.0).
    Level(f32),
    /// Figma's next step in or out, about the pointer if it's on the canvas.
    In,
    Out,
}

enum Drag {
    /// The view, from where it was when the drag began.
    Pan { origin: Pos2, pan: Vec2 },
    /// The selection: `anchor` is the grabbed node and where it started, `origin` the pointer
    /// on the plane. One undo step: the merge closes on release.
    Nodes { anchor: (String, [f32; 2]), origin: Pos2 },
    /// A wire from an output; `lifted` is the input it was pulled off, if any.
    Wire { from: (String, u8), lifted: Option<(String, u8)> },
    /// A wire drawn back from a free input, to an output.
    Back { into: (String, u8) },
    /// A selection rectangle from `origin`; `base` was selected before (Shift adds).
    Band { origin: Pos2, base: Vec<String> },
    /// A cable tie slid along, `grab` where it was held from its middle (on the plane). One
    /// undo step.
    Tie { id: String, grab: Vec2 },
    /// A line drawn across cables with Alt: let go, a tie gathers those it crosses.
    Cut { origin: Pos2 },
    /// A signal's cable taken out of a card's jack (`node`, the `source`), from the signal's
    /// output `from`: onto another card it moves one of its values, onto nothing it's gone.
    Signal { from: (String, u8), node: String, source: String },
}

/// The node menu (TouchDesigner's OP Create dialog): search, pick, Enter.
pub struct Menu {
    /// Where a new node goes on the plane.
    graph: Pos2,
    /// A wire dropped on empty canvas: the new node gets wired from it.
    from: Option<(String, u8)>,
    /// A wire's input the new node goes into (its + button): the node goes in between.
    into: Option<(String, u8)>,
    /// A node to turn into the kind picked, instead of adding one (its menu's Replace).
    replace: Option<String>,
    query: String,
    /// The group whose tab is picked; None is All.
    tab: Option<&'static str>,
    selected: usize,
    /// Scroll the list to its top this frame.
    top: bool,
}

/// A row of the node menu: a kind, or (a Shared's) an output of the shared signals to link it
/// to, by its key ("shared:n_ab12/0") and its name.
#[derive(Clone)]
struct Pick {
    kind: &'static NodeKind,
    link: Option<(String, String)>,
}

impl Menu {
    fn new(graph: Pos2, from: Option<(String, u8)>, into: Option<(String, u8)>, replace: Option<String>) -> Self {
        Menu { graph, from, into, replace, query: String::new(), tab: None, selected: 0, top: true }
    }
}

/// Find a node: the words typed, which of the nodes they match is shown, and whether the field
/// has yet to take the keyboard.
pub struct Find {
    query: String,
    at: usize,
    focus: bool,
    /// When it opened (it drops in), once drawn.
    opened: Option<f64>,
}

impl Find {
    /// Open with `words` typed, on their first match (`VELO_DEMO_FIND`, screenshots).
    pub fn with(words: &str) -> Self {
        Self { query: words.to_string(), at: 0, focus: true, opened: None }
    }
}

impl Find {
    /// The field takes the keyboard again (the key that opens it, pressed while it's open).
    pub fn refocus(&mut self) {
        self.focus = true;
    }
}

impl Default for Find {
    fn default() -> Self {
        Self { query: String::new(), at: 0, focus: true, opened: None }
    }
}

/// The nodes of `scene` whose name or kind holds `words`, whatever the case, in its order.
fn found(scene: &Scene, words: &str) -> Vec<String> {
    let words = words.trim().to_lowercase();
    if words.is_empty() {
        return Vec::new();
    }
    scene.nodes.iter().filter(|n| n.name.to_lowercase().contains(&words) || n.kind.to_lowercase().contains(&words)).map(|n| n.id.clone()).collect()
}

/// What's being typed on the canvas: the id of the group or note, and its words so far.
struct Typing {
    id: String,
    text: String,
    focus: bool,
}

/// The canvas' UI state: the view per scene and the selection. Not saved, not undoable.
#[derive(Default)]
pub struct State {
    dot: Option<egui::TextureHandle>,
    dropped_at: Option<f64>,
    /// The listed outputs' recent values (node id, output), a sample every 1/30 s, and when
    /// the last was taken: the curves in Audio In's and Beat's rows.
    trails: HashMap<(String, u8), VecDeque<f32>>,
    trail_at: f64,
    // A hit travels once, even if its output fans out to several cables.
    hits: HashMap<Id, HitPulse>,
    cameras: HashMap<String, Camera>,
    /// The scenes whose view is still the fit they were given, each with that view and the
    /// room it was fitted to (the canvas' uncovered part, the card over it, its center): fitted
    /// again when the room changes, until the view is panned or zoomed.
    fitted: HashMap<String, (Camera, FitRoom)>,
    anim: Option<(Camera, Camera, f64)>,
    /// Where a wheel or pinch zoom is headed, and the screen point it zooms about.
    goal: Option<(f32, Pos2)>,
    pub selected: Vec<String>,
    /// A note chosen with a click: outlined, how its words are set in the inspector.
    pub note: Option<String>,
    /// The mouse held a Mapping's corner on an output when last looked.
    pub corner_drag: bool,
    /// A selected wire, by the input it ends at.
    pub wire: Option<(String, u8)>,
    /// A selected signal's line: the node it moves (one value or several), the source.
    pub map: Option<(String, String)>,
    /// Wires just made, by their input, and when: a light runs along each.
    pulses: Vec<((String, u8), f64)>,
    /// Ports a dragged wire is drawn to: a bubble round each, growing or going.
    bubbles: Vec<Bubble>,
    /// Wires just plugged in by hand: the end slides home, a ring spreads, lights run round the card.
    landings: Vec<Landing>,
    /// A wire let go of nowhere, springing back into its port.
    loose: Option<Loose>,
    /// The dragged cable's middle, hanging and swinging as it's moved (screen point, velocity).
    sag: Option<(Pos2, Vec2)>,
    /// The nodes a dragged wire can't go into: faded while it's dragged, and back after.
    dim: Vec<String>,
    /// The scene the selection belongs to.
    scene: Option<String>,
    drag: Option<Drag>,
    pub menu: Option<Menu>,
    /// Asked for by a key or a button; done where the canvas knows its size.
    pub open_menu: bool,
    /// The search over the canvas, while it's open.
    pub find: Option<Find>,
    pub zoom_to: Option<ZoomTo>,
    reveal: Option<String>,
    /// A group's name or a note's words being typed, where they are on the canvas.
    typing: Option<Typing>,
    /// A note was just added: its words are typed at once, the next frame.
    note_new: bool,
    /// The pointer was over a group's title or a note last frame.
    on_label: bool,
    /// Under the pointer last frame (the keymap's canvas keys work then).
    pub hovered: bool,
    /// The node whose parameters drop down under its card (its header's chevron).
    pub props: Option<String>,
    /// What the right button was pressed on: a node, or the empty canvas, and where.
    context: Option<(Option<String>, Pos2)>,
    /// The cable it was pressed on, as ties name it: its menu can put a bend there.
    context_cable: Option<String>,
    /// The Grid cell its inspector edits (from 0).
    pub grid_cell: usize,
    /// The Mapping surface its editors have picked (from 0), and the corner picked on it (a
    /// quad's top-left, top-right, bottom-right, bottom-left; a triangle's top, bottom-right,
    /// bottom-left): the arrows move that one.
    pub mapping: (usize, Option<usize>),
    /// The Mapping node whose editor is open, a window of its own, and whether its corners are
    /// on the outputs too, to be dragged there.
    pub mapping_editor: Option<String>,
    pub mapping_outputs: bool,
    /// A signal dropped on a card: its output ("n_ab12/4"), the card's node, where: the
    /// parameter it'll move is picked from a menu there.
    pick: Option<(String, String, Pos2)>,
    /// The part of the canvas no panel covers (last frame's): what fitting fills, where the
    /// zoom menu and empty state go. The panels float over the rest.
    pub view: Option<Rect>,
    /// The floating preview card over the canvas (last frame's), if it shows: fitting keeps
    /// the nodes out from under it.
    pub covered: Option<Rect>,
    pub preview_width: Option<f32>,
    /// Asked for by the toolbar or the menu: the nodes arranged, done where the canvas runs.
    pub arrange: bool,
    /// The nodes copied last (Cmd+C or X) and the wires among them: Velo's own clipboard, for
    /// any scene, not the system's.
    clip: Option<(Vec<velo_core::Node>, Vec<velo_core::Edge>)>,
    /// Their names, a line each, for the system's clipboard next frame: egui sends Cmd+V only
    /// while it holds something.
    pub copied: Option<String>,
    /// Asked for by a key: the copied nodes pasted where the canvas knows the pointer.
    pub paste: bool,
    /// Nodes just arranged: where each was and when, it slides to its place.
    glides: HashMap<String, ([f32; 2], f64)>,
    /// Signals just plugged into a card (its node, the source) and when: a ring leaves its jack.
    pub plug_ins: Vec<((String, String), f64)>,
    /// How far each card's open slot is out (0..1), by node.
    slots: HashMap<String, f32>,
    /// Ties just made, where and when: their cables cinch in.
    cinch: Vec<([f32; 2], f64)>,
    /// The toolbar's tie tool: a plain drag across cables ties them (as Alt+drag does).
    pub tie_tool: bool,
    /// The nodes hidden (the toolbar's eye): the picture behind, nothing over it.
    pub hidden: bool,
    /// The tie clicked last: Delete takes it off.
    tie: Option<String>,
    /// A signal's cable taken off one card and dropped on another (that card, the source): once
    /// a value of the new card is picked, the old card's lose it.
    repick: Option<(String, String)>,
    /// The recent audio peak, with a slow decay.
    peak: f32,
    /// The shared signals a Shared node's inspector may change from a scene (its Edit here),
    /// by their node's id: until the app closes, never saved.
    pub unlocked: std::collections::HashSet<String>,
}

/// A bubble round a port a dragged wire is drawn to: its size (0..1) on its way from `from` to
/// `to` since `at`, in the wire's color.
struct Bubble {
    port: (String, u8, bool),
    color: egui::Color32,
    from: f32,
    to: f32,
    at: f64,
}

impl Bubble {
    /// It pops in on a spring and shrinks away quicker.
    fn length(&self, motion: f32) -> f32 {
        motion * if self.to > self.from { 3.0 } else { 1.2 }
    }

    fn size(&self, now: f64, motion: f32) -> f32 {
        let length = self.length(motion);
        if length <= 0.0 {
            return self.to;
        }
        let k = (now - self.at) as f32 / length;
        self.from + (self.to - self.from) * if self.to > self.from { kit::spring(k) } else { kit::ease(k) }
    }

    fn moving(&self, now: f64, motion: f32) -> bool {
        ((now - self.at) as f32) < self.length(motion)
    }
}

/// A wire plugged in by hand: its input (what finds it), which end went in (the output, for one
/// drawn back from an input), where it was let go on the plane, its color, when.
struct Landing {
    to: (String, u8),
    output: bool,
    drop: Pos2,
    color: egui::Color32,
    at: f64,
}

/// A wire let go of nowhere: the port it springs back into (node, port, an output), where it
/// was let go on the plane, its color, when.
struct Loose {
    port: (String, u8, bool),
    drop: Pos2,
    color: egui::Color32,
    at: f64,
}

/// The chevron in a card's footer that drops its parameters down under it.
fn props_button(r: Rect, zoom: f32) -> Rect {
    Rect::from_center_size(pos2(r.right() - 14.0 * zoom, r.bottom() - FOOTER_H * zoom / 2.0), vec2(20.0, 18.0) * zoom)
}

fn power_button(r: Rect, zoom: f32) -> Rect {
    Rect::from_center_size(pos2(r.right() - 26.0 * zoom, r.top() + HEADER_H * zoom / 2.0), vec2(42.0, 22.0) * zoom)
}

fn paint_power(painter: &Painter, t: &Theme, b: Rect, zoom: f32, cat: egui::Color32, off: bool) {
    let color = if off { t.fg_muted } else { cat };
    let bg = if off { t.bg_field } else { Theme::mix(t.bg_field, cat, 0.16) };
    painter.rect(b.shrink(zoom), 5.0 * zoom, bg, Stroke::new(1.0, Theme::mix(bg, color, 0.55)), StrokeKind::Inside);
    kit::icon_at(painter, b.left_center() + vec2(10.0 * zoom, 0.0), icons::POWER, 12.0 * zoom, color);
    painter.text(b.center() + vec2(7.0 * zoom, 0.0), Align2::CENTER_CENTER, if off { "OFF" } else { "ON" }, mono(10.0 * zoom), color);
}

// Compare a pass to the actual frame budget, including external display pacing.
fn load_color(t: &Theme, ms: f32, budget: f32, limited: bool) -> egui::Color32 {
    if ms >= budget {
        t.error
    } else if limited || ms >= budget * 0.5 {
        t.warn
    } else {
        t.lit(widgets::TE_GREEN)
    }
}

/// A card's content: its picture, meters or curve, between the header and the footer.
fn viewer_rect(r: Rect, zoom: f32) -> Rect {
    Rect::from_min_max(pos2(r.left() + 1.0, r.top() + HEADER_H * zoom + 0.5), pos2(r.right() - 1.0, r.bottom() - FOOTER_H * zoom - 0.5))
}

/// The middle of a listed output's row (under the deck, when the card has one).
fn row_y(r: Rect, zoom: f32, deck: f32, row: usize) -> f32 {
    r.top() + (HEADER_H + deck + (row as f32 + 0.5) * ROW_H) * zoom
}

/// A card's width on the plane: an Audio In's twice the others', for its deck and its curves.
fn node_w(kind: &str) -> f32 {
    if kind == velo_core::AUDIO { 2.0 * NODE_W } else { NODE_W }
}

/// How tall the meter panel under a card's header is (an Audio In's), on the plane.
fn deck_h(kind: &str) -> f32 {
    if kind == velo_core::AUDIO { DECK_H } else { 0.0 }
}

/// A card on the plane at `pos`, its jacks apart: as tall as its rows or its inputs need. Its
/// place is a usual card's top left: a wider one reaches further left, its outputs where they were.
fn plane_rect(scene: &Scene, n: &velo_core::Node, pos: [f32; 2]) -> Rect {
    let w = node_w(&n.kind);
    let h = match rows(scene, n) {
        Some(list) => HEADER_H + deck_h(&n.kind) + list.len().max(1) as f32 * ROW_H + FOOTER_H,
        None => {
            let scope = node_kind(&n.kind).is_some_and(|k| k.category == velo_core::Category::Signal) && n.kind != velo_core::LFO;
            HEADER_H + ports_span(velo_core::inputs_shown(scene, n)).max(if scope { SCOPE_H } else { 0.0 }) + FOOTER_H
        }
    };
    Rect::from_min_size(pos2(pos[0] + NODE_W - w, pos[1]), vec2(w, h))
}

/// The signals plugged into a card, a jack each under its footer: their sources, in order. A
/// shared signal's jack has no line on the canvas (its node is on the shared signals' own).
fn jacks(n: &velo_core::Node) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for m in n.mappings.iter().filter(|m| velo_core::signal_output(&m.source).or_else(|| velo_core::shared_output(&m.source)).is_some()) {
        if !out.contains(&m.source.as_str()) {
            out.push(&m.source);
        }
    }
    out
}

/// A card on the plane with its jacks: what it takes of the canvas.
fn plane_room(scene: &Scene, n: &velo_core::Node) -> Rect {
    let r = plane_rect(scene, n, n.pos);
    Rect::from_min_size(r.min, r.size() + vec2(0.0, jacks(n).len() as f32 * JACK_H))
}

/// A tie to make: where on the plane, and the cables it holds (as ties name them).
pub type Held = ([f32; 2], Vec<String>);
/// A link that skips columns, and where it goes through each column it crosses: in, out.
type Lane = ((usize, usize), Vec<[Pos2; 2]>);
/// The room a lane takes between a column's boxes, and how far past the column it reaches.
const LANE_H: f32 = 16.0;
const LANE_REACH: f32 = 20.0;

/// Boxes laid out to read left to right: a column per step from where a box starts (what feeds
/// it is in a column before; a `pinned` one, an Output, in the last), each column's boxes in the
/// order of what feeds them, right-aligned and spaced. `ys` breaks ties: where each stood. Each
/// box's place, from the first column's left edge; and, for each link that skips columns, its
/// lane through each one it crosses (where it comes in, where it goes out): room kept free
/// between that column's boxes, so its cable passes between them, not under them. And where
/// each box's column starts (a box narrower than its column stands in from there).
fn layered(sizes: &[Vec2], links: &[(usize, usize)], pinned: &[bool], ys: &[f32]) -> (Vec<Rect>, Vec<Lane>, Vec<f32>) {
    let count = sizes.len();
    let mut links = links.to_vec();
    links.retain(|(a, b)| a != b);
    links.sort_unstable();
    links.dedup();
    // a link that closes a loop (two groups feeding each other) pushes nothing right: found
    // depth first, in order, so the same links are left out each time
    fn walk(i: usize, links: &[(usize, usize)], state: &mut [u8], flow: &mut Vec<(usize, usize)>) {
        state[i] = 1;
        for &(a, b) in links.iter().filter(|l| l.0 == i) {
            if state[b] != 1 {
                flow.push((a, b));
                if state[b] == 0 {
                    walk(b, links, state, flow);
                }
            }
        }
        state[i] = 2;
    }
    let (mut state, mut flow) = (vec![0u8; count], Vec::new());
    for i in 0..count {
        if state[i] == 0 {
            walk(i, &links, &mut state, &mut flow);
        }
    }
    // a box's column: one past the furthest of what feeds it
    let mut col = vec![0usize; count];
    for _ in 0..count {
        let mut moved = false;
        for &(a, b) in &flow {
            if col[b] <= col[a] && col[a] + 1 < count {
                (col[b], moved) = (col[a] + 1, true);
            }
        }
        if !moved {
            break;
        }
    }
    let last = col.iter().copied().max().unwrap_or(0);
    for i in (0..count).filter(|&i| pinned[i]) {
        col[i] = last;
    }
    // a box nothing feeds sits just before the first one it feeds, near it, not far left
    for i in (0..count).filter(|&i| !links.iter().any(|&(_, b)| b == i)) {
        if let Some(first) = links.iter().filter(|&&(a, _)| a == i).map(|&(_, b)| col[b]).min() {
            col[i] = col[i].max(first.saturating_sub(1));
        }
    }
    // the lanes: a slim box in each column a link skips, stacked with the others so it gets
    // room of its own, level with what it joins. A box's links share its lane in a column
    let (mut sizes, mut ys) = (sizes.to_vec(), ys.to_vec());
    let mut lane_of: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut joins: Vec<(usize, usize)> = Vec::new();
    let mut chains: Vec<((usize, usize), Vec<usize>)> = Vec::new();
    for &(a, b) in &links {
        if !flow.contains(&(a, b)) || col[b] <= col[a] + 1 {
            joins.push((a, b));
            continue;
        }
        let (mut from, mut chain) = (a, Vec::new());
        for c in col[a] + 1..col[b] {
            let lane = *lane_of.entry((a, c)).or_insert_with(|| {
                sizes.push(vec2(0.0, LANE_H));
                // (under the boxes it's level with, wherever those stood: arranged again, the same)
                ys.push(f32::MAX);
                col.push(c);
                sizes.len() - 1
            });
            joins.push((from, lane));
            chain.push(lane);
            from = lane;
        }
        joins.push((from, b));
        chains.push(((a, b), chain));
    }
    joins.sort_unstable();
    joins.dedup();
    let (links, boxes, count) = (joins, count, sizes.len());
    let columns: Vec<Vec<usize>> = (0..=last).map(|c| (0..count).filter(|&i| col[i] == c).collect()).collect();
    // each box level with what it's linked to, pushed down past the one above it: left to
    // right with what feeds it, then right to left the ones nothing feeds, with what they feed
    const GAP_X: f32 = 2.0 * SPACING;
    const GAP_Y: f32 = 40.0;
    let mut center = vec![0.0f32; count];
    let mean = |ys: Vec<f32>| (!ys.is_empty()).then(|| ys.iter().sum::<f32>() / ys.len() as f32);
    let stack = |list: &[usize], want: &[Option<f32>], center: &mut Vec<f32>| {
        let mut order: Vec<usize> = (0..list.len()).collect();
        order.sort_by(|&a, &b| want[a].unwrap_or(f32::MAX).total_cmp(&want[b].unwrap_or(f32::MAX)).then(ys[list[a]].total_cmp(&ys[list[b]])));
        let mut floor: Option<f32> = None;
        for k in order {
            let (i, h) = (list[k], sizes[list[k]].y);
            let top = match (want[k].map(|c| c - h / 2.0), floor) {
                (Some(w), Some(f)) => w.max(f),
                (Some(w), None) => w,
                (None, Some(f)) => f,
                (None, None) => 0.0,
            };
            center[i] = top + h / 2.0;
            floor = Some(top + h + GAP_Y);
        }
    };
    for list in &columns {
        let want: Vec<Option<f32>> = list.iter().map(|&i| mean(links.iter().filter(|&&(a, b)| b == i && col[a] < col[i]).map(|&(a, _)| center[a]).collect())).collect();
        stack(list, &want, &mut center);
    }
    for list in columns.iter().rev() {
        let want: Vec<Option<f32>> = list
            .iter()
            .map(|&i| match links.iter().any(|&(_, b)| b == i) {
                true => Some(center[i]),
                false => mean(links.iter().filter(|&&(a, b)| a == i && col[b] > col[i]).map(|&(_, b)| center[b]).collect()).or(Some(center[i])),
            })
            .collect();
        stack(list, &want, &mut center);
    }
    // the columns side by side, boxes right-aligned in theirs: wider ones reach left. A lane
    // runs its column's whole width, a little past each side
    let (mut placed, mut starts) = (vec![Rect::NOTHING; count], vec![0.0; boxes]);
    let mut x = 0.0;
    for list in columns.iter().filter(|l| !l.is_empty()) {
        let width = list.iter().map(|&i| sizes[i].x).fold(0.0, f32::max);
        for &i in list {
            if i < boxes {
                starts[i] = x;
            }
            placed[i] = if i < boxes { Rect::from_min_size(pos2(x + width - sizes[i].x, center[i] - sizes[i].y / 2.0), sizes[i]) } else { Rect::from_x_y_ranges(x - LANE_REACH..=x + width + LANE_REACH, center[i]..=center[i]) };
        }
        x += width + GAP_X;
    }
    let lanes = chains.into_iter().map(|(link, chain)| (link, chain.into_iter().map(|lane| [placed[lane].left_top(), placed[lane].right_top()]).collect())).collect();
    placed.truncate(boxes);
    (placed, lanes, starts)
}

/// Shared by the toolbar and the last step of a chat reply. Explicit scene ids
/// let the latter run with the canvas closed, without changing the selection.
fn arrange_ops(scene: &Scene, curved: bool, mut animation: Option<(&mut State, f64)>) -> Vec<(&'static str, Value)> {
    let (moves, mut ties) = arrange(scene);
    let mut ops = Vec::new();
    for (node, to) in &moves {
        if let Some((st, now)) = &mut animation
            && let Some(n) = scene.node(node)
        {
            st.glides.insert(node.clone(), (n.pos, *now));
        }
        ops.push(("node.move", json!({ "scene": scene.id, "node": node, "pos": to })));
    }
    // A lane holds cables clear of the cards. Curves also get bundles where
    // they leave an output or meet an input, as if the old ties were gone.
    if curved {
        let moves: HashMap<_, _> = moves.into_iter().collect();
        let bare = Scene { ties: Vec::new(), ..scene.clone() };
        for (at, cables) in bundles(&bare, &|n| moves.get(&n.id).copied().unwrap_or(n.pos)) {
            ties.push(([at.x, at.y], cables));
            if let Some((st, now)) = &mut animation {
                st.cinch.push(([at.x, at.y], *now));
            }
        }
    }
    // Keep existing tie ids when the routing is already right.
    if !scene.ties.iter().map(|t| (t.pos, &t.cables)).eq(ties.iter().map(|(pos, cables)| (*pos, cables))) {
        for tie in &scene.ties {
            ops.push(("tie.remove", json!({ "scene": scene.id, "tie": tie.id })));
        }
        for (at, cables) in ties {
            ops.push(("tie.add", json!({ "scene": scene.id, "pos": at, "cables": cables })));
        }
    }
    ops
}

impl App {
    pub(crate) fn arrange_after_reply(&mut self, scene_id: &str) {
        let Some(scene) = self.session.project.scene(scene_id) else { return };
        let ops = arrange_ops(scene, !self.settings.circuit_cables, None);
        if !ops.is_empty() {
            // Fit only this graph when it is next drawn, even if another scene
            // has been selected since the request.
            self.canvas.cameras.remove(scene_id);
            for (op, props) in ops {
                self.run_merge(op, props, crate::agent::MERGE);
            }
        }
    }
}

/// Where each node goes for the graph to read left to right ([`layered`]: a signal before what
/// it moves, the Output last), the whole centered where it was. A group is one box among the
/// others, its nodes arranged the same way inside it: they stay together, and nothing else lands
/// in its frame. A cable that would cross a column of cards gets a lane between them
/// ([`layered`]), held there by a tie where it comes into the column and one where it leaves
/// (the cables of one lane in one tie). The nodes that move and where to, and those ties: where,
/// and which cables (as ties name them).
pub fn arrange(scene: &Scene) -> (Vec<(String, [f32; 2])>, Vec<Held>) {
    let nodes = &scene.nodes;
    let index: HashMap<&str, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
    // what feeds what: wires, and signals into what they move
    let mut links: Vec<(usize, usize)> = scene.edges.iter().filter_map(|e| Some((*index.get(e.from.0.as_str())?, *index.get(e.to.0.as_str())?))).collect();
    // (and each cable by its name, for the ties)
    let mut cables: Vec<(usize, usize, String)> = scene.edges.iter().filter_map(|e| Some((*index.get(e.from.0.as_str())?, *index.get(e.to.0.as_str())?, velo_core::Tie::wire(&e.to)))).collect();
    for (j, n) in nodes.iter().enumerate() {
        links.extend(n.mappings.iter().filter_map(|m| velo_core::signal_output(&m.source).and_then(|(id, _)| index.get(id)).map(|&i| (i, j))));
        cables.extend(jacks(n).into_iter().filter_map(|source| Some((*index.get(velo_core::signal_output(source)?.0)?, j, velo_core::Tie::line(&n.id, source)))));
    }
    let size = |i: usize| plane_room(scene, &nodes[i]).size();
    let output = |i: usize| node_kind(&nodes[i].kind).is_some_and(|k| k.category == velo_core::Category::Output);
    // the boxes: a group's nodes (a node is in one group), then each node by itself
    const LONE: usize = usize::MAX;
    let (mut of, mut boxes): (Vec<usize>, Vec<(Vec<usize>, bool)>) = (vec![LONE; nodes.len()], Vec::new());
    for g in &scene.groups {
        let held: Vec<usize> = g.nodes.iter().filter_map(|id| index.get(id.as_str()).copied()).filter(|&i| of[i] == LONE).collect();
        if !held.is_empty() {
            held.iter().for_each(|&i| of[i] = boxes.len());
            boxes.push((held, true));
        }
    }
    for (i, of) in of.iter_mut().enumerate().filter(|(_, of)| **of == LONE) {
        *of = boxes.len();
        boxes.push((vec![i], false));
    }
    // inside each box: its nodes' places from its top left, the room it takes (a group's with
    // its frame and title), and its own lanes, by the nodes they join
    let inside: Vec<(Vec<Rect>, Vec2, Vec<Lane>)> = boxes
        .iter()
        .map(|(held, group)| {
            let at = |i: usize| held.iter().position(|&h| h == i);
            let wires: Vec<(usize, usize)> = links.iter().filter_map(|&(a, b)| Some((at(a)?, at(b)?))).collect();
            let sizes: Vec<Vec2> = held.iter().map(|&i| size(i)).collect();
            let (places, lanes, _) = layered(&sizes, &wires, &held.iter().map(|&i| output(i)).collect::<Vec<_>>(), &held.iter().map(|&i| nodes[i].pos[1]).collect::<Vec<_>>());
            // (a lane above or below every card makes the frame taller)
            let all = places.iter().copied().chain(lanes.iter().flat_map(|(_, l)| l.iter().map(|[a, b]| Rect::from_two_pos(*a, *b)))).reduce(Rect::union).unwrap_or(Rect::ZERO);
            let (pad, title) = if *group { (GROUP_PAD, GROUP_TITLE) } else { (0.0, 0.0) };
            let by = vec2(pad, pad + title) - all.min.to_vec2();
            let lanes = lanes.into_iter().map(|((a, b), l)| ((held[a], held[b]), l.into_iter().map(|p| p.map(|p| p + by)).collect())).collect();
            (places.iter().map(|r| r.translate(by)).collect(), all.size() + vec2(2.0 * pad, 2.0 * pad + title), lanes)
        })
        .collect();
    let sizes: Vec<Vec2> = inside.iter().map(|(_, room, _)| *room).collect();
    let wires: Vec<(usize, usize)> = links.iter().map(|&(a, b)| (of[a], of[b])).collect();
    let pinned: Vec<bool> = boxes.iter().map(|(held, _)| held.iter().any(|&i| output(i))).collect();
    let ys: Vec<f32> = boxes.iter().map(|(held, _)| held.iter().map(|&i| nodes[i].pos[1]).fold(f32::INFINITY, f32::min)).collect();
    let (places, lanes, starts) = layered(&sizes, &wires, &pinned, &ys);
    // a card's place is a usual card's top left: wider ones reach left
    let mut rooms = vec![Rect::NOTHING; nodes.len()];
    for (b, (held, _)) in boxes.iter().enumerate() {
        for (k, &i) in held.iter().enumerate() {
            rooms[i] = inside[b].0[k].translate(places[b].min.to_vec2());
        }
    }
    let shift = match (bounds(scene, None), rooms.iter().copied().reduce(Rect::union)) {
        (Some(old), Some(new)) => old.center() - new.center(),
        _ => Vec2::ZERO,
    };
    let place = |r: Rect| [(r.right() - NODE_W + shift.x).round(), (r.top() + shift.y).round()];
    let to: Vec<[f32; 2]> = rooms.iter().map(|r| place(*r)).collect();
    let stands = |n: &velo_core::Node| index.get(n.id.as_str()).map_or(n.pos, |&i| to[i]);
    // each cable's lanes: between two boxes the boxes', inside a group the group's own. The
    // cables through one point are one tie's
    let mut ties: Vec<Held> = Vec::new();
    for (a, b, key) in cables {
        let mut through: Vec<Pos2> = if of[a] == of[b] {
            let by = places[of[a]].min.to_vec2();
            inside[of[a]].2.iter().filter(|(link, _)| *link == (a, b)).flat_map(|(_, l)| l.iter().flatten().map(move |p| *p + by + shift)).collect()
        } else {
            lanes.iter().filter(|(link, _)| *link == (of[a], of[b])).flat_map(|(_, l)| l.iter().flatten().map(|p| *p + shift)).collect()
        };
        // into a card narrower than its column: a bend where the column starts, level with the
        // input, so the cable climbs in the gap between the columns and comes in level, not
        // across the wider boxes above and below
        let lone = of[a] != of[b] && !boxes[of[b]].1 && rooms[b].left() > starts[of[b]] + 1.0;
        if let (true, Some((from, into))) = (lone, plane_ends(scene, &key, &stands)) {
            let last = through.last().map_or(from.y, |p| p.y);
            if (last - into.y).abs() >= 1.0 {
                through.push(pos2(starts[of[b]] + shift.x - LANE_REACH, into.y));
            }
        }
        for p in through {
            let at = [p.x.round(), p.y.round()];
            match ties.iter_mut().find(|(q, _)| *q == at) {
                Some((_, held)) => held.push(key.clone()),
                None => ties.push((at, vec![key.clone()])),
            }
        }
    }
    (to.into_iter().enumerate().filter(|&(i, p)| nodes[i].pos != p).map(|(i, p)| (nodes[i].id.clone(), p)).collect(), ties)
}

/// How long a tie keeps its cables straight and level, side by side, and how far apart.
const TIE_RUN: f32 = 30.0;
const TIE_GAP: f32 = 4.0;
/// How long a bend (a tie of one cable) keeps its cable level.
const BEND_RUN: f32 = 6.0;
/// How near (screen points) a dragged tie lines up with a port or another tie of its cables.
const BEND_SNAP: f32 = 7.0;

/// A cable from `a` to `b` through the ties holding it (screen points: its own place in each
/// bundle, left to right), straight through each, curving between.
fn routed(a: Pos2, b: Pos2, through: &[(Pos2, f32)], zoom: f32) -> Vec<Pos2> {
    let (mut pts, mut from) = (Vec::new(), a);
    for &(p, run) in through {
        // (how long it runs level there: a bundle's tie holds it straight, a bend barely)
        let half = vec2(run * zoom / 2.0, 0.0);
        pts.extend(bezier(from, p - half, zoom));
        from = p + half;
    }
    pts.extend(bezier(from, b, zoom));
    pts
}

/// How far a cable runs level out of an output and into an input before it turns, as a trace.
const STUB: f32 = 14.0;

/// From `a` to `b` as a circuit's trace: runs that are level, upright or at 45° and nothing
/// else. A level run, the slope, a level run; where it climbs more than it travels, a slope, an
/// upright run, a slope. Two points level, upright or at 45° of each other: one straight run.
fn leg(a: Pos2, b: Pos2) -> Vec<Pos2> {
    let d = b - a;
    let (dx, dy) = (d.x.abs(), d.y.abs());
    if dx < 0.5 || dy < 0.5 || (dx - dy).abs() < 0.5 {
        return vec![a, b];
    }
    let (sx, sy) = (d.x.signum(), d.y.signum());
    let turn = if dx > dy { vec2(sx * (dx - dy) / 2.0, 0.0) } else { vec2(sx * dx / 2.0, sy * dx / 2.0) };
    vec![a, a + turn, b - turn, b]
}

/// A cable from `a` to `b` as a trace ([`leg`]) through the ties holding it (as [`routed`] takes
/// them): level out of the output and into the input, level through a bundle's tie, turning at a
/// bend.
fn traced(a: Pos2, b: Pos2, through: &[(Pos2, f32)], zoom: f32) -> Vec<Pos2> {
    let stub = vec2(STUB * zoom, 0.0);
    let mut stops = vec![a, a + stub];
    for &(p, run) in through {
        // (a bend is a point; a bundle's tie holds its cables level a little)
        let half = if run > BEND_RUN { vec2(run * zoom / 2.0, 0.0) } else { Vec2::ZERO };
        stops.extend([p - half, p + half]);
    }
    stops.extend([b - stub, b]);
    let mut pts = vec![a];
    for pair in stops.windows(2) {
        for p in leg(pair[0], pair[1]).into_iter().skip(1) {
            if pts.last().is_none_or(|q| q.distance(p) > 0.25) {
                pts.push(p);
            }
        }
    }
    pts
}

/// Where a cable starts and ends on the plane, as a tie names it, each node at `at(node)`: an
/// output, and an input or a jack.
fn plane_ends(scene: &Scene, key: &str, at: &dyn Fn(&velo_core::Node) -> [f32; 2]) -> Option<(Pos2, Pos2)> {
    let output = |id: &str, p: u8| {
        let n = scene.node(id)?;
        let r = plane_rect(scene, n, at(n));
        Some(match rows(scene, n) {
            Some(list) => pos2(r.right(), row_y(r, 1.0, deck_h(&n.kind), list.iter().position(|&q| q == p).unwrap_or(0))),
            None => port_pos(&n.kind, r, 1.0, node_kind(&n.kind).map_or(1, |k| k.outputs.len()), p, true),
        })
    };
    match key.split_once(' ') {
        Some((node, source)) => {
            let (from, p) = velo_core::signal_output(source)?;
            let n = scene.node(node)?;
            let r = plane_rect(scene, n, at(n));
            let k = jacks(n).iter().position(|s| *s == source)?;
            Some((output(from, p)?, jack_socket(Rect::from_min_size(r.left_bottom(), vec2(r.width(), 0.0)), 1.0, k)))
        }
        None => {
            let e = scene.edges.iter().find(|e| velo_core::Tie::wire(&e.to) == key)?;
            let n = scene.node(&e.to.0)?;
            let to = port_pos(&n.kind, plane_rect(scene, n, at(n)), 1.0, velo_core::inputs_shown(scene, n), e.to.1, false);
            Some((output(&e.from.0, e.from.1)?, to))
        }
    }
}

/// The bundles worth a tie, nodes at `at(node)`: two or more cables from one output, tied just
/// past it, and two or more into one node, tied just before it; none a tie already holds all of.
fn bundles(scene: &Scene, at: &dyn Fn(&velo_core::Node) -> [f32; 2]) -> Vec<(Pos2, Vec<String>)> {
    let keys: Vec<String> = scene.edges.iter().map(|e| velo_core::Tie::wire(&e.to)).chain(scene.nodes.iter().flat_map(|n| jacks(n).into_iter().map(|s| velo_core::Tie::line(&n.id, s)))).collect();
    let mut from: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut into: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for key in keys {
        let nodes = cable_nodes(scene, &key);
        if let [source, target] = nodes[..] {
            let out = match key.split_once(' ') {
                Some((_, s)) => s.to_string(),
                None => scene.edges.iter().find(|e| velo_core::Tie::wire(&e.to) == key).map_or_else(|| source.to_string(), |e| velo_core::Tie::wire(&e.from)),
            };
            from.entry(out).or_default().push(key.clone());
            into.entry(target.to_string()).or_default().push(key);
        }
    }
    let held = |cables: &[String]| scene.ties.iter().any(|t| cables.iter().all(|c| t.cables.contains(c)));
    let mut out = Vec::new();
    for (side, groups) in [(1.0, from), (-1.0, into)] {
        for cables in groups.into_values().filter(|c| c.len() >= 2 && !held(c)) {
            let ends: Vec<(Pos2, Pos2)> = cables.iter().filter_map(|c| plane_ends(scene, c, at)).collect();
            if ends.is_empty() {
                continue;
            }
            // past the output's edge, or before the node's, level with where the cables meet it
            let edge: Vec<Pos2> = ends.iter().map(|(a, b)| if side > 0.0 { *a } else { *b }).collect();
            let y = edge.iter().map(|p| p.y).sum::<f32>() / edge.len() as f32;
            out.push((pos2(edge[0].x + side * SPACING, y), cables));
        }
    }
    out
}

/// The nodes a cable joins, as a tie names it: a wire's two, a signal's line's source and card.
fn cable_nodes<'a>(scene: &'a Scene, key: &'a str) -> Vec<&'a str> {
    match key.split_once(' ') {
        Some((node, source)) => velo_core::signal_output(source).map_or(vec![node], |(from, _)| vec![from, node]),
        None => {
            let to = key.rsplit_once('/').map_or(key, |(node, _)| node);
            let from = scene.edges.iter().find(|e| velo_core::Tie::wire(&e.to) == key).map(|e| e.from.0.as_str());
            from.into_iter().chain([to]).collect()
        }
    }
}

/// A tie on screen round its `n` cables `gap` apart: a capsule standing across them.
fn tie_rect(at: Pos2, n: usize, gap: f32, zoom: f32) -> Rect {
    // one cable: a bend, a round point on it
    if n <= 1 {
        return Rect::from_center_size(at, Vec2::splat(9.0 * zoom.max(0.6)));
    }
    Rect::from_center_size(at, vec2(8.0 * zoom.max(0.6), n.max(1) as f32 * gap + 10.0 * zoom.max(0.6)))
}

/// The × over a tie that takes it off (shown while the pointer is near it or it's chosen).
fn untie_badge(tie: Rect) -> Rect {
    Rect::from_center_size(tie.center_top() - vec2(0.0, 11.0), vec2(14.0, 14.0))
}

/// Whether the segments `a`–`b` and `c`–`d` cross.
fn crosses(a: Pos2, b: Pos2, c: Pos2, d: Pos2) -> bool {
    let side = |p: Pos2, q: Pos2, r: Pos2| (q - p).x * (r - p).y - (q - p).y * (r - p).x;
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}

/// Where a jack's socket is, the `k`th line of a card's strip of them: on the card's left edge,
/// as its inputs are.
fn jack_socket(strip: Rect, zoom: f32, k: usize) -> Pos2 {
    pos2(strip.left(), strip.top() + (k as f32 + 0.5) * JACK_H * zoom)
}

fn node_rect(cam: &Camera, center: Pos2, pos: [f32; 2]) -> Rect {
    Rect::from_min_size(cam.screen(center, pos2(pos[0], pos[1])), vec2(NODE_W, NODE_H) * cam.zoom)
}

/// How far down a card its ports spread: along the viewer, or further when they're many (a
/// Blend of sixteen), a port at least every [`PORT_GAP`].
fn ports_span(count: usize) -> f32 {
    VIEWER_H.max((count as f32 + 1.0) * PORT_GAP)
}

const PORT_GAP: f32 = 9.0;

/// Inputs down the left edge, outputs down the right, spread along the viewer.
fn port_pos(kind: &str, r: Rect, zoom: f32, count: usize, i: u8, output: bool) -> Pos2 {
    let top = r.top() + HEADER_H * zoom;
    if kind == velo_core::BEAT_KICK {
        return if output { pos2(r.right(), top + 78. * zoom) } else { pos2(r.left(), kick_track(r, zoom, i as usize).center().y) };
    }
    // along the card's own viewer: a taller card (a signal's, a Blend of sixteen) spreads them over all of it
    let span = (r.height() / zoom - HEADER_H - FOOTER_H).max(ports_span(count));
    let y = top + span * zoom * (f32::from(i) + 1.0) / (count as f32 + 1.0);
    pos2(if output { r.right() } else { r.left() }, y)
}

/// A multi-output signal node's outputs, listed as rows in its card: those not hidden (its
/// `hidden` parameter, a bit per output), and any in use whatever it says.
pub fn rows(scene: &Scene, n: &velo_core::Node) -> Option<Vec<u8>> {
    let k = node_kind(&n.kind).filter(|k| k.category == velo_core::Category::Signal && k.outputs.len() > 1)?;
    let hidden = n.params.get("hidden").map_or(0, |v| v[0] as u32);
    Some((0..k.outputs.len() as u8).filter(|&p| hidden & (1 << p) == 0 || output_used(scene, &n.id, p)).collect())
}

/// Whether a node's output is wired or mapped.
pub fn output_used(scene: &Scene, node: &str, port: u8) -> bool {
    scene.edges.iter().any(|e| e.from.0 == node && e.from.1 == port) || scene.nodes.iter().flat_map(|m| &m.mappings).any(|m| velo_core::signal_output(&m.source) == Some((node, port)))
}

/// The nodes' bounds on the plane (some ids only, or all).
fn bounds(scene: &Scene, only: Option<&[String]>) -> Option<Rect> {
    let mut nodes = scene.nodes.iter().filter(|n| only.is_none_or(|ids| ids.contains(&n.id))).map(|n| plane_room(scene, n));
    let first = nodes.next()?;
    Some(nodes.fold(first, |a, r| a.union(r)))
}

/// Point to the nearest node only when every node is out of sight.
fn offscreen_target(view: Rect, covered: Option<Rect>, cards: &[Rect], strips: &[Rect]) -> Option<usize> {
    let mut closest = None;
    let mut best = f32::INFINITY;
    for (i, (card, strip)) in cards.iter().zip(strips).enumerate() {
        let shell = card.union(*strip);
        if view.intersects(shell) && !covered.is_some_and(|r| r.contains_rect(shell.intersect(view))) {
            return None;
        }
        let d = shell.distance_sq_to_pos(view.center());
        if d < best {
            best = d;
            closest = Some(i);
        }
    }
    closest
}

/// The zoom that fits `b` in `view` with a margin.
fn fit_zoom(b: Rect, view: Rect) -> f32 {
    ((view.width() - 2.0 * FIT_MARGIN).max(50.0) / b.width()).min((view.height() - 2.0 * FIT_MARGIN).max(50.0) / b.height())
}

/// The view that centers `b` in `view` (the uncovered part of the canvas, whose center is
/// `center`'s offset), no closer than `max` zoom.
fn fit(b: Option<Rect>, center: Pos2, view: Rect, max: f32) -> Camera {
    let Some(b) = b else { return Camera { pan: view.center() - center, zoom: 1.0 } };
    let zoom = fit_zoom(b, view).clamp(MIN_ZOOM, max);
    Camera { pan: view.center() - center - b.center().to_vec2() * zoom, zoom }
}

/// The part of `view` beside a card floating over it (left, right, above or below) where the
/// nodes `b` come out largest, so they're fitted where they're seen; `view` itself when
/// there's no card, or what's left beside it is too small to hold a graph.
fn uncovered(view: Rect, card: Option<Rect>, b: Option<Rect>) -> Rect {
    let Some(c) = card.map(|c| c.expand(FIT_MARGIN / 2.0)).filter(|c| c.intersects(view)) else { return view };
    let sides = [
        Rect::from_min_max(view.min, Pos2::new(c.left(), view.bottom())),
        Rect::from_min_max(Pos2::new(c.right(), view.top()), view.max),
        Rect::from_min_max(view.min, Pos2::new(view.right(), c.top())),
        Rect::from_min_max(Pos2::new(view.left(), c.bottom()), view.max),
    ];
    let room = |r: &Rect| b.map_or(r.area(), |b| fit_zoom(b, *r));
    let best = sides.into_iter().filter(|r| r.width() >= 240.0 && r.height() >= 180.0).max_by(|x, y| room(x).total_cmp(&room(y)));
    best.unwrap_or(view)
}

/// How far out you can zoom: until every node shows (Figma-style, recomputed as the graph
/// grows), and at least to [`ZOOM_FLOOR`] so an empty scene doesn't zoom out forever.
fn min_zoom(scene: &Scene, view: Rect) -> f32 {
    bounds(scene, None).map_or(ZOOM_FLOOR, |b| fit_zoom(b, view).min(ZOOM_FLOOR)).max(MIN_ZOOM)
}

/// Figma's next zoom step in or out from `z`.
fn step(z: f32, up: bool) -> f32 {
    if up { STEPS.into_iter().find(|s| *s > z * 1.001).unwrap_or(MAX_ZOOM) } else { STEPS.into_iter().rev().find(|s| *s < z * 0.999).unwrap_or(MIN_ZOOM) }
}

/// A wire's curve, leaving the output and entering the input horizontally.
fn bezier(a: Pos2, b: Pos2, zoom: f32) -> Vec<Pos2> {
    let [c1, c2] = handles(a, b, zoom);
    let n = ((a.distance(b) / 12.0) as usize).clamp(8, 40);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            (a.to_vec2() * (u * u * u) + c1.to_vec2() * (3.0 * u * u * t) + c2.to_vec2() * (3.0 * u * t * t) + b.to_vec2() * (t * t * t)).to_pos2()
        })
        .collect()
}

fn handles(a: Pos2, b: Pos2, zoom: f32) -> [Pos2; 2] {
    let dx = ((b.x - a.x).abs() * 0.5).max(48.0 * zoom);
    [a + vec2(dx, 0.0), b - vec2(dx, 0.0)]
}

fn near_polyline(p: Pos2, pts: &[Pos2], reach: f32) -> bool {
    pts.windows(2).any(|s| foot(s[0], s[1], p).distance(p) <= reach)
}

/// The point of the segment `a`–`b` nearest `p`.
fn foot(a: Pos2, b: Pos2, p: Pos2) -> Pos2 {
    let k = ((p - a).dot(b - a) / a.distance_sq(b).max(1e-6)).clamp(0.0, 1.0);
    a + (b - a) * k
}

/// A polyline's point nearest `p`, when it passes within `reach` of it.
fn nearest(pts: &[Pos2], p: Pos2, reach: f32) -> Option<Pos2> {
    pts.windows(2).map(|w| foot(w[0], w[1], p)).min_by(|x, y| x.distance(p).total_cmp(&y.distance(p))).filter(|q| q.distance(p) <= reach)
}

/// The point a fraction `k` of the way along a polyline.
fn along(pts: &[Pos2], k: f32) -> Pos2 {
    let mut left = pts.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>() * k.clamp(0.0, 1.0);
    for w in pts.windows(2) {
        let l = w[0].distance(w[1]);
        if left <= l {
            return w[0] + (w[1] - w[0]) * (left / l.max(1e-6));
        }
        left -= l;
    }
    pts.last().copied().unwrap_or_default()
}

#[derive(Default)]
struct HitPulse {
    high: bool,
    at: Option<f64>,
}

impl HitPulse {
    fn sample(&mut self, now: f64, level: f32) -> Option<f32> {
        if !self.high && level >= 0.4 {
            self.high = true;
            self.at = Some(now);
        } else if level < 0.25 {
            self.high = false;
        }
        let phase = ((now - self.at?) * 2.) as f32;
        (0.0..1.0).contains(&phase).then_some(phase)
    }
}

/// A short stroke following the actual routed polyline, even through cable ties.
fn paint_hit(painter: &Painter, pts: &[Pos2], phase: f32, stroke: Stroke) {
    let len = pts.windows(2).map(|p| p[0].distance(p[1])).sum::<f32>();
    let span = 26.0_f32.min(len * 0.55);
    let mut end = phase * (len + span);
    for pair in pts.windows(2) {
        let d = pair[0].distance(pair[1]);
        if d > 0.0 && end > 0.0 && end - span < d {
            let at = |s: f32| pair[0].lerp(pair[1], (s / d).clamp(0.0, 1.0));
            let seg = [at(end - span), at(end)];
            painter.line_segment(seg, Stroke::new(stroke.width * 3.0, stroke.color.gamma_multiply(0.18)));
            painter.line_segment(seg, stroke);
        }
        end -= d;
        if end <= 0.0 {
            break;
        }
    }
}

/// How wide a link's popover is.
const LINK_W: f32 = 280.0;

/// A link popover's header: what it joins, and × to close it (true when clicked), over a divider.
/// The popover moves by it.
fn link_header(ui: &mut Ui, t: &Theme, title: &str) -> bool {
    let (rect, header) = ui.allocate_exact_size(vec2(ui.available_width(), t.control_h + 2.0 * t.gap), Sense::hover());
    let x = Rect::from_center_size(pos2(rect.right() - t.gap - 14.0, rect.center().y), vec2(t.control_h, t.control_h));
    if header.hovered() && !ui.rect_contains_pointer(x) {
        ui.ctx().set_cursor_icon(if ui.input(|i| i.pointer.primary_down()) { CursorIcon::Grabbing } else { CursorIcon::Grab });
    }
    let close = ui.put(x, |ui: &mut Ui| kit::icon_button(ui, t, icons::X, tr!("Close"), false)).clicked();
    kit::fit_text(ui.painter(), pos2(rect.left() + t.pad, rect.center().y), Align2::LEFT_CENTER, title, t.body(), t.fg_text, x.left() - rect.left() - 2.0 * t.pad);
    kit::menu_line(ui, t);
    close
}

/// The number a mapping key names on a node (a vec2 by axis), as its slider shows it, and its
/// base value; none for a color (a signal turns its hue).
fn param_info(n: &velo_core::Node, key: &str) -> Option<(&'static velo_core::ParamInfo, f32)> {
    let (id, axis) = match key.rsplit_once('.') {
        Some((id, "x")) => (id, 0),
        Some((id, "y")) => (id, 1),
        _ => (key, 0),
    };
    let shader = crate::live::shader(&n.kind, n.code.as_deref())?;
    let (p, infos) = shader.controls.iter().find(|(p, _)| p.id == id)?;
    if p.ty == velo_engine::ParamType::Color {
        return None;
    }
    Some((infos.get(axis)?, n.params.get(id).copied().unwrap_or(p.default)[axis]))
}

/// What a signal can move on a node: its numbers (a vec2 by axis) and its colors (by their hue),
/// by mapping key, as its inspector names them.
pub(crate) fn mappable(n: &velo_core::Node) -> Vec<(String, String)> {
    use velo_engine::ParamType;
    let Some(shader) = crate::live::shader(&n.kind, n.code.as_deref()) else { return Vec::new() };
    shader
        .controls
        .iter()
        .filter(|(p, _)| (matches!(p.ty, ParamType::Float | ParamType::Int | ParamType::Vec2) && p.names.is_empty()) || p.ty == ParamType::Color)
        .flat_map(|(p, infos)| {
            infos.iter().enumerate().map(move |(a, info)| {
                let key = if p.ty == ParamType::Vec2 { format!("{}.{}", p.id, ["x", "y"][a]) } else { p.id.clone() };
                (key, if p.ty == ParamType::Color { tr!("{} (hue)", i18n::t(info.name)) } else { i18n::t(info.name).to_string() })
            })
        })
        .collect()
}

/// Text sizes that follow the zoom, in half points: glyphs get rasterized per size, so a
/// smooth zoom shouldn't ask for a new one every frame.
fn font(size: f32) -> FontId {
    FontId::proportional((size * 2.0).round() / 2.0)
}

/// A note's face at a size on screen: Inter, or the monospace.
fn note_font(note: &velo_core::Note, size: f32) -> FontId {
    FontId::new(font(size).size, if note.mono { egui::FontFamily::Monospace } else { egui::FontFamily::Proportional })
}

/// The same for numbers and the like.
fn mono(size: f32) -> FontId {
    Theme::mono((size * 2.0).round() / 2.0)
}

fn first_inputs(scene: &Scene, index: &HashMap<&str, usize>) -> Vec<Option<usize>> {
    let mut feed = vec![None; scene.nodes.len()];
    for e in scene.edges.iter().filter(|e| e.to.1 == 0) {
        if let (Some(&a), Some(&b)) = (index.get(e.from.0.as_str()), index.get(e.to.0.as_str())) {
            feed[b] = Some(a);
        }
    }
    feed
}

// Follow the same first-input bypass as the compiler. A disabled generator or a
// cycle consisting entirely of disabled nodes has no picture.
fn picture_input(scene: &Scene, feed: &[Option<usize>], mut i: usize) -> Option<usize> {
    for _ in 0..feed.len() {
        i = feed[i]?;
        let n = &scene.nodes[i];
        if !n.off {
            return Some(i);
        }
        if node_kind(&n.kind).is_none_or(|k| k.category == velo_core::Category::Generator || k.inputs.is_empty()) {
            return None;
        }
    }
    None
}

/// Each node's tint: its first input's, a little further round the wheel, so a chain reads as
/// one image flowing through (until the engine draws real viewers). Chains start from their
/// generator's kind (two Noises look alike, a Gradient differs), nudged by its id.
fn hues(scene: &Scene, feed: &[Option<usize>]) -> Vec<f32> {
    (0..scene.nodes.len())
        .map(|i| {
            let (mut at, mut steps) = (i, 0);
            // a Feedback loop has no start: stop going round it
            while let Some(up) = feed[at]
                && steps < 16
            {
                at = up;
                steps += 1;
            }
            let root = &scene.nodes[at];
            let kind = NODE_KINDS.iter().position(|k| k.id == root.kind).unwrap_or(0);
            (kind as f32 * 0.618_034 + 0.08 * widgets::hue_of(&root.id) + 0.06 * steps as f32).fract()
        })
        .collect()
}

/// A rounded rectangle washed from `a` (top-left) to `b` (bottom-right): a fan from the center.
fn wash(painter: &Painter, r: Rect, radius: f32, (a, b): (egui::Color32, egui::Color32)) {
    let at = |p: Pos2| Theme::mix(a, b, (p.x - r.left()) / r.width() * 0.6 + (p.y - r.top()) / r.height() * 0.4);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(r.center(), at(r.center()));
    let radius = radius.min(r.width() / 2.0).min(r.height() / 2.0);
    let corners = [r.right_bottom() + vec2(-radius, -radius), r.left_bottom() + vec2(radius, -radius), r.left_top() + vec2(radius, radius), r.right_top() + vec2(-radius, radius)];
    const STEPS: usize = 4;
    for (c, corner) in corners.into_iter().enumerate() {
        for s in 0..=STEPS {
            let angle = std::f32::consts::FRAC_PI_2 * (c as f32 + s as f32 / STEPS as f32);
            let p = corner + vec2(angle.cos(), angle.sin()) * radius;
            mesh.colored_vertex(p, at(p));
        }
    }
    let last = mesh.vertices.len() as u32 - 1;
    for i in 1..last {
        mesh.add_triangle(0, i, i + 1);
    }
    mesh.add_triangle(0, last, 1);
    painter.add(Shape::mesh(mesh));
}

/// A bubble round a port, and the end of a wire drawn to it: one blob while they're near, a neck
/// between them thinning as they part until it snaps (Hiroyuki Sato's metaballs, from Paper.js'
/// examples, MIT).
fn goo(painter: &Painter, (c1, r1): (Pos2, f32), tip: Option<(Pos2, f32)>, color: egui::Color32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    // how far apart, in radii, the neck still holds
    const HOLD: f32 = 1.9;
    let (fill, stroke) = (color.gamma_multiply(0.2), Stroke::new(1.0, color.gamma_multiply(0.7)));
    let neck = tip.map(|(c2, r2)| (c2, r2, c1.distance(c2))).filter(|&(_, r2, d)| r1 >= 1.0 && d > (r1 - r2).abs() && d < (r1 + r2) * HOLD);
    let Some((c2, r2, d)) = neck else {
        if r1 >= 0.5 {
            painter.circle(c1, r1, fill, stroke);
        }
        return;
    };
    // drawn along the line between the two (x) and across it (y): the top half, mirrored
    let (u1, u2) = if d < r1 + r2 { (((r1 * r1 + d * d - r2 * r2) / (2.0 * r1 * d)).clamp(-1.0, 1.0).acos(), ((r2 * r2 + d * d - r1 * r1) / (2.0 * r2 * d)).clamp(-1.0, 1.0).acos()) } else { (0.0, 0.0) };
    // the neck's spread: wide while they touch, none as it snaps
    let v = 0.5 * (1.0 - ((d - r1 - r2) / ((r1 + r2) * (HOLD - 1.0))).clamp(0.0, 1.0));
    let spread = ((r1 - r2) / d).clamp(-1.0, 1.0).acos();
    let (a1, a2) = (u1 + (spread - u1) * v, PI - u2 - (PI - u2 - spread) * v);
    let on = |c: Vec2, r: f32, a: f32| c + vec2(a.cos(), a.sin()) * r;
    let (p1, p2) = (on(Vec2::ZERO, r1, a1), on(vec2(d, 0.0), r2, a2));
    let handle = (v * 2.4).min((p1 - p2).length() / (r1 + r2)) * (d * 2.0 / (r1 + r2)).min(1.0);
    let (h1, h2) = (on(p1, r1 * handle, a1 - FRAC_PI_2), on(p2, r2 * handle, a2 + FRAC_PI_2));
    // round the bubble's back to the neck, the neck, round the tip's front
    let mut top: Vec<Vec2> = (0..=24).map(|s| on(Vec2::ZERO, r1, PI + (a1 - PI) * s as f32 / 24.0)).collect();
    top.extend((1..12).map(|s| {
        let (k, u) = (s as f32 / 12.0, 1.0 - s as f32 / 12.0);
        p1 * (u * u * u) + h1 * (3.0 * u * u * k) + h2 * (3.0 * u * k * k) + p2 * (k * k * k)
    }));
    top.extend((0..=8).map(|s| on(vec2(d, 0.0), r2, a2 * (1.0 - s as f32 / 8.0))));
    // a strip across: every x once, so no triangle overlaps another
    let mut x = f32::MIN;
    for p in &mut top {
        x = x.max(p.x);
        (p.x, p.y) = (x, p.y.max(0.0));
    }
    let ex = (c2 - c1) / d;
    let at = |p: &Vec2, side: f32| c1 + ex * p.x + ex.rot90() * (p.y * side);
    let mut mesh = Mesh::default();
    for p in &top {
        mesh.colored_vertex(at(p, 1.0), fill);
        mesh.colored_vertex(at(p, -1.0), fill);
    }
    for i in 0..top.len() as u32 - 1 {
        mesh.add_triangle(2 * i, 2 * i + 1, 2 * i + 2);
        mesh.add_triangle(2 * i + 1, 2 * i + 3, 2 * i + 2);
    }
    painter.add(Shape::mesh(mesh));
    let edge = top.iter().map(|p| at(p, 1.0)).chain(top[1..top.len() - 1].iter().rev().map(|p| at(p, -1.0)));
    painter.add(Shape::closed_line(edge.collect(), stroke));
}

/// A card's outline from `from`, on its left or right edge, round and back: what lights run along.
fn outline(r: Rect, radius: f32, from: Pos2) -> Vec<Pos2> {
    let corners = [r.right_bottom() + vec2(-radius, -radius), r.left_bottom() + vec2(radius, -radius), r.left_top() + vec2(radius, radius), r.right_top() + vec2(-radius, radius)];
    // clockwise: down from the right edge, up from the left
    let first = if from.x < r.center().x { 2 } else { 0 };
    let round = (0..4).flat_map(move |c| {
        let c = (c + first) % 4;
        (0..=4).map(move |s| {
            let a = std::f32::consts::FRAC_PI_2 * (c as f32 + s as f32 / 4.0);
            corners[c] + vec2(a.cos(), a.sin()) * radius
        })
    });
    std::iter::once(from).chain(round).chain(std::iter::once(from)).collect()
}

/// A port's name in a small pill beside it, outside the card.
fn port_label(painter: &Painter, t: &Theme, p: Pos2, text: &str, output: bool) {
    let galley = painter.layout_no_wrap(text.to_string(), Theme::mono(t.text_sm), t.fg_text);
    let size = galley.size() + vec2(10.0, 4.0);
    let x = if output { p.x + 10.0 } else { p.x - 10.0 - size.x };
    let pill = Rect::from_min_size(pos2(x, p.y - size.y / 2.0), size);
    painter.rect_filled(pill, CornerRadius::same(t.radius_sm / 2), t.bg_control);
    painter.galley(pill.min + vec2(5.0, 2.0), galley, t.fg_text);
}

/// A node as the canvas draws it this frame.
struct Look<'a> {
    name: &'a str,
    kind: Option<&'a NodeKind>,
    selected: bool,
    off: bool,
    live: bool,
    budget: f32,
    on_air: bool,
    hue: f32,
    /// What the viewer shows instead of its tint: the engine's preview (the Output node).
    picture: Option<(egui::TextureId, Rect)>,
    /// No shader yet: a "coming soon" badge on the viewer.
    soon: bool,
    /// Its parameters' chevron (hovered or selected), and whether they're dropped down.
    props: Option<bool>,
    /// Its outputs listed as rows instead of a viewer.
    rows: bool,
    /// Its emoji, or none.
    icon: &'a str,
    /// How many mappings move it, and how much the strongest of their sources reads now.
    maps: usize,
    glow: f32,
    /// What it cost the GPU lately, in ms, where the GPU says.
    cost: Option<f32>,
    rate: Option<crate::live::NodeRate>,
    /// Nothing it feeds shows now: it sleeps, its picture the last it drew.
    asleep: bool,
    /// The card with its jacks in its foot: what its fill, its border and its glow go round.
    shell: Rect,
}

/// An LFO's card: its shape over one cycle, and a dot where it is now.
fn paint_lfo(painter: &Painter, t: &Theme, r: Rect, zoom: f32, lfo: &velo_engine::signal::Lfo, beats: f64) {
    let viewer = viewer_rect(r, zoom);
    painter.rect_filled(viewer, 0, t.bg_field);
    let mut area = viewer.shrink(8.0 * zoom);
    if zoom >= TEXT_ZOOM {
        let center = area.top() + 6. * zoom;
        painter.text(pos2(area.left(), center), Align2::LEFT_CENTER, tr!("{} beats", lfo.beats), font(11. * zoom), t.fg_muted);
        painter.text(pos2(area.right(), center), Align2::RIGHT_CENTER, format!("{:.0}%", 100. * lfo.at(beats)), mono(12. * zoom), t.cat_signal);
        area.min.y += 19. * zoom;
    }
    paint_grid(painter, t, area);
    // the curve against the cycle: x is the way through it, at the shape's value
    let cycle = f64::from(lfo.beats);
    let start = (beats / cycle).floor() * cycle - f64::from(lfo.phase) * cycle;
    let point = |x: f32| pos2(area.left() + x * area.width(), area.bottom() - lfo.at(start + f64::from(x) * cycle) * area.height());
    let points: Vec<Pos2> = (0..=64).map(|k| point(k as f32 / 64.0)).collect();
    widgets::fill_under(painter, &points, area.bottom(), t.cat_signal.gamma_multiply(0.18), t.cat_signal.gamma_multiply(0.01));
    painter.add(Shape::line(points, Stroke::new(1.5 * zoom.sqrt(), t.cat_signal)));
    let now = ((beats - start) / cycle).rem_euclid(1.0) as f32;
    painter.vline(point(now).x, area.y_range(), Stroke::new(1., t.cat_signal.gamma_multiply(0.6)));
    painter.circle_filled(point(now), 3.5 * zoom.sqrt(), t.fg_text);
}

/// What a small graph's curve is read against: the range it can take as lines at 0, a half and
/// 1, as many upright lines as keep its cells near square (three columns at least, twelve at
/// most).
fn paint_grid(painter: &Painter, t: &Theme, area: Rect) {
    let (edge, inner) = (Stroke::new(1.0, t.line.gamma_multiply(0.42)), Stroke::new(1.0, t.line.gamma_multiply(0.48)));
    for level in [0.0, 0.5, 1.0] {
        painter.hline(area.x_range(), area.bottom() - level * area.height(), if level == 0.5 { inner } else { edge });
    }
    // two rows high: a column as wide as a row is tall, or nearly
    let columns = ((2.0 * area.width() / area.height().max(1.0)).round() as usize).clamp(3, 12);
    for k in 1..columns {
        painter.vline(area.left() + area.width() * k as f32 / columns as f32, area.y_range(), inner);
    }
}

/// A signal's last second and a half as a curve across `area`, the oldest at its left edge, now
/// at its right: filled under it, or the line alone.
fn paint_trail(painter: &Painter, area: Rect, zoom: f32, trail: &VecDeque<f32>, color: egui::Color32, filled: bool) {
    if trail.len() < 2 {
        return;
    }
    let step = area.width() / (TRAIL - 1) as f32;
    let start = area.right() - step * (trail.len() - 1) as f32;
    let line: Vec<Pos2> = trail.iter().enumerate().map(|(i, x)| pos2(start + step * i as f32, area.bottom() - x.clamp(0.0, 1.0) * area.height())).collect();
    if filled {
        widgets::fill_under(painter, &line, area.bottom(), color.gamma_multiply(0.3), color.gamma_multiply(0.03));
    }
    painter.add(Shape::line(line, Stroke::new(if filled { 1.3 } else { 1.0 } * zoom.sqrt(), color)));
}

/// One listed output as its card draws it: its name, whether it's a hit (kick, snare, hat,
/// beat), what it reads now and lately.
struct Row<'a> {
    name: &'a str,
    hit: bool,
    /// From the drum model: a badge after its name.
    model: bool,
    now: f32,
    trail: Option<&'a VecDeque<f32>>,
}

/// Where an Audio In without sound says so: the middle of its curves, right of their names.
fn silence_center(r: Rect, zoom: f32, deck: f32, rows: usize) -> Pos2 {
    pos2(r.center().x + 39. * zoom, r.top() + (HEADER_H + deck + rows as f32 * ROW_H / 2.) * zoom)
}

/// A card's outputs as rows filling all of it between its header and its footer: a graph a row
/// with a line between each, its last second and a half as a filled curve running to its port, a
/// dot that swells with it, its name inside at the top left; a hit lights its row up. Returns
/// where the model's badges went (their hover says what they mean). `silence`: nothing comes
/// in (an Audio In without sound), said across the rows instead of leaving them blank: the veil's
/// time, the words.
fn paint_rows(painter: &Painter, t: &Theme, r: Rect, zoom: f32, deck: f32, rows: &[Row], silence: Option<(f32, [&str; 2])>) -> Vec<Rect> {
    let mut badges = Vec::new();
    let top = r.top() + (HEADER_H + deck) * zoom;
    let panel = Rect::from_min_max(pos2(r.left() + 1.0, top), pos2(r.right() - 1.0, top + rows.len() as f32 * ROW_H * zoom));
    painter.rect_filled(panel, 0, t.bg_field);
    for (k, row) in rows.iter().enumerate() {
        let (y, v) = (row_y(r, zoom, deck, k), row.now.clamp(0.0, 1.0));
        let band = Rect::from_min_max(pos2(panel.left(), y - ROW_H * zoom / 2.0), pos2(panel.right(), y + ROW_H * zoom / 2.0));
        if k > 0 {
            painter.hline(band.x_range(), band.top(), Stroke::new(1.0, t.line));
        }
        if row.hit && v > 0.05 {
            painter.rect_filled(band, 0, t.cat_signal.gamma_multiply(0.18 * v));
        }
        // Map 0 and 1 to the row edges. The row clip keeps the stroke out of adjacent plots.
        let mut area = band;
        if zoom >= TEXT_ZOOM {
            let width = if deck > 0. { 78. } else { 60. };
            area.min.x += width * zoom;
            painter.rect_filled(Rect::from_min_max(band.min, pos2(area.left(), band.bottom())), 0, t.bg_card.gamma_multiply(0.52));
            painter.vline(area.left(), band.y_range(), Stroke::new(1., t.line));
        }
        let plot = painter.with_clip_rect(band);
        let painter = &plot;
        paint_grid(painter, t, area);
        if let Some(trail) = row.trail {
            paint_trail(painter, area, zoom, trail, t.cat_signal, true);
        }
        let radius = (1.5 + 2.5 * v) * zoom.sqrt();
        let now = pos2(area.right() - radius, area.bottom() - v * area.height());
        painter.circle_filled(now, radius, Theme::mix(t.cat_signal, t.fg_text, 0.6 * v));
        if zoom >= TEXT_ZOOM {
            let label = band.left_top() + vec2(9., 13.) * zoom;
            let name_width = area.left() - label.x - 4. * zoom;
            kit::fit_text(painter, label, Align2::LEFT_CENTER, row.name, font(11. * zoom), t.fg_text, name_width);
            let value = painter.text(label + vec2(0., 17.) * zoom, Align2::LEFT_CENTER, format!("{:.0}%", 100. * v), mono(11. * zoom), Theme::mix(t.fg_muted, t.cat_signal, (v * 3.).min(1.)));
            if row.model {
                let text = painter.text(pos2(area.left() - 7. * zoom, value.center().y), Align2::RIGHT_CENTER, widgets::MODEL_BADGE, mono(8.0 * zoom), t.fg_muted);
                let badge = text.expand2(vec2(2.0, 1.0) * zoom);
                painter.rect_stroke(badge, CornerRadius::same((2.0 * zoom) as u8), Stroke::new(1.0, t.line), StrokeKind::Inside);
                badges.push(badge);
            }
        }
    }
    if let Some((time, [title, hint])) = silence.filter(|_| zoom >= TEXT_ZOOM && !rows.is_empty()) {
        // under the names, over the flat curves: what's wrong and where to fix it
        let width = panel.width() - 104.0 * zoom;
        let title = painter.layout(title.to_string(), font(13.0 * zoom), t.fg_text, width);
        let format = egui::TextFormat { font_id: font(11.0 * zoom), color: t.fg_muted, line_height: Some(15.0 * zoom), ..Default::default() };
        let mut hint = egui::text::LayoutJob::single_section(hint.to_string(), format);
        (hint.wrap.max_width, hint.halign) = (width, egui::Align::Center);
        let hint = painter.layout_job(hint);
        let gap = 2.0 * zoom;
        let size = vec2(title.size().x.max(hint.size().x), title.size().y + gap + hint.size().y);
        // (a little up: the demo beat's button goes under it)
        let block = Rect::from_center_size(silence_center(r, zoom, deck, rows.len()) - vec2(0., 16.) * zoom, size);
        // A feathered veil drawn in one mesh. The opaque core keeps type legible even on a peak.
        let mut mesh = egui::Mesh::default();
        const N: u32 = 48;
        let ink = Theme::mix(t.bg_field, t.bg_panel, 0.28);
        mesh.colored_vertex(block.center(), ink);
        for i in 0..N {
            let theta = i as f32 * std::f32::consts::TAU / N as f32;
            let wave = (theta * 3. + time * 0.83).sin() * 0.10 + (theta * 5. - time * 0.46).cos() * 0.065;
            let round = |x: f32| x.signum() * x.abs().sqrt();
            let ray = vec2(round(theta.cos()), round(theta.sin()));
            for (spread, opacity) in [(0., 1.), (0.35, 0.92), (0.7, 0.42), (1., 0.)] {
                let radii = size * 0.55 + zoom * (vec2(7., 6.) + vec2(43., 48.) * (spread * (1. + wave)));
                mesh.colored_vertex(block.center() + ray * radii, ink.gamma_multiply(opacity));
            }
        }
        for i in 0..N {
            let (a, b) = (1 + i * 4, 1 + ((i + 1) % N) * 4);
            mesh.add_triangle(0, a, b);
            for k in 0..3 {
                mesh.add_triangle(a + k, b + k, a + k + 1);
                mesh.add_triangle(a + k + 1, b + k, b + k + 1);
            }
        }
        painter.with_clip_rect(panel).add(Shape::mesh(mesh));
        painter.galley(pos2(block.center().x - title.size().x / 2.0, block.top()), title, t.fg_text);
        painter.galley(pos2(block.center().x, block.bottom() - hint.size().y), hint, t.fg_muted);
    }
    badges
}

/// The same input as the top bar. Leave room for a custom node name and power.
fn source_button(r: Rect, z: f32) -> Rect {
    let right = power_button(r, z).left_center() - vec2(5. * z, 0.);
    Rect::from_center_size(right - vec2(82. * z, 0.), vec2(164., 21.) * z)
}

/// Keep the meter and tempo in independent columns so changes in digits never move them.
fn paint_deck(p: &Painter, t: &Theme, room: Rect, z: f32, level: f32, peak: f32, clock: Option<[f32; 3]>) {
    let level = level.clamp(0., 1.);
    let at = |x, y| room.left_top() + vec2(x, y) * z;
    let color = if level > 0.001 { t.cat_signal } else { t.fg_muted };
    let bar = Rect::from_min_max(at(12., 56.), at(197., 70.));
    let n = if z >= 0.7 { 36 } else { 16 };
    let pitch = bar.width() / n as f32;
    if z < TEXT_ZOOM {
        let bar = room.shrink2(vec2(12., 32.) * z);
        p.rect_filled(bar, 2, t.bg_field);
        p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * level, bar.height())), 2, color);
        return;
    }
    p.vline(at(210., 0.).x, at(0., 12.).y..=at(0., 71.).y, Stroke::new(1., t.line));
    let label = font(11. * z);
    p.text(at(12., 15.), Align2::LEFT_CENTER, tr!("Level"), label.clone(), t.fg_muted);
    p.text(at(12., 36.), Align2::LEFT_CENTER, format!("{:.0}%", level * 100.), mono(22. * z), color);
    p.text(at(197., 37.), Align2::RIGHT_CENTER, format!("{} {:.0}%", tr!("Peak"), peak * 100.), mono(11. * z), t.fg_text);
    for i in 0..n {
        let x = bar.left() + pitch * i as f32;
        let segment = Rect::from_min_size(pos2(x, bar.top()), vec2(pitch - 1.5 * z, bar.height()));
        let k = (i as f32 + 0.5) / n as f32;
        let ink = if k <= level { Theme::mix(t.cat_signal, t.warn, ((k - 0.8) * 5.).max(0.)) } else { t.line };
        p.rect_filled(segment, z, ink);
    }
    if peak > 0.01 {
        p.vline(bar.left() + bar.width() * peak.clamp(0., 1.), bar.expand(2. * z).y_range(), Stroke::new(1.6 * z, t.fg_text));
    }
    if let Some([bpm, hit, phase]) = clock {
        p.text(at(223., 15.), Align2::LEFT_CENTER, "BPM", label, t.fg_muted);
        p.text(at(223., 36.), Align2::LEFT_CENTER, format!("{bpm:.1}"), mono(22. * z), t.fg_text);
        for i in 0..4 {
            let rect = Rect::from_min_size(at(223. + 22. * i as f32, 56.), vec2(18., 14.) * z);
            let active = i == (phase.rem_euclid(1.) * 4.) as usize;
            let pulse = if active && !t.disable_effects && t.motion > 0. { hit.clamp(0., 1.) } else { 0. };
            p.rect_filled(rect, 3. * z, if active { Theme::mix(t.cat_signal, t.fg_text, 0.55 * pulse) } else { t.line });
        }
    }
}

/// A signal plugged into a card, as its jack shows it.
struct Jack {
    /// Where it's from and what it moves.
    label: String,
    /// What comes through now (0..1).
    v: f32,
    /// Its cable pointed at or chosen, eased (0..1).
    hot: f32,
    /// Just plugged in: how far its ring has spread (0..1), 1 for long ago.
    ring: f32,
}

/// The jacks in a card's foot, a line each for a signal plugged in: its socket on the card's
/// left edge where the cable goes in (an input port's, with a hole and a pin lit by what comes
/// through, larger while its cable is pointed at), where it's from and what it moves. `slot`
/// (0..1): a new line sliding out for a signal dragged onto the card, its socket open.
fn paint_jacks(painter: &Painter, t: &Theme, strip: Rect, zoom: f32, lines: &[Jack], slot: f32, paint_base: impl Fn(Pos2)) {
    let socket_at = |k: usize, hot: f32| (jack_socket(strip, zoom, k), (4.0 + 0.7 * hot) * zoom);
    for (k, jack) in lines.iter().enumerate() {
        let ((socket, r), v) = (socket_at(k, jack.hot), jack.v.clamp(0.0, 1.0));
        if k > 0 {
            painter.hline(strip.x_range(), strip.top() + k as f32 * JACK_H * zoom, Stroke::new(1.0, t.line.gamma_multiply(0.6)));
        }
        paint_base(socket);
        painter.circle_filled(socket, r, Theme::mix(Theme::mix(t.line, t.cat_signal, 0.75), t.fg_text, 0.4 * jack.hot));
        painter.circle_filled(socket, r * 0.5, t.bg_base);
        painter.circle_filled(socket, r * 0.22, Theme::mix(t.fg_muted, t.cat_signal, 0.3 + 0.7 * v));
        painter.circle_stroke(socket, r, Stroke::new(1.5, Theme::mix(t.cat_signal, t.fg_text, 0.5 * jack.hot)));
        if jack.ring < 1.0 {
            painter.circle_stroke(socket, r + 14.0 * zoom * jack.ring, Stroke::new(1.5, t.cat_signal.gamma_multiply(1.0 - jack.ring)));
        }
        if zoom >= TEXT_ZOOM {
            let left = socket.x + 12.0 * zoom;
            let ink = Theme::mix(Theme::mix(t.fg_muted, t.fg_text, 0.3 + 0.7 * v), t.fg_text, jack.hot);
            kit::fit_text(painter, pos2(left, socket.y), Align2::LEFT_CENTER, &jack.label, font(10.5 * zoom), ink, strip.right() - 8.0 * zoom - left);
        }
    }
    // the open slot: a ring waiting for the plug, a line saying what it does
    if slot > 0.01 {
        let (socket, r) = socket_at(lines.len(), slot);
        if !lines.is_empty() {
            painter.hline(strip.x_range(), strip.top() + lines.len() as f32 * JACK_H * zoom, Stroke::new(1.0, t.line.gamma_multiply(0.6 * slot)));
        }
        painter.circle_filled(socket, r, t.bg_base.gamma_multiply(slot));
        painter.circle_stroke(socket, r, Stroke::new(1.5, t.cat_signal.gamma_multiply(slot)));
        if zoom >= TEXT_ZOOM {
            let left = socket.x + 12.0 * zoom;
            kit::fit_text(painter, pos2(left, socket.y), Align2::LEFT_CENTER, tr!("Plug in to move one of its values"), font(10.5 * zoom), t.fg_muted.gamma_multiply(slot), strip.right() - 8.0 * zoom - left);
        }
    }
}

/// One input of a signal node as its card shows it: its name, and what comes in now and lately
/// (None: nothing is wired in).
type Input<'a> = (&'a str, Option<(f32, Option<&'a VecDeque<f32>>)>);

/// What a signal node's card says about itself.
struct Scope<'a> {
    /// What it does, in a line, with its settings as they are.
    caption: String,
    inputs: Vec<Input<'a>>,
    out: f32,
    trail: Option<&'a VecDeque<f32>>,
    /// Strength and trigger thresholds, aligned with the two live input meters.
    kick: Option<[f32; 2]>,
    /// The level an input must cross for the node to act: a hit's threshold, what a Compare
    /// compares with.
    threshold: Option<f32>,
    /// A Sequencer's steps (each as high as it is set) or a Counter's places, and the one it's on.
    steps: Option<(Vec<f32>, usize)>,
}

/// One geometry for the port, the painted meter and the draggable threshold.
fn kick_track(r: Rect, z: f32, i: usize) -> Rect {
    let v = viewer_rect(r, z);
    Rect::from_min_size(v.left_top() + vec2(15., 19. + 26. * i as f32) * z, vec2(v.width() - 24. * z, 4. * z))
}

/// A signal node's card, so that what happens inside it can be read: what it does in a line;
/// what comes in as thin grey lines, the level they must cross as a dashed one, and over them
/// what it gives as a green curve running to its port, all over the last second and a half; a
/// Sequencer's steps or a Counter's places as a strip with the one it's on lit; and in its foot
/// each input by name with what comes in and, at the right, what goes out. Far out, where words
/// can't be read, the curves alone.
fn paint_signal(painter: &Painter, t: &Theme, r: Rect, zoom: f32, scope: &Scope) {
    let viewer = viewer_rect(r, zoom);
    painter.rect_filled(viewer, 0, t.bg_field);
    let words = zoom >= TEXT_ZOOM;
    let pad = 8.0 * zoom;
    let (head, foot) = if !words {
        (pad, pad)
    } else if scope.kick.is_some() {
        (56. * zoom, 24. * zoom)
    } else {
        (36. * zoom, 22. * zoom)
    };
    let strip = scope.steps.as_ref().map(|_| 21.0 * zoom).unwrap_or(0.0);
    let area = Rect::from_min_max(pos2(viewer.left(), viewer.top() + head), pos2(viewer.right(), viewer.bottom() - foot - strip));
    let level = |v: f32| area.bottom() - v.clamp(0.0, 1.0) * area.height();
    paint_grid(painter, t, area);
    if let Some(at) = scope.threshold {
        painter.extend(Shape::dashed_line(&[pos2(area.left(), level(at)), pos2(area.right(), level(at))], Stroke::new(1.0, t.fg_muted.gamma_multiply(0.6)), 4.0 * zoom, 3.0 * zoom));
    }
    for trail in scope.inputs.iter().filter(|_| scope.kick.is_none()).filter_map(|(_, input)| input.and_then(|(_, trail)| trail)) {
        paint_trail(painter, area, zoom, trail, t.fg_muted.gamma_multiply(0.7), false);
    }
    if let Some(trail) = scope.trail {
        paint_trail(painter, area, zoom, trail, t.cat_signal, true);
    }
    let v = scope.out.clamp(0.0, 1.0);
    painter.circle_filled(pos2(area.right(), level(v)), (1.5 + 2.5 * v) * zoom.sqrt(), Theme::mix(t.cat_signal, t.fg_text, 0.6 * v));
    if let Some((cells, at)) = &scope.steps {
        // a square a step, as large as sixteen of them allow, evenly apart: an empty step an
        // outline, a set one filled as far as it is set, the one it's on bright
        let n = cells.len().max(1) as f32;
        let gap = if n > 10.0 { 3.0 } else { 5.0 } * zoom;
        let side = ((viewer.width() - 2.0 * pad - gap * (n - 1.0)) / n).min(11.0 * zoom);
        let top = area.bottom() + (strip - side) / 2.0;
        for (i, v) in cells.iter().enumerate() {
            let cell = Rect::from_min_size(pos2(viewer.left() + pad + i as f32 * (side + gap), top), vec2(side, side));
            let round = CornerRadius::same((2.0 * zoom) as u8);
            let v = v.clamp(0.0, 1.0);
            if i == *at {
                painter.rect_filled(cell.expand(zoom), round, t.fg_text);
            } else {
                if v > 0.0 {
                    painter.rect_filled(cell, round, t.cat_signal.gamma_multiply(0.25 + 0.55 * v));
                }
                painter.rect_stroke(cell, round, Stroke::new(1.0, if v > 0.0 { t.cat_signal.gamma_multiply(0.7) } else { t.fg_muted.gamma_multiply(0.5) }), StrokeKind::Inside);
            }
        }
    }
    if !words {
        return;
    }
    if let Some(limits) = scope.kick {
        for (i, ((name, input), limit)) in scope.inputs.iter().zip(limits).enumerate() {
            let track = kick_track(r, zoom, i);
            let origin = track.left_top() - vec2(0., 8. * zoom);
            let value = input.map_or(0., |(v, _)| v.clamp(0., 1.));
            let ink = if value >= limit { t.cat_signal } else { t.fg_muted };
            let right = track.right();
            let readout = painter.text(pos2(right, origin.y), Align2::RIGHT_CENTER, format!("{:.0}%", value * 100.), mono(11. * zoom), ink);
            kit::fit_text(painter, origin, Align2::LEFT_CENTER, *name, font(11. * zoom), t.fg_text, readout.left() - origin.x - pad);

            painter.rect_filled(track, 2. * zoom, t.line);
            painter.rect_filled(Rect::from_min_size(track.min, vec2(value * track.width(), track.height())), 2. * zoom, ink);
            let handle = Rect::from_center_size(pos2(track.left() + track.width() * limit, track.center().y), vec2(3., 10.) * zoom);
            painter.rect_filled(handle, 1.5 * zoom, t.fg_text);
        }
        let y = viewer.bottom() - foot / 2.;
        let out = painter.text(pos2(viewer.right() - pad, y), Align2::RIGHT_CENTER, format!("{:.0}%", 100. * v), mono(12. * zoom), t.cat_signal);
        kit::fit_text(painter, pos2(viewer.left() + pad, y), Align2::LEFT_CENTER, &scope.caption, font(10.5 * zoom), t.fg_muted, out.left() - viewer.left() - 3. * pad);
        return;
    }
    // what it does, on two lines at most
    let mut caption = egui::text::LayoutJob::simple(scope.caption.clone(), font(10.5 * zoom), t.fg_muted, viewer.width() - 2.0 * pad);
    caption.wrap.max_rows = 2;
    caption.wrap.overflow_character = Some('…');
    painter.galley(viewer.left_top() + vec2(pad, 5.0 * zoom), painter.layout_job(caption), t.fg_muted);
    // the foot: the inputs from the left, the output at the right, where its port is
    painter.hline(viewer.x_range(), viewer.bottom() - foot, Stroke::new(1.0, t.line));
    let y = viewer.bottom() - foot / 2.0;
    let number = |v: f32| format!("{v:.2}");
    let (names, digits) = (font(10.0 * zoom), mono(10.0 * zoom));
    let wide = |text: &str, font: &FontId| painter.layout_no_wrap(text.to_string(), font.clone(), t.fg_muted).size().x;
    // two inputs with long names don't fit beside the output: their names are cut to three
    // letters then, and the output is its number alone (green, by its port)
    let full: f32 = scope.inputs.iter().map(|(name, _)| wide(crate::i18n::t(name), &names) + wide("0.00", &digits) + 14.0 * zoom).sum::<f32>() + wide(tr!("out"), &names) + wide("0.00", &digits) + 4.0 * zoom;
    let tight = full > viewer.width() - 2.0 * pad;
    let mut x = viewer.left() + pad;
    for (name, input) in &scope.inputs {
        let name: String = if tight { crate::i18n::t(name).chars().take(3).collect() } else { crate::i18n::t(name).to_string() };
        let label = painter.text(pos2(x, y), Align2::LEFT_CENTER, name, names.clone(), t.fg_muted);
        let value = painter.text(pos2(label.right() + 4.0 * zoom, y), Align2::LEFT_CENTER, input.map_or("–".to_string(), |(now, _)| number(now)), digits.clone(), if input.is_some() { t.fg_text } else { t.fg_muted });
        x = value.right() + if tight { 6.0 } else { 10.0 } * zoom;
    }
    let out = painter.text(pos2(viewer.right() - pad, y), Align2::RIGHT_CENTER, number(scope.out), mono(11.0 * zoom), t.cat_signal);
    if !tight {
        painter.text(pos2(out.left() - 4.0 * zoom, y), Align2::RIGHT_CENTER, tr!("out"), names, t.fg_muted);
    }
}

/// A signal node's settings as its card reads them: what the node has set, its kind's defaults
/// for the rest, and which of its inputs something is plugged into.
struct Settings<'a> {
    node: &'a velo_core::Node,
    params: Vec<velo_engine::shader::Param>,
    wired: Vec<bool>,
}

impl Settings<'_> {
    fn v(&self, id: &str) -> f32 {
        self.node.params.get(id).map(|v| v[0]).or_else(|| self.params.iter().find(|p| p.id == id).map(|p| p.default[0])).unwrap_or(0.0)
    }

    /// A choice's name ("Lag", "Random"), translated.
    fn named(&self, id: &str) -> String {
        self.params.iter().find(|p| p.id == id).and_then(|p| p.names.get(self.v(id).round().max(0.0) as usize)).map(|s| crate::i18n::t(s).to_string()).unwrap_or_default()
    }

    fn wired(&self, port: usize) -> bool {
        self.wired.get(port).copied().unwrap_or(false)
    }

    /// The level an input must cross for the node to act, where it has one.
    fn threshold(&self) -> Option<f32> {
        match self.node.kind.as_str() {
            velo_core::ENVELOPE | velo_core::COUNTER | velo_core::HOLD | velo_core::TOGGLE => Some(self.v("threshold")),
            velo_core::RANDOM if self.wired(0) => Some(self.v("threshold")),
            velo_core::COMPARE if !self.wired(1) => Some(self.v("value")),
            _ => None,
        }
    }

    /// A Sequencer's steps or a Counter's places, and the one it's on (`out` is what it gives now).
    fn steps(&self, beats: f64, out: f32) -> Option<(Vec<f32>, usize)> {
        let n = self.v("steps").round().clamp(2.0, 16.0) as usize;
        match self.node.kind.as_str() {
            velo_core::SEQUENCER => {
                let every = velo_engine::signal::SEQ_BEATS[(self.v("rate").round().max(0.0) as usize).min(velo_engine::signal::SEQ_BEATS.len() - 1)];
                Some(((1..=n).map(|i| self.v(&format!("step_{i}"))).collect(), (beats / every).floor().rem_euclid(n as f64) as usize))
            }
            velo_core::COUNTER => Some((vec![0.0; n], (out.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize)),
            _ => None,
        }
    }

    /// What the node does, in a line, with its settings as they are. A Math's or a Compare's b is
    /// its own value while nothing is wired into it; a Random turns on the beat.
    fn caption(&self) -> String {
        let v = |id: &str| self.v(id);
        let named = |id: &str| self.named(id);
        let time = |ms: f32| if ms >= 1000.0 { format!("{} s", ms / 1000.0) } else { format!("{ms:.0} ms") };
        let two = |x: f32| format!("{x:.2}");
        let b = if self.wired(1) { "b".to_string() } else { two(v("value")) };
        match self.node.kind.as_str() {
            velo_core::BEAT_KICK => format!("↗ {}   ↘ {}", time(v("attack_ms")), time(v("release_ms"))),
            velo_core::BAND => {
                let hz = |f: f32| if f >= 1000.0 { format!("{:.1} kHz", f / 1000.0).replace(".0 ", " ") } else { format!("{f:.0} Hz") };
                let (low, high) = (v("low_hz").min(v("high_hz")), v("low_hz").max(v("high_hz")));
                if v("auto") > 0.5 { tr!("{} to {} · its own range", hz(low), hz(high)) } else { tr!("{} to {}", hz(low), hz(high)) }
            }
            velo_core::SMOOTH => tr!("{} · up in {} · down in {}", named("mode"), time(v("rise_ms")), time(v("fall_ms"))),
            velo_core::MATH => ["a + b", "a − b", "a × b", "min(a, b)", "max(a, b)", "(a + b) / 2", "|a − b|"].get(v("operation").round().max(0.0) as usize).map(|e| e.replace('b', &b)).unwrap_or_default(),
            velo_core::GAIN => tr!("in × {}", format!("{:.1}", v("gain"))),
            velo_core::COMPARE => tr!("1 while a is {} {}", named("operation").to_lowercase(), b),
            velo_core::ENVELOPE if v("mode") >= 0.5 => tr!("While over {}: up in {}, held at {}, down in {}", two(v("threshold")), time(v("attack_ms")), two(v("sustain")), time(v("release_ms"))),
            velo_core::ENVELOPE => tr!("On a hit over {}: up in {}, down in {}", two(v("threshold")), time(v("attack_ms")), time(v("release_ms"))),
            velo_core::COUNTER => tr!("A step on each hit, through {} · {}", v("steps"), named("mode")),
            velo_core::SEQUENCER => tr!("{} steps · {} each", v("steps"), named("rate").to_lowercase()),
            velo_core::HOLD => tr!("Keeps what in reads at each trigger").to_string(),
            velo_core::TOGGLE => tr!("Flips between 0 and 1 on each hit").to_string(),
            velo_core::TIMER => tr!("A hit every {}", time(v("seconds") * 1000.0)),
            velo_core::RANDOM if self.wired(0) => tr!("A new value on each trigger").to_string(),
            velo_core::RANDOM => tr!("A new value every {} beats", v("beats")),
            velo_core::TIME => tr!("{} over {}", named("shape"), time(v("seconds") * 1000.0)),
            velo_core::QUANTIZE => tr!("Snapped to {} steps", v("steps")),
            velo_core::SPEED => tr!("A cycle of {}, as fast as in", time(v("seconds") * 1000.0)),
            velo_core::DELAY => tr!("In, as it was {} beats ago", v("beats")),
            velo_core::SPRING => tr!("Follows in on a spring of {}", time(v("time_ms"))),
            velo_core::SLOPE => tr!("How fast in changes · {} · full in {}", named("direction").to_lowercase(), time(v("time_ms"))),
            velo_core::REMAP if v("auto") > 0.5 => tr!("In, stretched to its own range").to_string(),
            velo_core::REMAP => tr!("In, from {}–{} to {}–{}", two(v("in_min")), two(v("in_max")), two(v("out_min")), two(v("out_max"))),
            velo_core::PROBE => tr!("The picture's {}", named("measure").to_lowercase()),
            velo_core::SHARED_IN => tr!("Shared: the same in every scene").to_string(),
            _ => String::new(),
        }
    }
}

/// A card's viewer, all of its content: its picture (16:9, cropped to fill a taller card), or its
/// tint (and "coming soon" on a node that doesn't render).
fn viewer_paint(ui: &Ui, painter: &Painter, t: &Theme, viewer: Rect, zoom: f32, look: &Look, corner: CornerRadius) {
    let shade = (look.live && zoom >= TEXT_ZOOM).then(|| live_shade(viewer, zoom, corner, t.bg_field));
    match look.picture {
        None if look.off => {
            painter.rect_filled(viewer, corner, t.bg_field);
        }
        Some((id, cell)) => {
            let k = (viewer.width() / viewer.height()) / (16.0 / 9.0);
            let size = if k < 1.0 { vec2(cell.width() * k, cell.height()) } else { vec2(cell.width(), cell.height() / k) };
            let uv = Rect::from_center_size(cell.center(), size);
            egui::Image::new((id, viewer.size())).uv(uv).corner_radius(corner).tint(t.picture_tint()).paint_at(ui, viewer);
            if let Some(shade) = &shade {
                painter.add(live_blur(shade, viewer, id, uv, cell, t.picture_tint()));
            }
        }
        None => wash(painter, viewer, f32::from(corner.nw), widgets::wash(t, look.hue)),
    }
    if let Some(shade) = shade {
        painter.add(shade);
    }
    // asleep: its last picture, dimmed, saying why it doesn't move
    if look.asleep {
        painter.rect_filled(viewer, corner, t.bg_base.gamma_multiply(0.6));
        if zoom >= TEXT_ZOOM {
            painter.text(viewer.center(), Align2::CENTER_CENTER, tr!("Not shown now"), font(t.text_sm * zoom), t.fg_muted);
        }
    }
    if look.soon && !look.off && zoom >= TEXT_ZOOM {
        let text = painter.layout_no_wrap(tr!("Coming soon").to_string(), font(t.text_sm * zoom), t.fg_text);
        let badge = Rect::from_center_size(viewer.center(), text.size() + vec2(12.0, 6.0) * zoom);
        painter.rect_filled(badge, CornerRadius::same((badge.height() / 2.0) as u8), t.bg_card.gamma_multiply(0.9));
        painter.galley(badge.center() - text.size() / 2.0, text, t.fg_text);
    }
}

/// Fade from the two outer edges, following the rounded corners. The middle stays untouched.
fn live_shade(r: Rect, zoom: f32, corner: CornerRadius, bg: egui::Color32) -> Mesh {
    let mut mesh = Mesh::default();
    mesh.reserve_vertices(36);
    mesh.reserve_triangles(32);
    for (edge, direction, height, radius) in [(r.top(), 1.0, HEADER_H, corner.nw), (r.bottom(), -1.0, FOOTER_H, corner.sw)] {
        let depth = height * zoom * 1.8;
        let radius = f32::from(radius).min(depth * 0.4);
        let start = mesh.vertices.len() as u32;
        let mut row = |distance: f32, inset: f32| {
            let y = edge + direction * distance;
            let f = 1.0 - distance / depth;
            let color = bg.gamma_multiply(0.96 * f * f * (2.0 - f));
            let i = mesh.vertices.len() as u32;
            mesh.colored_vertex(pos2(r.left() + inset, y), color);
            mesh.colored_vertex(pos2(r.right() - inset, y), color);
            if i > start {
                mesh.add_triangle(i - 2, i - 1, i);
                mesh.add_triangle(i, i - 1, i + 1);
            }
        };
        if radius > 0.0 {
            for step in 0..4 {
                let (sin, cos) = (std::f32::consts::FRAC_PI_2 * step as f32 / 4.0).sin_cos();
                row(radius * (1.0 - cos), radius * (1.0 - sin));
            }
        }
        row(radius, 0.0);
        for f in [0.45, 0.65, 0.82, 1.0] {
            row(depth * f, 0.0);
        }
    }
    mesh
}

/// Blend four nearby samples of the existing preview under the labels, in one textured mesh.
/// Stay half a texel inside the thumbnail so filtering never pulls in the next node.
fn live_blur(shade: &Mesh, viewer: Rect, id: egui::TextureId, uv: Rect, cell: Rect, tint: egui::Color32) -> Mesh {
    use velo_engine::runtime::THUMB;
    let texel = cell.size() / vec2(THUMB[0] as f32, THUMB[1] as f32);
    let bounds = cell.shrink2(texel * 0.5);
    let map = egui::emath::RectTransform::from_to(viewer, uv);
    let mut mesh = Mesh::with_texture(id);
    mesh.reserve_vertices(4 * shade.vertices.len());
    mesh.reserve_triangles(4 * shade.indices.len() / 3);
    for (i, offset) in [vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(1.0, -1.0), vec2(-1.0, 1.0)].into_iter().enumerate() {
        let base = mesh.vertices.len() as u32;
        for v in &shade.vertices {
            let strength = f32::from(v.color.a()) / 255.0;
            let uv = bounds.clamp(map * v.pos + offset * texel * strength);
            let color = tint.gamma_multiply(strength / (1.0 + i as f32 * strength));
            mesh.vertices.push(egui::epaint::Vertex { pos: v.pos, uv, color });
        }
        mesh.indices.extend(shade.indices.iter().map(|index| base + index));
    }
    mesh
}

fn paint_node(ui: &Ui, painter: &Painter, t: &Theme, r: Rect, zoom: f32, look: Look) -> CornerRadius {
    let Look { name, kind, .. } = look;
    let radius = (f32::from(t.radius_md) * zoom).clamp(2.0, 255.0) as u8;
    let cat = kind.map_or(t.fg_muted, |k| t.category(k.category));
    // moving with a signal: a glow as strong as what moves it
    let (glow, shell) = (look.glow.clamp(0.0, 1.0), look.shell);
    let jacks = shell.bottom() > r.bottom() + 0.5;
    // Keep the bottom corner below the last socket's shoulder.
    let corner = CornerRadius { sw: if jacks { (4.0 * zoom) as u8 } else { radius }, ..CornerRadius::same(radius) };
    painter.rect_filled(shell, corner, t.bg_card);
    if jacks {
        let strip = Rect::from_min_max(r.left_bottom(), shell.max);
        painter.rect_filled(strip, CornerRadius { nw: 0, ne: 0, ..corner }, t.cat_signal.gamma_multiply(0.035 + 0.14 * glow));
    }
    // header, content, footer (and the jacks under it): the header tinted with the category, a
    // divider under each part
    let header = Rect::from_min_size(r.min, vec2(r.width(), HEADER_H * zoom));
    let footer = Rect::from_min_max(pos2(r.left(), r.bottom() - FOOTER_H * zoom), r.max);
    let foot = if jacks { 0 } else { radius };
    let top = CornerRadius { nw: radius, ne: radius, sw: 0, se: 0 };
    let bottom = CornerRadius { nw: 0, ne: 0, sw: foot, se: foot };
    if look.live {
        viewer_paint(ui, painter, t, r, zoom, &look, CornerRadius { sw: foot, se: foot, ..corner });
    } else {
        painter.rect_filled(header, top, Theme::mix(t.bg_card, cat, 0.10));
        painter.rect_filled(footer, bottom, Theme::mix(t.bg_card, t.bg_field, 0.5));
        painter.hline(r.x_range(), header.bottom(), Stroke::new(1.0, Theme::mix(t.line, cat, 0.3)));
        painter.hline(r.x_range(), footer.top(), Stroke::new(1.0, t.line));
    }
    if jacks {
        painter.hline(r.x_range(), footer.bottom(), Stroke::new(1.0, t.line));
    }
    painter.rect_stroke(shell, corner, Stroke::new(1.0, t.line), StrokeKind::Inside);
    kit::spotlight(ui, t, shell, corner);
    // the header: its emoji (or its category's dot) and its name
    let mark = pos2(header.left() + 13.0 * zoom, header.center().y);
    let glyph = kind.and_then(|k| node_presentation(k.id)).filter(|_| zoom >= TEXT_ZOOM);
    let emoji = !look.icon.is_empty() && zoom >= TEXT_ZOOM;
    if emoji {
        painter.text(mark, Align2::CENTER_CENTER, look.icon, font(13.0 * zoom), t.fg_text);
    } else if let Some((symbol, _)) = glyph {
        kit::icon_at(painter, mark, symbol, 14.0 * zoom, cat);
    } else if !look.live {
        painter.circle_filled(mark, 3.5 * zoom, cat);
    }
    if zoom >= TEXT_ZOOM {
        let left = mark.x + if emoji || glyph.is_some() { 12.0 } else { 9.0 } * zoom;
        let right = if kind.is_some_and(|k| k.id == velo_core::AUDIO) {
            source_button(r, zoom).left() - 5. * zoom
        } else if look.on_air {
            painter.text(header.right_center() - vec2(8.0 * zoom, 0.0), Align2::RIGHT_CENTER, "LIVE", mono(t.text_xs * zoom), t.accent).left() - 4.0 * zoom
        } else if kind.is_some_and(|k| k.category == velo_core::Category::Output) {
            header.right() - 10.0 * zoom
        } else {
            power_button(r, zoom).left() - 4.0 * zoom
        };
        kit::fit_text(painter, pos2(left, header.center().y), Align2::LEFT_CENTER, name, font(t.text_md * zoom), t.fg_text, right - left);
        // the footer: the kind, what moves it, the parameters' chevron
        let mut right = footer.right() - 8.0 * zoom;
        if let Some(open) = look.props {
            let b = props_button(r, zoom);
            let angle = if open { std::f32::consts::PI } else { 0.0 };
            kit::icon_turned(painter, b.center(), icons::CARET_DOWN, 13.0 * zoom, if open { t.accent } else { t.fg_muted }, angle);
            right = b.left() - 2.0 * zoom;
        }
        if look.maps > 0 {
            let text = format!("{} {}", icons::WAVE_SINE, look.maps);
            let at = painter.text(pos2(right, footer.center().y), Align2::RIGHT_CENTER, text, font(10.5 * zoom), Theme::mix(t.fg_muted, t.cat_signal, 0.5 + 0.5 * glow));
            right = at.left() - 6.0 * zoom;
        }
        let left = footer.left() + 8.0 * zoom;
        if let Some(rate) = look.rate {
            let limited = rate.limited;
            let color = if limited { t.warn } else { t.fg_text };
            let text = rate.label();
            let at = painter.text(pos2(right, footer.center().y), Align2::RIGHT_CENTER, text, mono(t.text_xs * zoom), color);
            right = at.left() - 6.0 * zoom;
            if !look.live
                && !look.asleep
                && let Some(ms) = look.cost
            {
                painter.circle_filled(pos2(right, footer.center().y), 2.8 * zoom, load_color(t, ms, look.budget, limited));
                right -= 7.0 * zoom;
            }
        }
        if !look.live || look.selected {
            if let Some(ms) = look.cost.filter(|_| !look.asleep) {
                let text = format!("{ms:.1} ms");
                let font = mono(t.text_xs * zoom);
                if painter.layout_no_wrap(text.clone(), font.clone(), t.fg_muted).size().x <= right - left {
                    painter.text(pos2(left, footer.center().y), Align2::LEFT_CENTER, text, font, t.fg_muted);
                }
            } else if right - left > 20.0 * zoom {
                let label = kind.map_or("?", |k| if name == k.label || name == i18n::t(k.label) { i18n::t(crate::role_of(k)) } else { i18n::t(k.label) });
                kit::fit_text(painter, pos2(left, footer.center().y), Align2::LEFT_CENTER, label.to_uppercase(), mono(t.text_xs * zoom), t.fg_muted, right - left);
            }
        }
    } else if zoom >= 0.3 {
        kit::fit_text(painter, pos2(r.left(), r.top() - 3.0), Align2::LEFT_BOTTOM, name, font(t.text_sm), t.fg_text, r.width());
    } else if !look.live {
        painter.rect_filled(header, corner, cat.gamma_multiply(0.65));
    }
    if !look.rows && !look.live {
        viewer_paint(ui, painter, t, viewer_rect(r, zoom), zoom, &look, CornerRadius::ZERO);
    }
    if look.selected {
        painter.rect_stroke(shell, corner, Stroke::new(1.5, t.accent), StrokeKind::Outside);
        if !t.disable_effects {
            painter.rect_stroke(shell.expand(1.5), corner + 2, Stroke::new(3.0, t.accent.gamma_multiply(0.15)), StrokeKind::Outside);
        }
    }
    corner
}

/// The opening in a card's edge. The shoulders start tangent to the side and turn
/// around the pin. Paint it after the viewer and selection, before the pin and hover rings.
struct Socket {
    at: Pos2,
    output: bool,
    selected: bool,
    scale: f32,
}

impl Socket {
    fn rim(&self) -> Vec<Pos2> {
        // A circular recess tangent to two smaller shoulder arcs.
        let radius = 9.25_f32;
        let shoulder = (12.0_f32.powi(2) - radius * radius) / (2.0 * radius);
        let angle = (shoulder / (radius + shoulder)).acos();
        let side = if self.output { -1.0 } else { 1.0 };
        let mut rim = Vec::with_capacity(33);
        for i in 0..=16 {
            let (x, y) = if i < 6 {
                let (s, c) = (angle * i as f32 / 6.0).sin_cos();
                (shoulder * (1.0 - c), 12.0 - shoulder * s)
            } else {
                let (s, c) = (angle * (16 - i) as f32 / 10.0).sin_cos();
                (radius * c, radius * s)
            };
            rim.push(self.at + vec2(side * x, -y) * self.scale);
        }
        for i in (0..16).rev() {
            rim.push(pos2(rim[i].x, 2.0 * self.at.y - rim[i].y));
        }
        rim
    }

    /// `edge`: the colour of the card's border here, which the opening carries on.
    fn paint(&self, painter: &Painter, t: &Theme, backdrop: Option<(egui::TextureId, Rect)>, edge: egui::Color32) {
        let mut rim = self.rim();
        let outward = vec2(if self.output { 1.0 } else { -1.0 }, 0.0);
        let mut cut = Mesh::default();
        cut.reserve_vertices(rim.len() * 2);
        cut.reserve_triangles((rim.len() - 1) * 2);
        let outside = if self.selected { 4.5_f32.min(self.scale * 5.0) } else { 0.5 };
        for &p in &rim {
            let i = cut.vertices.len() as u32;
            cut.colored_vertex(pos2(self.at.x, p.y) + outward * outside, t.bg_base);
            cut.colored_vertex(p, t.bg_base);
            if i > 0 {
                cut.add_triangle(i - 2, i - 1, i);
                cut.add_triangle(i, i - 1, i + 1);
            }
        }
        // Restore the same part of the output under the opening, including its letterbox.
        if let Some((id, area)) = backdrop.filter(|(_, area)| area.intersects(cut.calc_bounds())) {
            if !area.contains_rect(cut.calc_bounds()) {
                painter.add(cut.clone());
            }
            let map = egui::emath::RectTransform::from_to(area, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)));
            cut.texture_id = id;
            for v in &mut cut.vertices {
                v.uv = map * v.pos;
                v.color = t.picture_tint();
            }
            painter.with_clip_rect(area).add(cut);
        } else {
            painter.add(cut);
        }
        let stroke = if self.selected {
            let halo = rim.iter().map(|&p| p + outward * 3.0).collect();
            painter.add(Shape::line(halo, Stroke::new(3.0, t.accent.gamma_multiply(0.15))));
            for p in &mut rim {
                *p += outward * 0.75;
            }
            Stroke::new(1.5, t.accent)
        } else {
            Stroke::new(1.0, edge)
        };
        painter.add(Shape::line(rim, stroke));
        painter.circle_filled(self.at, 6.4 * self.scale, Theme::mix(t.bg_control, t.fg_muted, 0.23));
    }
}

/// A port: filled with its wire's color when wired, a hollow ring when not. Under the pointer
/// (`hot`, eased 0..1) it grows and lights up.
fn paint_port(painter: &Painter, t: &Theme, socket: &Socket, wired: Option<egui::Color32>, hot: f32) {
    let p = socket.at;
    let r = (4.0 + hot) * socket.scale;
    let ring = Theme::mix(wired.unwrap_or_else(|| Theme::mix(t.line, t.fg_muted, 0.6)), t.accent, hot);
    let fill = wired.map_or(t.bg_card, |c| Theme::mix(t.line, c, 0.85));
    painter.circle_filled(p, r, Theme::mix(fill, t.accent, 0.3 * hot));
    painter.circle_stroke(p, r, Stroke::new(1.5, ring));
}

impl App {
    /// Whether the canvas gets the keyboard: it has the focus, or nothing does and the
    /// pointer is over it.
    pub fn canvas_keys(&self, ctx: &egui::Context) -> bool {
        self.session.active().is_some()
            && match ctx.memory(|m| m.focused()) {
                Some(focused) => focused == id(),
                None => self.canvas.hovered,
            }
    }

    /// The active scene's graph, filling `ui`: the whole window under the bars. The panels
    /// float over it (Figma UI3); `self.canvas.view` is the part they leave uncovered.
    pub fn node_canvas(&mut self, ui: &mut Ui, backdrop: Option<(egui::TextureId, Rect)>) {
        let t = self.theme.clone();
        let keys = self.canvas_keys(ui.ctx()) && !self.modal() && !ui.ctx().text_edit_focused();
        let rect = ui.max_rect();
        // a child clipped to the canvas: spotlights and labels never spill onto the bars
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(rect));
        ui.set_clip_rect(rect);
        let bg = ui.interact(rect, id(), Sense::click_and_drag());
        let Some(scene) = self.session.active() else { return };
        let picture = self.live.as_ref().and_then(crate::live::Live::picture);
        let thumbs: Vec<Option<(egui::TextureId, Rect)>> = scene.nodes.iter().map(|n| self.live.as_ref().and_then(|l| l.thumb(&n.id))).collect();
        let budget = 1000.0 / self.output_hz();
        let on_air = self.live.as_ref().is_some_and(|l| l.live_scene() == Some(&scene.id));
        let st = &mut self.canvas;
        // the uncovered part is known from the second frame: until then, look but don't settle
        let settled = st.view.is_some();
        if !settled {
            ui.ctx().request_repaint();
        }
        let view = st.view.filter(|v| v.width() > 100.0 && v.height() > 100.0).unwrap_or(rect);
        let (now, dt) = ui.input(|i| (i.time, i.stable_dt.min(0.1)));
        let (pointer, shift) = ui.input(|i| (i.pointer.hover_pos(), i.modifiers.shift));
        let space = ui.input(|i| i.key_down(Key::Space)) && !ui.ctx().text_edit_focused();
        // the camera hangs off the whole canvas' center: panels opening and closing over it
        // leave the graph where it is
        let center = rect.center();
        if st.scene.as_deref() != Some(scene.id.as_str()) {
            // another scene: the selection was the old one's (the very first frame keeps what
            // was set up before it, the demo's)
            if st.scene.is_some() {
                (st.selected, st.wire, st.drag, st.menu, st.anim, st.goal) = (Vec::new(), None, None, None, None, None);
            }
            st.scene = Some(scene.id.clone());
        }
        // undo can take nodes and wires away under the selection
        st.selected.retain(|n| scene.node(n).is_some());
        if st.wire.as_ref().is_some_and(|(n, p)| scene.wire_into(n, *p).is_none()) {
            st.wire = None;
        }
        if st.map.as_ref().is_some_and(|(n, s)| !scene.node(n).is_some_and(|n| n.mappings.iter().any(|m| &m.source == s))) {
            st.map = None;
        }
        // not through a panel, the toolbar or the zoom menu over it
        // (a group's title and a note are widgets of their own over it: the pointer on one is
        // still on the canvas, which scrolls and zooms under it as anywhere else)
        st.hovered = bg.hovered() || bg.dragged() || std::mem::take(&mut st.on_label);

        // ---- the view ----
        // where fitting puts the nodes: clear of the preview card and of the toolbar along the
        // bottom (its pill and the gap under it)
        let free = uncovered(view.with_max_y(view.bottom() - TOOLBAR_ROOM), st.covered, bounds(scene, None));
        // a view nobody chose is the fit, and stays one: fitted once and kept, the nodes were
        // left off screen when the canvas changed size right after (the panels laying out, the
        // OS clamping the window at open). A pan or a zoom makes the view the user's: it differs
        // from the fit it was given, and is kept as it is from then on
        let room: FitRoom = (view, st.covered, center);
        let fitted = st.fitted.get(&scene.id).copied();
        let kept = st.cameras.get(&scene.id).copied().filter(|cam| fitted.is_none_or(|(fit, to)| *cam != fit || to == room));
        let mut cam = kept.unwrap_or_else(|| fit(bounds(scene, None), center, free, 1.0));
        if kept.is_none() {
            st.fitted.insert(scene.id.clone(), (cam, room));
        } else if fitted.is_some_and(|(fit, _)| cam != fit) {
            st.fitted.remove(&scene.id);
        }
        let min = min_zoom(scene, view);
        if let Some(to) = st.zoom_to.take() {
            // keys and the zoom menu ease there; the pointer if it's on the canvas, else the view's center
            let at = pointer.filter(|_| st.hovered).unwrap_or(view.center());
            let target = match to {
                ZoomTo::Fit => fit(bounds(scene, None), center, free, 1.0),
                ZoomTo::Selection => fit(bounds(scene, Some(&st.selected)).or(bounds(scene, None)), center, free, 2.0),
                ZoomTo::Found => fit(bounds(scene, Some(&st.selected)).or(bounds(scene, None)), center, free, 1.0),
                ZoomTo::Level(z) => cam.zoomed(center, view.center(), z.clamp(min, MAX_ZOOM)),
                ZoomTo::In => cam.zoomed(center, at, step(cam.zoom, true).clamp(min, MAX_ZOOM)),
                ZoomTo::Out => cam.zoomed(center, at, step(cam.zoom, false).clamp(min, MAX_ZOOM)),
            };
            (st.anim, st.goal) = (Some((cam, target, now)), None);
        }
        if let Some(id) = st.reveal.take()
            && let Some(n) = scene.node(&id)
        {
            let r = node_rect(&cam, center, n.pos);
            if !rect.shrink(t.pad * 4.0).contains_rect(r) {
                st.anim = Some((cam, Camera { pan: cam.pan + (center - r.center()), ..cam }, now));
            }
        }
        if let Some((from, to, at)) = st.anim {
            let k = if t.motion > 0.0 { ((now - at) as f32 / (t.motion * 2.0)).min(1.0) } else { 1.0 };
            cam = Camera::lerp(from, to, kit::ease(k));
            if k >= 1.0 {
                st.anim = None;
            } else {
                ui.ctx().request_repaint();
            }
        }
        if st.hovered {
            // pinch and Cmd/Ctrl+scroll (egui's zoom) zoom about the pointer; plain scroll, and
            // two fingers on a touch screen, pan (FigCraft's reading of the input)
            let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta + i.multi_touch().map_or(Vec2::ZERO, |m| m.translation_delta), i.zoom_delta()));
            if let Some(p) = pointer
                && (zoom - 1.0).abs() > 1e-4
            {
                let goal = st.goal.map_or(cam.zoom, |g| g.0) * zoom;
                (st.goal, st.anim) = (Some((goal.clamp(min, MAX_ZOOM), p)), None);
            } else if scroll != Vec2::ZERO {
                cam.pan += scroll;
                st.anim = None;
            }
            ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
        }
        // the zoom eases toward where the wheel or the pinch sent it
        if let Some((goal, at)) = st.goal {
            let k = if t.motion > 0.0 { 1.0 - (-dt / ZOOM_EASE).exp() } else { 1.0 };
            let z = cam.zoom + (goal - cam.zoom) * k;
            let done = (goal - z).abs() <= goal * 0.002;
            cam = cam.zoomed(center, at, if done { goal } else { z });
            if done {
                st.goal = None;
            } else {
                ui.ctx().request_repaint();
            }
        }

        // the nodes hidden: the picture behind them alone, the view kept for when they're back
        if st.hidden {
            if settled {
                st.cameras.insert(scene.id.clone(), cam);
            }
            return;
        }

        // ---- where everything is on screen ----
        let nodes = &scene.nodes;
        let kinds: Vec<Option<&NodeKind>> = nodes.iter().map(|n| node_kind(&n.kind)).collect();
        let index: HashMap<&str, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
        // a card listing its outputs is as tall as its rows; one with many inputs, as tall as
        // they need
        let rows: Vec<Option<Vec<u8>>> = nodes.iter().map(|n| rows(scene, n)).collect();
        let shown: Vec<usize> = nodes.iter().map(|n| velo_core::inputs_shown(scene, n)).collect();
        // nodes just arranged slide from where they were
        let slid = |n: &velo_core::Node| match st.glides.get(&n.id) {
            Some((from, at)) if t.motion > 0.0 => {
                let k = kit::ease(((now - at) as f32 / (t.motion * 3.0)).min(1.0));
                [from[0] + (n.pos[0] - from[0]) * k, from[1] + (n.pos[1] - from[1]) * k]
            }
            _ => n.pos,
        };
        let rects: Vec<Rect> = nodes
            .iter()
            .map(|n| {
                let r = plane_rect(scene, n, slid(n));
                Rect::from_min_size(cam.screen(center, r.min), r.size() * cam.zoom)
            })
            .collect();
        st.glides.retain(|_, (_, at)| now - *at < f64::from(t.motion) * 3.0);
        if !st.glides.is_empty() {
            ui.ctx().request_repaint();
        }
        // a signal's wire dragged over a card, or its value there being picked: a new jack slides
        // out of the card's foot for it (the jack plugged in takes its place at once)
        let signal = |i: usize| kinds[i].is_some_and(|k| k.category == velo_core::Category::Signal);
        // a signal card's meter and its wires' glow move with the music: at the preview's rate
        if self.live.is_some() && (0..nodes.len()).any(|i| signal(i) && rects[i].intersects(rect)) {
            kit::animate(ui.ctx());
        }
        let signal_drag = matches!(&st.drag, Some(Drag::Wire { from, .. } | Drag::Signal { from, .. }) if index.get(from.0.as_str()).is_some_and(|&a| signal(a)));
        let opening = match (&st.pick, pointer.filter(|_| signal_drag)) {
            (Some((_, node, _)), _) => index.get(node.as_str()).copied(),
            (None, Some(p)) => (0..nodes.len()).rev().find(|&i| !signal(i) && Rect::from_min_max(rects[i].min, rects[i].max + vec2(0.0, (jacks(&nodes[i]).len() + 1) as f32 * JACK_H * cam.zoom)).contains(p)),
            _ => None,
        };
        let step = if t.motion > 0.0 { dt / t.motion } else { 1.0 };
        let slots: Vec<f32> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let plugged = st.plug_ins.iter().any(|((node, _), at)| node == &n.id && at.is_nan());
                let open = st.slots.entry(n.id.clone()).or_insert(0.0);
                *open = if plugged {
                    0.0
                } else if opening == Some(i) {
                    (*open + step).min(1.0)
                } else {
                    (*open - step).max(0.0)
                };
                kit::ease(*open)
            })
            .collect();
        st.slots.retain(|_, open| *open > 0.0);
        if slots.iter().any(|&s| s > 0.0 && s < 1.0) {
            ui.ctx().request_repaint();
        }
        // the jacks in each card's foot, the open slot under them
        let strips: Vec<Rect> = nodes.iter().zip(&rects).zip(&slots).map(|((n, r), slot)| Rect::from_min_max(r.left_bottom(), pos2(r.right(), r.bottom() + (jacks(n).len() as f32 + slot) * JACK_H * cam.zoom))).collect();
        let count = |i: usize, output: bool| kinds[i].map_or(0, |k| if output { k.outputs.len() } else { shown[i] });
        // a listed output's port sits on its row; a hidden one isn't there
        let listed = |i: usize, p: u8, output: bool| !output || rows[i].as_ref().is_none_or(|l| l.contains(&p));
        let port = |i: usize, p: u8, output: bool| match (&rows[i], output) {
            (Some(list), true) => pos2(rects[i].right(), row_y(rects[i], cam.zoom, deck_h(&nodes[i].kind), list.iter().position(|&q| q == p).unwrap_or(0))),
            _ => port_pos(&nodes[i].kind, rects[i], cam.zoom, count(i, output), p, output),
        };
        // every cable's ends: a wire's by its input, a signal's line by the card it moves and its
        // source (as ties name them)
        let mut ends: HashMap<String, (Pos2, Pos2)> = HashMap::new();
        for e in &scene.edges {
            if let (Some(&a), Some(&b)) = (index.get(e.from.0.as_str()), index.get(e.to.0.as_str())) {
                ends.insert(velo_core::Tie::wire(&e.to), (port(a, e.from.1, true), port(b, e.to.1, false)));
            }
        }
        for (j, n) in nodes.iter().enumerate() {
            for (k, source) in jacks(n).into_iter().enumerate() {
                if let Some(&i) = velo_core::signal_output(source).and_then(|(id, _)| index.get(id)) {
                    let out = velo_core::signal_output(source).map_or(0, |(_, out)| out);
                    ends.insert(velo_core::Tie::line(&n.id, source), (port(i, out, true), jack_socket(strips[j], cam.zoom, k)));
                }
            }
        }
        // the ties on screen, each with its cables still there, in the order they come from (a
        // tie just made starts loose and cinches in)
        let cinching = (t.motion * 2.5).max(1e-3);
        st.cinch.retain(|(_, at)| ((now - at) as f32) < cinching);
        if !st.cinch.is_empty() {
            ui.ctx().request_repaint();
        }
        let ties: Vec<(Pos2, Vec<String>, f32)> = scene
            .ties
            .iter()
            .map(|tie| {
                let mut held: Vec<String> = tie.cables.iter().filter(|c| ends.contains_key(*c)).cloned().collect();
                held.sort_by(|a, b| ends[a].0.y.total_cmp(&ends[b].0.y));
                let loose = st.cinch.iter().find(|(at, _)| *at == tie.pos).map_or(0.0, |(_, at)| 1.0 - kit::ease(((now - at) as f32 / cinching).min(1.0)));
                (cam.screen(center, pos2(tie.pos[0], tie.pos[1])), held, TIE_GAP * cam.zoom * (1.0 + 5.0 * loose))
            })
            .collect();
        // a cable's line, through the ties holding it: a trace, or a curve (the toolbar's switch)
        let curved = !self.settings.circuit_cables;
        // where a cable passes its ties: its own place in each bundle, left to right
        let through = |key: &str| {
            // (a tie of one cable is a bend in it: a point it passes, not a bundle to run straight through)
            let mut through: Vec<(Pos2, f32)> =
                ties.iter().filter_map(|(at, held, gap)| held.iter().position(|c| c == key).map(|k| (*at + vec2(0.0, (k as f32 - (held.len() - 1) as f32 / 2.0) * gap), if held.len() == 1 { BEND_RUN } else { TIE_RUN }))).collect();
            through.sort_by(|p, q| p.0.x.total_cmp(&q.0.x));
            through
        };
        let route = |key: &str, a: Pos2, b: Pos2| {
            let through = through(key);
            if curved { routed(a, b, &through, cam.zoom) } else { traced(a, b, &through, cam.zoom) }
        };
        // a bend (a tie of one cable) shows as a small dot of its cable's colour, where it holds it
        // whether the cable turns there or runs straight on (a bundle shows its capsule instead)
        let bends = |key: &str, pts: &[Pos2]| -> Vec<Pos2> { ties.iter().filter(|(_, held, _)| held.len() == 1 && held[0] == key).filter_map(|(at, ..)| nearest(pts, *at, (BEND_RUN + 8.0) * cam.zoom)).collect() };
        // every wire on screen as a polyline (off-screen ones: None)
        let wires: Vec<Option<(usize, Vec<Pos2>)>> = scene
            .edges
            .iter()
            .map(|e| {
                let a = *index.get(e.from.0.as_str())?;
                let key = velo_core::Tie::wire(&e.to);
                let (p0, p3) = *ends.get(&key)?;
                let pts = route(&key, p0, p3);
                Rect::from_points(&pts).expand(40.0).intersects(rect).then_some((a, pts))
            })
            .collect();
        // a card with parameters has a chevron in its header: they drop down under it
        let chevron = |i: usize| (cam.zoom >= TEXT_ZOOM && crate::live::shader(&nodes[i].kind, nodes[i].code.as_deref()).is_some()).then(|| props_button(rects[i], cam.zoom));
        let live_card = |i: usize| !self.settings.framed_cards && !signal(i);
        let power = |i: usize| (cam.zoom >= TEXT_ZOOM && !kinds[i].is_some_and(|k| k.category == velo_core::Category::Output)).then(|| power_button(rects[i], cam.zoom));
        // every signal's line on screen to a card it moves, one however many of its values it
        // moves: the card, the signal node, its output, the source, the line
        let mut maps: Vec<(usize, usize, u8, String, Vec<Pos2>)> = Vec::new();
        for (j, n) in nodes.iter().enumerate() {
            for map in &n.mappings {
                if maps.iter().any(|g| g.0 == j && g.3 == map.source) {
                    continue;
                }
                let Some((id, out)) = velo_core::signal_output(&map.source) else { continue };
                let Some(&i) = index.get(id) else { continue };
                // into its jack in the card's foot, through the ties holding it
                let key = velo_core::Tie::line(&n.id, &map.source);
                let Some(&(p0, p3)) = ends.get(&key) else { continue };
                let line = route(&key, p0, p3);
                if Rect::from_points(&line).expand(40.0).intersects(rect) {
                    maps.push((j, i, out, map.source.clone(), line));
                }
            }
        }
        // the cables a line from `a` to `b` crosses, and where (as ties name them)
        let cut = |a: Pos2, b: Pos2| {
            let at = |pts: &[Pos2]| pts.windows(2).find(|s| crosses(a, b, s[0], s[1])).map(|s| s[0].lerp(s[1], 0.5));
            let mut crossed: Vec<(String, Pos2)> = wires.iter().enumerate().filter_map(|(e, w)| Some((velo_core::Tie::wire(&scene.edges[e].to), at(&w.as_ref()?.1)?))).collect();
            crossed.extend(maps.iter().filter_map(|m| Some((velo_core::Tie::line(&nodes[m.0].id, &m.3), at(&m.4)?))));
            crossed
        };
        let reach = (PORT_REACH * cam.zoom).max(6.0);
        let hit = |p: Pos2| {
            // ports first (they straddle the card's edge), the topmost node first
            for i in (0..nodes.len()).rev() {
                if strips[i].contains(p) {
                    return Hit::Node(i);
                }
                if !rects[i].expand(reach).contains(p) {
                    continue;
                }
                for output in [true, false] {
                    if let Some(j) = (0..count(i, output) as u8).find(|&j| listed(i, j, output) && port(i, j, output).distance(p) <= reach) {
                        return Hit::Port(i, j, output);
                    }
                }
                if rects[i].contains(p) {
                    return Hit::Node(i);
                }
            }
            if let Some(k) = ties.iter().position(|(at, held, gap)| !held.is_empty() && untie_badge(tie_rect(*at, held.len(), *gap, cam.zoom)).contains(p)) {
                return Hit::Untie(k);
            }
            if let Some(k) = ties.iter().position(|(at, held, gap)| !held.is_empty() && tie_rect(*at, held.len(), *gap, cam.zoom).expand(3.0).contains(p)) {
                return Hit::Tie(k);
            }
            let wire = wires.iter().enumerate().find(|(_, w)| w.as_ref().is_some_and(|(_, pts)| near_polyline(p, pts, WIRE_REACH)));
            if let Some((e, _)) = wire {
                return Hit::Wire(e);
            }
            maps.iter().position(|m| near_polyline(p, &m.4, WIRE_REACH)).map_or(Hit::Empty, Hit::Map)
        };

        // ---- input ----
        let mut ops: Vec<(&'static str, Value, Option<&'static str>)> = Vec::new();
        let mut close_merge = false;
        let mut rename = None;
        let mut menu = None;
        // ---- groups and notes: frames round nodes and words on the canvas, to keep it in order.
        // A group's title and a note's words are widgets of their own over the canvas ----
        if std::mem::take(&mut st.note_new)
            && let Some(n) = scene.notes.last()
        {
            st.typing = Some(Typing { id: n.id.clone(), text: n.text.clone(), focus: true });
        }
        // each group's frame round its nodes on screen, and the strip its title's on
        let frames: Vec<(usize, Rect, Rect)> = scene
            .groups
            .iter()
            .enumerate()
            .filter_map(|(g, group)| {
                let mut held = group.nodes.iter().filter_map(|id| index.get(id.as_str())).map(|&i| Rect::from_min_max(rects[i].min, pos2(rects[i].right(), strips[i].bottom())));
                let first = held.next()?;
                let body = held.fold(first, |a, b| a.union(b)).expand(GROUP_PAD * cam.zoom);
                let title = GROUP_TITLE * cam.zoom.max(0.45);
                let frame = Rect::from_min_max(body.min - vec2(0.0, title), body.max);
                Some((g, frame, Rect::from_min_size(frame.min, vec2(frame.width(), title))))
            })
            .collect();
        let mut lit_groups = Vec::new();
        for (g, _, title) in &frames {
            let group = &scene.groups[*g];
            let on = title.intersect(rect);
            if !on.is_positive() || st.typing.as_ref().is_some_and(|w| w.id == group.id) {
                continue;
            }
            let r = ui.interact(on, id().with(("group", group.id.as_str())), Sense::click_and_drag());
            // dragged by its title, its nodes go with it; clicked, they're selected
            if r.dragged() && r.drag_delta() != Vec2::ZERO {
                let by = r.drag_delta() / cam.zoom;
                ops.push(("node.move", json!({ "nodes": group.nodes, "by": [by.x, by.y] }), Some("node.move")));
            }
            close_merge |= r.drag_stopped();
            if r.clicked() {
                st.selected = group.nodes.clone();
            }
            let mut retitle = r.double_clicked();
            kit::context_menu(&t, &r).show(|ui| {
                if ui.button(format!("{}  {}", icons::PENCIL_SIMPLE, tr!("Rename…"))).clicked() {
                    retitle = true;
                    ui.close();
                }
                if ui.button(format!("{}  {}", icons::X, tr!("Ungroup"))).clicked() {
                    ops.push(("group.remove", json!({ "group": group.id }), None));
                    ui.close();
                }
            });
            if retitle {
                st.typing = Some(Typing { id: group.id.clone(), text: group.name.clone(), focus: true });
            }
            if r.hovered() || r.dragged() {
                ui.ctx().set_cursor_icon(if r.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
                lit_groups.push(*g);
                st.on_label = true;
            }
        }
        // the note chosen is one of this scene's, and nothing else is chosen with it
        if !st.selected.is_empty() || st.note.as_ref().is_some_and(|id| !scene.notes.iter().any(|n| &n.id == id)) {
            st.note = None;
        }
        // each note's words on screen (said so while it has none), set as it says
        let noted: Vec<(usize, Pos2, std::sync::Arc<egui::Galley>)> = scene
            .notes
            .iter()
            .enumerate()
            .map(|(k, note)| {
                let font_id = note_font(note, (NOTE_SIZE * note.size * cam.zoom).clamp(5.0, 240.0));
                let (words, color) = if note.text.is_empty() { (tr!("Note").to_string(), t.fg_muted.gamma_multiply(0.6)) } else { (note.text.clone(), t.fg_text.gamma_multiply(0.92)) };
                let job = egui::text::LayoutJob::single_section(words, egui::TextFormat { font_id, color, italics: note.italic, ..Default::default() });
                (k, cam.screen(center, pos2(note.pos[0], note.pos[1])), ui.painter().layout_job(job))
            })
            .collect();
        for (k, at, galley) in &noted {
            let note = &scene.notes[*k];
            let on = Rect::from_min_size(*at, galley.size()).expand(4.0).intersect(rect);
            if !on.is_positive() || st.typing.as_ref().is_some_and(|w| w.id == note.id) {
                continue;
            }
            let r = ui.interact(on, id().with(("note", note.id.as_str())), Sense::click_and_drag());
            // a click chooses it, as one on a node chooses the node
            if r.clicked() || r.drag_started() {
                st.note = Some(note.id.clone());
                (st.selected, st.wire, st.map, st.tie) = (Vec::new(), None, None, None);
            }
            if r.dragged() && r.drag_delta() != Vec2::ZERO {
                let to = pos2(note.pos[0], note.pos[1]) + r.drag_delta() / cam.zoom;
                ops.push(("note.set", json!({ "note": note.id, "pos": [to.x, to.y] }), Some("note.move")));
            }
            close_merge |= r.drag_stopped();
            let mut rewrite = r.double_clicked();
            kit::context_menu(&t, &r).show(|ui| {
                if ui.button(format!("{}  {}", icons::PENCIL_SIMPLE, tr!("Edit the words"))).clicked() {
                    rewrite = true;
                    ui.close();
                }
                for (label, size) in [(tr!("Large"), 1.8), (tr!("Heading"), 1.0), (tr!("Label"), 0.6)] {
                    if kit::menu_tick(ui, &t, (note.size - size).abs() < 0.05, label).clicked() {
                        ops.push(("note.set", json!({ "note": note.id, "size": size }), None));
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button(RichText::new(format!("{}  {}", icons::TRASH, tr!("Delete"))).color(t.error)).clicked() {
                    ops.push(("note.remove", json!({ "note": note.id }), None));
                    ui.close();
                }
            });
            if rewrite {
                st.typing = Some(Typing { id: note.id.clone(), text: note.text.clone(), focus: true });
            }
            if r.hovered() || r.dragged() {
                ui.ctx().set_cursor_icon(if r.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
                st.on_label = true;
            }
        }
        // arranged: every node to its place in one undo step, sliding there, the view following
        if std::mem::take(&mut st.arrange) {
            ops.extend(arrange_ops(scene, curved, Some((st, now))).into_iter().map(|(op, props)| (op, props, Some("arrange"))));
            close_merge = true;
            st.zoom_to = Some(ZoomTo::Fit);
        }
        // a mapping's settings changed on its line's popover (merge keys of their own)
        let mut map_ops: Vec<(&'static str, Value, Option<String>)> = Vec::new();
        let alt = ui.input(|i| i.modifiers.alt);
        let tool = st.tie_tool;
        let hover = if st.drag.is_none() && st.hovered { pointer.map(hit) } else { None };
        if bg.drag_started() {
            bg.request_focus();
            let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(center);
            st.anim = None;
            st.drag = if bg.drag_started_by(PointerButton::Middle) || (space && bg.drag_started_by(PointerButton::Primary)) {
                Some(Drag::Pan { origin, pan: cam.pan })
            } else if bg.drag_started_by(PointerButton::Primary) {
                match hit(origin) {
                    Hit::Port(i, p, true) => Some(Drag::Wire { from: (nodes[i].id.clone(), p), lifted: None }),
                    // pulling on a wired input lifts its wire off; on a free one, draws a wire back
                    Hit::Port(i, p, false) => Some(match scene.wire_into(&nodes[i].id, p) {
                        Some(e) => Drag::Wire { from: e.from.clone(), lifted: Some(e.to.clone()) },
                        None => Drag::Back { into: (nodes[i].id.clone(), p) },
                    }),
                    Hit::Node(i) => {
                        let n = &nodes[i];
                        if !st.selected.contains(&n.id) {
                            if !shift {
                                st.selected.clear();
                            }
                            st.selected.push(n.id.clone());
                        }
                        st.wire = None;
                        Some(Drag::Nodes { anchor: (n.id.clone(), n.pos), origin: cam.graph(center, origin) })
                    }
                    Hit::Tie(k) => {
                        let tie = &scene.ties[k];
                        Some(Drag::Tie { id: tie.id.clone(), grab: cam.graph(center, origin) - pos2(tie.pos[0], tie.pos[1]) })
                    }
                    Hit::Untie(_) => None,
                    // with Alt or the tie tool, a line across cables: let go, a tie gathers them
                    Hit::Empty | Hit::Wire(_) | Hit::Map(..) if alt || tool => Some(Drag::Cut { origin }),
                    // a signal's cable comes out of its jack, to go into another card or nowhere
                    Hit::Map(g) => {
                        let (j, i, out, source) = (maps[g].0, maps[g].1, maps[g].2, maps[g].3.clone());
                        Some(Drag::Signal { from: (nodes[i].id.clone(), out), node: nodes[j].id.clone(), source })
                    }
                    // a wire grabbed anywhere comes off its input, to go into another or nowhere
                    Hit::Wire(e) => {
                        st.wire = Some(scene.edges[e].to.clone());
                        Some(Drag::Wire { from: scene.edges[e].from.clone(), lifted: Some(scene.edges[e].to.clone()) })
                    }
                    Hit::Empty => Some(Drag::Band { origin, base: if shift { st.selected.clone() } else { Vec::new() } }),
                }
            } else {
                None
            };
        }
        // a dragged wire's end looks for an input (one from an output) or an output (one drawn
        // back from an input): the nearest it may go into, or a card's first free one
        let fits = |drag: &Drag, i: usize, j: u8| match drag {
            Drag::Wire { from, lifted } => lifted.as_ref().is_some_and(|l| l.0 == nodes[i].id && l.1 == j) || scene.can_connect((&from.0, from.1), (&nodes[i].id, j)).is_ok(),
            Drag::Back { into } => scene.can_connect((&nodes[i].id, j), (&into.0, into.1)).is_ok(),
            _ => false,
        };
        let seek = match &st.drag {
            Some(Drag::Wire { .. } | Drag::Signal { .. }) => Some(false),
            Some(Drag::Back { .. }) => Some(true),
            _ => None,
        };
        let bubble = SNAP * cam.zoom.sqrt().clamp(0.7, 1.5);
        let snap = match (&st.drag, seek, pointer) {
            (Some(drag), Some(output), Some(p)) => {
                let mut best: Option<(f32, usize, u8)> = None;
                for i in (0..nodes.len()).filter(|&i| rects[i].expand(PULL * bubble).contains(p)) {
                    for j in (0..count(i, output) as u8).filter(|&j| listed(i, j, output)) {
                        let d = port(i, j, output).distance(p);
                        if d <= PULL * bubble && best.is_none_or(|b| d < b.0) && fits(drag, i, j) {
                            best = Some((d, i, j));
                        }
                    }
                }
                if best.is_none()
                    && let Hit::Node(i) = hit(p)
                {
                    let free = (0..count(i, output) as u8).find(|&j| listed(i, j, output) && (output || scene.wire_into(&nodes[i].id, j).is_none()) && fits(drag, i, j));
                    best = free.map(|j| (0.0, i, j));
                }
                best.map(|(_, i, j)| (i, j, output))
            }
            _ => None,
        };
        let cat_of = |i: usize| kinds[i].map_or(t.fg_muted, |k| t.category(k.category));
        // a dragged wire has its source's color; one drawn back, the color of the output it'd take
        let drag_color = match (&st.drag, snap) {
            (Some(Drag::Wire { from, .. } | Drag::Signal { from, .. }), _) => index.get(from.0.as_str()).map_or(t.accent, |&a| cat_of(a)),
            (Some(Drag::Back { .. }), Some((i, ..))) => cat_of(i),
            _ => t.accent,
        };
        // the nodes it can't go into fade while it's dragged (only those on screen are asked); a
        // signal's wire also goes onto any other card, to move one of its values
        if let (Some(drag), Some(output)) = (&st.drag, seek) {
            let signal = |i: usize| kinds[i].is_some_and(|k| k.category == velo_core::Category::Signal);
            let mapping = matches!(drag, Drag::Wire { from, .. } | Drag::Signal { from, .. } if index.get(from.0.as_str()).is_some_and(|&a| signal(a)));
            let takes = |i: usize| (mapping && !signal(i)) || (0..count(i, output) as u8).any(|j| listed(i, j, output) && fits(drag, i, j));
            st.dim = (0..nodes.len()).filter(|&i| rects[i].intersects(rect) && !takes(i)).map(|i| nodes[i].id.clone()).collect();
        }
        let dim = ui.ctx().animate_bool_with_time(id().with("dim"), seek.is_some(), t.motion * 1.5);
        if dim == 0.0 {
            st.dim.clear();
        }
        // where a wire let go now was let go, on the plane
        let drop = pointer.map(|p| cam.graph(center, p));
        // a lone node with nothing wired, dragged onto a wire, goes into it
        let splice = match (&st.drag, pointer) {
            (Some(Drag::Nodes { anchor: (id, _), .. }), Some(p)) if st.selected.len() == 1 => index.get(id.as_str()).and_then(|&i| {
                let free = count(i, false) > 0 && count(i, true) > 0 && !scene.edges.iter().any(|e| &e.from.0 == id || &e.to.0 == id);
                let e = wires.iter().position(|w| free && w.as_ref().is_some_and(|(_, pts)| near_polyline(p, pts, WIRE_REACH * 3.0)))?;
                let edge = &scene.edges[e];
                (scene.can_connect((&edge.from.0, edge.from.1), (id, 0)).is_ok() && scene.can_connect((id, 0), (&edge.to.0, edge.to.1)).is_ok()).then_some(e)
            }),
            _ => None,
        };
        match &st.drag {
            Some(Drag::Pan { origin, pan }) => {
                if let Some(p) = pointer {
                    cam.pan = *pan + (p - *origin);
                }
            }
            Some(Drag::Nodes { anchor: (id, start), origin }) => {
                // the grabbed node follows the pointer exactly; the rest of the selection moves with it
                if let (Some(p), Some(n)) = (pointer, scene.node(id)) {
                    let d = cam.graph(center, p) - *origin;
                    let by = [start[0] + d.x - n.pos[0], start[1] + d.y - n.pos[1]];
                    if by != [0.0, 0.0] {
                        ops.push(("node.move", json!({ "nodes": st.selected, "by": by }), Some("node.move")));
                    }
                }
            }
            Some(Drag::Band { origin, base }) => {
                if let Some(p) = pointer {
                    let band = Rect::from_two_pos(*origin, p);
                    let inside = nodes.iter().zip(&rects).filter(|(n, r)| band.intersects(**r) && !base.contains(&n.id));
                    st.selected = base.iter().cloned().chain(inside.map(|(n, _)| n.id.clone())).collect();
                }
            }
            Some(Drag::Tie { id, grab }) => {
                if let Some(p) = pointer {
                    let mut at = cam.screen(center, cam.graph(center, p) - *grab);
                    // near level with a port its cables join, or level or upright with another
                    // of their ties, it lines up with it: straight runs come easy (Alt: anywhere)
                    if let (false, Some(k)) = (alt, scene.ties.iter().position(|t| t.id == *id)) {
                        let others = || ties.iter().enumerate().filter(|(j, t)| *j != k && t.1.iter().any(|c| ties[k].1.contains(c))).map(|(_, t)| t.0);
                        let ports = ties[k].1.iter().filter_map(|c| ends.get(c)).flat_map(|(a, b)| [a.y, b.y]);
                        let near = |v: f32, to: &mut dyn Iterator<Item = f32>| to.filter(|w| (w - v).abs() <= BEND_SNAP).min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())).unwrap_or(v);
                        at = pos2(near(at.x, &mut others().map(|o| o.x)), near(at.y, &mut ports.chain(others().map(|o| o.y))));
                    }
                    let to = cam.graph(center, at);
                    ops.push(("tie.move", json!({ "tie": id, "pos": [to.x, to.y] }), Some("tie.move")));
                }
            }
            _ => {}
        }
        if bg.drag_stopped() || (st.drag.is_some() && !bg.dragged()) {
            match st.drag.take() {
                Some(Drag::Nodes { anchor: (id, _), .. }) => {
                    st.dropped_at = Some(now);
                    if let Some(e) = splice {
                        let edge = &scene.edges[e];
                        ops.push(("edge.connect", json!({ "from": [edge.from.0, edge.from.1], "to": [id, 0] }), Some("node.move")));
                        ops.push(("edge.connect", json!({ "from": [id, 0], "to": [edge.to.0, edge.to.1] }), Some("node.move")));
                        st.pulses.extend([((id.clone(), 0), now), (edge.to.clone(), now)]);
                    }
                    close_merge = true;
                }
                Some(Drag::Wire { from, lifted }) => {
                    let to = snap.map(|(i, j, _)| (nodes[i].id.clone(), j));
                    // plugged in (or back where it was): its end slides home; let go of nowhere: it
                    // springs back into its output (no motion: neither)
                    let land = |to: &(String, u8)| drop.filter(|_| t.motion > 0.0).map(|drop| Landing { to: to.clone(), output: false, drop, color: drag_color, at: now });
                    let loose = drop.filter(|_| t.motion > 0.0).map(|drop| Loose { port: (from.0.clone(), from.1, true), drop, color: drag_color, at: now });
                    match (to, lifted) {
                        (Some(to), Some(old)) if to == old => {
                            st.wire = None;
                            st.landings.extend(land(&to));
                        }
                        (Some(to), lifted) => {
                            st.pulses.push((to.clone(), now));
                            st.landings.extend(land(&to));
                            st.wire = None;
                            ops.push(("edge.connect", json!({ "from": [from.0, from.1], "to": [to.0, to.1] }), Some("wire")));
                            if let Some(old) = lifted {
                                ops.push(("edge.disconnect", json!({ "to": [old.0, old.1] }), Some("wire")));
                            }
                            close_merge = true;
                        }
                        (None, Some(old)) => {
                            st.wire = None;
                            st.loose = loose;
                            ops.push(("edge.disconnect", json!({ "to": [old.0, old.1] }), None));
                        }
                        // a new wire dropped on empty canvas: pick a node for it to go into; a
                        // signal dropped on a card: pick the parameter it moves
                        (None, None) => {
                            let signal = index.get(from.0.as_str()).and_then(|&i| kinds[i]).is_some_and(|k| k.category == velo_core::Category::Signal);
                            match pointer.map(|p| (p, hit(p))) {
                                Some((p, Hit::Node(i) | Hit::Port(i, ..))) if signal && kinds[i].is_some_and(|k| k.category != velo_core::Category::Signal) => {
                                    st.pick = Some((format!("{}/{}", from.0, from.1), nodes[i].id.clone(), p));
                                }
                                Some((p, Hit::Empty | Hit::Wire(_) | Hit::Map(..))) => menu = Some((p, Some(from))),
                                _ => st.loose = loose,
                            }
                        }
                    }
                }
                Some(Drag::Back { into }) => match snap {
                    Some((i, j, _)) => {
                        st.pulses.push((into.clone(), now));
                        st.landings.extend(drop.filter(|_| t.motion > 0.0).map(|drop| Landing { to: into.clone(), output: true, drop, color: drag_color, at: now }));
                        ops.push(("edge.connect", json!({ "from": [nodes[i].id, j], "to": [into.0, into.1] }), Some("wire")));
                        close_merge = true;
                    }
                    None => st.loose = drop.filter(|_| t.motion > 0.0).map(|drop| Loose { port: (into.0, into.1, false), drop, color: drag_color, at: now }),
                },
                Some(Drag::Tie { .. }) => close_merge = true,
                // a signal's cable let go: back where it was, onto another card (its values to
                // pick from, the old card losing it once one is picked), or onto nothing (gone,
                // springing back into its output)
                Some(Drag::Signal { from, node, source }) => match pointer.map(hit) {
                    Some(Hit::Node(i) | Hit::Port(i, ..)) if !signal(i) => {
                        if nodes[i].id != node {
                            st.pick = pointer.map(|p| (source.clone(), nodes[i].id.clone(), p));
                            st.repick = Some((node, source));
                        }
                    }
                    _ => {
                        for m in scene.node(&node).into_iter().flat_map(|n| &n.mappings).filter(|m| m.source == source) {
                            ops.push(("mapping.remove", json!({ "node": node, "param": m.param, "source": source }), Some("unmap")));
                        }
                        close_merge = true;
                        st.map = None;
                        st.loose = drop.filter(|_| t.motion > 0.0).map(|drop| Loose { port: (from.0, from.1, true), drop, color: drag_color, at: now });
                    }
                },
                // the cables the line crossed, tied where they crossed it; they cinch in
                Some(Drag::Cut { origin }) => {
                    let crossed = pointer.filter(|p| p.distance(origin) > 6.0).map(|p| cut(origin, p)).unwrap_or_default();
                    if !crossed.is_empty() {
                        let mid = crossed.iter().fold(Vec2::ZERO, |sum, (_, at)| sum + at.to_vec2()) / crossed.len() as f32;
                        let at = cam.graph(center, mid.to_pos2());
                        let cables: Vec<&String> = crossed.iter().map(|(key, _)| key).collect();
                        ops.push(("tie.add", json!({ "pos": [at.x, at.y], "cables": cables }), None));
                        st.cinch.push(([at.x, at.y], now));
                    }
                }
                _ => {}
            }
        }
        if bg.clicked() {
            st.note = None;
            bg.request_focus();
            let on_chevron = bg.interact_pointer_pos().and_then(|p| (0..nodes.len()).rev().find(|&i| chevron(i).is_some_and(|b| b.contains(p))));
            let on_power = bg.interact_pointer_pos().and_then(|p| match hit(p) {
                Hit::Node(i) if power(i).is_some_and(|b| b.contains(p)) => Some(i),
                _ => None,
            });
            if let Some(i) = on_power {
                ops.push(("node.toggle", json!({ "nodes": [nodes[i].id] }), None));
            } else if let Some(i) = on_chevron {
                let id = nodes[i].id.clone();
                st.props = (st.props.as_ref() != Some(&id)).then(|| id.clone());
                (st.selected, st.wire) = (vec![id], None);
            } else if let Some(p) = bg.interact_pointer_pos() {
                let target = hit(p);
                if !matches!(target, Hit::Map(..)) {
                    st.map = None;
                }
                match target {
                    // Alt+click takes a wire or a mapping away
                    Hit::Wire(e) if alt => ops.push(("edge.disconnect", json!({ "to": [scene.edges[e].to.0, scene.edges[e].to.1] }), None)),
                    Hit::Map(g) if alt => {
                        let (j, source) = (maps[g].0, &maps[g].3);
                        for map in nodes[j].mappings.iter().filter(|m| &m.source == source) {
                            ops.push(("mapping.remove", json!({ "node": nodes[j].id, "param": map.param, "source": map.source }), Some("unmap")));
                        }
                        close_merge = true;
                    }
                    Hit::Map(g) => {
                        st.map = Some((nodes[maps[g].0].id.clone(), maps[g].3.clone()));
                        (st.selected, st.wire) = (Vec::new(), None);
                    }
                    Hit::Node(i) | Hit::Port(i, ..) => {
                        let id = &nodes[i].id;
                        st.wire = None;
                        match st.selected.iter().position(|s| s == id) {
                            Some(at) if shift => {
                                st.selected.remove(at);
                            }
                            _ if shift => st.selected.push(id.clone()),
                            _ => {
                                st.selected = vec![id.clone()];
                            }
                        }
                    }
                    Hit::Wire(e) => {
                        st.wire = Some(scene.edges[e].to.clone());
                        st.selected.clear();
                    }
                    // Alt+click or its × takes a tie off; a click chooses it (Delete takes it off)
                    Hit::Tie(k) if alt => ops.push(("tie.remove", json!({ "tie": scene.ties[k].id }), None)),
                    Hit::Untie(k) => {
                        ops.push(("tie.remove", json!({ "tie": scene.ties[k].id }), None));
                        st.tie = None;
                    }
                    Hit::Tie(k) => {
                        st.tie = Some(scene.ties[k].id.clone());
                        (st.selected, st.wire, st.map) = (Vec::new(), None, None);
                    }
                    Hit::Empty => {
                        st.tie = None;
                        if !shift {
                            st.selected.clear();
                            st.wire = None;
                        }
                    }
                }
            }
        }
        // a quick third click is a triple to egui: here it still means what a double does (as in FigCraft)
        if (bg.double_clicked() || bg.triple_clicked())
            && let Some(p) = bg.interact_pointer_pos()
        {
            match hit(p) {
                Hit::Node(i) if !power(i).is_some_and(|b| b.contains(p)) => rename = Some((nodes[i].id.clone(), nodes[i].name.clone())),
                Hit::Empty => menu = Some((p, None)),
                // a tie double-clicked comes off: its cables go their own ways
                Hit::Tie(k) => ops.push(("tie.remove", json!({ "tie": scene.ties[k].id }), None)),
                // a cable double-clicked gets a bend there: a point to drag it round things by
                Hit::Wire(e) => {
                    let g = cam.graph(center, p);
                    ops.push(("tie.add", json!({ "pos": [g.x, g.y], "cables": [velo_core::Tie::wire(&scene.edges[e].to)] }), None));
                }
                Hit::Map(m) => {
                    let g = cam.graph(center, p);
                    ops.push(("tie.add", json!({ "pos": [g.x, g.y], "cables": [velo_core::Tie::line(&nodes[maps[m].0].id, &maps[m].3)] }), None));
                }
                _ => {}
            }
        }
        if keys && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            st.note = None;
            st.selected.clear();
            (st.wire, st.map) = (None, None);
        }
        if bg.has_focus() {
            // Tab is the node menu here and Esc deselects: neither moves the focus away
            ui.memory_mut(|m| m.set_focus_lock_filter(id(), EventFilter { tab: true, escape: true, ..Default::default() }));
        }
        if std::mem::take(&mut st.open_menu) {
            // at the pointer; from the keyboard elsewhere, beside the node it would append to
            let beside = match st.selected.as_slice() {
                [one] => index.get(one.as_str()).map(|&i| rects[i].right_top() + vec2(t.pad * 2.0, 0.0)),
                _ => None,
            };
            let at = pointer.filter(|_| st.hovered).or(beside).unwrap_or(view.center());
            menu = Some((at, None));
        }
        // at the pointer, else in the middle of the view
        let paste = std::mem::take(&mut st.paste).then(|| cam.graph(center, pointer.filter(|_| st.hovered).unwrap_or(view.center())));
        if let Some((at, from)) = menu {
            st.menu = Some(Menu::new(cam.graph(center, at), from, None, None));
        }

        // ---- paint ----
        let painter = ui.painter_at(rect);
        // Reserve the bottom layer now. Feed the dots the same paths and phases we paint below.
        let mut grid = backdrop.is_none().then(|| (painter.add(Shape::Noop), dots::Grid::new(rect, center + cam.pan, cam.zoom)));
        let detail = cam.zoom >= TEXT_ZOOM;
        let reactive = detail && !self.settings.static_grid;
        let motion = t.motion > 0.0 && detail && !t.disable_effects;
        // cable effects (flow, pulses, signal glow) have their own switch: off, the canvas paints less
        let cables = !self.settings.static_cables;
        let wire_motion = motion && cables;
        if !motion {
            st.loose = None;
        }
        if !wire_motion {
            st.pulses.clear();
            st.landings.clear();
        }
        if let Some((_, dots)) = grid.as_mut().filter(|_| reactive) {
            for (i, card) in rects.iter().enumerate().filter(|(_, r)| rect.expand(70.0).intersects(**r)).take(80) {
                let ink = kinds[i].map_or(t.accent, |k| t.category(k.category));
                dots.wave(card.union(strips[i]), 64.0, if nodes[i].off { 0.065 } else { 0.19 }, ink);
            }
            for (i, pts) in wires.iter().flatten().take(80) {
                dots.wire(pts, if nodes[*i].off { 0.15 } else { 0.46 }, kinds[*i].map_or(t.accent, |k| t.category(k.category)));
            }
            for (_, _, _, _, pts) in maps.iter().take(40) {
                dots.wire(pts, 0.44, t.cat_signal);
            }
        }
        let mut waves = grid.as_mut().filter(|_| reactive && t.motion > 0.0).map(|(_, dots)| dots);
        if let Some(dots) = &mut waves {
            if let Some(p) = pointer.filter(|_| st.hovered && !matches!(st.drag, Some(Drag::Pan { .. }))) {
                dots.wave(Rect::from_pos(p), 108.0, if seek.is_some() { 0.78 } else { 0.39 }, t.accent);
            }
            let dragging = matches!(st.drag, Some(Drag::Nodes { .. }));
            let release = st.dropped_at.map_or(1.0, |at| ((now - at) as f32 / (t.motion * 2.5)).clamp(0.0, 1.0));
            if release < 1.0 {
                kit::animate(ui.ctx());
            }
            if dragging || release < 1.0 || !st.glides.is_empty() {
                for node in st.selected.iter().chain(st.glides.keys()).take(24) {
                    if let Some(&i) = index.get(node.as_str()) {
                        let phase = if dragging || st.glides.contains_key(node) { 0.0 } else { release };
                        dots.wave(rects[i], 88.0 + 90.0 * phase, 1.0 - phase, kinds[i].map_or(t.accent, |k| t.category(k.category)));
                    }
                }
            }
        }
        // the groups' frames under everything, each in a hue of its own, its name on its strip
        for (g, frame, title) in &frames {
            let group = &scene.groups[*g];
            let (tint, _) = widgets::wash(&t, widgets::hue_of(&group.id));
            let lit = if lit_groups.contains(g) { 1.0 } else { 0.0 };
            let round = CornerRadius::same((10.0 * cam.zoom.max(0.5)) as u8);
            painter.rect_filled(*frame, round, tint.gamma_multiply(0.07 + 0.04 * lit));
            painter.rect_stroke(*frame, round, Stroke::new(1.0, tint.gamma_multiply(0.5 + 0.3 * lit)), StrokeKind::Inside);
            // (its title goes on over the nodes, below; under the field while it's being typed)
            if st.typing.as_ref().is_some_and(|w| w.id == group.id) {
                painter.rect_filled(*title, CornerRadius { nw: round.nw, ne: round.ne, sw: 0, se: 0 }, Theme::mix(t.bg_base, tint, 0.3));
            }
        }
        // the notes: words straight on the canvas
        for (k, at, galley) in &noted {
            let note = &scene.notes[*k];
            if st.typing.as_ref().is_none_or(|w| w.id != note.id) {
                painter.galley(*at, galley.clone(), t.fg_text);
                if note.bold {
                    // shortcut: the one weight bundled, drawn again a hair to the right; a bold face once Velo bundles one
                    painter.galley(*at + vec2((NOTE_SIZE * note.size * cam.zoom / 22.0).clamp(0.5, 6.0), 0.0), galley.clone(), t.fg_text);
                }
            }
            if st.note.as_deref() == Some(note.id.as_str()) {
                painter.rect_stroke(Rect::from_min_size(*at, galley.size()).expand(6.0), CornerRadius::same(4), Stroke::new(1.5, t.accent), StrokeKind::Outside);
            }
        }
        // what's being typed: a group's name on its strip, a note's words where they are.
        // Enter (a note: Cmd Enter) or a click elsewhere keeps them, Esc doesn't
        if let Some(mut typing) = st.typing.take() {
            let group = frames.iter().find(|(g, ..)| scene.groups[*g].id == typing.id);
            let note = noted.iter().find(|(k, ..)| scene.notes[*k].id == typing.id);
            let field = match (group, note) {
                (Some((_, _, title)), _) => Some((title.shrink2(vec2(6.0, 2.0)), font((13.0 * cam.zoom).max(10.0)), false)),
                (None, Some((k, at, galley))) => {
                    let font = note_font(&scene.notes[*k], (NOTE_SIZE * scene.notes[*k].size * cam.zoom).clamp(5.0, 240.0));
                    Some((Rect::from_min_size(*at, vec2(galley.size().x.max(220.0) + 40.0, galley.size().y.max(font.size * 1.3))), font, true))
                }
                (None, None) => None,
            };
            if let Some((place, font, lines)) = field {
                let edit = if lines { egui::TextEdit::multiline(&mut typing.text).desired_rows(1) } else { egui::TextEdit::singleline(&mut typing.text) };
                let r = ui.put(place, edit.font(font).frame(egui::Frame::NONE).margin(egui::Margin::ZERO).text_color(t.fg_text).id(id().with("typing")));
                if std::mem::take(&mut typing.focus) {
                    r.request_focus();
                }
                let (enter, command, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.modifiers.command, i.key_pressed(Key::Escape)));
                let keep = r.lost_focus() || (enter && (!lines || command));
                if escape {
                    // (a note left without words was never wanted)
                    if lines && scene.notes.iter().any(|n| n.id == typing.id && n.text.is_empty()) {
                        ops.push(("note.remove", json!({ "note": typing.id }), None));
                    }
                } else if keep {
                    let words = typing.text.trim().to_string();
                    match (lines, words.is_empty()) {
                        (true, true) => ops.push(("note.remove", json!({ "note": typing.id }), None)),
                        (true, false) => ops.push(("note.set", json!({ "note": typing.id, "text": words }), None)),
                        (false, false) => ops.push(("group.rename", json!({ "group": typing.id, "name": words }), None)),
                        (false, true) => {}
                    }
                } else {
                    st.typing = Some(typing);
                }
            }
        }
        let selected: HashSet<&str> = st.selected.iter().map(String::as_str).collect();
        let paths = (cam.zoom < TEXT_ZOOM && !selected.is_empty()).then(|| {
            let roots: Vec<_> = selected.iter().filter_map(|id| index.get(id).copied()).collect();
            let links: Vec<_> = scene
                .edges
                .iter()
                .filter_map(|e| Some((*index.get(e.from.0.as_str())?, *index.get(e.to.0.as_str())?)))
                .chain(nodes.iter().enumerate().flat_map(|(j, n)| n.mappings.iter().filter_map(|m| velo_core::signal_output(&m.source)).filter_map(|(id, _)| index.get(id).copied()).map(move |i| (i, j))))
                .collect();
            trace_paths(nodes.len(), &roots, &links)
        });
        let on_path = |a: usize, b: usize| paths.as_ref().is_some_and(|(up, down)| up[b] || down[a]);
        let lifted = match &st.drag {
            Some(Drag::Wire { lifted: Some(l), .. }) => Some(l),
            _ => None,
        };
        let width = (1.5 * cam.zoom).clamp(1.0, 2.5);
        // what a signal node's output reads now: its meters, its wires' glow
        let feed = first_inputs(scene, &index);
        let read = |id: &str, port: u8| index.get(id).filter(|&&i| !nodes[i].off).and_then(|_| self.live.as_ref()?.signal(id, port)).unwrap_or(0.0);
        let beats = self.live.as_ref().map_or(now * 2., crate::live::Live::beats);
        let flow = wire_motion && wires.iter().flatten().count() <= 80;
        // Bound both the number of animated strokes and their tessellation far outside the viewport.
        let mut animated = false;
        let hits = &mut st.hits;
        if hits.len() > nodes.len() * 16 {
            hits.clear();
        }
        let mut signal_path = |i: usize, port: u8, pts: &[Pos2], stroke: Stroke, v: f32, dots: Option<&mut dots::Grid>| {
            if cam.zoom < TEXT_ZOOM || Rect::from_points(pts).size().max_elem() > 3200.0 {
                painter.add(Shape::line(pts.to_vec(), stroke));
                return;
            }
            painter.extend(Shape::dashed_line(pts, stroke, 2.0 * cam.zoom, 5.0 * cam.zoom));
            if wire_motion && !nodes[i].off {
                let key = id().with((&nodes[i].id, port));
                if let Some(phase) = hits.entry(key).or_default().sample(beats, v) {
                    if let Some(dots) = dots {
                        dots.pulse(along(pts, phase), 0.75, t.cat_signal);
                    }
                    paint_hit(&painter, pts, phase, Stroke::new(3.5 * cam.zoom.sqrt(), Theme::mix(t.cat_signal, t.fg_text, 0.72)));
                    kit::animate(ui.ctx());
                }
            }
        };
        // what a source a card is plugged into reads now: this graph's signal node's, or a shared one's
        let heard_from = |source: &str| match velo_core::shared_output(source) {
            Some(_) => self.live.as_ref().map_or(0.0, |l| l.level(source)),
            None => velo_core::signal_output(source).map_or(0.0, |(id, p)| read(id, p)),
        };
        for (e, w) in wires.iter().enumerate() {
            let (Some((a, pts)), edge) = (w, &scene.edges[e]) else { continue };
            if lifted == Some(&edge.to) {
                continue;
            }
            // plugged in by hand: its end slides home from where it was let go, as the bubble
            // goes in, and it settles from bright to its rest color
            let landing = st.landings.iter().find(|l| l.to == edge.to).map(|l| (l, (now - l.at) as f32 / t.motion));
            let slid;
            let pts = match landing {
                Some((l, k)) if k < 1.2 => {
                    let home = if l.output { pts[0] } else { pts[pts.len() - 1] };
                    let end = cam.screen(center, l.drop).lerp(home, kit::ease(k / 1.2));
                    slid = if l.output { bezier(end, pts[pts.len() - 1], cam.zoom) } else { bezier(pts[0], end, cam.zoom) };
                    &slid
                }
                _ => pts,
            };
            let cat = kinds[*a].map_or(t.fg_muted, |k| t.category(k.category));
            let (color, w) = if st.wire.as_ref() == Some(&edge.to) {
                (t.accent, width + 1.0)
            } else if hover == Some(Hit::Wire(e)) {
                (Theme::mix(cat, t.fg_text, 0.4), width + 0.5)
            } else if index.get(edge.to.0.as_str()).is_some_and(|&b| on_path(*a, b)) {
                (t.accent, width + 0.75)
            } else if selected.contains(edge.from.0.as_str()) || selected.contains(edge.to.0.as_str()) {
                (Theme::mix(t.line, cat, 0.85), width)
            } else {
                (Theme::mix(t.line, cat, 0.5), width)
            };
            let (color, w) = landing.map_or((color, w), |(l, k)| {
                let k = kit::ease(k / 3.6);
                (Theme::mix(l.color, color, k), w + 1.0 - k)
            });
            let fade = if nodes[*a].off { 0.45 } else { 1.0 };
            let chosen = st.wire.as_ref() == Some(&edge.to);
            // grabbed attention: a glow under the hovered, the chosen and the one a node would go into
            if chosen || hover == Some(Hit::Wire(e)) || splice == Some(e) {
                let glow = if splice == Some(e) { t.accent } else { color };
                painter.add(Shape::line(pts.clone(), Stroke::new(w * 5.0, glow.gamma_multiply(0.14))));
            }
            // a wire just made: one light along it
            if let Some(&(_, at)) = st.pulses.iter().find(|(to, _)| to == &edge.to) {
                let k = ((now - at) / 0.45) as f32;
                if k < 1.0 {
                    let p = along(pts, kit::ease(k));
                    if let Some(dots) = &mut waves {
                        dots.pulse(p, 1.0 - k * 0.5, cat);
                    }
                    painter.circle_filled(p, 7.0 * cam.zoom.sqrt(), t.accent.gamma_multiply(0.25 * (1.0 - k)));
                    painter.circle_filled(p, 3.0 * cam.zoom.sqrt(), t.accent);
                    ui.ctx().request_repaint();
                }
            }
            // numbers between signal nodes: dashed, like the wires into parameters, brighter and
            // wider with what they carry
            if kinds[*a].is_some_and(|k| k.category == velo_core::Category::Signal) {
                let v = if t.disable_effects || !cables { 0. } else { read(&edge.from.0, edge.from.1).clamp(0.0, 1.0) };
                if v > 0.05 {
                    painter.add(Shape::line(pts.clone(), Stroke::new(w * (2.0 + 4.0 * v), t.cat_signal.gamma_multiply(0.12 * v))));
                }
                let dash = Theme::mix(Theme::mix(t.line, t.cat_signal, 0.8), t.fg_text, 0.5 * v).gamma_multiply(fade);
                signal_path(*a, edge.from.1, pts, Stroke::new(w * (1.0 + v), dash), v, waves.as_deref_mut());
                for at in bends(&velo_core::Tie::wire(&edge.to), pts) {
                    painter.circle_filled(at, w * (1.0 + v) * 1.3, dash);
                }
            } else {
                let moving = (flow || (wire_motion && (chosen || hover == Some(Hit::Wire(e)))))
                    && (!nodes[*a].off || picture_input(scene, &feed, *a).is_some())
                    && !self.live.as_ref().is_some_and(|l| l.asleep(&nodes[*a].id))
                    && Rect::from_points(pts).size().max_elem() <= 3200.0;
                if moving {
                    let phase = beats.rem_euclid(1.) as f32;
                    let light = Theme::mix(cat, t.fg_text, 0.58);
                    if let Some(dots) = &mut waves {
                        dots.pulse(along(pts, phase), (std::f32::consts::PI * phase).sin(), cat);
                    }
                    painter.add(Shape::line(pts.clone(), Stroke::new(w * 3.5, color.gamma_multiply(0.13))));
                    painter.add(Shape::line(pts.clone(), Stroke::new(w, Theme::mix(color, cat, 0.24))));
                    paint_hit(&painter, pts, phase, Stroke::new(w + 0.5, light));
                    animated = true;
                } else {
                    painter.add(Shape::line(pts.clone(), Stroke::new(w, color.gamma_multiply(fade))));
                }
                for at in bends(&velo_core::Tie::wire(&edge.to), pts) {
                    painter.circle_filled(at, w * 1.3, color.gamma_multiply(fade));
                }
            }
        }
        if animated {
            kit::animate(ui.ctx());
        }
        for (_, at) in st.pulses.iter_mut().filter(|(_, at)| at.is_nan()) {
            *at = now;
        }
        st.pulses.retain(|(_, at)| now - at < 0.45);
        let hues = hues(scene, &feed);
        // a wired input takes its wire's color: the color of what feeds it
        let color_of = |id: &str| index.get(id).and_then(|&i| kinds[i]).map_or(t.fg_muted, |k| t.category(k.category));
        let wired_in: HashMap<(&str, u8), egui::Color32> = scene.edges.iter().filter(|e| lifted != Some(&e.to)).map(|e| ((e.to.0.as_str(), e.to.1), color_of(&e.from.0))).collect();
        let wired_out: HashSet<(&str, u8)> = scene.edges.iter().map(|e| (e.from.0.as_str(), e.from.1)).chain(maps.iter().map(|(_, i, p, _, _)| (nodes[*i].id.as_str(), *p))).collect();
        let hot_port = match (hover, snap) {
            (_, Some(s)) => Some(s),
            (Some(Hit::Port(i, j, out)), _) => Some((i, j, out)),
            // a signal's cable pointed at: the output it leaves from, as its jack
            (Some(Hit::Map(g)), _) => maps.get(g).map(|m| (m.1, m.2, true)),
            _ => None,
        };
        // signal wires: from a signal node's output to each node a mapping of it moves, dashed

        // the drum model decides the hits, and the beat while the tempo follows the music
        let model = self.live.as_ref().is_some_and(|l| l.audio.settings.mode == velo_audio::Mode::Model);
        let following = self.settings.auto_bpm;
        let meters: Vec<(Vec<f32>, usize)> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                if n.off || n.kind == velo_core::LFO || !kinds[i].is_some_and(|k| k.category == velo_core::Category::Signal) {
                    return (Vec::new(), 0);
                }
                // a Probe's input is a picture: only what it gives is metered
                let ins = if n.kind == velo_core::PROBE { 0 } else { count(i, false) };
                let inputs = (0..ins as u8).map(|p| scene.wire_into(&n.id, p).map_or(0.0, |e| read(&e.from.0, e.from.1)));
                let values: Vec<f32> = inputs.chain((0..count(i, true) as u8).map(|p| read(&n.id, p))).collect();
                (values, ins)
            })
            .collect();
        st.trails.retain(|(id, _), _| index.get(id.as_str()).is_some_and(|&i| !nodes[i].off));
        // the rows' curves: a sample every 1/30 s
        if now - st.trail_at >= 1.0 / 30.0 {
            st.trail_at = now;
            for (i, n) in nodes.iter().enumerate() {
                // (a node with one output and no rows keeps that one's curve)
                let single = [0u8];
                let kept: &[u8] = match &rows[i] {
                    Some(list) => list,
                    None if !meters[i].0.is_empty() => &single,
                    None => &[],
                };
                let ins = if rows[i].is_none() { meters[i].1 } else { 0 };
                for (key, at) in kept.iter().map(|&p| (p, meters[i].1 + usize::from(p))).chain((0..ins).map(|p| (INPUT_TRAIL + p as u8, p))) {
                    let trail = st.trails.entry((n.id.clone(), key)).or_default();
                    trail.push_back(meters[i].0.get(at).copied().unwrap_or(0.0));
                    if trail.len() > TRAIL {
                        trail.pop_front();
                    }
                }
            }
        }
        // the Output going out, as the engine picks it: the last one something's wired into
        let outputs: Vec<usize> = (0..nodes.len()).filter(|&i| kinds[i].is_some_and(|k| k.category == velo_core::Category::Output)).collect();
        let going_out = outputs.iter().rev().copied().find(|&i| scene.edges.iter().any(|e| e.to.0 == nodes[i].id)).or(outputs.first().copied());
        let (mut chosen_map, mut map_label) = (None, None);
        // a value set from a link's popover: its node, its key, the value
        let mut values: Vec<(String, String, f32)> = Vec::new();
        for (_, at) in st.plug_ins.iter_mut().filter(|(_, at)| at.is_nan()) {
            *at = now;
        }
        st.plug_ins.retain(|(_, at)| now - at < 0.6);
        if !st.plug_ins.is_empty() {
            ui.ctx().request_repaint();
        }
        let mut audio_pick = (None, false);
        let audio_state = self.live.as_ref().filter(|_| nodes.iter().any(|n| n.kind == velo_core::AUDIO)).and_then(|l| l.audio.state());
        let level = nodes.iter().find(|n| n.kind == velo_core::AUDIO && !n.off).and_then(|n| Some(read(&n.id, node_kind(&n.kind)?.outputs.iter().position(|o| *o == "level")? as u8))).unwrap_or(0.0);
        st.peak = level.max(st.peak - dt * 0.35).max(0.0);
        for (g, (j, i, out, source, curve)) in maps.iter().enumerate() {
            let n = &nodes[*j];
            // taken out of its jack: drawn from the pointer instead
            if matches!(&st.drag, Some(Drag::Signal { node, source: s, .. }) if *node == n.id && s == source) {
                continue;
            }
            let moved: Vec<&velo_core::Mapping> = n.mappings.iter().filter(|m| &m.source == source).collect();
            let v = if t.disable_effects || !cables { 0. } else { read(&nodes[*i].id, *out).clamp(0.0, 1.0) };
            let hot = hover == Some(Hit::Map(g));
            let chosen = st.map.as_ref().is_some_and(|(node, s)| node == &n.id && s == source);
            if v > 0.05 || hot || chosen {
                let glow = if hot || chosen { 0.2 } else { 0.1 * v };
                painter.add(Shape::line(curve.clone(), Stroke::new((3.0 + 6.0 * v) * cam.zoom.sqrt(), t.cat_signal.gamma_multiply(glow))));
            }
            let fade = if nodes[*i].off { 0.45 } else { 1.0 };
            let lit = if hot || chosen { 0.7 } else { 0.4 * v };
            let color = if on_path(*i, *j) { t.accent } else { Theme::mix(t.cat_signal.gamma_multiply(0.8), t.fg_text, lit) }.gamma_multiply(fade);
            let stroke = Stroke::new((1.5 + 1.0 * v + f32::from(u8::from(hot || chosen))) * cam.zoom.sqrt(), color);
            signal_path(*i, *out, curve, stroke, v, waves.as_deref_mut());
            for at in bends(&velo_core::Tie::line(&n.id, source), curve) {
                painter.circle_filled(at, stroke.width * 1.3, color);
            }
            // it lands in the card's jack (drawn with the card); how many of its values, by the middle
            if moved.len() > 1 && cam.zoom >= PORT_ZOOM {
                let mid = along(curve, 0.5);
                painter.circle(mid, 8.0, t.bg_card, Stroke::new(1.0, color));
                painter.text(mid, Align2::CENTER_CENTER, moved.len().to_string(), Theme::mono(t.text_xs), t.fg_text);
            }
            if chosen {
                chosen_map = Some((*j, source.clone(), along(curve, 0.5)));
            } else if hot {
                // what it is: the source, what it moves and how far (over the cards, at the pointer)
                let what: Vec<String> = moved.iter().map(|m| format!("{} {:+.0}%", crate::param_name(n, &m.param), m.amount * 100.0)).collect();
                let text = format!("{} → {}", crate::mapping_source(&self.session.project, scene, source), what.join(" · "));
                map_label = Some((pointer.unwrap_or_else(|| along(curve, 0.5)), text));
            }
        }
        // the ties: a bundle's capsule always stands across its cables; a bend (a tie of one cable)
        // is drawn on it, a small dot where it holds it, its capsule showing only while it's
        // pointed at, slid or chosen
        for (k, (at, held, gap)) in ties.iter().enumerate().filter(|(_, (_, held, _))| !held.is_empty()) {
            let tie = &scene.ties[k];
            let chosen = st.tie.as_ref() == Some(&tie.id);
            let held_now = chosen || matches!(hover, Some(Hit::Tie(j) | Hit::Untie(j)) if j == k) || matches!(&st.drag, Some(Drag::Tie { id, .. }) if *id == tie.id);
            let hot = ui.ctx().animate_bool_with_time(id().with(("tie", tie.id.as_str())), held_now, t.motion);
            let r = tie_rect(*at, held.len(), *gap, cam.zoom);
            let round = CornerRadius::same((r.width() / 2.0) as u8);
            let bundle = held.len() > 1;
            if hot > 0.0 {
                painter.rect_filled(r.expand(4.0), CornerRadius::same((r.width() / 2.0 + 4.0) as u8), (if chosen { t.accent } else { t.fg_text }).gamma_multiply(0.1 * hot));
            }
            if bundle {
                painter.rect_filled(r, round, t.bg_card);
            }
            if bundle || hot > 0.0 {
                let ring = if chosen { t.accent } else { Theme::mix(Theme::mix(t.line, t.fg_text, 0.45), t.fg_text, hot) };
                painter.rect_stroke(r, round, Stroke::new(1.5, ring.gamma_multiply(if bundle { 1.0 } else { hot })), StrokeKind::Inside);
            }
            // near it or chosen: the × that takes it off
            let near = pointer.is_some_and(|p| r.expand(22.0).contains(p)) || chosen;
            let show = ui.ctx().animate_bool_with_time(id().with(("untie", tie.id.as_str())), near && st.drag.is_none(), t.motion);
            if show > 0.0 {
                let b = untie_badge(r);
                let over = hover == Some(Hit::Untie(k));
                painter.circle_filled(b.center(), 7.0 * show, Theme::mix(t.bg_card, t.error, if over { 0.6 } else { 0.0 }));
                painter.circle_stroke(b.center(), 7.0 * show, Stroke::new(1.0, Theme::mix(t.line, t.fg_text, 0.4).gamma_multiply(show)));
                kit::icon_at(&painter, b.center(), icons::X, 9.0 * show, t.fg_text.gamma_multiply(show));
            }
        }
        for (i, n) in nodes.iter().enumerate() {
            let r = rects[i];
            if !Rect::from_min_max(r.min, pos2(r.right(), strips[i].bottom())).expand(12.0).intersects(rect) {
                continue;
            }
            let output = kinds[i].is_some_and(|k| k.category == velo_core::Category::Output);
            let signal = kinds[i].is_some_and(|k| k.category == velo_core::Category::Signal);
            let soon = kinds[i].is_some_and(|k| !output && !signal && !velo_core::is_shader(k.id) && velo_engine::builtin(k.id).is_none());
            let props = chevron(i).map(|_| st.props.as_deref() == Some(n.id.as_str()));
            // (an Audio In's whole card glows with what it hears)
            let heard = if n.kind == velo_core::AUDIO { level } else { 0.0 };
            let glow = if n.off || t.disable_effects { 0.0 } else { n.mappings.iter().map(|m| heard_from(&m.source)).fold(heard, f32::max) };
            // what it draws: the output's the preview, any other node's its own small picture
            let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let input = picture_input(scene, &feed, i);
            let bypass = n.off && !signal && input.is_some() && kinds[i].is_some_and(|k| k.category != velo_core::Category::Generator);
            let no_signal = !n.off && input.is_none() && (output || kinds[i].is_some_and(|k| k.category == velo_core::Category::Effect && !k.inputs.is_empty() && k.id != velo_core::FEEDBACK));
            let shows = if n.off {
                input.filter(|_| bypass).and_then(|j| thumbs[j])
            } else if output {
                // of several Outputs, only the one going out shows the picture
                picture.filter(|_| Some(i) == going_out).map(|p| (p, full))
            } else {
                thumbs.get(i).copied().flatten()
            };
            let cost = self.live.as_ref().and_then(|l| l.cost(&n.id)).filter(|_| !n.off);
            let asleep = !n.off && !no_signal && self.live.as_ref().is_some_and(|l| l.asleep(&n.id));
            let shell = Rect::from_min_max(r.min, pos2(r.right(), strips[i].bottom()));
            let look = Look {
                name: &n.name,
                kind: kinds[i],
                selected: selected.contains(n.id.as_str()),
                off: n.off,
                live: live_card(i),
                budget,
                on_air: output && !no_signal && Some(i) == going_out && on_air && shows.is_some(),
                hue: hues[i],
                picture: shows,
                soon,
                props,
                rows: rows[i].is_some(),
                icon: &n.icon,
                maps: n.mappings.len(),
                glow,
                cost,
                rate: self.live.as_ref().and_then(|l| l.node_rate(&n.id, signal)).filter(|_| !n.off),
                asleep,
                shell,
            };
            let corner = paint_node(ui, &painter, &t, r, cam.zoom, look);
            let edge = kit::lit_edge(ui, &t, shell);
            if !n.off && n.kind == velo_core::LFO {
                paint_lfo(&painter, &t, r, cam.zoom, &velo_engine::signal::Lfo::from_params(|p| n.params.get(p).map(|v| v[0])), beats);
            } else if let (Some(list), Some(k)) = (&rows[i], kinds[i]) {
                let listed: Vec<Row> = list
                    .iter()
                    .map(|&p| {
                        let id = k.outputs[usize::from(p)];
                        let now = meters[i].0.get(meters[i].1 + usize::from(p)).copied().unwrap_or(0.0);
                        let model = model && (matches!(id, "kick" | "snare" | "hat") || (n.kind == velo_core::CLOCK && following));
                        Row { name: crate::source_label(id), hit: matches!(id, "kick" | "snare" | "hat" | "beat"), model, now, trail: if n.off { None } else { st.trails.get(&(n.id.clone(), p)) } }
                    })
                    .collect();
                let deck = deck_h(&n.kind);
                // whether sound comes in, as the audio chip knows it
                let heard = audio_state.as_ref().filter(|_| deck > 0.).map(|s| s.hearing == crate::live::Hearing::Live);
                let words = audio_state.as_ref().map(|s| crate::shell::silence_words(&s.hearing)).unwrap_or_default();
                let silence = (heard == Some(false) && !n.off).then(|| {
                    if motion && cam.zoom >= TEXT_ZOOM {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
                        now as f32
                    } else {
                        0.
                    }
                });
                let badges = paint_rows(&painter, &t, r, cam.zoom, deck, &listed, silence.map(|time| (time, words)));
                // no music, or no permission yet: the pictures move all the same
                if silence.is_some() && cam.zoom >= TEXT_ZOOM && !listed.is_empty() {
                    let z = cam.zoom;
                    let galley = painter.layout_no_wrap(format!("{}  {}", icons::PLAY, tr!("Play the demo beat")), font(11. * z), t.fg_text);
                    let b = Rect::from_center_size(silence_center(r, z, deck, listed.len()) + vec2(0., 22.) * z, galley.size() + vec2(18., 10.) * z);
                    let resp = ui.interact(b, ui.scope_id().with(("demo beat", &n.id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    painter.rect(b, 5. * z, if resp.hovered() { t.bg_control } else { t.bg_card }, Stroke::new(1., if resp.hovered() { t.accent } else { t.line }), StrokeKind::Inside);
                    painter.galley(b.center() - galley.size() / 2., galley, t.fg_text);
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr!("Play the demo beat")));
                    if resp.clicked() {
                        audio_pick = (Some(crate::live::Input::Beat), false);
                    }
                }
                if ui.ctx().pointer_hover_pos().is_some_and(|p| badges.iter().any(|b| b.contains(p))) {
                    bg.clone().on_hover_text(widgets::model_tip());
                }
                if deck > 0.0 {
                    let at = |id: &str| k.outputs.iter().position(|o| *o == id).map_or(0.0, |p| read(&n.id, p as u8));
                    let room = Rect::from_min_max(pos2(r.left() + 1.0, r.top() + HEADER_H * cam.zoom + 0.5), pos2(r.right() - 1.0, r.top() + (HEADER_H + deck) * cam.zoom));
                    let level = if n.off { 0.0 } else { at("level") };
                    let clock = self.live.as_ref().filter(|_| !n.off).map(|l| l.clock());
                    paint_deck(&painter, &t, room, cam.zoom, level, if n.off { 0. } else { st.peak }, clock);
                    if cam.zoom >= TEXT_ZOOM
                        && let Some(l) = &self.live
                    {
                        let b = source_button(r, cam.zoom);
                        let z = cam.zoom;
                        let resp = ui.interact(b, ui.scope_id().with(("audio input", &n.id)), Sense::click());
                        let state = audio_state.as_ref();
                        let name = state.and_then(|s| s.name.split(" · ").next()).filter(|s| !s.is_empty()).unwrap_or(tr!("Default input"));
                        let active = resp.hovered() || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
                        painter.rect(b, 5. * z, if active { t.bg_control } else { t.bg_field }, Stroke::new(1., if active { t.accent } else { t.line }), StrokeKind::Inside);
                        painter.circle_filled(b.left_center() + vec2(10. * z, 0.), 2.8 * z, if heard == Some(true) { t.cat_signal } else { t.warn });
                        kit::fit_text(&painter, b.left_center() + vec2(18. * z, 0.), Align2::LEFT_CENTER, name, font(11. * z), t.fg_text, b.width() - 40. * z);
                        kit::icon_at(&painter, b.right_center() - vec2(11. * z, 0.), icons::CARET_DOWN, 12. * z, t.fg_muted);
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr!("Audio source")));
                        let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(format!("{name}\n{}", tr!("The same input as the audio chip's, in the top bar")));
                        kit::menu(&t, &resp).show(|ui| {
                            audio_pick = crate::shell::audio_menu(ui, &t, state.unwrap_or(&crate::live::AudioState::default()), l.audio.input.as_ref());
                        });
                    }
                }
            } else if let (false, Some(k)) = (meters[i].0.is_empty(), kinds[i]) {
                let (samples, ins) = (&meters[i].0, meters[i].1);
                let set = Settings { node: n, params: velo_engine::signal::params(&n.kind).unwrap_or_default(), wired: (0..ins as u8).map(|p| scene.wire_into(&n.id, p).is_some()).collect() };
                let kick = (n.kind == velo_core::BEAT_KICK).then(|| [set.v("threshold"), set.v("trigger_level")]);
                let inputs = (0..ins)
                    .map(|p| {
                        if kick.is_some() {
                            let fallback = if p == 0 { "bass" } else { "beat" };
                            let (name, value) = if set.wired(p) { (if p == 0 { tr!("Strength") } else { tr!("Trigger") }, samples[p]) } else { (crate::source_label(fallback), self.live.as_ref().map_or(0., |l| l.level(fallback))) };
                            (name, Some((value, None)))
                        } else {
                            (k.inputs.get(p).copied().unwrap_or_default(), set.wired(p).then(|| (samples[p], st.trails.get(&(n.id.clone(), INPUT_TRAIL + p as u8)))))
                        }
                    })
                    .collect();
                let out = samples.get(ins).copied().unwrap_or(0.0);
                let scope = Scope { kick, caption: set.caption(), inputs, out, trail: st.trails.get(&(n.id.clone(), 0)), threshold: set.threshold(), steps: set.steps(beats, out) };
                paint_signal(&painter, &t, r, cam.zoom, &scope);
                if let Some(limits) = kick
                    && cam.zoom >= TEXT_ZOOM
                    && !space
                {
                    for (j, (key, label)) in [("threshold", tr!("Minimum strength")), ("trigger_level", tr!("Trigger threshold"))].into_iter().enumerate() {
                        let track = kick_track(r, cam.zoom, j);
                        let target = track.expand2(vec2(0., 5.) * cam.zoom);
                        let resp = ui.interact(target, ui.scope_id().with((&n.id, key)), Sense::click_and_drag());
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, label));
                        if (resp.dragged() || resp.clicked())
                            && let Some(p) = resp.interact_pointer_pos()
                        {
                            let next = ((p.x - track.left()) / track.width()).clamp(if j == 0 { 0. } else { 0.01 }, 1.);
                            values.push((n.id.clone(), key.to_string(), next));
                        }
                        close_merge |= resp.drag_stopped() || resp.clicked();
                        if resp.hovered() || resp.dragged() {
                            // what's set in place of what comes in, then the handle over it
                            let line = Rect::from_center_size(track.center() - vec2(0., 10. * cam.zoom), vec2(track.width() + 2., 14. * cam.zoom));
                            painter.rect_filled(line, 0, t.bg_field);
                            let set = painter.text(line.right_center(), Align2::RIGHT_CENTER, format!("{:.0}%", limits[j] * 100.), mono(11. * cam.zoom), t.fg_text);
                            kit::fit_text(&painter, line.left_center(), Align2::LEFT_CENTER, label, font(11. * cam.zoom), t.fg_text, set.left() - line.left() - 8. * cam.zoom);
                            let center = track.left_center() + vec2(track.width() * limits[j], 0.);
                            painter.circle_filled(center, 5. * cam.zoom, t.fg_text);
                            painter.circle_filled(center, 2. * cam.zoom, t.bg_field);
                            resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
                        }
                    }
                }
            }
            // the signals plugged in, a jack each in the card's foot, larger while its cable is
            // pointed at or chosen, a ring leaving one just plugged in
            let plugged = jacks(n);
            if !plugged.is_empty() || slots[i] > 0.0 {
                let lines: Vec<Jack> = plugged
                    .iter()
                    .map(|s| {
                        let moves: Vec<String> = n.mappings.iter().filter(|m| &m.source == s).map(|m| crate::param_name(n, &m.param).to_string()).collect();
                        let v = if n.off { 0.0 } else { heard_from(s) };
                        let pointed = maps.iter().position(|m| m.0 == i && &m.3 == s).is_some_and(|g| hover == Some(Hit::Map(g)));
                        let chosen = st.map.as_ref().is_some_and(|(node, source)| node == &n.id && source == s);
                        let hot = ui.ctx().animate_bool_with_time(id().with(("jack", n.id.as_str(), *s)), pointed || chosen, t.motion);
                        let ring = st.plug_ins.iter().find(|((node, source), _)| node == &n.id && source == s).map_or(1.0, |(_, at)| (((now - at) / 0.5) as f32).clamp(0.0, 1.0));
                        Jack { label: format!("{} → {}", crate::mapping_source(&self.session.project, scene, s), moves.join(", ")), v, hot, ring }
                    })
                    .collect();
                paint_jacks(&painter, &t, strips[i], cam.zoom, &lines, slots[i], |at| {
                    Socket { at, selected: selected.contains(n.id.as_str()), output: false, scale: cam.zoom * 0.85 }.paint(&painter, &t, backdrop, edge);
                });
            }
            if n.off || no_signal {
                let viewer = viewer_rect(r, cam.zoom);
                if n.off {
                    painter.rect_filled(shell, corner, t.bg_base.gamma_multiply(0.55));
                }
                if cam.zoom >= TEXT_ZOOM {
                    let text = if bypass {
                        "BYPASS"
                    } else if n.off {
                        "OFF"
                    } else {
                        tr!("NO SIGNAL")
                    };
                    let at = viewer.center();
                    let galley = painter.layout_no_wrap(text.into(), mono(11.0 * cam.zoom), t.fg_text);
                    painter.rect_filled(Rect::from_center_size(at, galley.size() + vec2(15.0, 7.0) * cam.zoom), corner.nw, t.bg_field.gamma_multiply(0.94));
                    painter.galley(at - galley.size() / 2.0, galley, t.fg_text);
                }
            }
            let cat = kinds[i].map_or(t.fg_muted, |k| t.category(k.category));
            if let Some(b) = power(i) {
                paint_power(&painter, &t, b, cam.zoom, cat, n.off);
            }
            // the ports go over the veil of a node that's off: their edge fades with its border
            let edge = if n.off { Theme::mix(edge, t.bg_base, 0.55) } else { edge };
            for output in [false, true] {
                for j in (0..count(i, output) as u8).filter(|&j| listed(i, j, output)) {
                    if cam.zoom < PORT_ZOOM && hot_port != Some((i, j, output)) {
                        continue;
                    }
                    let fed = if output { wired_out.contains(&(n.id.as_str(), j)).then_some(cat) } else { wired_in.get(&(n.id.as_str(), j)).copied() };
                    // Dense fan-ins share the same pitch as the input hit targets.
                    let pitch = if output && rows[i].is_some() { ROW_H } else { (r.height() / cam.zoom - HEADER_H - FOOTER_H) / (count(i, output) + 1) as f32 };
                    let scale = cam.zoom * (pitch / 24.0).min(1.0);
                    let socket = Socket { at: port(i, j, output), output, selected: selected.contains(n.id.as_str()), scale };
                    socket.paint(&painter, &t, backdrop, edge);
                    // while a wire is dragged, every port it may go into shows it
                    if let Some(drag) = &st.drag
                        && seek == Some(output)
                        && fits(drag, i, j)
                    {
                        painter.circle_stroke(port(i, j, output), 7.0 * cam.zoom.sqrt(), Stroke::new(1.5, drag_color.gamma_multiply(0.5)));
                    }
                    let hot = ui.ctx().animate_bool_with_time(id().with(("port", n.id.as_str(), j, output)), hot_port == Some((i, j, output)), t.motion);
                    if snap == Some((i, j, output)) {
                        painter.circle_stroke(socket.at, 10.0 * cam.zoom.sqrt(), Stroke::new(2.0, drag_color));
                    }
                    paint_port(&painter, &t, &socket, fed, hot);
                }
            }
            if cam.zoom < 0.3 && r.width() >= 22.0 {
                let at = viewer_rect(r, cam.zoom).center();
                painter.circle_filled(at, 8.0, t.bg_base.gamma_multiply(0.85));
                let icon = node_presentation(&n.kind).map_or(icons::FUNCTION, |p| p.0);
                kit::icon_at(&painter, at, icon, 12.0, t.fg_text);
            }
            if dim > 0.0 && st.dim.contains(&n.id) {
                let pad = 6.0 * cam.zoom.max(0.5);
                painter.rect_filled(shell.expand(pad), corner + pad.round() as u8, t.bg_base.gamma_multiply(0.6 * dim));
            }
        }
        if cam.zoom < TEXT_ZOOM
            && let Some(Hit::Node(i) | Hit::Port(i, ..)) = hover
        {
            let n = &nodes[i];
            let mut label = n.name.clone();
            if !n.off
                && let Some(rate) = self.live.as_ref().and_then(|l| l.node_rate(&n.id, signal(i)))
            {
                label.push_str("  ");
                label.push_str(&rate.label());
            }
            let galley = painter.layout_no_wrap(label, t.body(), t.fg_text);
            let pos = pos2((rects[i].center().x - galley.size().x * 0.5).clamp(view.left() + 6.0, (view.right() - galley.size().x - 6.0).max(view.left() + 6.0)), (rects[i].top() - galley.size().y - 8.0).max(view.top() + 4.0));
            painter.rect_filled(Rect::from_min_size(pos, galley.size()).expand(4.0), t.radius_sm, t.bg_panel);
            painter.galley(pos, galley, t.fg_text);
        }
        // ---- a dragged wire's snap: a bubble grows round the port it'd go into, its end melts into
        // it through a neck that stretches and snaps as it's pulled away; let go, it goes in ----
        if t.disable_effects {
            st.bubbles.clear();
        }
        let target = snap.filter(|_| !t.disable_effects).map(|(i, j, output)| (nodes[i].id.clone(), j, output));
        for b in &mut st.bubbles {
            let to = if Some(&b.port) == target.as_ref() { 1.0 } else { 0.0 };
            if b.to != to {
                (b.from, b.to, b.at) = (b.size(now, t.motion), to, now);
            }
            if seek.is_some() {
                b.color = drag_color;
            }
        }
        if let Some(port) = target.filter(|p| !st.bubbles.iter().any(|b| &b.port == p)) {
            st.bubbles.push(Bubble { port, color: drag_color, from: 0.0, to: 1.0, at: now });
        }
        st.bubbles.retain(|b| b.to > 0.0 || b.size(now, t.motion) > 0.0);
        let zs = cam.zoom.sqrt().clamp(0.7, 1.5);
        let tip = pointer.filter(|_| seek.is_some()).map(|p| (p, TIP * zs));
        for b in &st.bubbles {
            if let Some(&i) = index.get(b.port.0.as_str()) {
                goo(&painter, (port(i, b.port.1, b.port.2), bubble * b.size(now, t.motion).max(0.0)), tip, b.color);
            }
            if b.moving(now, t.motion) {
                ui.ctx().request_repaint();
            }
        }
        // just plugged in: a ring spreads from the port and two lights run round the card, one
        // each way, meeting on the far side
        for l in &st.landings {
            let k = ((now - l.at) as f32 / t.motion - 0.6) / 3.0;
            let Some(e) = scene.edges.iter().find(|e| e.to == l.to).filter(|_| (0.0..1.0).contains(&k)) else { continue };
            let (id, j) = if l.output { (&e.from.0, e.from.1) } else { (&e.to.0, e.to.1) };
            let Some(&i) = index.get(id.as_str()) else { continue };
            let (at, fade) = (port(i, j, l.output), 1.0 - k);
            if let Some(dots) = &mut waves {
                dots.wave(Rect::from_pos(at), 45.0 + 130.0 * k, fade, l.color);
            }
            let ring = bubble * (0.5 + 0.7 * kit::ease(k * 1.2));
            painter.circle_stroke(at, ring, Stroke::new(7.0 * zs, l.color.gamma_multiply(0.08 * fade)));
            painter.circle_stroke(at, ring, Stroke::new((1.0 + 2.0 * fade) * zs, l.color.gamma_multiply(0.6 * fade)));
            let round = outline(rects[i], (f32::from(t.radius_md) * cam.zoom).clamp(2.0, 255.0), at);
            let head = 0.5 * kit::ease(k);
            for way in [1.0, -1.0] {
                let trail: Vec<Pos2> = (0..12).map(|s| along(&round, 0.5 - way * (0.5 - head + s as f32 * 0.01))).collect();
                for (s, seg) in trail.windows(2).enumerate() {
                    painter.line_segment([seg[0], seg[1]], Stroke::new(2.5 * zs, l.color.gamma_multiply(fade * (1.0 - s as f32 / 11.0))));
                }
                painter.circle_filled(trail[0], 6.0 * zs, l.color.gamma_multiply(0.25 * fade));
            }
        }
        st.landings.retain(|l| ((now - l.at) as f32) < t.motion * 3.6);
        if !st.landings.is_empty() {
            ui.ctx().request_repaint();
        }
        // a wire let go of nowhere springs back into its port, fading
        if let Some(Loose { port: (id, j, output), drop, color, at }) = &st.loose {
            let k = (now - at) as f32 / (t.motion * 1.5);
            if let Some(&i) = index.get(id.as_str()).filter(|_| k < 1.0) {
                let home = port(i, *j, *output);
                let end = cam.screen(center, *drop).lerp(home, kit::ease(k));
                let line = if *output { bezier(home, end, cam.zoom) } else { bezier(end, home, cam.zoom) };
                painter.add(Shape::line(line, Stroke::new(width + 1.0, color.gamma_multiply(1.0 - k))));
                painter.circle_filled(end, 3.5 * zs * (1.0 - k), color.gamma_multiply(1.0 - k));
                ui.ctx().request_repaint();
            } else {
                st.loose = None;
            }
        }
        // a signal's wire over a card: drawn to the slot coming out of its foot, its end melting
        // into the open socket as it gets there
        let slot_socket = opening.filter(|_| signal_drag && snap.is_none()).map(|i| (jack_socket(strips[i], cam.zoom, jacks(&nodes[i]).len()), slots[i]));
        if let Some((socket, k)) = slot_socket {
            goo(&painter, (socket, bubble * k), pointer.map(|p| (p, TIP * zs)), drag_color);
        }
        // the wire being dragged: its end at the pointer, the bubble showing where it'd go
        if st.drag.is_none() {
            st.sag = None;
        }
        if let (Some(drag), Some(p)) = (&st.drag, pointer) {
            let p = slot_socket.map_or(p, |(socket, k)| p.lerp(socket, 0.6 * k));
            let ends = match drag {
                Drag::Wire { from, .. } | Drag::Signal { from, .. } => index.get(from.0.as_str()).map(|&a| (port(a, from.1, true), p)),
                Drag::Back { into } => index.get(into.0.as_str()).map(|&b| (p, port(b, into.1, false))),
                _ => None,
            };
            // held with Shift: rigid, as it'll lie once plugged in; else soft, hanging between its
            // ends and swinging as it's moved
            let line = ends.map(|(a, b)| {
                if ui.input(|i| i.modifiers.shift) {
                    st.sag = None;
                    return if curved { bezier(a, b, cam.zoom) } else { traced(a, b, &[], cam.zoom) };
                }
                let mid = a.lerp(b, 0.5);
                let rest = mid + vec2(0.0, (0.25 * a.distance(b)).min(160.0));
                let (mut m, mut v) = st.sag.unwrap_or((rest, Vec2::ZERO));
                let dt = ui.input(|i| i.stable_dt).min(1.0 / 30.0);
                v += ((rest - m) * 90.0 - v * 9.0) * dt;
                m += v * dt;
                st.sag = Some((m, v));
                if v.length() > 1.0 || m.distance(rest) > 0.5 {
                    ui.ctx().request_repaint();
                }
                // a quadratic through its ends with its middle at the hanging point
                let q = (m.to_vec2() * 2.0 - mid.to_vec2()).to_pos2();
                (0..=24)
                    .map(|i| {
                        let (t, u) = (i as f32 / 24.0, 1.0 - i as f32 / 24.0);
                        (a.to_vec2() * (u * u) + q.to_vec2() * (2.0 * u * t) + b.to_vec2() * (t * t)).to_pos2()
                    })
                    .collect::<Vec<_>>()
            });
            if let Some(line) = line {
                if let Some(dots) = &mut waves {
                    for &at in line.iter().step_by(3) {
                        dots.pulse(at, 0.5, drag_color);
                    }
                    dots.pulse(p, 1.0, drag_color);
                }
                painter.add(Shape::line(line, Stroke::new(width + 1.0, drag_color)));
                painter.circle_filled(p, 3.5 * zs, drag_color);
            }
        }
        if let Some((layer, dots)) = grid {
            let texture = st.dot.get_or_insert_with(|| dots::texture(ui.ctx()));
            painter.set(layer, dots.mesh(&t, texture.id()));
        }
        // a line drawn across cables with Alt: dashed, the cables it crosses counted at its end
        if let (Some(Drag::Cut { origin }), Some(p)) = (&st.drag, pointer) {
            let crossed = cut(*origin, p).len();
            painter.extend(Shape::dashed_line(&[*origin, p], Stroke::new(1.5, t.fg_text.gamma_multiply(0.75)), 5.0, 4.0));
            for (_, at) in cut(*origin, p) {
                painter.circle_filled(at, 3.0, t.fg_text);
            }
            let text = if crossed == 1 { tr!("1 cable").to_string() } else { tr!("{} cables", crossed) };
            painter.text(p + vec2(12.0, -10.0), Align2::LEFT_BOTTOM, text, FontId::monospace(t.text_xs), t.fg_text);
        }
        if let (Some(Drag::Band { origin, .. }), Some(p)) = (&st.drag, pointer) {
            let band = Rect::from_two_pos(*origin, p);
            painter.rect_filled(band, CornerRadius::same(2), t.select.gamma_multiply(0.06));
            painter.rect_stroke(band, CornerRadius::same(2), Stroke::new(1.0, t.select.gamma_multiply(0.5)), StrokeKind::Inside);
        }
        if let Some((i, j, output)) = hot_port
            && let Some(k) = kinds[i]
        {
            let names = if output { k.outputs } else { k.inputs };
            port_label(&painter, &t, port(i, j, output), names[usize::from(j)], output);
        }
        if nodes.is_empty() {
            empty_state(&painter, &t, view, scene.id == velo_core::SHARED);
        }
        if let Some((at, text)) = map_label {
            let galley = painter.layout_no_wrap(text, t.small(), t.fg_text);
            let pill = Rect::from_min_size(at + vec2(12.0, -28.0), galley.size() + vec2(2.0 * t.pad, t.gap * 2.0));
            painter.rect(pill, CornerRadius::same(t.radius_sm), t.bg_card, Stroke::new(1.0, t.cat_signal.gamma_multiply(0.6)), StrokeKind::Inside);
            painter.galley(pill.center() - galley.size() / 2.0, galley, t.fg_text);
        }
        // a chosen link, a wire or a signal's line, opens the same popover by its middle: what it
        // joins, everything about it to change, what to do with it
        let port_name = |i: usize, p: u8, output: bool| kinds[i].and_then(|k| if output { k.outputs } else { k.inputs }.get(usize::from(p)).copied()).unwrap_or("");
        if st.drag.is_none()
            && let Some(e) = st.wire.as_ref().and_then(|to| scene.edges.iter().position(|e| &e.to == to))
            && let Some((_, pts)) = &wires[e]
            && let (Some(&a), Some(&b)) = (index.get(scene.edges[e].from.0.as_str()), index.get(scene.edges[e].to.0.as_str()))
        {
            let edge = scene.edges[e].clone();
            let title = format!("{} · {}  →  {} · {}", nodes[a].name, port_name(a, edge.from.1, true), nodes[b].name, port_name(b, edge.to.1, false));
            // where it may come from: any output that can feed this input; where it may go: the card's inputs
            let mut froms: Vec<((String, u8), String)> = Vec::new();
            for (i, n) in nodes.iter().enumerate() {
                for p in 0..count(i, true) as u8 {
                    let from = (n.id.clone(), p);
                    if from == edge.from || scene.can_connect((&n.id, p), (&edge.to.0, edge.to.1)).is_ok() {
                        froms.push((from, format!("{} · {}", n.name, port_name(i, p, true))));
                    }
                }
            }
            // an input in use says by what: picking it takes that wire's place
            let intos: Vec<String> = (0..count(b, false) as u8)
                .map(|j| match scene.wire_into(&edge.to.0, j).filter(|_| j != edge.to.1).and_then(|w| index.get(w.from.0.as_str())) {
                    Some(&i) => format!("{} · {}", port_name(b, j, false), nodes[i].name),
                    None => port_name(b, j, false).to_string(),
                })
                .collect();
            let at = along(pts, 0.5) + vec2(12.0, 12.0);
            let mut close = false;
            egui::Area::new(id().with(("wire popover", &edge.to))).order(egui::Order::Foreground).default_pos(at).movable(true).constrain(true).show(ui.ctx(), |ui| {
                kit::popover_frame(ui.ctx(), &t).inner_margin(0).show(ui, |ui| {
                    ui.set_width(LINK_W);
                    close = link_header(ui, &t, &title);
                    egui::Frame::new().inner_margin(t.pad).show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(t.gap, t.gap);
                        ui.label(RichText::new(tr!("From")).font(t.body()).color(t.fg_muted));
                        let now = froms.iter().position(|f| f.0 == edge.from);
                        let r = kit::select(ui, &t, None, now.map_or("", |i| froms[i].1.as_str()));
                        if let Some(i) = kit::choice_menu(ui, &t, &r, now, || froms.iter().map(|f| f.1.as_str())).filter(|&i| Some(i) != now) {
                            map_ops.push(("edge.connect", json!({ "from": [froms[i].0.0, froms[i].0.1], "to": [edge.to.0, edge.to.1] }), None));
                        }
                        ui.add_space(t.gap);
                        ui.label(RichText::new(tr!("Into")).font(t.body()).color(t.fg_muted));
                        let r = kit::select(ui, &t, None, &intos[usize::from(edge.to.1).min(intos.len().saturating_sub(1))]);
                        if let Some(j) = kit::choice_menu(ui, &t, &r, Some(usize::from(edge.to.1)), || &intos).filter(|&j| j != usize::from(edge.to.1)) {
                            let key = Some("wire".to_string());
                            map_ops.push(("edge.connect", json!({ "from": [edge.from.0, edge.from.1], "to": [edge.to.0, j] }), key.clone()));
                            map_ops.push(("edge.disconnect", json!({ "to": [edge.to.0, edge.to.1] }), key));
                            close_merge = true;
                        }
                    });
                    kit::menu_line(ui, &t);
                    egui::Frame::new().inner_margin(t.pad).show(ui, |ui| {
                        let shown = kit::actions(ui, &t, &[(kit::Variant::Outline, Some(icons::PLUS), tr!("Insert a node")), (kit::Variant::Outline, Some(icons::TRASH), tr!("Remove"))]);
                        if shown[0].clicked() {
                            let mid = along(pts, 0.5);
                            st.menu = Some(Menu::new(cam.graph(center, mid), Some(edge.from.clone()), Some(edge.to.clone()), None));
                        }
                        if shown[1].clicked() {
                            ops.push(("edge.disconnect", json!({ "to": [edge.to.0, edge.to.1] }), None));
                        }
                    });
                });
            });
            if close {
                st.wire = None;
            }
        }
        if let Some((j, source, at)) = chosen_map {
            let n = &nodes[j];
            let moved: Vec<&velo_core::Mapping> = n.mappings.iter().filter(|m| m.source == source).collect();
            let title = format!("{}  →  {}", crate::mapping_source(&self.session.project, scene, &source), n.name);
            // the values it doesn't move yet, to move too, or instead of one it moves
            let all = mappable(n);
            let more: Vec<&(String, String)> = all.iter().filter(|(key, _)| !moved.iter().any(|m| &m.param == key)).collect();
            // what the source reads now, for the sliders' modulation
            let label = crate::mapping_source(&self.session.project, scene, &source);
            let level = self.live.as_ref().map_or(0.0, |l| l.level(&source));
            let mut close = false;
            egui::Area::new(id().with(("mapping", &n.id, &source))).order(egui::Order::Foreground).default_pos(at + vec2(12.0, 12.0)).movable(true).constrain(true).show(ui.ctx(), |ui| {
                kit::popover_frame(ui.ctx(), &t).inner_margin(0).show(ui, |ui| {
                    ui.set_width(LINK_W);
                    close = link_header(ui, &t, &title);
                    egui::ScrollArea::vertical().max_height(420.0).auto_shrink([false, true]).show(ui, |ui| {
                        for (k, m) in moved.iter().enumerate() {
                            if k > 0 {
                                kit::menu_line(ui, &t);
                            }
                            egui::Frame::new().inner_margin(t.pad).show(ui, |ui| {
                                ui.spacing_mut().item_spacing = vec2(t.gap * 2.0, t.gap * 2.0);
                                let mut edit = widgets::MapEdit::default();
                                ui.horizontal(|ui| {
                                    // what it moves: another value picked here is moved instead, the
                                    // same way
                                    ui.allocate_ui(vec2(ui.available_width() - t.control_h - t.gap, t.control_h + 4.0), |ui| {
                                        let r = kit::select(ui, &t, None, &crate::param_name(n, &m.param));
                                        kit::menu(&t, &r).show(|ui| {
                                            let options: Vec<&(String, String)> = all.iter().filter(|(key, _)| key == &m.param || more.iter().any(|o| &o.0 == key)).collect();
                                            let now = options.iter().position(|(key, _)| key == &m.param);
                                            if let Some(i) = kit::choose_labels(ui, &t, options.iter().map(|(_, label)| label), now).filter(|&i| Some(i) != now) {
                                                let (to, key) = (&options[i].0, Some("retarget".to_string()));
                                                map_ops.push(("mapping.add", json!({ "node": n.id, "param": to, "source": m.source }), key.clone()));
                                                let how = json!({ "node": n.id, "param": to, "source": m.source, "amount": m.amount, "attack_ms": m.attack_ms, "release_ms": m.release_ms, "invert": m.invert });
                                                map_ops.push(("mapping.set", how, key.clone()));
                                                map_ops.push(("mapping.remove", json!({ "node": n.id, "param": m.param, "source": m.source }), key));
                                                close_merge = true;
                                            }
                                        });
                                    });
                                    kit::right(ui, |ui| edit.remove = widgets::remove_button(ui, &t, tr!("Remove mapping")).clicked());
                                });
                                // the value itself, set here as on its card; its chip opens the
                                // mapping's popover, as it does in the inspector
                                if let Some((info, value)) = param_info(n, &m.param) {
                                    let mods = [widgets::ModView { source: &label, amount: m.amount, level }];
                                    let out = widgets::slider(ui, &t, info, value, &widgets::Marks { mods: &mods, ..Default::default() });
                                    if let Some(v) = out.value {
                                        values.push((n.id.clone(), m.param.clone(), v));
                                    }
                                    close_merge |= out.response.drag_stopped() || out.response.lost_focus();
                                    // Alt-drag on it sets the amount, as on its card
                                    edit.amount = out.amount;
                                    if let Some(chip) = out.badges.first()
                                        && let Some(set) = widgets::mapping_popup(&t, chip, &format!("{label} → {}", crate::param_name(n, &m.param)), m)
                                    {
                                        crate::map_ops(&set, &n.id, m, &mut map_ops);
                                        close_merge |= set.done;
                                    }
                                }
                                let fields = widgets::mapping_fields(ui, &t, m);
                                edit = widgets::MapEdit { remove: edit.remove, amount: fields.amount.or(edit.amount), ..fields };
                                crate::map_ops(&edit, &n.id, m, &mut map_ops);
                                close_merge |= edit.done;
                            });
                        }
                    });
                    kit::menu_line(ui, &t);
                    egui::Frame::new().inner_margin(t.pad).show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(t.gap, t.gap);
                        // the same link moves another value: picked from what's left
                        ui.add_enabled_ui(!more.is_empty(), |ui| {
                            let r = kit::select(ui, &t, Some(icons::PLUS), tr!("Move another value too"));
                            if let Some(i) = kit::choice_menu(ui, &t, &r, None, || more.iter().map(|(_, label)| label)) {
                                map_ops.push(("mapping.add", json!({ "node": n.id, "param": more[i].0, "source": source }), None));
                            }
                        });
                        if kit::actions(ui, &t, &[(kit::Variant::Outline, Some(icons::TRASH), tr!("Remove all"))])[0].clicked() {
                            for m in &moved {
                                map_ops.push(("mapping.remove", json!({ "node": n.id, "param": m.param, "source": m.source }), Some("unmap".to_string())));
                            }
                            close_merge = true;
                            close = true;
                        }
                    });
                });
            });
            if close {
                st.map = None;
            }
        }

        // ---- feedback ----
        let space_pan = space && st.hovered;
        let cursor = match (&st.drag, hover) {
            (Some(Drag::Pan { .. } | Drag::Nodes { .. } | Drag::Tie { .. } | Drag::Signal { .. }), _) => Some(CursorIcon::Grabbing),
            (Some(Drag::Cut { .. }), _) => Some(CursorIcon::Crosshair),
            (None, _) if space_pan => Some(CursorIcon::Grab),
            (None, Some(Hit::Tie(_))) => Some(CursorIcon::Grab),
            (None, Some(Hit::Untie(_))) => Some(CursorIcon::PointingHand),
            (None, Some(Hit::Empty | Hit::Wire(_) | Hit::Map(..))) if tool => Some(CursorIcon::Crosshair),
            (None, Some(Hit::Node(i))) if pointer.is_some_and(|p| power(i).is_some_and(|b| b.contains(p))) => Some(CursorIcon::PointingHand),
            (None, Some(Hit::Port(..))) => Some(CursorIcon::Crosshair),
            (None, Some(Hit::Map(..))) => Some(CursorIcon::PointingHand),
            (None, Some(Hit::Wire(_))) => Some(CursorIcon::Grab),
            _ => None,
        };
        if let Some(c) = cursor {
            ui.ctx().set_cursor_icon(c);
        }
        let hint = match hover {
            Some(Hit::Empty | Hit::Wire(_) | Hit::Map(..)) if tool => Some(tr!("Drag a line across cables to tie them")),
            Some(Hit::Port(_, _, true)) => Some(tr!("Drag to an input to wire it · drop on empty canvas to pick a node")),
            Some(Hit::Port(i, j, false)) if wired_in.contains_key(&(nodes[i].id.as_str(), j)) => Some(tr!("Drag to move this wire · drop it anywhere else to unplug it")),
            Some(Hit::Port(_, _, false)) => Some(tr!("Drag to an output to wire it")),
            Some(Hit::Node(i)) if pointer.is_some_and(|p| power(i).is_some_and(|b| b.contains(p))) => Some(if nodes[i].off { tr!("Turn on") } else { tr!("Turn off") }),
            Some(Hit::Node(_)) => Some(tr!("Drag to move · Shift+click adds to the selection · double-click to rename")),
            Some(Hit::Wire(_)) => Some(tr!("Drag the wire into another input or off · click for all about it · Alt+click removes it")),
            Some(Hit::Map(..)) => Some(tr!("A signal moving values of this node: click to set them or move another · Alt+click removes it")),
            Some(Hit::Tie(_)) => Some(tr!("A cable tie: drag it along its cables · click it, then Delete, or its × takes it off")),
            Some(Hit::Untie(_)) => Some(tr!("Take the tie off")),
            Some(Hit::Empty) if cfg!(target_os = "macos") => Some(tr!("Tab adds a node · drag to select · Alt+drag across cables ties them · scroll to pan · Cmd+scroll zooms · H frames all")),
            Some(Hit::Empty) => Some(tr!("Tab adds a node · drag to select · Alt+drag across cables ties them · scroll to pan · Ctrl+scroll zooms · H frames all")),
            _ => None,
        };
        if settled {
            st.cameras.insert(scene.id.clone(), cam);
        }
        let scene_id = scene.id.clone();
        // Figma's zoom readout in the corner, with its menu
        let map = &self.settings.keymap;
        let keys_of = |id: &str| map.keys(id).first().map(keymap::text).unwrap_or_default();
        // the right button: a node's own menu, or the add menu on the empty canvas
        if bg.secondary_clicked()
            && let Some(p) = bg.interact_pointer_pos()
        {
            st.context = match hit(p) {
                Hit::Node(i) | Hit::Port(i, ..) => {
                    let id = nodes[i].id.clone();
                    if !st.selected.contains(&id) {
                        st.selected = vec![id.clone()];
                    }
                    Some((Some(id), p))
                }
                _ => Some((None, p)),
            };
            st.context_cable = match hit(p) {
                Hit::Wire(e) => Some(velo_core::Tie::wire(&scene.edges[e].to)),
                Hit::Map(m) => Some(velo_core::Tie::line(&nodes[maps[m].0].id, &maps[m].3)),
                _ => None,
            };
        }
        let (target, mut act) = (st.context.clone(), None);
        kit::context_menu(&t, &bg).show(|ui| match &target {
            Some((Some(id), _)) => {
                let node = index.get(id.as_str()).map(|&i| &nodes[i]);
                if ui.add(egui::Button::new(format!("{}  {}", icons::SQUARES_FOUR, tr!("Group"))).shortcut_text(keys_of("canvas.group"))).clicked() {
                    act = Some(Act::Group);
                }
                // signal nodes of a scene: into the shared signals, a linked node left here
                let shareable = scene.id != velo_core::SHARED && st.selected.iter().all(|id| index.get(id.as_str()).is_some_and(|&i| velo_core::shareable(&nodes[i].kind)));
                if shareable && ui.button(format!("{}  {}", icons::BROADCAST, tr!("Share with every scene"))).clicked() {
                    act = Some(Act::Share);
                }
                // a Shared node: this scene's own copy of what it reads, to change here alone
                if node.is_some_and(|n| n.kind == velo_core::SHARED_IN) && ui.button(format!("{}  {}", icons::LINK_BREAK, tr!("Make local"))).clicked() {
                    act = Some(Act::Local(id.clone()));
                }
                if node.is_some_and(|n| node_kind(&n.kind).is_some_and(|k| k.category != velo_core::Category::Signal)) && kit::menu_tick(ui, &t, !self.settings.framed_cards, tr!("Full node previews")).clicked() {
                    self.settings.framed_cards ^= true;
                    ui.close();
                }
                let has_props = node.is_some_and(|n| crate::live::shader(&n.kind, n.code.as_deref()).is_some());
                if ui.add_enabled(has_props, egui::Button::new(format!("{}  {}", icons::SLIDERS_HORIZONTAL, tr!("Parameters")))).clicked() {
                    act = Some(Act::Props(id.clone()));
                }
                if ui.button(format!("{}  {}", icons::PENCIL_SIMPLE, tr!("Rename…"))).clicked() {
                    act = node.map(|n| Act::Rename(n.id.clone(), n.name.clone()));
                }
                if ui.add(egui::Button::new(format!("{}  {}", icons::COPY, tr!("Duplicate"))).shortcut_text(keys_of("canvas.duplicate"))).clicked() {
                    act = Some(Act::Duplicate);
                }
                if let Some(node) = node.filter(|n| !node_kind(&n.kind).is_some_and(|k| k.category == velo_core::Category::Output))
                    && ui.add(egui::Button::new(format!("{}  {}", icons::POWER, if node.off { tr!("Turn on") } else { tr!("Turn off") })).shortcut_text(keys_of("canvas.toggle"))).clicked()
                {
                    act = Some(Act::Toggle(node.off));
                }
                if ui.button(format!("{}  {}", icons::ARROWS_LEFT_RIGHT, tr!("Replace with…"))).clicked() {
                    act = target.as_ref().map(|(_, p)| Act::Replace(id.clone(), *p));
                }
                // a built-in as a Shader running its own code, to change from there
                if node.is_some_and(|n| velo_engine::as_shader(&n.kind).is_some()) && ui.button(format!("{}  {}", icons::CODE, tr!("Edit as shader"))).clicked() {
                    act = Some(Act::AsShader(id.clone()));
                }
                let wired = scene.edges.iter().any(|e| &e.from.0 == id || &e.to.0 == id);
                if ui.add_enabled(wired, egui::Button::new(format!("{}  {}", icons::LINK_BREAK, tr!("Disconnect")))).clicked() {
                    act = Some(Act::Disconnect(id.clone()));
                }
                ui.separator();
                if ui.add(egui::Button::new(RichText::new(format!("{}  {}", icons::TRASH, tr!("Delete"))).color(t.error)).shortcut_text(keys_of("canvas.delete"))).clicked() {
                    act = Some(Act::Delete);
                }
            }
            Some((None, p)) => {
                // on a cable: a point of its own to route it by, there
                if let Some(cable) = &st.context_cable
                    && ui.button(format!("{}  {}", icons::PATH, tr!("Add a bend here"))).clicked()
                {
                    act = Some(Act::Bend(cable.clone(), *p));
                }
                if ui.add(egui::Button::new(format!("{}  {}", icons::PLUS, tr!("Add a node…"))).shortcut_text(keys_of("canvas.add"))).clicked() {
                    act = Some(Act::Add(*p));
                }
                if ui.add(egui::Button::new(format!("{}  {}", icons::CROSSHAIR, tr!("Zoom to fit"))).shortcut_text(keys_of("canvas.home"))).clicked() {
                    act = Some(Act::Fit);
                }
                if ui.button(format!("{}  {}", icons::TREE_STRUCTURE, tr!("Arrange the nodes"))).clicked() {
                    act = Some(Act::Arrange);
                }
                if ui.button(format!("{}  {}", icons::PENCIL_SIMPLE, tr!("Write a note here"))).clicked() {
                    act = Some(Act::Note(*p));
                }
            }
            None => {}
        });
        let (duplicate, delete) = (matches!(act, Some(Act::Duplicate)), matches!(act, Some(Act::Delete)));
        match act {
            Some(Act::Props(id)) => (st.props, st.selected) = (Some(id.clone()), vec![id]),
            Some(Act::Rename(id, name)) => rename = Some((id, name)),
            Some(Act::Toggle(on)) => ops.push(("node.toggle", json!({ "nodes": st.selected, "on": on }), None)),
            Some(Act::Disconnect(id)) => {
                for e in scene.edges.iter().filter(|e| e.from.0 == id || e.to.0 == id) {
                    ops.push(("edge.disconnect", json!({ "to": [e.to.0, e.to.1] }), Some("disconnect")));
                }
                close_merge = true;
            }
            Some(Act::Add(p)) => st.menu = Some(Menu::new(cam.graph(center, p), None, None, None)),
            Some(Act::Replace(id, p)) => st.menu = Some(Menu::new(cam.graph(center, p), None, None, Some(id))),
            Some(Act::AsShader(id)) => {
                // its values, mappings and id stay, so macros and bindings still reach it
                if let Some(n) = scene.node(&id)
                    && let Some((kind, code)) = velo_engine::as_shader(&n.kind)
                {
                    ops.push(("node.replace", json!({ "node": id, "kind": kind, "params": n.params, "mappings": n.mappings, "code": code, "keep_name": true }), None));
                }
            }
            Some(Act::Fit) => st.zoom_to = Some(ZoomTo::Fit),
            Some(Act::Arrange) => st.arrange = true,
            Some(Act::Group) => ops.push(("group.add", json!({ "nodes": st.selected }), None)),
            Some(Act::Share) => ops.push(("node.share", json!({ "nodes": st.selected }), None)),
            Some(Act::Local(id)) => ops.push(("node.make_local", json!({ "node": id }), None)),
            Some(Act::Bend(cable, p)) => {
                let at = cam.graph(center, p);
                ops.push(("tie.add", json!({ "pos": [at.x, at.y], "cables": [cable] }), None));
            }
            Some(Act::Note(p)) => {
                let g = cam.graph(center, p);
                ops.push(("note.add", json!({ "pos": [g.x, g.y], "text": "" }), None));
                st.note_new = true;
            }
            _ => {}
        }
        // the groups' titles, over the nodes: far out a node's name stands above its card at a
        // size of its own, and the strip covers it, so a group is always read by its name
        for (g, _, title) in &frames {
            let group = &scene.groups[*g];
            if st.typing.as_ref().is_some_and(|w| w.id == group.id) {
                continue;
            }
            let (tint, _) = widgets::wash(&t, widgets::hue_of(&group.id));
            let lit = if lit_groups.contains(g) { 0.1 } else { 0.0 };
            let corner = (10.0 * cam.zoom.max(0.5)) as u8;
            painter.rect_filled(*title, CornerRadius { nw: corner, ne: corner, sw: 0, se: 0 }, Theme::mix(t.bg_base, tint, 0.3 + lit));
            let font = font((13.0 * cam.zoom).max(10.0));
            let inset = 10.0 * cam.zoom.max(0.5);
            kit::fit_text(&painter, title.left_center() + vec2(inset, 0.0), Align2::LEFT_CENTER, group.name.as_str(), font, Theme::mix(tint, t.fg_text, 0.8), title.width() - 2.0 * inset);
        }
        // Find: the matching nodes one at a time, selected and brought into view; Enter goes to
        // the next (Shift: the one before), Esc closes
        if let Some(mut find) = st.find.take() {
            let hits = found(scene, &find.query);
            let (mut go, mut close) = (false, false);
            // in the canvas' top-right corner, beside the preview card while that sits there
            let mut corner = view.right_top() + vec2(-t.pad, t.pad);
            if let Some(card) = st.covered.filter(|c| c.top() < corner.y + 48.0 && c.right() > corner.x - 200.0) {
                corner.x = card.left() - t.gap;
            }
            // it drops in from just above as it opens
            let opened = *find.opened.get_or_insert(now);
            let k = if t.motion > 0.0 { kit::ease(((now - opened) / 0.2) as f32) } else { 1.0 };
            corner.y -= 10.0 * (1.0 - k);
            if k < 1.0 {
                ui.ctx().request_repaint();
            }
            let (count, missing) = (hits.len(), !find.query.trim().is_empty() && hits.is_empty());
            kit::pill(ui.ctx(), &t, "find", corner, Align2::RIGHT_TOP, |ui| {
                ui.multiply_opacity(k);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = t.gap;
                        // the glass, lit while the words find something
                        let (glass, _) = ui.allocate_exact_size(vec2(22.0, t.control_h), Sense::hover());
                        kit::icon_at(ui.painter(), glass.center(), icons::MAGNIFYING_GLASS, 15.0, if count > 0 { t.accent } else { t.fg_muted });
                        let r = ui.add(kit::field(&mut find.query).hint_text(tr!("Find a node…")).desired_width(150.0));
                        if std::mem::take(&mut find.focus) {
                            r.request_focus();
                        }
                        if r.changed() {
                            (find.at, go) = (0, true);
                        }
                        let (enter, back, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.modifiers.shift, i.key_pressed(egui::Key::Escape)));
                        let mut step = (enter && r.lost_focus()).then_some(!back);
                        // which of the matches it's on, and the ways to the one before and the next
                        let at = if count > 0 { format!("{}/{count}", find.at.min(count - 1) + 1) } else { "0/0".to_string() };
                        ui.label(RichText::new(at).font(Theme::mono(t.text_xs)).color(if count > 0 { t.fg_text } else { t.fg_muted.gamma_multiply(0.6) }));
                        ui.add_enabled_ui(count > 1, |ui| {
                            if kit::icon_button_turned(ui, &t, icons::CARET_DOWN, std::f32::consts::PI, tr!("Previous match (Shift Enter)"), false).clicked() {
                                step = Some(false);
                            }
                            if kit::icon_button(ui, &t, icons::CARET_DOWN, tr!("Next match (Enter)"), false).clicked() {
                                step = Some(true);
                            }
                        });
                        if let Some(forward) = step.filter(|_| count > 0) {
                            find.at = (find.at + if forward { 1 } else { count - 1 }) % count;
                            go = true;
                            r.request_focus();
                        }
                        close = esc || kit::icon_button(ui, &t, icons::X, tr!("Close (Esc)"), false).clicked();
                    });
                    // nothing by those words: said under the field
                    if missing {
                        ui.horizontal(|ui| {
                            ui.add_space(22.0 + t.gap);
                            ui.label(RichText::new(format!("{}  {}", icons::WARNING, tr!("No match"))).small().color(t.warn));
                        });
                        ui.add_space(2.0);
                    }
                });
            });
            if go && let Some(id) = hits.get(find.at.min(hits.len().saturating_sub(1))) {
                // selected, and the view goes to it
                (st.selected, st.zoom_to) = (vec![id.clone()], Some(ZoomTo::Found));
                (st.wire, st.map) = (None, None);
                ui.ctx().request_repaint();
            }
            if !close {
                st.find = Some(find);
            }
        }
        let viewport = view.with_max_y(view.bottom() - TOOLBAR_ROOM);
        let away = offscreen_target(viewport, st.covered, &rects, &strips);
        if self.settings.minimap && !rects.is_empty() && view.width() > 320.0 && view.height() > 172.0 {
            let size = vec2(160.0, 88.0);
            let area = Rect::from_min_size(view.right_bottom() - size - vec2(t.pad, 56.0), size);
            let area = if st.covered.is_some_and(|c| c.intersects(area)) { area.translate(vec2(view.left() + t.pad - area.left(), 0.0)) } else { area };
            let map = ui.interact(area, id().with("minimap"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
            // Freeze the map's world bounds during a drag, even when the viewport moves.
            let initial = rects.iter().fold(viewport, |b, r| b.union(*r)).translate(-cam.pan);
            let world = ui.data_mut(|d| {
                let key = map.id.with("bounds");
                if !map.dragged() {
                    d.insert_temp(key, initial);
                }
                d.get_temp::<Rect>(key).unwrap_or(initial)
            });
            let bounds = world.translate(cam.pan);
            let scale = ((area.width() - 20.0) / bounds.width()).min((area.height() - 20.0) / bounds.height());
            let project = |r: Rect| Rect::from_center_size(area.center() + (r.center() - bounds.center()) * scale, (r.size() * scale).max(vec2(3.0, 3.0)));
            painter.rect(area, t.radius_md, t.bg_panel, Stroke::new(1.0, t.line), StrokeKind::Inside);
            let window = project(viewport);
            painter.with_clip_rect(area.shrink(2.0)).rect_filled(window, 3, t.accent.gamma_multiply(0.09));
            for edge in &scene.edges {
                if let (Some(&a), Some(&b)) = (index.get(edge.from.0.as_str()), index.get(edge.to.0.as_str())) {
                    painter.line_segment([project(rects[a]).right_center(), project(rects[b]).left_center()], Stroke::new(1.0, t.fg_muted));
                }
            }
            for (to, from, _, _, _) in &maps {
                painter.line_segment([project(rects[*from]).right_center(), project(rects[*to]).left_center()], Stroke::new(1.0, t.cat_signal.gamma_multiply(0.65)));
            }
            for (i, r) in rects.iter().enumerate() {
                let color = if st.selected.contains(&nodes[i].id) { t.accent } else { kinds[i].map_or(t.fg_muted, |k| t.category(k.category)) };
                painter.rect_filled(project(*r), 2, color);
            }
            painter.with_clip_rect(area.shrink(2.0)).rect_stroke(window, 3, Stroke::new(1.2, Theme::mix(t.accent, t.fg_text, 0.55)), StrokeKind::Inside);
            if let Some(p) = map.interact_pointer_pos().filter(|_| map.dragged() || map.clicked()) {
                let target = bounds.center() + (area.clamp(p) - area.center()) / scale;
                st.cameras.insert(scene.id.clone(), Camera { pan: cam.pan + viewport.center().to_vec2() - target.to_vec2(), ..cam });
                (st.anim, st.goal) = (None, None);
                ui.ctx().request_repaint();
            }
        }
        if let Some(i) = away.filter(|_| free.width() > 112.0 && free.height() > 78.0 && st.anim.is_none()) {
            let dir = (rects[i].center() - free.center()).normalized();
            let inner = free.shrink2(vec2(55.0, 37.0));
            let distance = (inner.width() / dir.x.abs().max(0.001)).min(inner.height() / dir.y.abs().max(0.001)) * 0.5;
            let mut at = inner.center() + dir * distance;
            if self.settings.minimap && at.y > view.bottom() - 175.0 && at.x > view.right() - 220.0 {
                at.y = (view.bottom() - 180.0).max(inner.top());
            }
            let bubble = Rect::from_center_size(at, vec2(88.0, 48.0));
            let response = ui.interact(bubble, id().with("return-to-graph"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr!("Zoom to fit"));
            let hot = kit::hover(ui, &t, &response);
            painter.rect(bubble, 14, t.bg_panel, Stroke::new(1.4, Theme::mix(t.line, t.accent, 0.6 + 0.4 * hot)), StrokeKind::Inside);
            let preview = Rect::from_min_size(bubble.min + vec2(6.0, 6.0), vec2(52.0, 36.0));
            if let Some((tex, uv)) = thumbs[i] {
                egui::Image::new((tex, preview.size())).uv(uv).corner_radius(9).tint(t.picture_tint()).paint_at(ui, preview);
            } else {
                let ink = kinds[i].map_or(t.fg_muted, |k| t.category(k.category));
                painter.rect_filled(preview, 9, Theme::mix(t.bg_field, ink, 0.15));
                kit::icon_at(&painter, preview.center(), node_presentation(&nodes[i].kind).map_or(icons::FUNCTION, |p| p.0), 19.0, ink);
            }
            kit::icon_turned(&painter, at + vec2(28.0, 0.0), icons::ARROW_RIGHT, 18.0, t.fg_text, dir.angle());
            if response.clicked() {
                st.zoom_to = Some(ZoomTo::Fit);
                ui.ctx().request_repaint();
            }
        }
        let corner = view.right_bottom() - vec2(t.pad, t.pad);
        kit::pill(ui.ctx(), &t, "zoom", corner, Align2::RIGHT_BOTTOM, |ui| {
            let r = kit::action(ui, &t, kit::Variant::Ghost, None, &format!("{:.0}%  {}", cam.zoom * 100.0, icons::CARET_DOWN)).on_hover_text(tr!("Zoom"));
            kit::menu(&t, &r).show(|ui| {
                if kit::menu_tick(ui, &t, !self.settings.framed_cards, tr!("Full node previews")).clicked() {
                    self.settings.framed_cards ^= true;
                    ui.close();
                }
                if kit::menu_tick(ui, &t, self.settings.minimap, tr!("Minimap")).clicked() {
                    self.settings.minimap ^= true;
                }
                ui.separator();
                let items = [
                    (tr!("Zoom in"), "canvas.zoom_in", ZoomTo::In),
                    (tr!("Zoom out"), "canvas.zoom_out", ZoomTo::Out),
                    (tr!("Zoom to fit"), "canvas.home", ZoomTo::Fit),
                    (tr!("Zoom to selection"), "canvas.zoom_selection", ZoomTo::Selection),
                    ("50%", "", ZoomTo::Level(0.5)),
                    ("100%", "canvas.zoom_100", ZoomTo::Level(1.0)),
                    ("200%", "", ZoomTo::Level(2.0)),
                ];
                for (i, (label, command, to)) in items.into_iter().enumerate() {
                    if i == 2 || i == 4 {
                        ui.separator();
                    }
                    let enabled = to != ZoomTo::Selection || !st.selected.is_empty();
                    if ui.add_enabled(enabled, egui::Button::new(label).shortcut_text(keys_of(command))).clicked() {
                        st.zoom_to = Some(to);
                        ui.close();
                    }
                }
            });
        });

        // the dropdown stays while its node is the one selected
        if st.props.as_ref().is_some_and(|p| st.selected.as_slice() != std::slice::from_ref(p)) {
            st.props = None;
        }
        let dropdown = st.props.as_ref().and_then(|p| index.get(p.as_str()).map(|&i| (p.clone(), rects[i])));
        if audio_pick.0.is_some() || audio_pick.1 {
            self.pick_audio(ui.ctx(), audio_pick);
        }
        self.run_ops(ops);
        self.run_ops(map_ops);
        for (node, key, v) in values {
            self.set_param(&node, &key, v, "link value");
        }
        if close_merge {
            self.session.close_merge();
        }
        if let Some((node, name)) = rename {
            self.rename = Some(shell::Renaming::node(&scene_id, &node, &name));
        }
        if let Some(hint) = hint {
            self.info_next = hint.into();
        }
        if let Some((node, card)) = dropdown {
            self.props_dropdown(ui.ctx(), &t, &node, card);
        }
        self.param_picker(ui.ctx(), &t);
        if duplicate {
            self.duplicate_nodes();
        }
        if let Some(at) = paste {
            self.paste_nodes(at);
        }
        if delete {
            self.delete_selection();
        }
    }

    /// A signal dropped on a card: the menu of that node's parameters it can move (numbers, a
    /// vec2 by axis; a color by its hue); picking one maps it.
    fn param_picker(&mut self, ctx: &egui::Context, t: &Theme) {
        let Some((source, node, at)) = self.canvas.pick.clone() else { return };
        let target = self.session.active().and_then(|s| s.node(&node)).cloned();
        let Some(keys) = target.as_ref().filter(|n| crate::live::shader(&n.kind, n.code.as_deref()).is_some()).map(mappable) else {
            self.canvas.pick = None;
            return;
        };
        let (mut picked, mut close) = (None, false);
        // a menu like every other: its lines, and a search once the node has many parameters
        let area = egui::Area::new(egui::Id::unique("signal-pick")).order(egui::Order::Foreground).fixed_pos(at).show(ctx, |ui| {
            kit::menu_rows(t).apply(ui.style_mut());
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(240.0);
                kit::menu_title(ui, t, tr!("MOVE WITH THIS SIGNAL"));
                picked = kit::choose_labels(ui, t, keys.iter().map(|(_, label)| label), None).map(|i| keys[i].0.clone());
                if keys.is_empty() {
                    kit::menu_title(ui, t, tr!("Nothing here moves with a signal"));
                }
            });
        });
        if area.response.clicked_elsewhere() || ctx.input(|i| i.key_pressed(Key::Escape)) {
            close = true;
        }
        if let Some(param) = picked {
            self.run_merge("mapping.add", json!({ "node": node, "param": param, "source": source }), "remap");
            self.canvas.plug_ins.push(((node.clone(), source.clone()), f64::NAN));
            // a cable moved here from another card: that card lets go of it, one undo step
            if let Some((old, from)) = self.canvas.repick.take().filter(|(_, s)| *s == source) {
                let params: Vec<String> = self.session.active().and_then(|s| s.node(&old)).map(|n| n.mappings.iter().filter(|m| m.source == from).map(|m| m.param.clone()).collect()).unwrap_or_default();
                for p in params {
                    self.run_merge("mapping.remove", json!({ "node": old, "param": p, "source": from }), "remap");
                }
            }
            self.session.close_merge();
            close = true;
        }
        if close {
            (self.canvas.pick, self.canvas.repick) = (None, None);
        }
    }

    /// A node's parameters dropped down under its card, as the inspector shows them: a header
    /// with its name and a close button, then its sections, scrolling past a screenful.
    fn props_dropdown(&mut self, ctx: &egui::Context, t: &Theme, node: &str, card: Rect) {
        let Some(n) = self.session.active().and_then(|s| s.node(node)).cloned() else { return };
        let kind = node_kind(&n.kind);
        let width = card.width().max(280.0);
        let mut close = false;
        // as tall as the window leaves under the card, at most a screenful of controls
        let at = card.left_bottom() + vec2(0.0, 6.0);
        let room = (ctx.content_rect().bottom() - at.y - t.bar_h - 16.0).clamp(120.0, 440.0);
        // on the menus' layer, not over it: its own menus and popovers open on top of it
        egui::Area::new(egui::Id::unique(("props", node))).order(egui::Order::Foreground).fixed_pos(at).show(ctx, |ui| {
            let frame = Frame::new().fill(t.bg_panel).stroke(Stroke::new(1.0, t.line)).corner_radius(t.radius_md).shadow(ctx.global_style().visuals.popup_shadow);
            frame.show(ui, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                kit::bar(ui, t, |ui| {
                    ui.add_space(t.pad);
                    let dot = kind.map_or(t.fg_muted, |k| t.category(k.category));
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, t.control_h), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.0, dot);
                    ui.label(RichText::new(&n.name).strong().color(t.fg_text));
                    // the kind, when the name doesn't say it
                    if let Some(k) = kind.filter(|k| !n.name.starts_with(i18n::t(k.label))) {
                        ui.label(RichText::new(i18n::t(k.label)).small().color(t.fg_muted));
                    }
                    kit::right(ui, |ui| {
                        ui.add_space(t.gap);
                        close = kit::icon_button(ui, t, icons::X, tr!("Close"), false).clicked();
                    });
                });
                let line = ui.available_rect_before_wrap();
                ui.painter().hline(line.x_range(), line.top(), Stroke::new(1.0, t.line));
                // the scroll bar sits inside the card's edge, not on it
                Frame::new().inner_margin(Margin { left: 0, right: 4, top: 1, bottom: 4 }).show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(room).auto_shrink([false, true]).show(ui, |ui| {
                        Frame::new().inner_margin(Margin { left: t.pad as i8, right: (t.pad - 4.0) as i8, top: t.gap as i8, bottom: t.pad as i8 }).show(ui, |ui| {
                            ui.spacing_mut().item_spacing = vec2(t.gap, t.gap);
                            let media = velo_core::shows_media(&n.kind);
                            if media {
                                self.media_section(ui, t, node, true);
                            }
                            if n.kind == "velo.grid" {
                                self.grid_section(ui, t, node, true);
                            } else if n.kind == velo_core::MAPPING {
                                self.mapping_section(ui, t, node, true);
                            } else {
                                self.node_params(ui, t, node, !media);
                            }
                        });
                    });
                });
            });
        });
        if close {
            self.canvas.props = None;
        }
    }

    /// TouchDesigner's OP Create dialog as a modal: type to filter, a tab per group, wrapping
    /// onto more rows (All first; the ones a search leaves empty are dimmed), ↑ ↓ and Enter, or click.
    pub fn node_menu(&mut self, ctx: &egui::Context) {
        let Some(menu) = &mut self.canvas.menu else { return };
        let t = self.theme.clone();
        // VELO_OPEN_NODE_MENU=<words>: opened with those words searched (screenshots)
        static DEMO: std::sync::Once = std::sync::Once::new();
        DEMO.call_once(|| {
            if let Some(q) = std::env::var("VELO_OPEN_NODE_MENU").ok().filter(|q| q != "1") {
                menu.query = q;
            }
        });
        let words: Vec<String> = menu.query.to_lowercase().split_whitespace().map(String::from).collect();
        let wiring = menu.from.is_some();
        let into = menu.into.is_some();
        // the shared signals take signal nodes only
        let shared = self.session.active_scene.as_deref() == Some(velo_core::SHARED);
        let fits = |k: &&NodeKind| {
            let text = format!("{} {} {} {} {}", k.label, i18n::t(k.label), i18n::t(k.category.label()), i18n::t(k.group()), k.id).to_lowercase();
            // a dropped wire needs something with an input; one put into a wire, an output too
            (!wiring || !k.inputs.is_empty()) && (!into || !k.outputs.is_empty()) && (!shared || velo_core::shareable(k.id)) && words.iter().all(|w| text.contains(w.as_str()))
        };
        // a Shared for each output of the shared signals, in a scene: not on a dropped wire (it
        // takes none), nor to replace a node
        let links = if shared || wiring || menu.replace.is_some() { Vec::new() } else { crate::shared_sources(&self.session.project) };
        let linked = |name: &str| words.iter().all(|w| format!("{} {}", name.to_lowercase(), tr!("Shared").to_lowercase()).contains(w.as_str()));
        let found: Vec<Pick> = NODE_KINDS
            .iter()
            .flat_map(|k| match k.id {
                velo_core::SHARED_IN => links.iter().filter(|(_, name)| linked(name)).map(|l| Pick { kind: k, link: Some(l.clone()) }).collect(),
                _ => Some(Pick { kind: k, link: None }).filter(|p| fits(&p.kind)).into_iter().collect::<Vec<_>>(),
            })
            .collect();
        // the tabs: All, then the groups in the menu's order; one with nothing found is off
        let mut tabs: Vec<Option<&'static str>> = vec![None];
        for k in NODE_KINDS {
            if !tabs.contains(&Some(k.group())) {
                tabs.push(Some(k.group()));
            }
        }
        let has = |g: Option<&str>| g.is_none_or(|g| found.iter().any(|p| p.kind.group() == g));
        // Ctrl+Tab (Shift: back) walks the tabs that have something
        let (back, next) = ctx.input_mut(|i| (i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab), i.consume_key(Modifiers::CTRL, Key::Tab)));
        let mut tab = menu.tab.filter(|&g| has(Some(g)));
        if back || next {
            let step = if next { 1 } else { tabs.len() - 1 };
            let mut i = tabs.iter().position(|&g| g == tab).unwrap_or(0);
            i = (i + step) % tabs.len();
            while !has(tabs[i]) {
                i = (i + step) % tabs.len();
            }
            (menu.tab, tab, menu.selected, menu.top) = (tabs[i], tabs[i], 0, true);
        }
        let matches: Vec<Pick> = found.iter().filter(|p| tab.is_none_or(|g| p.kind.group() == g)).cloned().collect();
        // what the new node will be wired after, for the footer
        let after = append_source(&self.session, &self.canvas.selected, menu.from.as_ref()).and_then(|(id, _)| self.session.active()?.node(&id).map(|n| n.name.clone()));
        let mut chosen = None;
        let title = if menu.replace.is_some() { tr!("Replace a node") } else { tr!("Add a node") };
        let (tab_key, close) = kit::modal_flush(ctx, &t, "node-menu", title, MENU_W, |ui| {
            let field = Margin { left: t.pad as i8, right: t.pad as i8, top: t.pad as i8, bottom: t.gap as i8 };
            let r = egui::Frame::new().inner_margin(field).show(ui, |ui| kit::input(ui, &t, Some(icons::MAGNIFYING_GLASS), &mut menu.query, tr!("Search nodes…"), f32::INFINITY)).inner;
            r.request_focus();
            if r.changed() {
                (menu.selected, menu.top) = (0, true);
            }
            let items: Vec<(Option<&'static str>, &str, &str)> = tabs.iter().map(|&g| (g, group_icon(g), g.map_or(tr!("All"), i18n::t))).collect();
            egui::Frame::new().inner_margin(Margin { left: t.pad as i8, right: t.pad as i8, top: 0, bottom: t.pad as i8 }).show(ui, |ui| {
                // as many rows as the modal's width needs
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                    if let Some(g) = kit::tabs(ui, &t, Id::unique("node-menu-tabs"), tab, &items, false, |g| !has(g)) {
                        (menu.tab, menu.selected, menu.top) = (g, 0, true);
                    }
                });
            });
            let line = ui.available_rect_before_wrap();
            ui.painter().hline(line.x_range(), line.top() - 0.5, Stroke::new(1.0, t.line));
            let (up, down, enter, tab_key) =
                ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Tab)));
            let last = matches.len().saturating_sub(1);
            menu.selected = if down {
                (menu.selected + 1).min(last)
            } else if up {
                menu.selected.saturating_sub(1)
            } else {
                menu.selected.min(last)
            };
            // as tall whatever it shows, so the modal holds still while you type
            let list = egui::ScrollArea::vertical().max_height(LIST_H).auto_shrink([false, false]);
            // egui keeps scroll offsets (even across runs): each opening, search and tab starts at the top
            let list = if std::mem::take(&mut menu.top) { list.vertical_scroll_offset(0.0) } else { list };
            list.show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut group = None;
                for (i, pick) in matches.iter().enumerate() {
                    let k = pick.kind;
                    // the groups' names in All; a tab says it already
                    if tab.is_none() && group != Some(k.group()) {
                        group = Some(k.group());
                        let top = if i == 0 { t.gap * 1.5 } else { t.gap * 3.0 };
                        egui::Frame::new().inner_margin(Margin { left: t.pad as i8, right: t.pad as i8, top: top as i8, bottom: t.gap as i8 }).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            kit::caps(ui, &t, &i18n::t(k.group()).to_uppercase());
                        });
                    }
                    let r = kit::row_sized(ui, &t, Id::unique(("node-menu-row", k.id, pick.link.as_ref().map(|l| &l.0))), i == menu.selected, MENU_ROW_H);
                    let mut painter = ui.painter_at(r.rect);
                    painter.multiply_opacity(kit::row_alpha(ui, &r));
                    // its icon on a tile of its category's color, its name over what it does
                    let color = t.category(k.category);
                    let tile = Rect::from_center_size(pos2(r.rect.left() + t.pad + 15.0, r.rect.center().y), vec2(30.0, 30.0));
                    painter.rect_filled(tile, t.radius_sm, color.gamma_multiply(0.16));
                    let presentation = node_presentation(k.id);
                    kit::icon_at(&painter, tile.center(), presentation.map_or(icons::SPARKLE, |(icon, _)| icon), 17.0, color);
                    let x = tile.right() + t.pad + 2.0;
                    kit::fit_text(&painter, pos2(x, r.rect.center().y), Align2::LEFT_BOTTOM, pick.link.as_ref().map_or(i18n::t(k.label), |l| l.1.as_str()), t.body(), t.fg_text, r.rect.right() - t.pad - x);
                    if let Some(about) = presentation.map(|(_, about)| i18n::t(about)) {
                        kit::fit_text(&painter, pos2(x, r.rect.center().y + 2.0), Align2::LEFT_TOP, about, t.small(), t.fg_muted, r.rect.right() - t.pad - x);
                    }
                    if r.clicked() {
                        chosen = Some(pick.clone());
                    }
                    if i == menu.selected && (up || down) {
                        r.scroll_to_me(None);
                    }
                }
                if matches.is_empty() {
                    egui::Frame::new().inner_margin(t.pad).show(ui, |ui| ui.label(egui::RichText::new(tr!("Nothing found")).color(t.fg_muted)));
                }
            });
            let foot = ui.available_rect_before_wrap();
            ui.painter().hline(foot.x_range(), foot.top() - 0.5, Stroke::new(1.0, t.line));
            egui::Frame::new().inner_margin(Margin::symmetric(t.pad as i8, (t.gap * 1.5) as i8)).show(ui, |ui| {
                let keys = match &after {
                    Some(name) => tr!("↑ ↓ choose · Ctrl+Tab group · Enter adds it after {} · Esc closes", name),
                    None => tr!("↑ ↓ choose · Ctrl+Tab group · Enter adds · Esc closes").to_string(),
                };
                let text = match matches.len() {
                    0 => keys,
                    1 => format!("{} · {keys}", tr!("1 node")),
                    n => format!("{} · {keys}", tr!("{} nodes", n)),
                };
                ui.label(egui::RichText::new(text).small().color(t.fg_muted));
            });
            if enter {
                chosen = matches.get(menu.selected).cloned();
            }
            tab_key
        });
        if let Some(Pick { kind, link }) = chosen {
            let (graph, from, into, replace) = (menu.graph, menu.from.take(), menu.into.take(), menu.replace.take());
            self.canvas.menu = None;
            match replace {
                Some(node) => self.replace_node(&node, kind),
                None => self.add_node(kind, graph, from, into, link),
            }
        } else if close || tab_key {
            self.canvas.menu = None;
        }
        if self.canvas.menu.is_none() {
            ctx.memory_mut(|m| m.request_focus(id()));
        }
    }

    /// Turns a node into another kind where it stands: the values and mappings of parameters
    /// the new kind has too come along (a Blur's mix into a Kaleido's mix), the wires that fit.
    fn replace_node(&mut self, node: &str, kind: &'static NodeKind) {
        let Some(n) = self.session.active().and_then(|s| s.node(node)).cloned() else { return };
        let code = velo_engine::template(kind.id);
        let has = |param: &str| crate::live::shader(kind.id, code).is_some_and(|s| s.controls.iter().any(|(p, _)| p.id == param.split('.').next().unwrap_or(param)));
        let params: BTreeMap<&String, &[f32; 4]> = n.params.iter().filter(|(p, _)| has(p)).collect();
        let mappings: Vec<&velo_core::Mapping> = n.mappings.iter().filter(|m| has(&m.param)).collect();
        // a Shader node starts from the template
        self.run("node.replace", json!({ "node": node, "kind": kind.id, "params": params, "mappings": mappings, "code": code }));
    }

    /// Adds a node from the menu. With a dropped wire, or one node selected, it's wired from
    /// that output and placed after it (TouchDesigner's append); otherwise it goes at `at`.
    /// `into`: the input it then feeds (a node put into a wire). `link`: a Shared's output of
    /// the shared signals and its name, which the node takes.
    fn add_node(&mut self, kind: &'static NodeKind, at: Pos2, from: Option<(String, u8)>, into: Option<(String, u8)>, link: Option<(String, String)>) {
        let dropped = from.is_some();
        let source = append_source(&self.session, &self.canvas.selected, from.as_ref()).filter(|_| !kind.inputs.is_empty());
        let Some(scene) = self.session.active() else { return };
        let mut pos = match (&source, dropped) {
            // its input where the wire was let go
            (Some(_), true) => at - vec2(0.0, HEADER_H + VIEWER_H / 2.0),
            (Some((id, _)), false) => scene.node(id).map_or(at, |n| pos2(n.pos[0] + NODE_W + SPACING, n.pos[1])),
            (None, _) => at - vec2(NODE_W / 2.0, HEADER_H / 2.0),
        };
        let size = vec2(NODE_W, NODE_H);
        let taken = |p: Pos2| scene.nodes.iter().any(|n| plane_room(scene, n).expand(8.0).intersects(Rect::from_min_size(p, size)));
        for _ in 0..50 {
            if !taken(pos) {
                break;
            }
            pos.y += NODE_H + SPACING / 2.0;
        }
        let before = scene.nodes.len();
        // node and wire are one undo step
        // a Shader node starts from its first preset, named after it
        let code = velo_engine::template(kind.id);
        let name = code.and_then(|c| velo_engine::ShaderNode::parse(c).ok()).map_or_else(|| i18n::t(kind.label).to_string(), |n| i18n::t(&n.name).to_string());
        let (link, name) = link.map_or((None, name), |(key, name)| (Some(key), name));
        // a Mesh picked from the menu starts on a shape (model.rs) rather than on nothing; one
        // duplicated, pasted or added by an agent keeps the media it was given, none included
        let media = (kind.id == velo_core::MESH).then_some("shape:torus");
        self.run_merge("node.add", json!({ "kind": kind.id, "pos": [pos.x, pos.y], "name": name, "code": code, "link": link, "media": media }), "node.add");
        let added = self.session.active().filter(|s| s.nodes.len() > before).and_then(|s| s.nodes.last()).map(|n| n.id.clone());
        if let (Some(new), Some((src, port))) = (&added, source) {
            self.run_merge("edge.connect", json!({ "from": [src, port], "to": [new, 0] }), "node.add");
        }
        if let (Some(new), Some(to)) = (&added, into) {
            self.run_merge("edge.connect", json!({ "from": [new, 0], "to": [to.0, to.1] }), "node.add");
            // its light starts when the canvas next draws (it knows the time)
            self.canvas.pulses.push((to, f64::NAN));
        }
        self.session.close_merge();
        if let Some(new) = added {
            self.canvas.selected = vec![new.clone()];
            self.canvas.wire = None;
            self.canvas.reveal = Some(new);
        }
    }

    fn import_scene(&mut self) -> Option<(&Scene, [f32; 2])> {
        if self.session.active().is_none() {
            self.run("scene.add", json!({}));
        }
        let scene = self.session.active()?;
        let right = scene.nodes.iter().map(|n| n.pos[0]).fold(f32::MIN, f32::max);
        let x = if right == f32::MIN { 0.0 } else { right + NODE_W + SPACING };
        Some((scene, [x, 0.0]))
    }

    /// Imports an ISF shader file (`.fs`) as a Shader node, right of the others, selected; it
    /// says what it found, or why it won't run.
    pub fn import_isf(&mut self, path: &std::path::Path) {
        let code = match std::fs::metadata(path).map(|m| m.len()) {
            Ok(n) if n <= 1 << 20 => std::fs::read_to_string(path).map_err(|e| e.to_string()),
            Ok(_) => Err(tr!("too big for a shader").to_string()),
            Err(e) => Err(e.to_string()),
        };
        let code = match code {
            Ok(c) if velo_engine::isf::is_isf(&c) => c,
            Ok(_) => return self.say(Tone::Error, tr!("{} isn't an ISF shader (a GLSL file under a /*{{ \"INPUTS\" … }}*/ header)", path.display())),
            Err(e) => return self.say(Tone::Error, tr!("Can't read {}: {}", path.display(), e)),
        };
        let Some((_, pos)) = self.import_scene() else { return };
        let name = path.file_stem().map_or_else(|| "ISF".to_string(), |s| s.to_string_lossy().into_owned());
        // an image input makes it an effect
        let kind = if velo_engine::own(&code).is_ok_and(|n| !n.inputs.is_empty()) { velo_core::SHADER_FX } else { velo_core::SHADER };
        self.run("node.add", json!({ "kind": kind, "pos": pos, "name": name, "code": code }));
        let Some(new) = self.session.active().and_then(|s| s.nodes.last()).map(|n| n.id.clone()) else { return };
        self.canvas.selected = vec![new.clone()];
        self.canvas.reveal = Some(new);
        match velo_engine::own(&code).and_then(|n| n.validate().map(|_| n)) {
            Ok(n) => self.say(Tone::Done, tr!("Imported {}: {} parameters{}", name, n.params.len(), if n.inputs.is_empty() { "" } else { ", one image in" })),
            Err(e) => self.say(Tone::Error, tr!("Imported {}, but it doesn't run here yet: {}", name, e)),
        }
    }

    /// A picture, a GIF or a folder of frames as a new Image node, a movie as a Video node, right of the scene's nodes
    /// (a new scene if there's none). It shows once the file's decoded.
    pub fn import_media(&mut self, path: &std::path::Path) {
        let Some((_, pos)) = self.import_scene() else { return };
        let name = path.file_stem().map_or_else(|| "Image".to_string(), |s| s.to_string_lossy().into_owned());
        // a movie makes a Video node, anything else an Image node
        let movie = path.extension().is_some_and(|e| velo_engine::media::MOVIES.iter().any(|m| e.eq_ignore_ascii_case(m)));
        let kind = if movie { velo_core::VIDEO } else { velo_core::IMAGE };
        self.run("node.add", json!({ "kind": kind, "pos": pos, "name": name, "media": path.to_string_lossy() }));
        let Some(new) = self.session.active().and_then(|s| s.nodes.last()).map(|n| n.id.clone()) else { return };
        self.canvas.selected = vec![new.clone()];
        self.canvas.reveal = Some(new);
    }

    /// Several pictures or movies dropped at once: a Media List of them (up to its most), right
    /// of the scene's nodes, into an Output with nothing in yet, selected; one undo step.
    pub fn import_media_set(&mut self, paths: &[std::path::PathBuf]) {
        let paths = &paths[..paths.len().min(velo_core::MEDIA_LIST_FILES)];
        let media: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        if self.add_imported_list("media set", |pos| json!({ "pos": pos, "kind": velo_core::MEDIA_LIST, "media": media.join("\n") })) {
            self.say(Tone::Done, tr!("{} files in a Media List, a new one every 4 beats", paths.len()));
        }
    }

    /// A .txt, .csv or .tsv dropped: a Text List of its items, right of the scene's nodes, into
    /// an Output with nothing in yet, selected; one undo step.
    pub fn import_text_list(&mut self, path: &std::path::Path) {
        let (items, said) = match read_items(path) {
            Ok(read) => read,
            Err(e) => return self.say(Tone::Error, tr!("Can't read {}: {}", path.display(), e)),
        };
        let name = path.file_stem().map_or_else(|| "Text List".to_string(), |s| s.to_string_lossy().into_owned());
        if self.add_imported_list("text list", |pos| json!({ "pos": pos, "kind": velo_core::TEXT_LIST, "name": name, "text": velo_core::join_items(&items) })) {
            self.say(Tone::Done, said);
        }
    }

    fn add_imported_list(&mut self, key: &str, props: impl FnOnce([f32; 2]) -> Value) -> bool {
        let Some((scene, pos)) = self.import_scene() else { return false };
        let output = scene.nodes.iter().find(|n| n.kind == velo_core::OUTPUT && scene.wire_into(&n.id, 0).is_none()).map(|n| n.id.clone());
        self.run_merge("node.add", props(pos), key);
        let Some(list) = self.session.active().and_then(|s| s.nodes.last()).map(|n| n.id.clone()) else { return false };
        if let Some(out) = output {
            self.run_merge("edge.connect", json!({ "from": [list, 0], "to": [out, 0] }), key);
        }
        self.session.close_merge();
        self.canvas.selected = vec![list.clone()];
        self.canvas.reveal = Some(list);
        true
    }

    /// A Text List's items replaced by a file's, picked in a dialog; one undo step.
    pub fn import_items_dialog(&mut self, node: &str) {
        let Some(path) = rfd::FileDialog::new().add_filter(tr!("Text or table"), &velo_core::TEXT_FILES).pick_file() else { return };
        match read_items(&path) {
            Ok((items, said)) => {
                self.session.close_merge();
                self.run("node.set_text", json!({ "node": node, "text": velo_core::join_items(&items) }));
                self.say(Tone::Done, said);
            }
            Err(e) => self.say(Tone::Error, tr!("Can't read {}: {}", path.display(), e)),
        }
    }

    pub fn import_isf_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new().add_filter(tr!("ISF shader"), &["fs", "frag", "glsl"]).pick_file() {
            self.import_isf(&path);
        }
    }

    pub fn toggle_nodes(&mut self) {
        if !self.canvas.selected.is_empty() {
            self.run("node.toggle", json!({ "nodes": self.canvas.selected }));
        }
    }

    /// Duplicates the selection, wires among it included, a little down and to the right.
    pub fn duplicate_nodes(&mut self) {
        let Some(scene) = self.session.active() else { return };
        let picked: Vec<_> = scene.nodes.iter().filter(|n| self.canvas.selected.contains(&n.id)).cloned().collect();
        let inner: Vec<_> = scene.edges.iter().filter(|e| picked.iter().any(|p| p.id == e.from.0) && picked.iter().any(|p| p.id == e.to.0)).cloned().collect();
        let mut copies = HashMap::new();
        for n in picked {
            let [x, y] = n.pos;
            self.run_merge("node.add", json!({ "kind": n.kind, "pos": [x + 32.0, y + 32.0], "name": n.name, "params": n.params, "mappings": n.mappings, "code": n.code, "media": n.media, "icon": n.icon }), "duplicate");
            if let Some(copy) = self.session.active().and_then(|s| s.nodes.last()) {
                let id = copy.id.clone();
                if n.off {
                    self.run_merge("node.toggle", json!({ "nodes": [id], "on": false }), "duplicate");
                }
                copies.insert(n.id, id);
            }
        }
        for e in inner {
            if let (Some(a), Some(b)) = (copies.get(&e.from.0), copies.get(&e.to.0)) {
                self.run_merge("edge.connect", json!({ "from": [a, e.from.1], "to": [b, e.to.1] }), "duplicate");
            }
        }
        self.session.close_merge();
        self.canvas.selected = copies.into_values().collect();
    }

    /// Cmd+C: the selected nodes and the wires among them, kept for Cmd+V; whether any were.
    pub fn copy_nodes(&mut self) -> bool {
        let Some(scene) = self.session.active() else { return false };
        let nodes: Vec<velo_core::Node> = scene.nodes.iter().filter(|n| self.canvas.selected.contains(&n.id)).cloned().collect();
        if nodes.is_empty() {
            return false;
        }
        let inner = |id: &String| nodes.iter().any(|n| n.id == *id);
        let edges = scene.edges.iter().filter(|e| inner(&e.from.0) && inner(&e.to.0)).cloned().collect();
        self.canvas.copied = Some(nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join("\n"));
        self.canvas.clip = Some((nodes, edges));
        true
    }

    /// Cmd+X: copied, then deleted (one undo step).
    pub fn cut_nodes(&mut self) {
        if self.copy_nodes() {
            (self.canvas.tie, self.canvas.wire, self.canvas.map) = (None, None, None);
            self.delete_selection();
        }
    }

    /// Cmd+V: the copied nodes into the scene being edited, their top-left corner at `at` on
    /// the plane, selected; one undo step.
    fn paste_nodes(&mut self, at: Pos2) {
        let Some((nodes, edges)) = &self.canvas.clip else { return };
        let props = json!({ "nodes": nodes, "edges": edges, "pos": [at.x, at.y] });
        let before = self.session.active().map_or(0, |s| s.nodes.len());
        self.run("node.paste", props);
        if let Some(scene) = self.session.active().filter(|s| s.nodes.len() > before) {
            self.canvas.selected = scene.nodes[before..].iter().map(|n| n.id.clone()).collect();
            self.canvas.wire = None;
        }
    }

    /// Delete / Backspace: the selected wire, else the selected nodes (one undo step).
    pub fn delete_selection(&mut self) {
        if let Some(note) = self.canvas.note.take() {
            self.run("note.remove", json!({ "note": note }));
            return;
        }
        if let Some(tie) = self.canvas.tie.take() {
            self.run("tie.remove", json!({ "tie": tie }));
            return;
        }
        if let Some((node, source)) = self.canvas.map.take() {
            let params: Vec<String> = self.session.active().and_then(|s| s.node(&node)).map(|n| n.mappings.iter().filter(|m| m.source == source).map(|m| m.param.clone()).collect()).unwrap_or_default();
            for param in params {
                self.run_merge("mapping.remove", json!({ "node": node, "param": param, "source": source }), "unmap");
            }
            self.session.close_merge();
            return;
        }
        if let Some(to) = self.canvas.wire.take() {
            self.run("edge.disconnect", json!({ "to": [to.0, to.1] }));
            return;
        }
        for node in std::mem::take(&mut self.canvas.selected) {
            self.run_merge("node.remove", json!({ "node": node }), "node.remove");
        }
        self.session.close_merge();
    }

    pub fn select_all_nodes(&mut self) {
        self.canvas.selected = self.session.active().map(|s| s.nodes.iter().map(|n| n.id.clone()).collect()).unwrap_or_default();
        self.canvas.wire = None;
    }
}

/// A .txt, .csv or .tsv's items for a Text List (a megabyte of text, [`velo_core::TEXT_LIST_ITEMS`]
/// items at most) and what to say about them, or why not.
fn read_items(path: &std::path::Path) -> Result<(Vec<String>, String), String> {
    match std::fs::metadata(path).map(|m| m.len()) {
        Ok(n) if n <= 1 << 20 => {}
        Ok(_) => return Err(tr!("more than a megabyte of text").to_string()),
        Err(e) => return Err(e.to_string()),
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut items = velo_core::file_items(&bytes, &path.extension().unwrap_or_default().to_string_lossy());
    if items.is_empty() {
        return Err(tr!("there are no words in it").to_string());
    }
    let (name, found, max) = (path.file_name().unwrap_or_default().to_string_lossy(), items.len(), velo_core::TEXT_LIST_ITEMS);
    items.truncate(max);
    let said = if found > max { tr!("The first {} of {} items from {}: a Text List takes {} at most", max, found, name, max) } else { tr!("{} items from {}", found, name) };
    Ok((items, said))
}

/// The output a new node gets wired from: a dropped wire's, else the one selected node's first.
fn append_source(session: &Session, selected: &[String], from: Option<&(String, u8)>) -> Option<(String, u8)> {
    if let Some(from) = from {
        return Some(from.clone());
    }
    let [one] = selected else { return None };
    let node = session.active()?.node(one)?;
    node_kind(&node.kind).filter(|k| !k.outputs.is_empty()).map(|_| (node.id.clone(), 0))
}

/// An empty scene says how to start: a key cap, painted (labels would take the canvas' clicks).
fn empty_state(painter: &Painter, t: &Theme, rect: Rect, shared: bool) {
    let c = rect.center() - vec2(0.0, 24.0);
    let mark = Rect::from_center_size(c - vec2(0.0, 72.0), vec2(72.0, 72.0));
    painter.image(widgets::brand(painter.ctx(), widgets::ICON_256), mark, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Theme::NO_TINT);
    let (title, how) = if shared { (tr!("No shared signals yet"), tr!("Press Tab to add a signal node: every scene can map its outputs.")) } else { (tr!("No nodes yet"), tr!("Press Tab to add one, or double-click anywhere.")) };
    painter.text(c - vec2(0.0, 10.0), Align2::CENTER_CENTER, title, t.body(), t.fg_text);
    painter.text(c + vec2(0.0, 10.0), Align2::CENTER_CENTER, how, t.body(), t.fg_muted);
    let galley = painter.layout_no_wrap("Tab".into(), Theme::mono(t.text_md), t.fg_text);
    let cap = Rect::from_center_size(c + vec2(0.0, 44.0), galley.size() + vec2(20.0, 10.0));
    painter.rect_filled(cap, CornerRadius::same(t.radius_sm), t.bg_control);
    painter.hline(cap.x_range(), cap.bottom() - 0.5, Stroke::new(1.0, t.bg_field));
    painter.galley(cap.center() - galley.size() / 2.0, galley, t.fg_text);
    // the motto (not translated: it's the name's companion)
    painter.text(cap.center() + vec2(0.0, 48.0), Align2::CENTER_CENTER, MOTTO, t.small(), t.fg_muted.gamma_multiply(0.7));
}

/// Velo's motto (README.md, docs/product.md §1).
pub const MOTTO: &str = "Sound shapes light.";

/// `VELO_DEMO_GRAPH`: fills the active scene, if empty, with a small believable patch (1) or a
/// stress graph of about `n` nodes in rows of ten (n > 1). Built with the operators, like a
/// user would; returns a node to select.
pub fn demo(session: &mut Session, n: usize) -> Option<String> {
    if session.active().is_none() {
        session.run("scene.add", json!({})).ok()?;
    }
    if !session.active()?.nodes.is_empty() {
        return None;
    }
    let (dx, dy) = (NODE_W + SPACING, NODE_H + 40.0);
    let mut ids = Vec::new();
    let mut add = |s: &mut Session, kind: &str, x: f32, y: f32| {
        let _ = s.run("node.add", json!({ "kind": kind, "pos": [x * dx, y * dy] }));
        ids.push(s.active().and_then(|c| c.nodes.last()).map(|n| n.id.clone()).unwrap_or_default());
    };
    let mut wires = Vec::new();
    if n <= 1 {
        let plan = [
            ("velo.noise", 0.0, 0.0),
            ("velo.kaleido", 1.0, 0.0),
            ("velo.color", 2.0, 0.0),
            ("velo.gradient", 0.0, 1.0),
            ("velo.shapes", 0.0, 2.0),
            ("velo.transform", 1.0, 2.0),
            ("velo.displace", 2.0, 1.5),
            ("velo.blend", 3.0, 0.75),
            ("velo.feedback", 4.0, 0.75),
            ("velo.output", 5.0, 0.75),
        ];
        for (kind, x, y) in plan {
            add(session, kind, x, y);
        }
        wires = vec![(0, 1, 0), (1, 2, 0), (2, 7, 0), (3, 6, 0), (4, 5, 0), (5, 6, 1), (6, 7, 1), (7, 8, 0), (8, 9, 0)];
    } else {
        // rows of ten: a generator, effects and blends, a layer stack or an output; extra
        // inputs come from the row above, so the graph stays a DAG with cross-links
        const ROW: [&str; 10] = ["", "velo.transform", "velo.blend", "velo.kaleido", "velo.displace", "velo.color", "velo.blend", "velo.blur", "velo.feedback", ""];
        const GENERATORS: [&str; 5] = ["velo.noise", "velo.gradient", "velo.shapes", "velo.shader", "velo.image"];
        for r in 0..n.div_ceil(10) {
            for (c, effect) in ROW.into_iter().enumerate() {
                let kind = match c {
                    0 => GENERATORS[r % 5],
                    9 if r % 2 == 0 => "velo.layers",
                    9 => "velo.output",
                    _ => effect,
                };
                add(session, kind, c as f32, r as f32);
                let i = r * 10 + c;
                if c > 0 {
                    wires.push((i - 1, i, 0));
                }
                if r > 0 {
                    match c {
                        2 | 4 | 6 => wires.push((i - 11, i, 1)),
                        9 if r % 2 == 0 => wires.extend([(i - 11, i, 1), (i - 13, i, 2), (i - 15, i, 3)]),
                        _ => {}
                    }
                }
            }
        }
    }
    for (a, b, port) in wires {
        let _ = session.run("edge.connect", json!({ "from": [ids[a], 0], "to": [ids[b], port] }));
    }
    ids.get(2).cloned()
}

/// `VELO_DEMO_SHADER=1|broken`: a scene of its own, "Shader": a Shader node on the template
/// (or with a typo on line 19) through Kaleido to the Output. Returns the Shader node.
pub fn demo_shader(session: &mut Session, broken: bool) -> Option<String> {
    session.run("scene.add", json!({ "name": "Shader" })).ok()?;
    let code = if broken { velo_engine::TEMPLATE.replace("g.time * speed", "g.tim * speed") } else { velo_engine::TEMPLATE.to_string() };
    let (dx, dy) = (NODE_W + SPACING, NODE_H + 40.0);
    let mut ids = Vec::new();
    for (i, kind) in [velo_core::SHADER, "velo.kaleido", "velo.output"].into_iter().enumerate() {
        let code = (i == 0).then_some(code.as_str());
        session.run("node.add", json!({ "kind": kind, "pos": [i as f32 * dx, dy * 0.5], "code": code })).ok()?;
        ids.push(session.active()?.nodes.last()?.id.clone());
    }
    for pair in ids.windows(2) {
        session.run("edge.connect", json!({ "from": [pair[0], 0], "to": [pair[1], 0] })).ok()?;
    }
    ids.into_iter().next()
}

/// `VELO_DEMO_SURFACES`: a scene with a Mapping laying three pictures on a box's three faces as a
/// projector in front of its corner sees them, its outlines on. Built with the operators; returns
/// the Mapping's id.
pub fn demo_surfaces(session: &mut Session) -> Option<String> {
    session.run("scene.add", json!({ "name": "Box" })).ok()?;
    let (dx, dy) = (NODE_W + SPACING, NODE_H + 40.0);
    let mut ids = Vec::new();
    for (kind, x, y) in [("velo.noise", 0.0, 0.0), ("velo.gradient", 0.0, 1.0), ("velo.shapes", 0.0, 2.0), (velo_core::MAPPING, 1.0, 1.0), ("velo.output", 2.0, 1.0)] {
        session.run("node.add", json!({ "kind": kind, "pos": [x * dx, y * dy] })).ok()?;
        ids.push(session.active()?.nodes.last()?.id.clone());
    }
    for (from, to, port) in [(0, 3, 0), (1, 3, 1), (2, 3, 2), (3, 4, 0)] {
        session.run("edge.connect", json!({ "from": [ids[from], 0], "to": [ids[to], port] })).ok()?;
    }
    // the top face, the left and the right, meeting at the box's near corner in the middle
    let faces = [
        ("top_1", [0.5, 0.18, 0.66, 0.34]),
        ("bottom_1", [0.34, 0.34, 0.5, 0.5]),
        ("top_2", [0.34, 0.34, 0.5, 0.5]),
        ("bottom_2", [0.34, 0.7, 0.5, 0.86]),
        ("top_3", [0.5, 0.5, 0.66, 0.34]),
        ("bottom_3", [0.5, 0.86, 0.66, 0.7]),
        ("outlines", [1.0, 0.0, 0.0, 0.0]),
    ];
    for (param, value) in faces {
        session.run("node.set_param", json!({ "node": ids[3], "param": param, "value": value })).ok()?;
    }
    Some(ids[3].clone())
}

/// `VELO_DEMO_SCENES`: a second scene, "Drop" (Shapes through Kaleido and Feedback, its zoom on
/// the kick), launched on 4 bars with an 8-beat crossfade. Built with the operators; returns its id.
pub fn demo_drop(session: &mut Session) -> Option<String> {
    session.run("scene.add", json!({ "name": "Drop" })).ok()?;
    // VELO_DEMO_TRANSITION=Wipe|Zoom|Glitch|Flash: launched with that instead (screenshots)
    let transition = std::env::var("VELO_DEMO_TRANSITION").unwrap_or_else(|_| "Crossfade".into());
    session.run("scene.set_launch", json!({ "quantize": "Bars4", "duration": 8, "transition": transition })).ok()?;
    let (dx, dy) = (NODE_W + SPACING, NODE_H + 40.0);
    let mut ids = Vec::new();
    for (i, kind) in ["velo.shapes", "velo.kaleido", "velo.feedback", "velo.color", "velo.output"].into_iter().enumerate() {
        session.run("node.add", json!({ "kind": kind, "pos": [i as f32 * dx, (i % 2) as f32 * dy * 0.5] })).ok()?;
        ids.push(session.active()?.nodes.last()?.id.clone());
    }
    for pair in ids.windows(2) {
        session.run("edge.connect", json!({ "from": [pair[0], 0], "to": [pair[1], 0] })).ok()?;
    }
    session.run("node.set_param", json!({ "node": ids[1], "param": "segments", "value": 8 })).ok()?;
    session.run("node.set_param", json!({ "node": ids[3], "param": "hue", "value": 0.35 })).ok()?;
    session.run("mapping.add", json!({ "node": ids[1], "param": "zoom", "source": "kick" })).ok()?;
    session.active_scene.clone()
}

/// `VELO_DEMO_MACROS`, on the demo patch: four named macros driving Kaleido, Color and Feedback,
/// three variations, a few controller bindings. Built with the operators; returns Kaleido's id.
pub fn demo_macros(session: &mut Session) -> Option<String> {
    let scene = session.active()?;
    let id = |kind: &str| scene.nodes.iter().find(|n| n.kind == kind).map(|n| n.id.clone());
    let (kaleido, color, feedback, noise) = (id("velo.kaleido")?, id("velo.color")?, id("velo.feedback")?, id("velo.noise")?);
    let targets = [(0, "Zoom", &kaleido, "zoom", 0.8, 2.6), (0, "Zoom", &noise, "scale", 2.0, 8.0), (1, "Hue", &color, "hue", -0.4, 0.4), (2, "Spin", &kaleido, "spin", -0.3, 0.3), (3, "Trails", &feedback, "decay", 0.8, 0.98)];
    for (index, name, node, param, min, max) in targets {
        session.run("macro.rename", json!({ "index": index, "name": name })).ok()?;
        session.run("macro.assign", json!({ "index": index, "node": node, "param": param, "min": min, "max": max })).ok()?;
    }
    for values in [[0.2, 0.5, 0.5, 0.3], [0.7, 0.2, 0.6, 0.8], [0.45, 0.85, 0.35, 0.6]] {
        for (index, value) in values.into_iter().enumerate() {
            session.run("macro.set", json!({ "index": index, "value": value })).ok()?;
        }
        session.run("variation.store", json!({})).ok()?;
    }
    session.run("variation.recall", json!({ "index": 1 })).ok()?;
    let midi = |msg: Value| json!({ "Midi": { "port": "Launch Control XL", "channel": 0, "msg": msg } });
    for (msg, target, behavior) in [
        (json!({ "Cc": 21 }), json!({ "Macro": 0 }), json!({ "Absolute": { "takeover": "Pickup" } })),
        (json!({ "Cc": 22 }), json!({ "Macro": 1 }), json!({ "Absolute": { "takeover": "Pickup" } })),
        (json!({ "Note": 36 }), json!({ "LaunchScene": 0 }), json!("Trigger")),
        (json!({ "Note": 41 }), json!({ "Variation": 0 }), json!("Trigger")),
        (json!({ "Note": 44 }), json!("Blackout"), json!("Toggle")),
    ] {
        session.run("binding.add", json!({ "control": midi(msg), "target": target, "behavior": behavior })).ok()?;
    }
    // and a key of the computer's keyboard as a pad: 3 flips Spin
    session.run("binding.add", json!({ "control": { "Key": "3" }, "target": { "Macro": 2 }, "behavior": "Toggle" })).ok()?;
    Some(kaleido)
}

/// Walk each direction separately so selecting a branch never lights unrelated siblings.
fn trace_paths(count: usize, roots: &[usize], links: &[(usize, usize)]) -> (Vec<bool>, Vec<bool>) {
    let walk = |reverse: bool| {
        let mut next = vec![Vec::new(); count];
        for &(from, to) in links {
            let (a, b) = if reverse { (to, from) } else { (from, to) };
            next[a].push(b);
        }
        let mut seen = vec![false; count];
        let mut stack = roots.to_vec();
        while let Some(i) = stack.pop() {
            if !std::mem::replace(&mut seen[i], true) {
                stack.extend_from_slice(&next[i]);
            }
        }
        seen
    };
    (walk(true), walk(false))
}

/// A node menu tab's icon: its group's (None is All).
fn group_icon(group: Option<&str>) -> &'static str {
    match group {
        None => icons::SQUARES_FOUR,
        Some("Generators") => icons::SPARKLE,
        Some("Effects") => icons::MAGIC_WAND,
        Some("Composite") => icons::INTERSECT,
        Some("Control") => icons::ARROWS_SPLIT,
        Some("Output") => icons::MONITOR,
        Some("Signals") => icons::BROADCAST,
        Some("Shared") => icons::LINK,
        _ => icons::FUNCTION,
    }
}

pub(crate) fn node_presentation(id: &str) -> Option<(&'static str, &'static str)> {
    use velo_core as v;
    Some(match id {
        "velo.noise" => (icons::CLOUD, "Cloudy noise that drifts: textures, smoke, fog."),
        "velo.gradient" => (icons::GRADIENT, "Two colors blended across the picture."),
        "velo.shapes" => (icons::SHAPES, "Rings, polygons or stars, repeated and turning."),
        "velo.waveform" => (icons::WAVEFORM, "The sound's wave or spectrum, drawn as a line."),
        v::SHADER => (icons::CODE, "A picture in WGSL: one of its presets (Plasma, Fire, Lasers…) or your own code, its knobs from its header."),
        v::IMAGE => (icons::IMAGE, "A picture, a GIF or a folder of frames from a file."),
        v::VIDEO => (icons::FILM_STRIP, "A movie from a file, looping."),
        v::LIVE => (icons::BROADCAST, "A live picture: an NDI source, a Spout sender or a camera, as it comes; or, in a layer on top, what plays under it."),
        v::MEDIA_LIST => (icons::IMAGES, "Pictures and movies in turn, streamed from disk: in order, at random or back and forth, on the beat."),
        v::AI_IMAGE => (icons::SPARKLE, "Pictures a model on this computer makes from your prompt, played in turn on the beat."),
        v::TEXT => (icons::TEXT_T, "Words set in a font, colored, sized and placed."),
        v::TEXT_LIST => (icons::LIST_BULLETS, "Lines of words one at a time: in order, at random or back and forth, on the beat."),
        v::PARTICLES => (icons::CONFETTI, "Thousands of glowing points or pictures of your own, thrown, pulled and stirred: map Kick onto Emission for bursts."),
        v::MESH => (icons::POLYGON, "A 3D model, a file or a built-in shape, drawn solid and lit, seen from a camera that turns round it; wire a picture into skin and the model wears it."),
        "velo.transform" => (icons::ARROWS_OUT_CARDINAL, "Moves, scales and turns what comes in."),
        "velo.kaleido" => (icons::FLOWER, "Mirrors what comes in into a kaleidoscope."),
        "velo.color" => (icons::PALETTE, "Brightness, contrast, hue, tint and more."),
        "velo.blur" => (icons::DROP, "Softens what comes in."),
        v::FEEDBACK => (icons::ARROWS_CLOCKWISE, "Mixes in its own last frame: trails and echoes."),
        "velo.displace" => (icons::WAVES, "Pushes the picture around by a second one, its map."),
        "velo.opacity" => (icons::CIRCLE_HALF, "How much of what comes in shows: fades it out, over black or what's under it."),
        "velo.levels" => (icons::CHART_BAR, "Black and white points, gamma and an S-curve, on every channel or one."),
        "velo.threshold" => (icons::CIRCLE_HALF_TILT, "Two colors, split where the picture crosses a level: masks and stencils."),
        "velo.edges" => (icons::POLYGON, "Lines where the picture changes, alone or over it."),
        "velo.channels" => (icons::SWATCHES, "Swaps, copies or splits the red, green, blue and alpha."),
        "velo.crop" => (icons::CROP, "Cuts the edges away: in place, stretched to fill or fitted."),
        "velo.polar" => (icons::TARGET, "Wraps the picture round its middle, or unrolls a round one."),
        "velo.uvmap" => (icons::MAP_TRIFOLD, "Shows the picture where a second one, its map, says: any warp."),
        "velo.lookup" => (icons::EYEDROPPER, "Recolors the picture by its brightness from a second one, its palette."),
        "velo.freeze" => (icons::SNOWFLAKE, "Holds the picture on a hit, or takes a frame every few beats."),
        "velo.timemachine" => (icons::HOURGLASS, "The picture as it was a few frames ago; with a map, each part as far back as the map is bright."),
        "velo.key" => (icons::SCISSORS, "Cuts a color, the dark or the bright out of the picture, to see through it."),
        "velo.lumablur" => (icons::DROP_HALF, "Blurs the picture as much as a second one, its map, is bright there."),
        v::SHADER_FX => (icons::CODE, "An effect in WGSL on what comes in: one of its presets (Glitch, VHS, LED Wall…) or your own code."),
        v::BLEND => (icons::CIRCLES_THREE, "Up to sixteen pictures in one: a blend mode, its intensity, a key for dark backgrounds."),
        "velo.layers" => (icons::STACK, "Up to eight pictures, each with its mode, opacity and order."),
        "velo.mask" => (icons::SELECTION_INVERSE, "Shows the picture where the mask is bright."),
        "velo.merge" => (icons::GIT_MERGE, "Up to four pictures as one's red, green, blue and alpha."),
        v::GRID => (icons::GRID_FOUR, "Up to eight pictures in a grid of cells."),
        v::MAPPING => (
            icons::FRAME_CORNERS,
            "Up to sixteen surfaces, quads and triangles, whose corners you place where the projector meets the thing: a box's faces, panels, windows. Each shows the picture wired into it, and they can chase and flash on the beat.",
        ),
        v::SWITCH => (icons::TOGGLE_RIGHT, "One of up to sixteen pictures at a time, picked by a value: cut, crossfaded, dissolved or wiped. Only the one it shows renders."),
        v::OUTPUT => (icons::PROJECTOR_SCREEN, "Where the scene's picture leaves: the preview, a display."),
        v::AUDIO => (icons::MICROPHONE, "The music as signals: its level, bands, hits and melody."),
        v::CLOCK => (icons::METRONOME, "The tempo as signals: a hit on every beat, a ramp through the bar."),
        v::BEAT_KICK => (icons::LIGHTNING, "A kick on every beat, as strong as the bass, none while the bass is low."),
        v::BAND => (icons::CHART_BAR, "How loud the music is between two frequencies: the acid line, the sub, the vocals."),
        v::SECTION => (icons::CONFETTI, "Where the music is in the track: 1 on drop, build, breakdown or chill while it lasts. Best in the shared signals."),
        v::LFO => (icons::WAVE_SINE, "A shape that repeats over a number of beats."),
        v::TIME => (icons::CLOCK, "A ramp or a wave over a number of seconds."),
        v::REMAP => (icons::ARROWS_DOWN_UP, "Brings a signal into the range you want, smoothed."),
        v::MATH => (icons::MATH_OPERATIONS, "Two signals made one: added, multiplied, the larger…"),
        v::GAIN => (icons::GAUGE, "Makes what comes in stronger: up to 16 times, never past 1."),
        v::ENVELOPE => (icons::WAVE_TRIANGLE, "A rise and a fall on each hit, or held while what comes in stays high."),
        v::COUNTER => (icons::HASH, "Steps on each hit, up, down or at random."),
        v::SEQUENCER => (icons::DOTS_NINE, "A value a step on each beat."),
        v::HOLD => (icons::PUSH_PIN, "On each hit, holds what comes in, or a random value."),
        v::TOGGLE => (icons::TOGGLE_LEFT, "Flips between 0 and 1 on each hit."),
        v::COMPARE => (icons::SCALES, "1 while what comes in is above (or below) a level."),
        v::TIMER => (icons::TIMER, "A hit every so many seconds, again and again."),
        v::RANDOM => (icons::DICE_FIVE, "A new random value every few beats or on each hit, gliding or not."),
        v::SMOOTH => (icons::CHART_LINE_UP, "Follows what comes in slowly: a glide or a lag, up and down apart."),
        v::QUANTIZE => (icons::STAIRS, "Snaps what comes in to a few even steps."),
        v::SPEED => (icons::SPEEDOMETER, "Goes round as fast as what comes in says: motion that speeds up and slows down, never jumps."),
        v::DELAY => (icons::CLOCK_COUNTER_CLOCKWISE, "What comes in, played back a few beats later."),
        v::SPRING => (icons::SPIRAL, "Follows what comes in on a spring: it overshoots and swings back."),
        v::SLOPE => (icons::TREND_UP, "How fast what comes in rises or falls: 1 for a sudden jump."),
        v::PROBE => (icons::CROSSHAIR, "A picture read as a number: its brightness or a channel, over all of it, a part or a point."),
        v::SHARED_IN => (icons::LINK, "A shared signal on this scene's canvas, wired to what it moves: the same in every scene, changed in one place."),
        _ => return None,
    })
}

/// What a node kind does, in a line, in English: the node menu shows it translated, agents read it
/// as it is.
pub fn node_about(id: &str) -> Option<&'static str> {
    node_presentation(id).map(|(_, about)| about)
}

/// An engine for a test, and its turn on the GPU, held as long as the test runs: several devices
/// driven at once can stall a driver (seen on Windows CI, a scene never going live).
#[cfg(test)]
fn test_engine() -> Option<(std::sync::MutexGuard<'static, ()>, velo_engine::Engine)> {
    static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let turn = GPU.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    velo_engine::Engine::start(None).inspect_err(|_| eprintln!("no GPU adapter here: skipped")).ok().map(|engine| (turn, engine))
}

#[cfg(test)]
fn until_scene<H>(h: &mut H, what: &str, scene: &str, app: fn(&H) -> &App, frame: fn(&mut H, Vec<egui::Event>)) {
    // (a CI runner's software GPU takes seconds to build a scene)
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while app(h).live.as_ref().unwrap().live_scene() != Some(scene) {
        assert!(std::time::Instant::now() < deadline, "{what} within 30 s: {}", app(h).live.as_ref().unwrap().mix_state());
        frame(h, Vec::new());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, RawInput};

    #[test]
    fn arranging_reads_left_to_right_without_overlaps() {
        let mut session = Session::default();
        // Pulse Rings: Shapes into Feedback into Output, and the kick and the snare moving them
        let rings = crate::templates::TEMPLATES.iter().find(|t| t.name == "Pulse Rings").unwrap();
        crate::templates::add(&mut session, rings, None).unwrap();
        let scene = session.active().unwrap().clone();
        let mut moved = scene.clone();
        for (id, to) in arrange(&scene).0 {
            moved.nodes.iter_mut().find(|n| n.id == id).unwrap().pos = to;
        }
        let x = |kind: &str| moved.nodes.iter().find(|n| n.kind == kind).map(|n| plane_rect(&moved, n, n.pos)).unwrap();
        assert!(x(velo_core::AUDIO).right() < x("velo.shapes").left(), "the signal before what it moves");
        assert!(x("velo.shapes").right() < x("velo.feedback").left() && x("velo.feedback").right() < x("velo.output").left(), "wired left to right");
        for (i, a) in moved.nodes.iter().enumerate() {
            for b in &moved.nodes[i + 1..] {
                assert!(!plane_room(&moved, a).intersects(plane_room(&moved, b)), "{} over {}", a.kind, b.kind);
            }
        }
        assert!(arrange(&moved).0.is_empty(), "arranged twice, nothing moves");
    }

    #[test]
    fn arranging_keeps_a_groups_nodes_together_in_a_frame_of_their_own() {
        // two chains into a Blend, framed across: each group holds the start of one and the end
        // of the other, so by columns alone the two frames would lie over each other
        let mut s = Session::default();
        s.run("scene.add", json!({})).unwrap();
        let mut add = |kind: &str| {
            s.run("node.add", json!({ "kind": kind })).unwrap();
            s.active().unwrap().nodes.last().unwrap().id.clone()
        };
        let [a1, a2, b1, b2, blend, lone, out] = ["velo.noise", "velo.blur", "velo.gradient", "velo.kaleido", "velo.blend", "velo.shapes", "velo.output"].map(&mut add);
        for (from, to, port) in [(&a1, &a2, 0), (&b1, &b2, 0), (&a2, &blend, 0), (&b2, &blend, 1), (&blend, &out, 0)] {
            s.run("edge.connect", json!({ "from": [from, 0], "to": [to, port] })).unwrap();
        }
        s.run("group.add", json!({ "nodes": [a1, b2], "name": "X" })).unwrap();
        s.run("group.add", json!({ "nodes": [b1, a2], "name": "Y" })).unwrap();
        let mut moved = s.active().unwrap().clone();
        for (id, to) in arrange(&moved.clone()).0 {
            moved.nodes.iter_mut().find(|n| n.id == id).unwrap().pos = to;
        }
        let room = |id: &str| plane_room(&moved, moved.node(id).unwrap());
        // a group's frame as the canvas draws it: round its nodes, its title on top
        let frames: Vec<Rect> = moved.groups.iter().map(|g| g.nodes.iter().map(|id| room(id)).reduce(Rect::union).unwrap().expand(GROUP_PAD)).map(|body| Rect::from_min_max(body.min - vec2(0.0, GROUP_TITLE), body.max)).collect();
        assert!(!frames[0].intersects(frames[1]), "one frame over the other: {frames:?}");
        for (g, frame) in moved.groups.iter().zip(&frames) {
            for n in moved.nodes.iter().filter(|n| !g.nodes.contains(&n.id)) {
                assert!(!frame.intersects(room(&n.id)), "{} in {}'s frame", n.name, g.name);
            }
        }
        for (i, a) in moved.nodes.iter().enumerate() {
            for b in &moved.nodes[i + 1..] {
                assert!(!room(&a.id).intersects(room(&b.id)), "{} over {}", a.name, b.name);
            }
        }
        assert!(room(&blend).right() < room(&out).left() && room(&lone).right() < room(&out).left(), "the Output last");
        assert!(arrange(&moved).0.is_empty(), "arranged twice, nothing moves");
    }

    #[test]
    fn a_trace_runs_level_upright_or_at_45_and_through_its_bends() {
        let (a, b) = (pos2(0.0, 0.0), pos2(300.0, 170.0));
        // on its own, through a bend, through a bundle's tie; forward, climbing, going back
        let bend = (pos2(120.0, -60.0), BEND_RUN);
        let tie = (pos2(200.0, 240.0), TIE_RUN);
        for (to, through) in [(b, vec![]), (b, vec![bend]), (b, vec![bend, tie]), (pos2(40.0, 400.0), vec![]), (pos2(-200.0, 90.0), vec![bend])] {
            let pts = traced(a, to, &through, 1.0);
            assert_eq!((pts[0], pts[pts.len() - 1]), (a, to));
            assert_eq!((pts[1].y, pts[pts.len() - 2].y), (a.y, to.y), "level out of the output and into the input");
            for pair in pts.windows(2) {
                let d = pair[1] - pair[0];
                assert!(d.x.abs() < 0.01 || d.y.abs() < 0.01 || (d.x.abs() - d.y.abs()).abs() < 0.01, "a run that's neither level, upright nor at 45°: {d:?} in {pts:?}");
            }
            for (p, run) in &through {
                assert!(pts.iter().any(|q| q.distance(*p) < 0.01) || *run > BEND_RUN, "it turns at its bend: {pts:?}");
                assert!(near_polyline(*p, &pts, 0.5), "through {p:?}: {pts:?}");
            }
        }
    }

    #[test]
    fn arranging_gives_a_cable_that_skips_a_column_a_lane_between_the_cards() {
        // Noise → Blur → Blend, and Noise straight into Blend's other input, past the Blur; a
        // Gradient feeds the Blur's column too, so there's a card either side of the lane
        let mut s = Session::default();
        s.run("scene.add", json!({})).unwrap();
        let mut add = |kind: &str| {
            s.run("node.add", json!({ "kind": kind })).unwrap();
            s.active().unwrap().nodes.last().unwrap().id.clone()
        };
        let [noise, blur, kaleido, blend, mix] = ["velo.noise", "velo.blur", "velo.kaleido", "velo.blend", "velo.blend"].map(&mut add);
        for (from, to, port) in [(&noise, &blur, 0), (&noise, &kaleido, 0), (&blur, &mix, 0), (&kaleido, &mix, 1), (&mix, &blend, 0), (&noise, &blend, 1)] {
            s.run("edge.connect", json!({ "from": [from, 0], "to": [to, port] })).unwrap();
        }
        let scene = s.active().unwrap().clone();
        let (moves, ties) = arrange(&scene);
        let mut moved = scene.clone();
        for (id, to) in moves {
            moved.nodes.iter_mut().find(|n| n.id == id).unwrap().pos = to;
        }
        // the long wire's lane: a tie into and out of each of the two columns it crosses
        let long = velo_core::Tie::wire(&(blend.clone(), 1));
        let lane: Vec<Pos2> = ties.iter().filter(|(_, cables)| cables.contains(&long)).map(|(at, _)| pos2(at[0], at[1])).collect();
        assert_eq!((lane.len(), ties.len()), (4, 4), "{ties:?}");
        let rooms: Vec<Rect> = moved.nodes.iter().map(|n| plane_room(&moved, n)).collect();
        for pair in lane.chunks(2) {
            assert_eq!(pair[0].y, pair[1].y, "level through the column");
            for r in &rooms {
                assert!(!r.expand(4.0).intersects(Rect::from_two_pos(pair[0], pair[1])), "the lane {pair:?} runs under a card {r:?}");
            }
        }
        // and as a trace the whole cable keeps off every card but its own two
        let (a, b) = plane_ends(&moved, &long, &|n| n.pos).unwrap();
        let mut through: Vec<(Pos2, f32)> = lane.iter().map(|p| (*p, BEND_RUN)).collect();
        through.sort_by(|p, q| p.0.x.total_cmp(&q.0.x));
        let pts = traced(a, b, &through, 1.0);
        for (n, r) in moved.nodes.iter().zip(&rooms).filter(|(n, _)| n.id != noise && n.id != blend) {
            for pair in pts.windows(2) {
                let steps = (pair[0].distance(pair[1]) / 4.0).ceil().max(1.0) as usize;
                assert!((0..=steps).all(|k| !r.contains(pair[0] + (pair[1] - pair[0]) * (k as f32 / steps as f32))), "the cable crosses {}", n.name);
            }
        }
    }

    #[test]
    fn bundles_tie_what_meets_and_only_once() {
        let mut session = Session::default();
        let bloom = crate::templates::TEMPLATES.iter().find(|t| t.name == "Kaleido Bloom").unwrap();
        crate::templates::add(&mut session, bloom, None).unwrap();
        let scene = session.active().unwrap().clone();
        let blend = scene.nodes.iter().find(|n| n.kind == "velo.blend").unwrap();
        let found = bundles(&scene, &|n| n.pos);
        let into_blend: Vec<_> = found.iter().filter(|(_, cables)| cables.iter().all(|c| c.starts_with(&blend.id))).collect();
        assert_eq!(into_blend.len(), 1, "Blend's two inputs, bundled");
        assert!(into_blend[0].0.x < plane_rect(&scene, blend, blend.pos).left(), "just before it");
        for (at, cables) in &found {
            session.run("tie.add", json!({ "pos": [at.x, at.y], "cables": cables })).unwrap();
        }
        assert!(bundles(session.active().unwrap(), &|n| n.pos).is_empty(), "tied once");
    }

    #[test]
    fn overview_traces_both_directions_without_sibling_branches() {
        let (up, down) = trace_paths(6, &[1], &[(0, 1), (1, 2), (2, 3), (3, 2), (4, 2), (0, 5)]);
        assert_eq!(up, [true, true, false, false, false, false]);
        assert_eq!(down, [false, true, true, true, false, false]);
    }

    #[test]
    fn the_camera_round_trips_and_zooms_about_the_pointer() {
        let (c, p) = (pos2(500.0, 400.0), pos2(640.0, 300.0));
        let cam = Camera { pan: vec2(30.0, -12.0), zoom: 0.8 };
        let g = cam.graph(c, p);
        assert!(cam.screen(c, g).distance(p) < 1e-3);
        let zoomed = cam.zoomed(c, p, 1.2);
        assert!((zoomed.zoom - 1.2).abs() < 1e-5);
        assert!(zoomed.screen(c, g).distance(p) < 1e-3, "the point under the pointer stays put");
        assert_eq!((step(1.0, true), step(1.0, false), step(0.7, true), step(8.0, true)), (2.0, 0.5, 1.0, MAX_ZOOM));
    }

    #[test]
    fn you_zoom_out_only_until_every_node_shows() {
        let view = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 700.0));
        let mut s = Session::default();
        assert_eq!(min_zoom(&Scene::default(), view), ZOOM_FLOOR, "an empty scene stops at the floor");
        demo(&mut s, 1);
        assert_eq!(min_zoom(s.active().unwrap(), view), ZOOM_FLOOR, "a small patch fits well before the floor");
        let mut s = Session::default();
        demo(&mut s, 200);
        let scene = s.active().unwrap();
        let min = min_zoom(scene, view);
        assert!(min < ZOOM_FLOOR && min > MIN_ZOOM, "{min}");
        // at that zoom, the view that fits everything is on screen
        let cam = fit(bounds(scene, None), view.center(), view, 1.0);
        assert!((cam.zoom - min).abs() < 1e-4);
        let b = bounds(scene, None).unwrap();
        assert!(view.expand(1.0).contains_rect(Rect::from_two_pos(cam.screen(view.center(), b.min), cam.screen(view.center(), b.max))));
    }

    #[test]
    fn a_bend_shows_on_its_cable_turned_or_straight() {
        // a corner: in from the left at 45°, out level to the right
        let corner = [pos2(0.0, 100.0), pos2(100.0, 0.0), pos2(200.0, 0.0)];
        assert!(nearest(&corner, pos2(100.0, 1.0), 14.0).is_some_and(|at| at.distance(pos2(100.0, 0.0)) < 1.0));
        // the middle of a straight run: on it too
        let level = [pos2(0.0, 0.0), pos2(200.0, 0.0)];
        assert_eq!(nearest(&level, pos2(100.0, 2.0), 14.0), Some(pos2(100.0, 0.0)));
        // a curve passed smoothly: on it
        let curve = bezier(pos2(0.0, 0.0), pos2(400.0, 120.0), 1.0);
        assert!(nearest(&curve, along(&curve, 0.5), 14.0).is_some());
        // a tie off the cable (it's elsewhere): none
        assert_eq!(nearest(&corner, pos2(100.0, 60.0), 14.0), None);
    }

    #[test]
    fn wires_are_found_near_their_curve() {
        let pts = bezier(pos2(0.0, 0.0), pos2(200.0, 100.0), 1.0);
        assert_eq!((pts[0], *pts.last().unwrap()), (pos2(0.0, 0.0), pos2(200.0, 100.0)));
        assert!(near_polyline(pos2(100.0, 50.0), &pts, WIRE_REACH), "the middle of an S-curve is its center");
        assert!(!near_polyline(pos2(100.0, 0.0), &pts, WIRE_REACH));
        // the light that runs along a wire: by length, not by point count
        let bend = [pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0)];
        assert_eq!(along(&bend, 0.75), pos2(10.0, 5.0));
        assert_eq!((along(&bend, -1.0), along(&bend, 2.0)), (pos2(0.0, 0.0), pos2(10.0, 10.0)));
    }

    #[test]
    fn demo_graphs_build_through_the_operators() {
        let mut s = Session::default();
        demo(&mut s, 1).unwrap();
        let scene = s.active().unwrap();
        assert_eq!((scene.nodes.len(), scene.edges.len()), (10, 9), "every planned wire is legal");
        demo_macros(&mut s).expect("the macros demo builds on it");
        assert_eq!((s.active().unwrap().variations.len(), s.project.bindings.len()), (3, 6));
        let mut s = Session::default();
        demo(&mut s, 200);
        let scene = s.active().unwrap();
        assert_eq!(scene.nodes.len(), 200);
        assert!(scene.edges.len() >= 250, "{} wires", scene.edges.len());
        assert!(demo(&mut s, 1).is_none(), "a scene with nodes is left alone");
    }

    // ---- the real UI, headless: synthetic pointer and keys through App::draw ----

    const SCREEN: Vec2 = vec2(1280.0, 800.0);
    const NONE: Modifiers = Modifiers::NONE;
    #[test]
    fn several_files_dropped_at_once_are_a_media_list() {
        let mut app = App::for_tests();
        app.run("scene.add", json!({}));
        app.run("node.add", json!({ "kind": velo_core::OUTPUT, "pos": [0.0, 0.0] }));
        let files: Vec<std::path::PathBuf> = ["a.png", "b.png", "c.mp4"].iter().map(|f| std::env::temp_dir().join(f)).collect();
        app.import_media_set(&files);
        let s = app.session.active().unwrap();
        let list = s.nodes.iter().find(|n| n.kind == velo_core::MEDIA_LIST).unwrap();
        let names: Vec<String> = velo_core::media_list(list).iter().map(|p| std::path::Path::new(p).file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["a.png", "b.png", "c.mp4"], "the files in the order dropped");
        let out = s.nodes.iter().find(|n| n.kind == velo_core::OUTPUT).unwrap();
        assert_eq!(s.wire_into(&out.id, 0).map(|e| e.from.0.as_str()), Some(list.id.as_str()));
        // one step to undo
        app.run("edit.undo", json!({}));
        assert_eq!(app.session.active().unwrap().nodes.len(), 1);
    }

    /// What a Cmd (macOS) or Ctrl chord carries from egui-winit.
    const CMD: Modifiers = if cfg!(target_os = "macos") { Modifiers { mac_cmd: true, command: true, ..Modifiers::NONE } } else { Modifiers { ctrl: true, command: true, ..Modifiers::NONE } };

    struct Harness {
        ctx: egui::Context,
        app: App,
        time: f64,
        /// Held down, as the window reports them with every frame.
        modifiers: Modifiers,
        /// The last frame's accessibility tree, once `ctx.enable_accesskit()` is on: where
        /// widgets are, by their names.
        access: Option<egui::accesskit::TreeUpdate>,
    }

    impl Harness {
        /// A scene with Noise, Blur and Output in a row, unwired, seen at 100 % with the plane's
        /// origin at the canvas' center.
        fn new() -> Self {
            let ctx = egui::Context::default();
            crate::theme::install_fonts(&ctx);
            let mut app = App::for_tests();
            app.theme.apply(&ctx);
            app.run("scene.add", json!({}));
            for (kind, x) in [("velo.noise", -340.0), ("velo.blur", -100.0), ("velo.output", 140.0)] {
                app.run("node.add", json!({ "kind": kind, "pos": [x, -100.0] }));
            }
            let mut h = Self { ctx, app, time: 0.0, modifiers: NONE, access: None };
            h.frame(Vec::new());
            h.frame(Vec::new());
            let scene = h.scene().id.clone();
            h.app.canvas.cameras.insert(scene, Camera::default());
            h.frame(Vec::new());
            h
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 1.0 / 60.0;
            let events = std::iter::once(Event::ModifiersChanged(self.modifiers)).chain(events).collect();
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)), time: Some(self.time), events, ..Default::default() };
            let (ctx, app) = (&self.ctx, &mut self.app);
            // nothing renders it: the font atlas' uploads go nowhere
            let mut out = ctx.run_ui(input, |ui| app.draw(ui));
            self.access = out.platform_output.accesskit_update.take();
            out.drop_without_applying_deltas();
        }

        /// The window's close button: the commands the app sent back to the window.
        fn close_window(&mut self) -> Vec<egui::ViewportCommand> {
            self.time += 1.0 / 60.0;
            let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)), time: Some(self.time), ..Default::default() };
            input.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
            let (ctx, app) = (&self.ctx, &mut self.app);
            let mut out = ctx.run_ui(input, |ui| app.draw(ui));
            let commands = out.viewport_output.remove(&egui::ViewportId::ROOT).map(|v| v.commands).unwrap_or_default();
            out.drop_without_applying_deltas();
            commands
        }

        /// Where the widget named `label` was last frame.
        fn widget(&self, label: &str) -> Option<Rect> {
            // a plain label's text is its value, not its name
            let (_, node) = self.access.as_ref()?.nodes.iter().find(|(_, n)| n.label() == Some(label) || (n.role() == egui::Role::Label && n.value() == Some(label)))?;
            let b = node.bounds()?;
            Some(Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32)))
        }

        fn key_at(&mut self, key: Key, physical: Key, modifiers: Modifiers) {
            self.modifiers = modifiers;
            for pressed in [true, false] {
                self.frame(vec![Event::Key { key, physical_key: Some(physical), pressed, repeat: false, modifiers }]);
            }
            self.modifiers = NONE;
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            self.key_at(key, key, modifiers);
        }

        fn text(&mut self, text: &str) {
            self.frame(vec![Event::Text(text.into())]);
        }

        fn move_to(&mut self, p: Pos2) {
            self.frame(vec![Event::PointerMoved(p)]);
        }

        fn button(&mut self, p: Pos2, pressed: bool, modifiers: Modifiers) {
            self.modifiers = modifiers;
            self.frame(vec![Event::PointerMoved(p), Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers }]);
            self.modifiers = NONE;
        }

        fn click_with(&mut self, p: Pos2, modifiers: Modifiers) {
            self.move_to(p);
            self.button(p, true, modifiers);
            self.button(p, false, modifiers);
        }

        fn click(&mut self, p: Pos2) {
            self.click_with(p, NONE);
        }

        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.move_to(from);
            self.button(from, true, NONE);
            for k in 1..=8 {
                self.move_to(from + (to - from) * k as f32 / 8.0);
            }
            self.button(to, false, NONE);
            self.frame(Vec::new());
        }

        fn scene(&self) -> &Scene {
            self.app.session.active().unwrap()
        }

        fn id(&self, i: usize) -> String {
            self.scene().nodes[i].id.clone()
        }

        fn cam(&self) -> Camera {
            self.app.canvas.cameras[&self.scene().id]
        }

        /// The canvas: the window under the top bar and over the status bar.
        fn center() -> Pos2 {
            Rect::from_min_max(pos2(0.0, Theme::dark().bar_h), pos2(SCREEN.x, SCREEN.y - 24.0)).center()
        }

        fn node_at(&self, i: usize) -> Rect {
            node_rect(&self.cam(), Self::center(), self.scene().nodes[i].pos)
        }

        fn port_at(&self, i: usize, port: u8, output: bool) -> Pos2 {
            let n = &self.scene().nodes[i];
            let count = if output { node_kind(&n.kind).unwrap().outputs.len() } else { velo_core::inputs_shown(self.scene(), n) };
            port_pos(&n.kind, self.node_at(i), self.cam().zoom, count, port, output)
        }

        fn wires(&self) -> Vec<(String, String, u8)> {
            self.scene().edges.iter().map(|e| (e.from.0.clone(), e.to.0.clone(), e.to.1)).collect()
        }
    }

    #[test]
    fn a_fitted_view_fits_again_when_the_canvas_changes_size_until_it_is_panned() {
        let mut h = Harness::new();
        let scene = h.scene().id.clone();
        // a frame of a window of another size (Harness::frame's is always SCREEN)
        fn frame(h: &mut Harness, screen: Vec2, events: Vec<Event>) {
            h.time += 1.0 / 60.0;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)), time: Some(h.time), events, ..Default::default() };
            let (ctx, app) = (&h.ctx, &mut h.app);
            ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
        }
        // every node inside the canvas between the panels (`_screen`: the window it was drawn in)
        let shown_with = |h: &Harness, cam: &Camera| {
            let canvas = h.app.center_rect.expect("the canvas was drawn");
            h.scene().nodes.iter().all(|n| canvas.contains_rect(node_rect(cam, canvas.center(), n.pos)))
        };
        let shown = |h: &Harness, _screen: Vec2| shown_with(h, &h.cam());
        let small = vec2(560.0, 400.0);
        // a scene just opened has no view of its own: it's fitted
        h.app.canvas.cameras.remove(&scene);
        for _ in 0..3 {
            frame(&mut h, SCREEN, Vec::new());
        }
        let wide = h.cam();
        assert!(shown(&h, SCREEN));
        // the window shrinks right after: fitted again, where the nodes had been left off it
        for _ in 0..3 {
            frame(&mut h, small, Vec::new());
        }
        assert!(h.cam() != wide && shown(&h, small), "fitted to the smaller canvas");
        assert!(!shown_with(&h, &wide));
        // moving a node is no reason to: the view stays under the hand
        let fitted = h.cam();
        let id = h.id(0);
        // far enough to be off however far out a narrow canvas between the panels is fitted
        h.app.run("node.move", json!({ "node": id, "pos": [-4000.0, -100.0] }));
        frame(&mut h, small, Vec::new());
        assert!(h.cam() == fitted, "the view stays");
        assert!(!shown(&h, small), "the moved node off it");
        // panned, the view is the user's: the window growing back leaves it alone
        // the canvas' middle: its bottom has the toolbar, its corner the preview
        let at = h.app.center_rect.expect("the canvas was drawn").center();
        frame(&mut h, small, vec![Event::PointerMoved(at)]);
        frame(&mut h, small, vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -40.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Trackpad, modifiers: NONE }]);
        for _ in 0..30 {
            frame(&mut h, small, Vec::new());
        }
        let panned = h.cam();
        assert!(panned.pan.y < fitted.pan.y - 10.0, "scrolled: {:?} → {:?}", fitted.pan, panned.pan);
        for _ in 0..3 {
            frame(&mut h, SCREEN, Vec::new());
        }
        assert!(h.cam() == panned, "a panned view is kept");
    }

    #[test]
    fn a_signal_dragged_onto_a_card_opens_a_jack_and_plugs_in() {
        let mut h = Harness::new();
        // clear of the toolbar along the canvas' foot
        h.app.run("node.add", json!({ "kind": velo_core::LFO, "pos": [-340.0, 60.0] }));
        h.frame(Vec::new());
        let (lfo, noise) = (h.scene().nodes.len() - 1, h.id(0));
        let (from, to) = (h.port_at(lfo, 0, true), h.node_at(0).center());
        h.move_to(from);
        h.button(from, true, NONE);
        for k in 1..=10 {
            h.move_to(from + (to - from) * k as f32 / 10.0);
        }
        for _ in 0..30 {
            h.move_to(to);
        }
        assert!(h.app.canvas.slots.get(&noise).is_some_and(|open| *open > 0.9), "a slot slid out of the card's foot");
        h.button(to, false, NONE);
        h.frame(Vec::new());
        assert_eq!(h.app.canvas.pick.as_ref().map(|p| p.1.as_str()), Some(noise.as_str()), "let go on it, its values to pick from");
        h.key(Key::Enter, NONE);
        h.frame(Vec::new());
        let moved = &h.scene().nodes[0].mappings;
        assert_eq!(moved.len(), 1, "the first value is moved by the LFO");
        assert_eq!(jacks(&h.scene().nodes[0]).len(), 1, "a jack for it");
        assert!(h.app.canvas.slots.get(&noise).is_none_or(|open| *open == 0.0), "the jack took the slot's place");
    }

    #[test]
    fn a_signals_cable_pulled_off_onto_nothing_unplugs() {
        let mut h = Harness::new();
        h.app.run("node.add", json!({ "kind": velo_core::LFO, "pos": [-340.0, 160.0] }));
        let (lfo, blur) = (h.scene().nodes.len() - 1, h.id(1));
        h.app.run("mapping.add", json!({ "node": blur, "param": "radius", "source": format!("{}/0", h.id(lfo)) }));
        h.frame(Vec::new());
        assert_eq!(h.scene().nodes[1].mappings.len(), 1);
        // the cable's middle (its curve's, between the LFO's output and the Blur's jack)
        let socket = jack_socket(Rect::from_min_size(h.node_at(1).left_bottom(), vec2(NODE_W, 0.0)), 1.0, 0);
        let mid = h.port_at(lfo, 0, true).lerp(socket, 0.5);
        h.drag(mid, mid + vec2(0.0, 220.0));
        assert!(h.scene().nodes[1].mappings.is_empty(), "let go of nowhere, it's gone");
        h.app.run("edit.undo", json!({}));
        assert_eq!(h.scene().nodes[1].mappings.len(), 1, "one step brings it back");
    }

    #[test]
    fn a_split_canvas_keeps_the_inspector_beside_the_nodes_or_floats_it() {
        let mut h = Harness::new();
        h.app.canvas.selected = vec![h.id(0)];
        h.ctx.enable_accesskit();
        h.app.command("app.split");
        for _ in 0..3 {
            h.frame(Vec::new());
        }
        let (center, nodes) = (h.app.center_rect.unwrap(), h.app.canvas.view.unwrap());
        let scale = h.widget("Scale").expect("the inspector, docked by the nodes");
        assert!(nodes.right() < scale.left() && scale.right() < center.right() - center.width() * 0.3, "nodes | inspector | picture: {nodes:?} {scale:?} {center:?}");
        // floating: its own window, the nodes take the inspector's room back
        h.app.command("app.float_inspector");
        for _ in 0..3 {
            h.frame(Vec::new());
        }
        assert!(h.widget("Scale").is_some() && h.app.canvas.view.unwrap().width() > nodes.width());
        // dragged by its bar (beside its title), it goes where it's dragged
        let (window, before) = (h.widget("inspector").expect("its window"), h.widget("Scale").unwrap());
        let grab = window.left_top() + vec2(120.0, 16.0);
        h.drag(grab, grab + vec2(-120.0, -60.0));
        h.frame(Vec::new());
        let after = h.widget("Scale").unwrap();
        assert!((after.min - before.min - vec2(-120.0, -60.0)).length() < 2.0, "{before:?} → {after:?}");
        h.app.command("app.split");
        h.app.command("app.split");
        assert!(h.app.settings.split == crate::Split::Off, "right, bottom, off");
    }

    #[test]
    fn a_card_lists_its_outputs_but_the_hidden_unless_in_use() {
        let mut s = Session::default();
        s.run("scene.add", json!({})).unwrap();
        s.run("node.add", json!({ "kind": "velo.kaleido" })).unwrap();
        let kaleido = s.active().unwrap().nodes[0].id.clone();
        // the kick, mapped: an Audio In added for it
        s.run("mapping.add", json!({ "node": kaleido, "param": "zoom", "source": "kick" })).unwrap();
        let audio = s.active().unwrap().nodes[1].id.clone();
        assert_eq!(rows(s.active().unwrap(), &s.active().unwrap().nodes[1]), Some(vec![0, 1, 2, 3, 4]), "at first level, bass, mid and high, and the kick in use");
        s.run("node.set_param", json!({ "node": audio, "param": "hidden", "value": 0b1111_1110 })).unwrap();
        assert_eq!(rows(s.active().unwrap(), &s.active().unwrap().nodes[1]), Some(vec![0, 4]), "level, and the kick in use");
        assert_eq!(rows(s.active().unwrap(), &s.active().unwrap().nodes[0]), None, "a picture node has a viewer");
    }

    #[test]
    fn a_single_or_double_click_on_a_slider_types_a_value() {
        for dropdown in [false, true] {
            click_types(dropdown, 1);
            click_types(dropdown, 2);
        }
    }

    /// In the inspector, or in the node's parameters dropped down on the canvas.
    fn click_types(dropdown: bool, clicks: usize) {
        let mut h = Harness::new();
        h.app.canvas.selected = vec![h.id(0)];
        if dropdown {
            h.app.settings.panels.inspector = false;
            h.app.canvas.props = Some(h.id(0));
        }
        h.ctx.enable_accesskit();
        h.frame(Vec::new());
        h.frame(Vec::new());
        let scale = h.widget("Scale").expect("the noise's Scale slider");
        h.move_to(scale.center());
        for _ in 0..clicks {
            h.button(scale.center(), true, NONE);
            h.button(scale.center(), false, NONE);
        }
        h.frame(Vec::new());
        assert!(h.ctx.text_edit_focused(), "the value's field has the keyboard (dropdown: {dropdown})");
        // the caret at the end: what's typed goes after the shown value, erased first
        for _ in 0..8 {
            h.key(Key::Backspace, NONE);
        }
        h.text("7.5");
        h.key(Key::Enter, NONE);
        assert_eq!(h.scene().nodes[0].params.get("scale").map(|v| v[0]), Some(7.5), "dropdown: {dropdown}");
        assert!(!h.ctx.text_edit_focused());
    }

    #[test]
    fn a_source_dropped_on_a_slider_maps_it_and_alt_drag_sets_its_amount() {
        let mut h = Harness::new();
        h.app.canvas.selected = vec![h.id(0)];
        h.ctx.enable_accesskit();
        h.frame(Vec::new());
        let scale = h.widget("Scale").expect("the noise's Scale slider in the inspector");
        let maps = |h: &Harness| h.scene().nodes[0].mappings.iter().map(|m| (m.param.clone(), m.source.clone(), m.amount)).collect::<Vec<_>>();
        // a Kick chip released over the slider
        for _ in 0..2 {
            egui::DragAndDrop::set_payload(&h.ctx, crate::widgets::SourceDrag("kick".into(), "Kick".into()));
            h.move_to(scale.center());
            h.button(scale.center(), false, NONE);
        }
        // from the scene's Audio In, added for it
        let audio = h.scene().nodes.iter().find(|n| n.kind == velo_core::AUDIO).map(|n| n.id.clone()).expect("an Audio In");
        assert_eq!(maps(&h), [("scale".to_string(), format!("{audio}/4"), 0.5)], "dropped twice, mapped once");
        // Alt-drag right: more amount, one undo step
        h.frame(Vec::new());
        let scale = h.widget("Scale").unwrap();
        let from = pos2(scale.center().x, scale.bottom() - 30.0);
        h.modifiers = Modifiers::ALT;
        h.move_to(from);
        h.button(from, true, Modifiers::ALT);
        h.modifiers = Modifiers::ALT;
        for k in 1..=6 {
            h.move_to(from + vec2(10.0 * k as f32, 0.0));
        }
        h.button(from + vec2(60.0, 0.0), false, Modifiers::ALT);
        h.modifiers = NONE;
        let amount = maps(&h)[0].2;
        assert!(amount > 0.6, "Alt-drag raised the amount: {amount}");
        assert_eq!(h.scene().nodes[0].params.get("scale"), None, "and left the base value alone");
        h.app.run("edit.undo", json!({}));
        assert_eq!(maps(&h)[0].2, 0.5);
        h.app.run("edit.undo", json!({}));
        assert!(maps(&h).is_empty());
    }

    #[test]
    fn the_shared_signals_open_from_the_rail_and_any_scene_maps_them() {
        let mut h = Harness::new();
        let scene = h.app.session.active_scene.clone().unwrap();
        h.app.run("node.add", json!({ "scene": velo_core::SHARED, "kind": velo_core::BEAT_KICK, "name": "Pump" }));
        let kick = h.app.session.project.shared.nodes[0].id.clone();
        h.ctx.enable_accesskit();
        h.frame(Vec::new());
        // one entry on top of the scenes, never launched: a click opens its canvas
        let row = h.widget("Shared signals").expect("the shared signals in the scenes rail");
        h.move_to(row.center());
        h.button(row.center(), true, NONE);
        h.button(row.center(), false, NONE);
        h.frame(Vec::new());
        assert_eq!(h.app.session.active_scene.as_deref(), Some(velo_core::SHARED));
        assert_eq!(h.scene().nodes.len(), 1, "its canvas shows its own nodes");
        // back in the scene, its Pump dragged from the deck onto Scale maps it, marked as shared
        h.app.run("scene.select", json!({ "scene": scene }));
        h.frame(Vec::new());
        h.app.canvas.selected = vec![h.id(0)];
        h.frame(Vec::new());
        let scale = h.widget("Scale").expect("the noise's Scale slider in the inspector");
        egui::DragAndDrop::set_payload(&h.ctx, crate::widgets::SourceDrag(velo_core::shared_key(&kick, 0), "Pump".into()));
        h.move_to(scale.center());
        h.button(scale.center(), false, NONE);
        h.frame(Vec::new());
        assert_eq!(h.scene().nodes[0].mappings[0].source, velo_core::shared_key(&kick, 0));
        assert_eq!(h.scene().nodes.len(), 3, "nothing added to the scene for it");
        let label = crate::mapping_source(&h.app.session.project, h.scene(), &velo_core::shared_key(&kick, 0));
        assert!(label.starts_with(crate::icons::BROADCAST) && label.ends_with("Pump"), "{label}");
        assert_eq!(jacks(&h.scene().nodes[0]).len(), 1, "a jack on its card");
        h.app.run("edit.undo", json!({}));
        assert!(h.scene().nodes[0].mappings.is_empty());
    }

    #[test]
    fn a_shared_signal_sits_on_a_scenes_canvas_linked_and_locked_until_edit_here() {
        let mut h = Harness::new();
        // a Smooth of the scene, shared: a linked node stands where it was
        h.app.run("node.add", json!({ "kind": velo_core::SMOOTH, "name": "Pump", "pos": [0, 400] }));
        let smooth = h.scene().nodes.last().unwrap().id.clone();
        h.app.run("node.share", json!({ "nodes": [smooth] }));
        let link = h.scene().nodes.last().unwrap().clone();
        assert_eq!((link.kind.as_str(), link.name.as_str(), link.link.clone()), (velo_core::SHARED_IN, "Pump", Some(velo_core::shared_key(&smooth, 0))));
        assert!(h.app.session.project.shared.node(&smooth).is_some());
        // selected: the shared Smooth's settings in its inspector, locked until Edit here is on
        h.app.canvas.selected = vec![link.id.clone()];
        h.ctx.enable_accesskit();
        h.frame(Vec::new());
        h.frame(Vec::new());
        let switch = h.widget("Edit here").expect("the lock in the Shared node's inspector");
        assert!(!h.app.canvas.unlocked.contains(&smooth), "locked to start with");
        h.click(switch.center());
        assert!(h.app.canvas.unlocked.contains(&smooth), "unlocked for the session");
        // a setting changed from the scene lands in the shared signals, where every scene reads it
        h.app.run("node.set_param", json!({ "node": smooth, "param": "rise_ms", "value": 50.0 }));
        assert_eq!(h.app.session.project.shared.node(&smooth).unwrap().params["rise_ms"][0], 50.0);
        // the node menu lists it under Shared: picked, another node linked to it
        h.app.canvas.selected.clear();
        h.app.canvas.menu = Some(Menu::new(pos2(600.0, 400.0), None, None, None));
        h.frame(Vec::new());
        h.text("pump");
        h.key(Key::Enter, NONE);
        let added = h.scene().nodes.last().unwrap();
        assert_eq!((added.name.as_str(), added.link.clone()), ("Pump 2", Some(velo_core::shared_key(&smooth, 0))));
        assert!(added.id != link.id && h.app.canvas.menu.is_none());
    }

    #[test]
    fn a_dropped_csv_becomes_a_text_list_into_the_free_output_in_one_step() {
        let mut h = Harness::new();
        let path = std::env::temp_dir().join(format!("velo-credits-{}.csv", std::process::id()));
        std::fs::write(&path, "Nome;Ruolo\nAda;DJ\n").unwrap();
        h.app.import_text_list(&path);
        std::fs::remove_file(&path).unwrap();
        let s = h.scene();
        let list = s.nodes.iter().find(|n| n.kind == velo_core::TEXT_LIST).expect("a Text List");
        assert_eq!(velo_core::text_items(list.text.as_deref().unwrap()), ["Nome\nRuolo", "Ada\nDJ"]);
        assert!(list.name.starts_with("velo-credits"));
        let out = s.nodes.iter().find(|n| n.kind == velo_core::OUTPUT).unwrap();
        assert_eq!(s.wire_into(&out.id, 0).map(|e| e.from.0.as_str()), Some(list.id.as_str()));
        h.app.run("edit.undo", json!({}));
        assert!(h.scene().nodes.iter().all(|n| n.kind != velo_core::TEXT_LIST), "one step to undo the drop");
        // a longer file: its first items
        let path = path.with_extension("txt");
        std::fs::write(&path, (1..=300).map(|i| format!("Line {i}\n")).collect::<String>()).unwrap();
        h.app.import_text_list(&path);
        std::fs::remove_file(&path).unwrap();
        let words = h.scene().nodes.iter().find(|n| n.kind == velo_core::TEXT_LIST).and_then(|n| n.text.clone()).unwrap();
        assert_eq!(velo_core::text_items(&words).len(), velo_core::TEXT_LIST_ITEMS);
    }

    #[test]
    fn a_scene_card_dragged_below_the_last_moves_there_and_a_click_still_selects() {
        let mut h = Harness::new();
        for name in ["B", "C"] {
            h.app.run("scene.add", json!({ "name": name }));
        }
        h.ctx.enable_accesskit();
        h.frame(Vec::new());
        let names = |h: &Harness| h.app.session.project.scenes.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        let (first, last) = (h.widget("Scene 1").expect("the first card"), h.widget("C").expect("the last card"));
        h.move_to(first.center());
        h.button(first.center(), true, NONE);
        let to = pos2(first.center().x, last.bottom() - 4.0);
        for k in 1..=8 {
            h.move_to(first.center().lerp(to, k as f32 / 8.0));
        }
        h.button(to, false, NONE);
        assert_eq!(names(&h), ["B", "C", "Scene 1"]);
        h.app.run("edit.undo", json!({}));
        assert_eq!(names(&h), ["Scene 1", "B", "C"], "one step to undo");
        h.frame(Vec::new());
        h.click(h.widget("B").expect("B's card").center());
        assert_eq!(h.app.session.active().map(|s| s.name.as_str()), Some("B"));
    }

    #[test]
    fn a_mappings_editor_adds_moves_and_removes_its_surfaces_each_in_an_undo_step() {
        use velo_core::Surface::{Quad, Triangle};
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        h.app.run("node.add", json!({ "kind": velo_core::MAPPING, "pos": [140.0, 100.0] }));
        let map = h.id(3);
        h.app.canvas.mapping_editor = Some(map.clone());
        let settle = |h: &mut Harness| (0..3).for_each(|_| h.frame(Vec::new()));
        settle(&mut h);
        let there = |h: &Harness| (0..velo_core::SURFACES).filter_map(|n| velo_core::surface(h.scene(), h.scene().node(&map).unwrap(), n)).collect::<Vec<_>>();
        let top = |h: &Harness, n: usize| h.scene().node(&map).unwrap().params.get(&format!("top_{n}")).copied();
        assert!(there(&h).is_empty(), "nothing wired, nothing added");
        // added in the editor: a quad, then a triangle, its top in the middle of a quad's top edge
        for button in ["New quad", "New triangle"] {
            h.click(h.widget(button).expect("the editor's buttons").center());
            settle(&mut h);
        }
        assert_eq!(there(&h), [Quad, Triangle]);
        assert_eq!(top(&h, 2).map(|v| [v[0], v[1]]), Some([0.375, 0.04]));
        assert_eq!(h.app.canvas.mapping, (1, None), "the new one is picked");
        // one step takes the triangle away whole, and brings it back
        h.app.run("edit.undo", json!({}));
        assert_eq!((there(&h), top(&h, 2)), (vec![Quad], None));
        h.app.run("edit.redo", json!({}));
        settle(&mut h);
        // a corner dragged on the map: surface 1's top-left, the whole drag one step
        let m = h.widget("Surfaces").expect("the editor's map");
        let at = |q: [f32; 2]| m.min + vec2(q[0], q[1]) * m.size();
        h.drag(at([0.02, 0.04]), at([0.1, 0.3]));
        let v = top(&h, 1).expect("moved");
        assert!((v[0] - 0.1).abs() < 0.02 && (v[1] - 0.3).abs() < 0.02 && v[2..] == [0.23, 0.04], "{v:?}");
        assert_eq!(h.app.canvas.mapping, (0, Some(0)));
        h.app.run("edit.undo", json!({}));
        assert_eq!(top(&h, 1), None, "back where it started");
        settle(&mut h);
        // removed by its row's button, and back with one undo
        h.click(h.widget("Remove surface 2").expect("its row's button").center());
        settle(&mut h);
        assert_eq!(there(&h), [Quad]);
        h.app.run("edit.undo", json!({}));
        assert_eq!(there(&h), [Quad, Triangle]);
        // selected, its inspector has what its surfaces do on the beat as sliders, and none for
        // the parameters its own sections and its editor set
        h.app.canvas.selected = vec![map.clone()];
        settle(&mut h);
        assert!(h.widget("Open the editor").is_some() && h.widget("Chase").is_some() && h.widget("Trace beats").is_some());
        assert!(h.widget("Shape 1").is_none() && h.widget("Picked").is_none());
    }

    #[test]
    fn a_mapping_chip_opens_its_settings_in_the_inspector_and_on_its_link() {
        for on_link in [false, true] {
            let mut h = Harness::new();
            let noise = h.id(0);
            h.app.run("mapping.add", json!({ "node": noise, "param": "scale", "source": "kick" }));
            let source = h.scene().nodes[0].mappings[0].source.clone();
            if on_link {
                h.app.canvas.map = Some((noise, source.clone()));
            } else {
                h.app.canvas.selected = vec![noise];
            }
            h.ctx.enable_accesskit();
            h.frame(Vec::new());
            h.frame(Vec::new());
            // its settings, wherever they show: an Attack knob each
            let attacks = |h: &Harness| h.access.as_ref().map_or(0, |a| a.nodes.iter().filter(|(_, n)| n.label().is_some_and(|l| l.starts_with("Attack"))).count());
            let before = attacks(&h);
            let chip = h.widget(&format!("{} +50%", crate::mapping_source(&h.app.session.project, h.scene(), &source))).expect("the chip under the slider");
            h.click(chip.center());
            h.frame(Vec::new());
            assert_eq!(attacks(&h), before + 1, "a click on the chip opened its settings (on its link: {on_link})");
        }
    }

    #[test]
    fn an_ai_image_asks_for_pictures_from_its_inspector() {
        let mut h = Harness::new();
        // nothing listens on the discard port: the ask fails at once, and says so
        h.app.settings.imagegen.endpoint = "http://127.0.0.1:9/v1".into();
        h.app.run("node.add", json!({ "kind": velo_core::AI_IMAGE, "pos": [-340.0, 200.0] }));
        let ai = h.id(3);
        h.app.canvas.selected = vec![ai.clone()];
        h.ctx.enable_accesskit();
        h.frame(Vec::new());
        h.frame(Vec::new());
        assert!(h.widget("PROMPT").is_some() && h.widget("Generate").is_some(), "its prompt and buttons in the inspector");
        h.app.run("node.set_text", json!({ "node": ai, "text": "neon jellyfish" }));
        h.frame(Vec::new());
        let generate = h.widget("Generate").unwrap();
        h.click(generate.center());
        h.frame(Vec::new());
        assert!(h.widget("Stop").is_some(), "making: Stop instead of Generate");
        // the worker answers on its own thread: a few frames for it
        for _ in 0..200 {
            if h.widget("Generate").is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            // what `logic` does every frame in the app (the harness draws only)
            h.app.poll_generations(&h.ctx.clone());
            h.frame(Vec::new());
        }
        h.frame(Vec::new());
        // painted under the buttons (notes aren't in the accessibility tree): what it says
        let said = h.app.gens.failed(&ai).unwrap_or_default().to_string();
        assert!(said.contains("Nothing answers at 127.0.0.1:9"), "why it made nothing: {said:?}");
        assert!(velo_core::media_list(&h.scene().nodes[3]).is_empty(), "and nothing was added");
    }

    #[test]
    fn a_mesh_starts_on_a_torus_and_takes_a_shape_from_its_menu() {
        let mut h = Harness::new();
        // added as an agent or a duplicate does it: the media it was given, none
        h.app.run("node.add", json!({ "kind": velo_core::MESH, "pos": [-340.0, 400.0] }));
        assert_eq!(h.scene().nodes[3].media, None, "an empty Mesh stays empty");
        h.app.run("edit.undo", json!({}));
        // picked from the node menu
        h.app.add_node(velo_core::node_kind(velo_core::MESH).unwrap(), egui::pos2(-340.0, 200.0), None, None, None);
        assert_eq!(h.scene().nodes[3].media.as_deref(), Some("shape:torus"), "something to see at once");
        h.app.canvas.selected = vec![h.id(3)];
        h.ctx.enable_accesskit();
        h.frame(Vec::new());
        h.frame(Vec::new());
        h.click(h.widget("Shape").expect("the shapes' menu beside Replace…").center());
        h.frame(Vec::new());
        h.click(h.widget("Cube").expect("the cube in it").center());
        h.frame(Vec::new());
        assert_eq!(h.scene().nodes[3].media.as_deref(), Some("shape:cube"));
        h.app.run("edit.undo", json!({}));
        assert_eq!(h.scene().nodes[3].media.as_deref(), Some("shape:torus"), "one undo step");
    }

    /// The whole way, against a real server: `VELO_IMAGEGEN_ENDPOINT=http://127.0.0.1:1234/v1
    /// cargo test -p velo an_ai_image_fills_from -- --ignored`.
    #[test]
    #[ignore = "needs a local images server"]
    fn an_ai_image_fills_from_a_real_server() {
        let mut h = Harness::new();
        h.app.settings.imagegen.endpoint = std::env::var("VELO_IMAGEGEN_ENDPOINT").expect("VELO_IMAGEGEN_ENDPOINT");
        h.app.run("node.add", json!({ "kind": velo_core::AI_IMAGE, "pos": [-340.0, 200.0] }));
        let ai = h.id(3);
        h.app.run("node.set_text", json!({ "node": ai, "text": "a red paper lantern glowing in fog" }));
        h.app.canvas.selected = vec![ai.clone()];
        h.ctx.enable_accesskit();
        h.frame(Vec::new());
        h.frame(Vec::new());
        h.click(h.widget("Generate").unwrap().center());
        h.frame(Vec::new());
        let started = std::time::Instant::now();
        while h.widget("Generate").is_none() && started.elapsed().as_secs() < 300 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            h.app.poll_generations(&h.ctx.clone());
            h.frame(Vec::new());
        }
        assert_eq!(h.app.gens.failed(&ai), None);
        let files: Vec<String> = velo_core::media_list(&h.scene().nodes[3]).into_iter().map(String::from).collect();
        assert_eq!(files.len(), 1, "one picture in the node");
        assert!(image::open(&files[0]).is_ok(), "{} is a picture", files[0]);
        assert_eq!(h.app.session.undo_label(), Some("Add a File"), "one undo step");
        eprintln!("{} in {:.1} s", files[0], started.elapsed().as_secs_f64());
    }

    #[test]
    fn wires_are_dragged_lifted_and_moved() {
        let mut h = Harness::new();
        let (noise, blur, out) = (h.id(0), h.id(1), h.id(2));
        h.drag(h.port_at(0, 0, true), h.port_at(1, 0, false));
        assert_eq!(h.wires(), [(noise.clone(), blur.clone(), 0)], "output dragged onto an input");
        assert_eq!(h.app.session.undo_label(), Some("Connect"));
        // dropped on a card, a wire takes its first free input
        h.drag(h.port_at(1, 0, true), h.node_at(2).center());
        assert_eq!(h.wires().len(), 2);
        // a wire into its own node snaps nowhere and changes nothing
        h.drag(h.port_at(1, 0, true), h.port_at(1, 0, false) + vec2(2.0, 0.0));
        assert_eq!(h.wires().len(), 2, "no node feeds itself");
        // pulled off an input and let go on empty canvas, it's unplugged
        h.drag(h.port_at(2, 0, false), h.port_at(2, 0, false) + vec2(0.0, 160.0));
        assert_eq!(h.wires(), [(noise.clone(), blur.clone(), 0)]);
        // pulled off one input onto another, it moves in one undo step
        h.drag(h.port_at(1, 0, false), h.port_at(2, 0, false));
        assert_eq!(h.wires(), [(noise.clone(), out.clone(), 0)]);
        h.app.run("edit.undo", json!({}));
        assert_eq!(h.wires(), [(noise, blur, 0)], "the move undoes at once");
    }

    #[test]
    fn a_wire_is_drawn_back_from_a_free_input_and_snaps_from_near() {
        let mut h = Harness::new();
        let (noise, blur) = (h.id(0), h.id(1));
        // let go on the canvas beside an output it may take: the bubble pulls it in
        h.drag(h.port_at(1, 0, false), h.port_at(0, 0, true) + vec2(20.0, 24.0));
        assert_eq!(h.wires(), [(noise, blur.clone(), 0)], "drawn back from Blur's input into Noise's output");
        // onto its own node's output it goes nowhere
        h.app.run("edge.disconnect", json!({ "to": [blur, 0] }));
        h.drag(h.port_at(1, 0, false), h.port_at(1, 0, true));
        assert!(h.wires().is_empty(), "no node feeds itself");
    }

    #[test]
    fn a_wire_is_grabbed_anywhere_cut_with_alt_and_takes_a_node_dropped_on_it() {
        let mut h = Harness::new();
        let (noise, blur, out) = (h.id(0), h.id(1), h.id(2));
        // the blur out of the way, then the noise straight into the output, past it
        h.drag(h.node_at(1).center(), h.node_at(1).center() + vec2(0.0, 200.0)); // clear of the toolbar
        h.drag(h.port_at(0, 0, true), h.port_at(2, 0, false));
        assert_eq!(h.wires(), [(noise.clone(), out.clone(), 0)]);
        // a lone node dropped on the wire goes into it, its move and wires one undo step
        let middle = h.port_at(0, 0, true).lerp(h.port_at(2, 0, false), 0.5);
        h.drag(h.node_at(1).center(), middle);
        assert_eq!(h.wires(), [(noise.clone(), blur.clone(), 0), (blur.clone(), out.clone(), 0)]);
        h.app.run("edit.undo", json!({}));
        assert_eq!(h.wires(), [(noise.clone(), out.clone(), 0)]);
        // grabbed by its middle and let go on empty canvas, the wire comes off
        h.drag(middle, middle - vec2(0.0, 200.0));
        assert!(h.wires().is_empty());
        h.app.run("edit.undo", json!({}));
        // Alt+click takes it away at once
        h.click_with(middle, Modifiers::ALT);
        assert!(h.wires().is_empty(), "Alt+click removes the wire");
    }

    #[test]
    fn closing_with_work_unsaved_asks_first_and_saved_work_just_goes() {
        let mut h = Harness::new();
        // the scene it built is unsaved: the close waits for an answer
        assert!(h.close_window().contains(&egui::ViewportCommand::CancelClose));
        assert!(matches!(h.app.pending, Some(crate::files::Pending::Quit)));
        // Don't Save: it closes, and leaves nothing to restore next time
        h.app.pending = None;
        h.app.saved = h.app.session.project.clone();
        assert!(!h.close_window().contains(&egui::ViewportCommand::CancelClose), "saved work just closes");
        assert!(h.app.pending.is_none());
    }

    #[test]
    fn quitting_while_an_output_shows_asks_once_even_with_work_unsaved() {
        let Some((_gpu, engine)) = super::test_engine() else { return };
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        h.app.live = Some(crate::live::Live::new(std::rc::Rc::new(engine), std::rc::Rc::default()));
        let shared = h.app.live.as_ref().expect("live").shared.clone();
        shared.borrow_mut().outputs.push(crate::host::Target::Window);
        // the work saved, an output showing: the close waits, and only that is asked
        h.app.saved = h.app.session.project.clone();
        assert!(h.close_window().contains(&egui::ViewportCommand::CancelClose));
        h.frame(Vec::new());
        assert!(h.widget("Quit").is_some() && h.widget("Save").is_none());
        // work unsaved too: one question, Save changes?, that says the outputs go dark too
        h.app.pending = None;
        h.app.saved = velo_core::Project::default();
        assert!(h.close_window().contains(&egui::ViewportCommand::CancelClose));
        h.frame(Vec::new());
        assert!(h.widget("Save").is_some() && h.widget("Quit").is_none());
        // the output closed and the work saved: it just goes
        h.app.pending = None;
        h.app.saved = h.app.session.project.clone();
        shared.borrow_mut().outputs.clear();
        assert!(!h.close_window().contains(&egui::ViewportCommand::CancelClose));
    }

    #[test]
    fn a_click_chooses_a_note_and_delete_takes_it_off() {
        let mut h = Harness::new();
        h.app.run("note.add", json!({ "pos": [0.0, -300.0], "text": "SMOKE" }));
        h.frame(Vec::new());
        let on = h.cam().screen(Harness::center(), pos2(0.0, -300.0)) + vec2(12.0, 8.0);
        h.click(on);
        let note = h.scene().notes[0].id.clone();
        assert_eq!(h.app.canvas.note.as_deref(), Some(note.as_str()), "chosen, for the inspector to set its words");
        assert!(h.app.canvas.selected.is_empty());
        // a node chosen takes its place; chosen again, Delete takes the note off, in one undo step
        h.click(h.node_at(0).center_top() + vec2(0.0, 8.0));
        assert!(h.app.canvas.note.is_none() && h.app.canvas.selected.len() == 1);
        h.click(on);
        h.app.delete_selection();
        assert!(h.scene().notes.is_empty() && h.app.canvas.note.is_none());
        assert_eq!(h.scene().nodes.len(), 3, "the nodes stay");
    }

    #[test]
    fn an_output_is_kept_for_the_next_start_until_closed_by_hand() {
        let Some((_gpu, engine)) = super::test_engine() else { return };
        let mut h = Harness::new();
        h.app.live = Some(crate::live::Live::new(std::rc::Rc::new(engine), std::rc::Rc::default()));
        let shared = h.app.live.as_ref().expect("live").shared.clone();
        let projector = crate::host::Target::Display("EPSON PJ".into());
        shared.borrow_mut().outputs.extend([crate::host::Target::Window, projector]);
        h.app.keep_outputs();
        assert_eq!(h.app.settings.outputs, ["", "EPSON PJ"]);
        // the projector unplugged: its output closes, and it opens again at the next start
        shared.borrow_mut().outputs.pop();
        h.app.keep_outputs();
        assert_eq!(h.app.settings.outputs, ["", "EPSON PJ"]);
        // the window closed by hand: forgotten
        let mut s = shared.borrow_mut();
        s.outputs.clear();
        s.closed.push(String::new());
        drop(s);
        h.app.keep_outputs();
        assert_eq!(h.app.settings.outputs, ["EPSON PJ"]);
    }

    #[test]
    fn a_new_wire_dropped_on_empty_canvas_asks_what_to_feed() {
        let mut h = Harness::new();
        let noise = h.id(0);
        h.drag(h.port_at(0, 0, true), h.port_at(0, 0, true) + vec2(60.0, 180.0));
        assert!(h.app.canvas.menu.as_ref().is_some_and(|m| m.from.is_some()), "the node menu opens for the wire");
        h.text("kal");
        h.key(Key::Enter, NONE);
        let kaleido = h.scene().nodes.last().unwrap().clone();
        assert_eq!(kaleido.kind, "velo.kaleido");
        assert_eq!(h.wires(), [(noise, kaleido.id, 0)]);
    }

    #[test]
    fn load_dot_scales_with_the_frame_budget_and_warns_on_adaptive_skips() {
        let t = Theme::dark();
        assert_eq!(load_color(&t, 7.0, 16.0, false), t.lit(widgets::TE_GREEN));
        assert_eq!(load_color(&t, 7.0, 16.0, true), t.warn);
        assert_eq!(load_color(&t, 8.0, 16.0, false), t.warn);
        assert_eq!(load_color(&t, 8.0, 8.0, false), t.error);
    }

    #[test]
    fn preferences_scale_and_shortcut_capture() {
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        h.app.show_settings = true;
        h.ctx.data_mut(|d| d.insert_temp(Id::unique("preferences page"), 1usize));
        for _ in 0..5 {
            h.frame(Vec::new());
        }
        h.click(h.widget("110%").unwrap().center());
        for _ in 0..5 {
            h.frame(Vec::new());
        }
        assert_eq!(h.app.settings.ui_percent, Some(110));
        assert!((h.ctx.zoom_factor() - 1.1).abs() < 0.001);
        h.ctx.data_mut(|d| d.insert_temp(Id::unique("preferences page"), 6usize));
        for _ in 0..5 {
            h.frame(Vec::new());
        }
        let old = h.app.settings.keymap.label("canvas.add");
        h.click(h.widget(&old).unwrap().center());
        h.key(Key::N, Modifiers::COMMAND);
        assert_eq!(h.app.settings.keymap.label("canvas.add"), old);
        assert_eq!(h.app.session.project.scenes.len(), 1);
        h.key(Key::F8, NONE);
        assert_eq!(h.app.settings.keymap.label("canvas.add"), "F8");
        let text = ron::to_string(&h.app.settings).unwrap();
        let saved: crate::Settings = ron::from_str(&text).unwrap();
        assert_eq!(saved.ui_percent, Some(110));
        assert_eq!(saved.keymap.label("canvas.add"), "F8");
    }

    #[test]
    fn autopilot_keeps_its_menu_when_choosing_a_scene() {
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        h.frame(Vec::new());
        h.click(h.widget("Autopilot: off").unwrap().center());
        for _ in 0..5 {
            h.frame(Vec::new());
        }
        h.click(h.widget("None").unwrap().center());
        for _ in 0..5 {
            h.frame(Vec::new());
        }
        assert!(h.widget("None").is_some());
        assert!(egui::Popup::is_any_open(&h.ctx));
        let scene = h.scene().name.clone();
        let option = h.access.as_ref().unwrap().nodes.iter().filter(|(_, n)| n.label() == Some(scene.as_str())).filter_map(|(_, n)| n.bounds()).find(|b| b.y0 > h.widget("None").unwrap().bottom() as f64).expect("inline scene");
        h.click(pos2((option.x0 + option.x1) as f32 / 2., (option.y0 + option.y1) as f32 / 2.));
        assert!(h.scene().silence);
        assert!(egui::Popup::is_any_open(&h.ctx));
    }

    #[test]
    fn one_hit_per_rising_edge_even_with_fanout() {
        let mut pulse = HitPulse::default();
        assert_eq!(pulse.sample(1.0, 0.85), Some(0.0));
        assert_eq!(pulse.sample(1.0, 0.85), Some(0.0));
        assert!(pulse.sample(1.25, 0.1).is_some_and(|phase| (phase - 0.5).abs() < 0.01));
        assert_eq!(pulse.sample(1.5, 0.3), None);
        assert_eq!(pulse.sample(1.6, 0.55), Some(0.0));
        assert_eq!(pulse.sample(2.1, 0.6), None);
    }

    #[test]
    fn project_view_preference_applies_on_open_not_during_editing() {
        use crate::Workspace;
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        h.app.show_settings = true;
        for _ in 0..5 {
            h.frame(Vec::new());
        }
        let chat = h.access.as_ref().unwrap().nodes.iter().filter(|(_, n)| n.label() == Some("Chat")).filter_map(|(_, n)| n.bounds()).find(|b| b.y0 > 50.).expect("Chat in General");
        h.click(pos2((chat.x0 + chat.x1) as f32 * 0.5, (chat.y0 + chat.y1) as f32 * 0.5));
        assert_eq!(h.app.workspace, Workspace::Studio);
        let settings: crate::Settings = ron::from_str(&ron::to_string(&h.app.settings).unwrap()).unwrap();
        assert_eq!(settings.project_view, Workspace::Chat);
        let mut app = App::for_tests();
        app.settings = settings;
        app.settings.hide_preview = true;
        assert!(!app.preview_wanted());
        app.request(crate::files::Pending::New);
        assert_eq!(app.workspace, Workspace::Chat);
        assert!(app.preview_wanted());
        app.switch_workspace(Workspace::Live);
        app.request(crate::files::Pending::Demo);
        assert_eq!(app.workspace, Workspace::Chat);
        app.settings.project_view = Workspace::Live;
        app.request(crate::files::Pending::New);
        assert_eq!(app.workspace, Workspace::Live);
        assert_eq!(ron::from_str::<crate::Settings>("(hide_preview:true)").unwrap().project_view, Workspace::Studio);
    }

    #[test]
    fn chat_scene_list_changes_context_without_losing_the_draft() {
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        let first = h.scene().name.clone();
        h.app.run("scene.add", json!({"name":"Second look"}));
        h.app.chat = crate::chat::Chat::offline(h.app.settings.ai.provider);
        h.app.switch_workspace(crate::Workspace::Chat);
        h.frame(Vec::new());
        h.text("Make it blue");
        let row = h.widget(&first).expect("First scene in the list");
        assert!(row.right() <= h.app.chat.panel_rect().left());
        h.click(row.center());
        assert_eq!(h.scene().name, first);
        assert_eq!(h.app.chat.draft, "Make it blue");
        h.app.command("app.toggle_scenes");
        h.frame(Vec::new());
        let picker = h.widget(&first).expect("Selected scene in the composer");
        assert!(picker.center().y > SCREEN.y * 0.6);
        h.click(picker.center());
        assert!(egui::Popup::is_any_open(&h.ctx));
    }

    #[test]
    fn chat_mentions_complete_and_remove_without_selecting_or_sending() {
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        h.app.run("scene.add", json!({"name":"Blue Moon"}));
        h.app.run("scene.add", json!({"name":"Red"}));
        h.app.settings.ai.provider = crate::ai::Provider::Local;
        h.app.chat = crate::chat::Chat::offline(h.app.settings.ai.provider);
        h.app.switch_workspace(crate::Workspace::Chat);
        h.frame(Vec::new());
        h.text("Prendi i colori di @blu");
        h.key(Key::Enter, NONE);
        assert_eq!(h.app.chat.draft, "Prendi i colori di @Blue Moon ");
        h.text("per @red");
        h.key(Key::Tab, NONE);
        assert_eq!(h.app.chat.draft, "Prendi i colori di @Blue Moon per @Red ");
        assert_eq!(h.scene().name, "Red");
        h.frame(Vec::new());
        h.click(h.widget("Remove @Blue Moon").expect("Inline scene reference").center());
        assert_eq!(h.app.chat.draft, "Prendi i colori di per @Red ");
        h.frame(Vec::new());
        h.click(h.widget("Mention a scene").expect("Mention button").center());
        h.text("blu");
        h.key(Key::Tab, NONE);
        assert!(h.app.chat.draft.ends_with("@Red @Blue Moon "), "{}", h.app.chat.draft);
        h.frame(Vec::new());
        h.click(h.widget("Remove @Red").expect("Remove mention from the selected scene").center());
        assert!(h.app.chat.draft.ends_with("per @Blue Moon "));
        h.frame(vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::SHIFT }]);
        assert!(h.app.chat.draft.ends_with("@Blue Moon \n"));
        assert_eq!(h.scene().name, "Red");
    }

    #[test]
    fn chat_suggestions_follow_the_keyboard_and_mouse_above_the_draft() {
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        h.app.run("scene.add", json!({"name":"Night Sky"}));
        h.app.run("scene.add", json!({"name":"Night Lights"}));
        h.app.settings.ai.provider = crate::ai::Provider::Local;
        h.app.chat = crate::chat::Chat::offline(h.app.settings.ai.provider);
        h.app.switch_workspace(crate::Workspace::Chat);
        h.frame(Vec::new());
        h.text("Use @nig");
        h.frame(Vec::new());
        h.key(Key::ArrowDown, NONE);
        h.key(Key::Enter, NONE);
        assert_eq!(h.app.chat.draft, "Use @Night Lights ");
        h.text("and @");
        h.frame(Vec::new());
        h.key(Key::Escape, NONE);
        assert!(h.widget("@Night Sky").is_none());
        h.text("sky");
        h.frame(Vec::new());
        h.frame(Vec::new());
        let target = h.widget("@Night Sky").expect("Filtered scene");
        assert!(target.bottom() < h.widget("Mention a scene").unwrap().top());
        h.click(target.center());
        assert_eq!(h.app.chat.draft, "Use @Night Lights and @Night Sky ");
        h.text("together");
        assert!(h.app.chat.draft.ends_with("@Night Sky together"));
    }

    #[test]
    fn panel_headers_move_stack_resize_and_swap() {
        use crate::dock::{Dock, Pane};
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        h.frame(Vec::new());
        let title = |h: &Harness, name| h.widget(name).unwrap_or_else(|| panic!("no {name}")).center();
        let start = title(&h, "Scenes");
        h.drag(start, pos2(SCREEN.x - 24.0, 330.0));
        assert_eq!(h.app.dock_edge(Pane::Scenes), Dock::Right);
        let scenes = title(&h, "Scenes");
        assert!(scenes.x > 1000.0);
        h.drag(title(&h, "Inspector"), pos2(SCREEN.x - 128.0, 130.0));
        assert_eq!(h.app.dock_edge(Pane::Inspector), Dock::Top);
        let inspector = title(&h, "Inspector");
        let scenes = title(&h, "Scenes");
        assert!(scenes.y > inspector.y + 150.0 && (scenes.x - inspector.x).abs() < 45.0);
        let divider = pos2(scenes.x, scenes.y - h.app.theme.bar_h / 2.0 - 1.0);
        h.drag(divider, divider + vec2(0.0, 38.0));
        assert!((title(&h, "Scenes").y - scenes.y - 38.0).abs() < 3.0);
        h.drag(title(&h, "Scenes"), pos2(SCREEN.x - 134.0, 200.0));
        assert!(title(&h, "Scenes").y < title(&h, "Inspector").y);
        // a deck this narrow stacks its blocks: its handle is the bar above them
        let deck = pos2(title(&h, "Variations").x, h.app.center_rect.unwrap().bottom() + 14.0);
        h.drag(deck, pos2(30.0, 280.0));
        assert_eq!(h.app.dock_edge(Pane::Deck), Dock::Left);
        assert!(title(&h, "Macros").y > title(&h, "Variations").y);
        h.app.switch_workspace(crate::Workspace::Chat);
        h.app.chat = crate::chat::Chat::offline(h.app.settings.ai.provider);
        h.frame(Vec::new());
        h.frame(Vec::new());
        h.drag(title(&h, "Scenes"), pos2(SCREEN.x / 2.0, 62.0));
        assert_eq!(h.app.dock_edge(Pane::Scenes), Dock::Top);
        assert!(h.app.chat.panel_rect().top() > 200.0);
        h.app.switch_workspace(crate::Workspace::Studio);
        assert_eq!(h.app.dock_edge(Pane::Deck), Dock::Left);
    }

    #[test]
    fn scenes_along_the_top_stand_side_by_side_and_reorder() {
        use crate::dock::{Dock, Pane};
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        for name in ["Second", "Third"] {
            h.app.run("scene.add", json!({ "name": name }));
        }
        h.frame(Vec::new());
        h.drag(h.widget("Scenes").unwrap().center(), pos2(SCREEN.x / 2.0, 62.0));
        assert_eq!(h.app.dock_edge(Pane::Scenes), Dock::Top);
        h.frame(Vec::new());
        let (second, third) = (h.widget("Second").unwrap(), h.widget("Third").unwrap());
        assert!((second.top() - third.top()).abs() < 1.0 && third.left() > second.right(), "{second:?} {third:?}");
        assert!((second.width() / second.height() - 16.0 / 9.0).abs() < 0.05, "a whole picture: {second:?}");
        h.drag(third.center(), pos2(second.left() + 8.0, second.center().y));
        let names: Vec<_> = h.app.session.project.scenes.iter().map(|s| s.name.clone()).collect();
        assert_eq!(names[1..], ["Third", "Second"]);
    }

    #[test]
    fn the_demo_beat_is_heard_but_not_remembered() {
        use crate::live::Input;
        let mut h = Harness::new();
        let before = h.app.settings.audio.clone();
        h.app.pick_audio(&h.ctx.clone(), (Some(Input::Beat), false));
        assert_eq!(h.app.settings.audio, before);
        assert!(h.app.live.as_ref().is_none_or(|l| l.audio.input == Some(Input::Beat)));
    }

    #[test]
    fn chat_title_drag_previews_then_docks_and_escape_cancels() {
        use crate::{
            chat::Chat,
            dock::{Dock, Pane},
        };
        let mut h = Harness::new();
        h.app.chat = Chat::offline(h.app.settings.ai.provider);
        h.app.command("app.chat");
        for _ in 0..15 {
            h.frame(Vec::new());
        }
        h.app.chat.draft = "Try @Intro".into();
        let title = |h: &Harness| h.app.chat.panel_rect().min + vec2(64.0, 18.0);
        let left = pos2(32.0, SCREEN.y / 2.0);
        let bottom = pos2(SCREEN.x / 2.0, SCREEN.y - 48.0);
        let right = pos2(SCREEN.x - 32.0, SCREEN.y / 2.0);
        h.button(title(&h), true, NONE);
        h.move_to(left);
        assert!(egui::DragAndDrop::has_payload_of_type::<Pane>(&h.ctx));
        assert_eq!(h.app.settings.chat_docks.studio, Dock::Right);
        h.key(Key::Escape, NONE);
        h.button(left, false, NONE);
        assert_eq!(h.app.settings.chat_docks.studio, Dock::Right);
        h.drag(title(&h), left);
        assert_eq!(h.app.settings.chat_docks.studio, Dock::Left);
        h.drag(title(&h), bottom);
        assert_eq!(h.app.settings.chat_docks.studio, Dock::Bottom);
        h.app.switch_workspace(crate::Workspace::Chat);
        h.frame(Vec::new());
        h.frame(Vec::new());
        h.drag(title(&h), right);
        assert_eq!(h.app.settings.chat_docks.chat, Dock::Right);
        let monitor = h.app.chat.panel_rect().left_top() + vec2(-140.0, 18.0);
        h.drag(monitor, pos2(SCREEN.x * 0.6, 62.0));
        assert_eq!(h.app.settings.chat_docks.chat, Dock::Bottom);
        h.drag(title(&h), SCREEN.to_pos2() * 0.5);
        assert_eq!(h.app.settings.chat_docks.chat, Dock::Bottom);
        assert_eq!(h.app.chat.draft, "Try @Intro");
    }

    #[test]
    fn chat_docks_keep_the_draft_and_remember_each_workspace() {
        use crate::{Workspace, chat::Chat, dock::Dock};
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        h.app.chat = Chat::offline(h.app.settings.ai.provider);
        h.app.command("app.chat");
        let settle = |h: &mut Harness| {
            for _ in 0..15 {
                h.frame(Vec::new());
            }
        };
        let choose = |h: &mut Harness, name: &str| {
            h.click(h.widget("Chat position").expect("dock menu button").center());
            for _ in 0..4 {
                h.frame(Vec::new());
            }
            let row = h.widget(&format!("{}  {name}", crate::icons::SIDEBAR_SIMPLE)).expect("dock menu row");
            h.click(row.center());
            settle(h);
        };
        settle(&mut h);
        h.app.chat.draft = "Try @Intro".into();
        assert_eq!(h.app.settings.chat_docks.studio, Dock::Right);
        assert!(h.app.chat.panel_rect().left() >= h.app.center_rect.unwrap().right());
        choose(&mut h, "Left");
        assert_eq!(h.app.settings.chat_docks.studio, Dock::Left);
        assert!(h.app.chat.panel_rect().right() <= h.app.center_rect.unwrap().left());
        choose(&mut h, "Bottom");
        assert_eq!(h.app.settings.chat_docks.studio, Dock::Bottom);
        assert!(h.app.chat.panel_rect().top() >= h.app.center_rect.unwrap().bottom());
        h.app.switch_workspace(Workspace::Chat);
        settle(&mut h);
        assert_eq!(h.app.settings.chat_docks.chat, Dock::Left);
        choose(&mut h, "Bottom");
        assert!(h.app.chat.panel_rect().top() > SCREEN.y * 0.4);
        choose(&mut h, "Right");
        assert!((h.app.chat.panel_rect().right() - SCREEN.x).abs() <= 1.0);
        h.app.switch_workspace(Workspace::Studio);
        settle(&mut h);
        assert!(h.app.chat.panel_rect().top() >= h.app.center_rect.unwrap().bottom());
        assert_eq!(h.app.chat.draft, "Try @Intro");
        let saved: crate::Settings = ron::from_str(&ron::to_string(&h.app.settings).unwrap()).unwrap();
        assert_eq!(saved.chat_docks.studio, Dock::Bottom);
        assert_eq!(saved.chat_docks.chat, Dock::Right);
    }

    #[test]
    fn switching_workspaces_preserves_studio_selection() {
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        h.app.canvas.selected = vec![h.id(0)];
        let before = h.app.session.revision();
        h.frame(Vec::new());
        h.app.chat = crate::chat::Chat::offline(h.app.settings.ai.provider);
        let panels = h.app.settings.panels;
        h.click(h.widget("Chat").expect("Chat layout").center());
        assert_eq!(h.app.workspace, crate::Workspace::Chat);
        h.frame(Vec::new());
        let chat = h.app.chat.panel_rect();
        assert!((chat.width() / SCREEN.x - 0.54).abs() < 0.01, "{chat:?}");
        assert!(h.widget("Autopilot: off").is_none());
        h.text("Make it blue");
        assert_eq!(h.app.chat.draft, "Make it blue");
        h.key(Key::Escape, NONE);
        h.key(Key::B, Modifiers::COMMAND);
        assert!(h.app.chat.panel_rect().width() > chat.width() + 180.0);
        h.key(Key::D, Modifiers::COMMAND);
        assert!(h.app.settings.panels == panels);
        h.click(h.widget("Live").expect("Live layout").center());
        assert_eq!(h.app.workspace, crate::Workspace::Live);
        h.click(h.widget("Studio").expect("Studio layout").center());
        assert_eq!(h.app.workspace, crate::Workspace::Studio);
        assert_eq!(h.app.chat.draft, "Make it blue");
        assert!(h.app.settings.panels == panels);
        assert!(!h.app.settings.framed_cards);
        assert_eq!(h.app.canvas.selected, [h.id(0)]);
        assert_eq!(before, h.app.session.revision());
    }

    #[test]
    fn preview_grip_resizes_about_the_right_edge_and_resets() {
        let mut h = Harness::new();
        let card = h.app.canvas.covered.unwrap();
        let grip = |r: Rect| r.left_bottom() + vec2(9.0, -9.0);
        h.drag(grip(card), grip(card) + vec2(-60.0, 34.0));
        let bigger = h.app.canvas.covered.unwrap();
        assert!(bigger.width() > card.width() + 30.0, "{card:?} -> {bigger:?}");
        assert!((bigger.right() - card.right()).abs() < 2.0);
        h.click(grip(bigger));
        h.click(grip(bigger));
        h.frame(Vec::new());
        assert!(h.app.canvas.preview_width.is_none());
        assert_eq!(card.width(), h.app.canvas.covered.unwrap().width());
    }

    #[test]
    fn return_hint_requires_every_node_to_be_hidden() {
        let view = Rect::from_min_size(pos2(0., 0.), vec2(100., 100.));
        let cards = [view.translate(vec2(300., 0.)), view.translate(vec2(90., 0.))];
        let strips = [Rect::NOTHING; 2];
        assert_eq!(offscreen_target(view, None, &[], &[]), None);
        assert_eq!(offscreen_target(view, None, &cards, &strips), None);
        assert_eq!(offscreen_target(view, Some(cards[1]), &cards, &strips), Some(1));
        assert_eq!(offscreen_target(view.translate(vec2(-100., 0.)), None, &cards, &strips), Some(1));
    }

    #[test]
    fn socket_rims_meet_the_card_edge_and_mirror_across_the_pin() {
        let pin = pos2(100.0, 75.0);
        let left = Socket { at: pin, output: false, selected: true, scale: 1.0 }.rim();
        let right = Socket { at: pin, output: true, selected: false, scale: 1.0 }.rim();
        assert_eq!(left.first().unwrap().x, pin.x);
        assert_eq!(left.last().unwrap().x, pin.x);
        assert!(left[left.len() / 2].x > pin.x + 8.0);
        for (a, b) in left.iter().zip(right) {
            assert_eq!(a.x + b.x, 2.0 * pin.x);
            assert_eq!(a.y, b.y);
        }
    }

    #[test]
    fn a_ports_opening_catches_the_light_its_cards_border_does() {
        let mut h = Harness::new();
        let (dark, card) = (h.app.theme.line, h.node_at(1));
        // the colours of the card's border and of its openings, the pointer at `p`
        let mut edges = |p: Pos2| {
            h.time += 1.0 / 60.0;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)), time: Some(h.time), events: vec![Event::PointerMoved(p)], ..Default::default() };
            let (ctx, app) = (&h.ctx, &mut h.app);
            let mut out = ctx.run_ui(input, |ui| app.draw(ui));
            let shapes = std::mem::take(&mut out.shapes);
            out.drop_without_applying_deltas();
            let border =
                shapes.iter().rev().find_map(|s| if let Shape::Rect(r) = &s.shape { (r.rect.expand(1.0).contains_rect(card) && card.expand(1.0).contains_rect(r.rect) && r.stroke.width == 1.0).then_some(r.stroke.color) } else { None });
            let openings: Vec<_> = shapes
                .iter()
                .filter_map(|s| if let Shape::Path(path) = &s.shape { Some(path) } else { None })
                .filter(|path| path.points.len() == 33 && card.expand(1.0).contains_rect(Rect::from_points(&path.points)))
                .map(|path| path.stroke.color.clone())
                .collect();
            (border.unwrap(), openings)
        };
        for (p, lit) in [(card.center(), true), (pos2(card.center().x, card.bottom() + 40.0), true), (pos2(card.center().x, card.bottom() + 200.0), false)] {
            let (border, openings) = edges(p);
            assert_eq!(border != dark, lit, "{p:?}");
            assert_eq!(openings, vec![egui::epaint::ColorMode::Solid(border); 2], "{p:?}");
        }
    }

    #[test]
    fn live_fades_start_at_both_edges_and_keep_blur_inside_the_thumbnail() {
        let r = Rect::from_min_size(pos2(24.0, 60.0), vec2(NODE_W, NODE_H));
        let shade = live_shade(r, 1.0, CornerRadius::same(10), egui::Color32::BLACK);
        assert!(shade.is_valid());
        for edge in [r.top(), r.bottom()] {
            let rows: Vec<_> = shade.vertices.iter().step_by(2).filter(|v| (v.pos.y - edge).abs() < r.height() * 0.5).collect();
            assert_eq!(rows[0].pos.y, edge);
            assert!(rows[0].color.a() > 200);
            assert!(rows.windows(2).all(|pair| pair[0].color.a() > pair[1].color.a()));
            assert_eq!(rows.last().unwrap().color.a(), 0);
        }
        let cell = Rect::from_min_size(pos2(0.25, 0.5), vec2(0.125, 0.125));
        let blur = live_blur(&shade, r, egui::TextureId::default(), cell, cell, egui::Color32::WHITE);
        assert!(blur.is_valid() && !blur.is_empty());
        assert!(blur.vertices.iter().all(|v| cell.shrink(0.0001).contains(v.uv)));
    }

    #[test]
    fn live_cards_keep_the_same_ports_and_resolve_bypass() {
        let mut h = Harness::new();
        h.app.settings.hide_preview = true;
        h.app.settings.framed_cards = false;
        h.frame(Vec::new());
        h.drag(h.port_at(0, 0, true), h.port_at(1, 0, false));
        h.drag(h.port_at(1, 0, true), h.port_at(2, 0, false));
        let input = |h: &Harness| {
            let scene = h.scene();
            let index = scene.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
            picture_input(scene, &first_inputs(scene, &index), 2)
        };
        assert_eq!(input(&h), Some(1));
        h.click(power_button(h.node_at(1), 1.0).left_center() + vec2(10.0, 0.0));
        assert_eq!(input(&h), Some(0));
        h.click(power_button(h.node_at(0), 1.0).right_center() - vec2(10.0, 0.0));
        assert_eq!(input(&h), None);
        assert_eq!(h.wires().len(), 2);
    }

    #[test]
    fn deck_tabs_keep_mappings_and_scene_controls() {
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        h.app.run("mapping.add", json!({"node":h.id(0), "param":"scale", "source":"kick"}));
        h.frame(Vec::new());
        h.click(h.widget("Modulations · 1").expect("modulation tab").center());
        h.frame(Vec::new());
        assert!(h.app.settings.deck_modulations);
        assert!(h.widget("Connect").is_some());
        let before = h.scene().nodes[0].mappings[0].amount;
        let amount = h.widget(&format!("Amount {}", crate::widgets::MAP_AMOUNT.format(before))).expect("route amount");
        h.drag(amount.center(), amount.center() + vec2(20.0, 0.0));
        assert_ne!(h.scene().nodes[0].mappings[0].amount, before);
        h.app.run("edit.undo", json!({}));
        assert_eq!(h.scene().nodes[0].mappings[0].amount, before);
        h.frame(Vec::new());
        h.click(h.widget("Scene").expect("scene tab").center());
        assert!(!h.app.settings.deck_modulations);
        assert_eq!(h.scene().nodes[0].mappings.len(), 1);
    }

    #[test]
    fn power_and_e_toggle_nodes_with_undo() {
        let mut h = Harness::new();
        h.app.settings.hide_preview = true;
        for zoom in [0.5, 1.0, 2.0] {
            let scene = h.scene().id.clone();
            h.app.canvas.cameras.insert(scene, Camera { zoom, ..Camera::default() });
            h.frame(Vec::new());
            h.click(power_button(h.node_at(1), zoom).center());
            assert!(h.scene().nodes[1].off, "power at zoom {zoom}");
            assert_eq!(h.app.session.undo_label(), Some("Turn Node On or Off"));
            h.app.run("edit.undo", json!({}));
            assert!(!h.scene().nodes[1].off);
        }
        h.move_to(Harness::center());
        h.key(Key::A, CMD);
        h.key(Key::E, NONE);
        assert_eq!(h.scene().nodes.iter().map(|n| n.off).collect::<Vec<_>>(), [true, true, false]);
        h.key(Key::E, NONE);
        assert!(h.scene().nodes.iter().all(|n| !n.off));
        h.app.run("edit.undo", json!({}));
        assert_eq!(h.scene().nodes.iter().map(|n| n.off).collect::<Vec<_>>(), [true, true, false]);
    }

    #[test]
    fn nodes_select_move_and_go() {
        let mut h = Harness::new();
        let (noise, blur) = (h.id(0), h.id(1));
        // a click selects, Shift+click adds, Esc lets go
        h.click(h.node_at(0).center());
        assert_eq!(h.app.canvas.selected, std::slice::from_ref(&noise));
        h.click_with(h.node_at(1).center(), Modifiers::SHIFT);
        assert_eq!(h.app.canvas.selected, [noise.clone(), blur.clone()]);
        h.key(Key::Escape, NONE);
        assert!(h.app.canvas.selected.is_empty());
        // a drag moves the node by exactly the pointer's travel, as one undo step
        let before = h.scene().nodes[1].pos;
        h.drag(h.node_at(1).center(), h.node_at(1).center() + vec2(100.0, 50.0));
        assert_eq!(h.scene().nodes[1].pos, [before[0] + 100.0, before[1] + 50.0]);
        assert_eq!(h.app.session.undo_label(), Some("Move Node"));
        h.app.run("edit.undo", json!({}));
        assert_eq!(h.scene().nodes[1].pos, before);
        // a rectangle from empty canvas selects what it touches
        let (a, b) = (h.node_at(0).left_top() - vec2(30.0, 30.0), h.node_at(1).center());
        h.drag(a, b);
        assert_eq!(h.app.canvas.selected, [noise, blur]);
        // Delete takes them, wires and all, in one undo step
        h.app.run("edge.connect", json!({ "from": [h.id(0), 0], "to": [h.id(1), 0] }));
        h.key(Key::Delete, NONE);
        assert_eq!(h.scene().nodes.len(), 1);
        assert!(h.wires().is_empty());
        h.app.run("edit.undo", json!({}));
        assert_eq!((h.scene().nodes.len(), h.wires().len()), (3, 1));
        // a click on a wire selects it, Backspace removes it
        let mid = (h.port_at(0, 0, true).to_vec2() + h.port_at(1, 0, false).to_vec2()) / 2.0;
        h.click(mid.to_pos2());
        assert!(h.app.canvas.wire.is_some());
        h.key(Key::Backspace, NONE);
        assert!(h.wires().is_empty());
        // Cmd+A, Cmd+D: every node, doubled
        h.move_to(Harness::center());
        h.key(Key::A, CMD);
        assert_eq!(h.app.canvas.selected.len(), 3);
        h.key(Key::D, CMD);
        assert_eq!(h.scene().nodes.len(), 6);
        assert_eq!(h.app.session.undo_label(), Some("Add Node"), "a duplicate is one step");
    }

    #[test]
    fn copied_nodes_paste_at_the_pointer_with_the_wires_among_them_into_any_scene() {
        let mut h = Harness::new();
        let (noise, blur, output) = (h.id(0), h.id(1), h.id(2));
        h.app.run("edge.connect", json!({ "from": [noise, 0], "to": [blur, 0] }));
        h.app.run("edge.connect", json!({ "from": [blur, 0], "to": [output, 0] }));
        h.click(h.node_at(0).center());
        h.click_with(h.node_at(1).center(), Modifiers::SHIFT);
        // egui sends Cmd+C and Cmd+V as the clipboard's events, not keys
        h.frame(vec![Event::Copy]);
        assert_eq!(h.scene().nodes.len(), 3, "a copy changes nothing");
        h.move_to(Harness::center() + vec2(0.0, 200.0));
        h.frame(vec![Event::Paste("Noise\nBlur".into())]);
        assert_eq!(h.app.session.undo_label(), Some("Paste Nodes"));
        let scene = h.scene();
        let new: Vec<String> = scene.nodes[3..].iter().map(|n| n.id.clone()).collect();
        let [x, y] = scene.nodes[3].pos;
        assert!(x.abs() <= 1.0 && (y - 200.0).abs() <= 1.0, "their top-left corner at the pointer: {x} {y}");
        assert_eq!(scene.nodes[4].pos, [x + 240.0, y], "as they stood");
        assert_eq!(h.app.canvas.selected, new, "selected");
        assert_eq!(h.wires().len(), 3, "the wire between them, not the one to the Output");
        assert!(h.wires().contains(&(new[0].clone(), new[1].clone(), 0)));
        // Cmd+X: kept, and gone in one undo step
        h.frame(vec![Event::Cut]);
        assert_eq!((h.scene().nodes.len(), h.wires().len()), (3, 2));
        h.app.run("edit.undo", json!({}));
        assert_eq!(h.scene().nodes.len(), 5);
        // into another scene, from a menu or a key the same
        h.app.run("scene.add", json!({}));
        h.frame(Vec::new());
        h.app.command("canvas.paste");
        h.frame(Vec::new());
        assert_eq!((h.scene().nodes.len(), h.wires().len()), (2, 1));
    }

    #[test]
    fn tab_appends_and_double_click_renames() {
        let mut h = Harness::new();
        let blur = h.id(1);
        h.click(h.node_at(1).center());
        h.key(Key::Tab, NONE);
        assert!(h.app.canvas.menu.is_some(), "Tab opens the node menu");
        h.text("colo");
        h.key(Key::Enter, NONE);
        assert!(h.app.canvas.menu.is_none());
        let color = h.scene().nodes.last().unwrap().clone();
        assert_eq!(color.kind, "velo.color");
        assert_eq!(h.wires(), [(blur.clone(), color.id.clone(), 0)], "appended after the selected node");
        assert!(color.pos[0] > h.scene().nodes[1].pos[0] + NODE_W, "to its right");
        assert_eq!(h.app.canvas.selected, std::slice::from_ref(&color.id), "the new node is selected: Tab again chains");
        h.app.run("edit.undo", json!({}));
        assert!(h.wires().is_empty() && h.scene().nodes.len() == 3, "node and wire undo together");
        // Esc closes the menu; double-click on empty canvas opens it
        h.key(Key::Tab, NONE);
        h.key(Key::Escape, NONE);
        assert!(h.app.canvas.menu.is_none());
        // under the nodes, over the toolbar and the macros
        let empty = Harness::center() + vec2(0.0, 120.0);
        h.click(empty);
        h.click(empty);
        assert!(h.app.canvas.menu.is_some(), "double-click on empty canvas");
        h.key(Key::Escape, NONE);
        let noise = h.node_at(0).center();
        h.click(noise);
        h.click(noise);
        assert!(h.app.rename.as_ref().is_some_and(|r| r.node.is_some()), "double-click on a node renames it");
    }

    #[test]
    fn the_view_zooms_like_figma() {
        let mut h = Harness::new();
        h.move_to(Harness::center() + vec2(40.0, 30.0));
        h.key(Key::Equals, CMD);
        assert_eq!(h.cam().zoom, 2.0, "Cmd+= goes a Figma step in");
        h.key(Key::Minus, CMD);
        h.key(Key::Minus, CMD);
        h.key(Key::Minus, CMD);
        assert_eq!(h.cam().zoom, ZOOM_FLOOR, "a small graph zooms out to the floor and no further");
        h.key_at(Key::Equals, Key::Num0, Modifiers::SHIFT);
        assert_eq!(h.cam().zoom, 1.0, "Shift+0 (\"=\" on an Italian keyboard) is 100 %");
        h.frame(vec![Event::Zoom(1.5)]);
        h.frame(Vec::new());
        assert!((h.cam().zoom - 1.5).abs() < 1e-3, "a pinch zooms about the pointer: {}", h.cam().zoom);
        h.key_at(Key::Exclamationmark, Key::Num1, Modifiers::SHIFT);
        let fitted = h.cam();
        assert!(fitted.zoom <= 1.0 && fitted.zoom >= ZOOM_FLOOR, "Shift+1 fits everything");
        h.key(Key::H, NONE);
        assert!(h.cam() == fitted, "so does H");
        // pan: two-finger scroll, middle-drag, Space+drag; the plane has no edge
        let pan = h.cam().pan;
        for _ in 0..3 {
            h.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -40.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Trackpad, modifiers: NONE }]);
        }
        for _ in 0..30 {
            h.frame(Vec::new());
        }
        assert!(h.cam().pan.y < pan.y - 100.0 && (h.cam().pan.x - pan.x).abs() < 1e-3, "scrolling pans: {:?} → {:?}", pan, h.cam().pan);
        let (pan, at) = (h.cam().pan, Harness::center() + vec2(0.0, 150.0));
        h.move_to(at);
        h.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Middle, pressed: true, modifiers: NONE }]);
        for k in 1..=6 {
            h.move_to(at + vec2(-50.0 * k as f32, 0.0));
        }
        h.frame(vec![Event::PointerButton { pos: at + vec2(-300.0, 0.0), button: PointerButton::Middle, pressed: false, modifiers: NONE }]);
        assert!((h.cam().pan - (pan + vec2(-300.0, 0.0))).length() < 1e-3, "middle-drag pans by the pointer's travel");
        let pan = h.cam().pan;
        h.frame(vec![Event::Key { key: Key::Space, physical_key: Some(Key::Space), pressed: true, repeat: false, modifiers: NONE }]);
        h.drag(at, at + vec2(0.0, -120.0));
        h.frame(vec![Event::Key { key: Key::Space, physical_key: Some(Key::Space), pressed: false, repeat: false, modifiers: NONE }]);
        assert!((h.cam().pan - (pan + vec2(0.0, -120.0))).length() < 1e-3, "Space+drag pans");
        assert!(h.app.canvas.selected.is_empty(), "…and selects nothing");
        // panels: Cmd+B, then focus mode hides them all and brings them back
        h.key(Key::B, CMD);
        assert!(!h.app.settings.panels.scenes);
        h.key(Key::Backslash, NONE);
        assert!(h.app.settings.panels == crate::Panels::NONE);
        // | on an Italian keyboard: Shift and the \ key
        h.key(Key::Pipe, Modifiers::SHIFT);
        assert!(h.app.settings.panels.inspector && !h.app.settings.panels.scenes, "focus mode restores what was open");
    }

    #[test]
    fn the_ai_panel_may_change_the_live_scene_outside_agents_may_not() {
        let Some((_gpu, engine)) = super::test_engine() else { return };
        let mut h = Harness::new();
        let first = h.scene().id.clone();
        h.app.live = Some(crate::live::Live::new(std::rc::Rc::new(engine), std::rc::Rc::default()));
        until_scene(&mut h, "the first scene live", &first, |h| &h.app, Harness::frame);
        let add = json!({ "id": "node.add", "props": { "kind": "velo.blur" } });
        let nodes = h.scene().nodes.len();
        assert!(h.app.agent_call("run_operator", &add, false).unwrap_err().contains("live"), "an outside agent is kept off it");
        assert_eq!(h.scene().nodes.len(), nodes);
        assert!(h.app.agent_call("run_operator", &add, true).is_ok(), "the panel: the user asked, in Velo");
        assert_eq!(h.scene().nodes.len(), nodes + 1);
    }

    #[test]
    fn the_sequence_plays_gives_way_to_a_hand_and_is_written_down() {
        let Some((_gpu, engine)) = super::test_engine() else { return };
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        let first = h.scene().id.clone();
        h.app.run("scene.duplicate", json!({}));
        h.app.run("scene.rename", json!({ "name": "Second" }));
        let second = h.scene().id.clone();
        h.app.live = Some(crate::live::Live::new(std::rc::Rc::new(engine), std::rc::Rc::default()));
        h.app.live.as_ref().unwrap().set_bpm(240.0);
        h.app.workspace = crate::Workspace::Timeline;
        let to = [0.9; velo_core::MACROS];
        h.app.run("sequence.set", json!({ "steps": [{ "scene": first, "bars": 1 }, { "scene": second, "bars": 1, "macros": to }], "again": true }));
        let value = |h: &Harness| h.app.session.project.scene(&second).unwrap().macros[0].value;
        assert_ne!(value(&h), 0.9);
        h.app.command("stage.sequence");
        until_scene(&mut h, "its first block", &first, |h| &h.app, Harness::frame);
        until_scene(&mut h, "its second, a bar later", &second, |h| &h.app, Harness::frame);
        assert_eq!(value(&h), 0.9, "in with its macros");
        until_scene(&mut h, "round to the first", &first, |h| &h.app, Harness::frame);
        // held: it stays past its bar
        h.app.command("stage.hold");
        let beats = h.app.live.as_ref().unwrap().beats();
        while h.app.live.as_ref().unwrap().beats() < beats + 9.0 {
            h.frame(Vec::new());
            assert_eq!(h.app.sequence.at.as_ref().map(|a| a.step), Some(0));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // its settings show on a click
        h.click(h.widget(&format!("{} · 1 bar", h.app.session.project.scene(&first).unwrap().name)).expect("its block").center());
        h.frame(Vec::new());
        assert!(h.widget("Play from here").is_some());
        // a scene that isn't next, by hand: the show is the performer's
        h.app.run("scene.add", json!({}));
        let third = h.scene().id.clone();
        h.app.launch(&third);
        h.frame(Vec::new());
        assert!(!h.app.settings.autopilot.on && !h.app.sequence.hold);
        // written down: what's played goes at the end, as long as it was out
        until_scene(&mut h, "the third by hand", &third, |h| &h.app, Harness::frame);
        h.app.toggle_take();
        let beats = h.app.live.as_ref().unwrap().beats();
        while h.app.live.as_ref().unwrap().beats() < beats + 8.0 {
            h.frame(Vec::new());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        h.app.toggle_take();
        let q = h.app.session.project.sequence.clone();
        assert!(q.steps.len() == 3 && q.steps[2].scene == third && (1..=3).contains(&q.steps[2].bars) && q.steps[2].macros.is_none(), "{q:?}");
        h.app.run("edit.undo", json!({}));
        assert_eq!(h.app.session.project.sequence.steps.len(), 2, "one undo step");
    }

    #[test]
    fn a_timeline_goes_on_to_the_next_and_its_tabs_open_and_undo() {
        // launched, on air or not yet: a slow GPU can take longer over a scene than its bar lasts
        fn until(h: &mut Harness, what: &str, scene: &str) {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while h.app.live.as_ref().unwrap().launched_scene() != Some(scene) {
                assert!(std::time::Instant::now() < deadline, "{what} within 30 s: {}", h.app.live.as_ref().unwrap().mix_state());
                h.frame(Vec::new());
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        let Some((_gpu, engine)) = super::test_engine() else { return };
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        let first = h.scene().id.clone();
        h.app.run("scene.duplicate", json!({}));
        let second = h.scene().id.clone();
        h.app.live = Some(crate::live::Live::new(std::rc::Rc::new(engine), std::rc::Rc::default()));
        h.app.live.as_ref().unwrap().set_bpm(240.0);
        h.app.workspace = crate::Workspace::Timeline;
        h.app.run("sequence.set", json!({ "steps": [{ "scene": first, "bars": 1 }], "again": false, "goes_on": true }));
        // an empty one between them is passed over
        h.app.run("sequence.add", json!({}));
        h.app.run("sequence.add", json!({ "name": "Encore" }));
        h.app.run("sequence.set", json!({ "steps": [{ "scene": second, "bars": 1 }], "again": false }));
        h.app.run("sequence.open", json!({ "timeline": 0 }));
        h.frame(Vec::new());
        h.app.command("stage.sequence");
        until(&mut h, "the first timeline", &first);
        until(&mut h, "the last, on its own", &second);
        assert_eq!(h.app.session.project.timeline, 2);
        assert!(h.app.settings.autopilot.on);
        // the show is over at the end of the last
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while h.app.settings.autopilot.on {
            assert!(std::time::Instant::now() < deadline, "over within 30 s");
            h.frame(Vec::new());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // a tab opens another, which waits at its start; an undo of an edit there stays there
        h.app.command("stage.sequence");
        h.frame(Vec::new());
        h.click(h.widget("Timeline 1").expect("its tab").center());
        h.frame(Vec::new());
        assert_eq!(h.app.session.project.timeline, 0);
        assert!(!h.app.settings.autopilot.on && h.app.sequence.at.is_none());
        // the key at the end of the row makes one more
        h.click(h.widget("Another timeline: the next song, another act").expect("the +").center());
        h.frame(Vec::new());
        assert_eq!((h.app.session.project.timelines.len(), h.app.session.project.sequence.steps.len()), (3, 0));
        h.app.run("edit.undo", json!({}));
        h.frame(Vec::new());
        assert_eq!(h.app.session.project.timelines.len(), 2);
        // another opened while one plays: nothing of it goes out by itself
        h.app.command("stage.sequence");
        until(&mut h, "the first again", &first);
        h.app.run("sequence.open", json!({ "timeline": 2 }));
        h.frame(Vec::new());
        assert!(!h.app.settings.autopilot.on && h.app.live.as_ref().unwrap().launched_scene() == Some(first.as_str()));
        // one just like the one that's open isn't it
        h.app.run("sequence.add", json!({}));
        h.app.run("sequence.add", json!({}));
        h.frame(Vec::new());
        h.app.sequence.head = 3.0;
        h.app.run("sequence.open", json!({ "timeline": 3 }));
        h.frame(Vec::new());
        assert_eq!(h.app.sequence.head, 0.0, "at its start");
    }

    #[test]
    fn the_show_check_names_what_would_go_wrong() {
        let mut h = Harness::new();
        let status = |h: &Harness, what: &str| h.app.check_json().as_array().unwrap().iter().find(|r| r["what"].as_str().unwrap().contains(what)).map(|r| r["status"].as_str().unwrap().to_string());
        assert_eq!(status(&h, "Every file is there").as_deref(), Some("fine"));
        h.app.run("sequence.set", json!({ "steps": [], "audio": { "path": if cfg!(windows) { "C:/nowhere/night.mp3" } else { "/nowhere/night.mp3" }, "bpm": 128.0, "at": 0.0 } }));
        h.app.run("lights.set", json!({ "lights": [{ "name": "PAR" }] }));
        use velo_core::{Behavior, Binding, Control, MidiMsg, Target};
        h.app.session.project.bindings.push(Binding { control: Control::Midi { port: Some("APC mini".into()), channel: 0, msg: MidiMsg::Note(3) }, target: Target::Blackout, behavior: Behavior::Toggle });
        for (what, how) in [("Files missing: 1", "broken"), ("APC mini isn't connected", "broken"), ("The lights are off", "look"), ("Scenes never tried", "look")] {
            assert_eq!(status(&h, what).as_deref(), Some(how), "{what}");
        }
        // its dialog, and a row's button
        h.ctx.enable_accesskit();
        h.app.command("stage.check");
        for _ in 0..3 {
            h.frame(Vec::new());
        }
        h.click(h.widget("Open").expect("the lights' button").center());
        h.frame(Vec::new());
        assert!(!h.app.check.open && h.app.lights.open);
    }

    #[test]
    fn the_layers_panel_stacks_fades_and_takes_scenes() {
        let mut h = Harness::new();
        let first = h.scene().id.clone();
        h.app.run("scene.duplicate", json!({}));
        h.app.run("scene.rename", json!({ "name": "Haze" }));
        let haze = h.scene().id.clone();
        h.app.run("scene.set_layer", json!({ "layer": "Top" }));
        h.app.run("scene.select", json!({ "scene": first }));
        h.ctx.enable_accesskit();
        h.app.command("stage.layers");
        for _ in 0..4 {
            h.frame(Vec::new());
        }
        let fader = h.widget("Opacity of Haze").unwrap();
        h.drag(fader.right_center() - vec2(1.0, 0.0), fader.center());
        let opacity = h.app.session.project.scene(&haze).unwrap().opacity;
        assert!(opacity.is_some_and(|o| (o - 0.5).abs() < 0.02), "{opacity:?}");
        // dragged by its picture under the scene on air: one undo step each
        let row = h.widget("Opacity of Haze").unwrap().left_center() - vec2(50.0, 10.0);
        h.drag(row, row + vec2(0.0, 95.0));
        h.frame(Vec::new());
        let layer = |h: &Harness| h.app.session.project.scene(&haze).unwrap().layer;
        assert_eq!(layer(&h), velo_core::Layer::Bottom);
        h.app.run("edit.undo", json!({}));
        assert_eq!(layer(&h), velo_core::Layer::Top);
        h.app.run("edit.undo", json!({}));
        assert_eq!(h.app.session.project.scene(&haze).unwrap().opacity, None);
        // one from the list, let go under them all
        h.app.run("scene.add", json!({ "name": "Floor" }));
        let floor = h.scene().id.clone();
        h.app.run("scene.select", json!({ "scene": first }));
        h.frame(Vec::new());
        let under = h.widget("Opacity of Haze").unwrap().left_center() + vec2(-50.0, 70.0);
        egui::DragAndDrop::set_payload(&h.ctx, crate::widgets::SceneDrag(floor.clone()));
        h.drag(under, under + vec2(0.0, 6.0));
        h.frame(Vec::new());
        assert_eq!(h.app.session.project.scene(&floor).unwrap().layer, velo_core::Layer::Bottom);
    }

    #[test]
    fn the_timelines_tracks_pull_taller_and_take_scenes() {
        let mut h = Harness::new();
        let scene = h.scene().clone();
        h.app.workspace = crate::Workspace::Timeline;
        h.ctx.enable_accesskit();
        for _ in 0..3 {
            h.frame(Vec::new());
        }
        let (tabs, bar) = (crate::timeline::TABS_H, h.app.theme.bar_h);
        let top = h.widget("Export").unwrap().center().y - bar / 2.0 - tabs;
        h.move_to(pos2(700.0, top + 2.0));
        h.button(pos2(700.0, top + 2.0), true, NONE);
        // slowly: no step is a whole point
        for k in 1..=150 {
            h.move_to(pos2(700.0, top - k as f32 * 0.4));
        }
        h.button(pos2(700.0, top - 60.0), false, NONE);
        h.frame(Vec::new());
        let track = h.widget("Playhead").unwrap();
        assert!((track.top() - (top - 60.0 + tabs + bar)).abs() < 3.0, "as far as it was pulled");
        // a scene's card, from the list onto the tracks
        let card = h.widget(&scene.name).unwrap();
        h.drag(card.center(), track.center() + vec2(0.0, 80.0));
        let blocks = |h: &Harness| h.app.session.project.sequence.steps.iter().map(|s| (s.scene.clone(), s.bars)).collect::<Vec<_>>();
        assert_eq!(blocks(&h), [(scene.id.clone(), 8)]);
        // picked, its keys work, but neither from behind a dialog nor while it's being stretched
        let block = h.widget(&format!("{} · 8 bars", scene.name)).unwrap();
        h.click(block.center());
        h.app.show_help = true;
        h.key(Key::Delete, NONE);
        h.app.show_help = false;
        h.frame(Vec::new());
        h.move_to(block.right_center() - vec2(2.0, 0.0));
        h.button(block.right_center() - vec2(2.0, 0.0), true, NONE);
        h.move_to(block.center());
        h.key(Key::Delete, NONE);
        h.move_to(block.center() + vec2(1.0, 0.0));
        h.button(block.center(), false, NONE);
        h.frame(Vec::new());
        assert_eq!(blocks(&h), [(scene.id.clone(), 4)]);
        h.key(Key::D, Modifiers::COMMAND);
        assert_eq!(blocks(&h).len(), 2);
        h.key(Key::Delete, NONE);
        assert_eq!(blocks(&h).len(), 1);
    }

    #[test]
    fn the_timelines_playhead_goes_by_keys_and_a_block_has_its_menu() {
        let Some((_gpu, engine)) = super::test_engine() else { return };
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        let scene = h.scene().clone();
        h.app.live = Some(crate::live::Live::new(std::rc::Rc::new(engine), std::rc::Rc::default()));
        h.app.workspace = crate::Workspace::Timeline;
        h.app.run("sequence.set", json!({ "steps": [{ "scene": scene.id, "bars": 4 }, { "scene": scene.id, "bars": 8 }] }));
        for _ in 0..3 {
            h.frame(Vec::new());
        }
        let bar = |h: &Harness| h.app.sequence.head / 4.0;
        h.key(Key::ArrowRight, NONE);
        h.key(Key::ArrowRight, NONE);
        h.key(Key::ArrowLeft, NONE);
        assert_eq!(bar(&h), 1.0);
        h.key(Key::Home, NONE);
        h.key(Key::ArrowLeft, NONE);
        assert_eq!(bar(&h), 0.0, "never before the start");
        // the second block's menu: from there, playing; Space pauses it
        let block = h.widget(&format!("{} · 8 bars", scene.name)).unwrap().center();
        let pick = |h: &mut Harness, what: &str| {
            h.move_to(block);
            for pressed in [true, false] {
                h.frame(vec![Event::PointerButton { pos: block, button: PointerButton::Secondary, pressed, modifiers: NONE }]);
            }
            h.frame(Vec::new());
            let line = h.widget(what).unwrap().center();
            h.click(line);
            h.frame(Vec::new());
        };
        pick(&mut h, &format!("{}  Play from here", icons::PLAY));
        assert!(h.app.settings.autopilot.on && h.app.settings.autopilot.sequence);
        assert!((4.0..4.5).contains(&bar(&h)), "{}", bar(&h));
        h.key(Key::Space, NONE);
        assert!(!h.app.settings.autopilot.on);
        pick(&mut h, &format!("{}  Remove", icons::TRASH));
        assert_eq!(h.app.session.project.sequence.steps.iter().map(|s| s.bars).collect::<Vec<_>>(), [4]);
    }

    #[test]
    fn the_timelines_music_leads_the_clock() {
        let (Some((_gpu, engine)), Some(ffmpeg)) = (super::test_engine(), velo_engine::record::ffmpeg()) else { return };
        let file = std::env::temp_dir().join(format!("velo-timeline-{}.wav", std::process::id()));
        let made = std::process::Command::new(ffmpeg).args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=220:duration=12"]).arg(&file).status();
        assert!(made.is_ok_and(|s| s.success()));
        let mut h = Harness::new();
        h.ctx.enable_accesskit();
        let first = h.scene().id.clone();
        h.app.run("scene.duplicate", json!({}));
        h.app.run("scene.rename", json!({ "name": "Second" }));
        let second = h.scene().id.clone();
        h.app.live = Some(crate::live::Live::new(std::rc::Rc::new(engine), std::rc::Rc::default()));
        h.app.workspace = crate::Workspace::Live;
        h.app.run("sequence.set", json!({ "steps": [{ "scene": first, "bars": 1 }, { "scene": second, "bars": 1 }], "again": true, "audio": { "path": file, "bpm": 150.0, "at": 1.0 } }));
        let asked = std::time::Instant::now();
        while h.app.song().is_none() {
            h.frame(Vec::new());
            assert!(asked.elapsed().as_secs() < 20, "the music is read");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // from the second bar's third beat: at once, the clock taken up there
        h.app.sequence.seek(6.0);
        h.app.command("stage.sequence");
        until_scene(&mut h, "the block under the playhead", &second, |h| &h.app, Harness::frame);
        until_scene(&mut h, "round to the first, on the music's beat", &first, |h| &h.app, Harness::frame);
        let live = h.app.live.as_ref().unwrap();
        let place = live.audio.timeline.clone().expect("the music plays");
        assert_eq!(live.clock()[0], 150.0);
        // the music, the playhead and the clock all in the same place
        let (heard, head, beats) = (place.second().map(|s| (s - 1.0) * 2.5).unwrap(), h.app.sequence.head, live.beats());
        let apart = |a: f64, b: f64| ((a - b + 2.0).rem_euclid(4.0) - 2.0).abs();
        assert!(apart(heard, head) < 0.35 && apart(head, beats) < 0.35, "{heard:.2} {head:.2} {beats:.2}");
        // paused, it's quiet, the playhead where it was
        h.app.command("stage.sequence");
        h.frame(Vec::new());
        h.frame(Vec::new());
        assert!(h.app.live.as_ref().unwrap().audio.timeline.is_none() && h.app.sequence.head > 0.0);
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn layer_visibility_leaves_the_selected_scene_alone() {
        let Some((_gpu, engine)) = super::test_engine() else { return };
        let mut h = Harness::new();
        let first = h.scene().id.clone();
        h.app.run("scene.add", json!({"name":"Overlay"}));
        let layer = h.scene().id.clone();
        h.app.run("scene.set_layer", json!({"scene":layer,"layer":"Top"}));
        h.app.run("scene.select", json!({"scene":first}));
        h.app.live = Some(crate::live::Live::new(std::rc::Rc::new(engine), std::rc::Rc::default()));
        h.ctx.enable_accesskit();
        h.app.settings.panels.scenes = true;
        for compact in [false, true] {
            h.app.settings.scenes_compact = compact;
            h.frame(Vec::new());
            h.frame(Vec::new());
            let card = h.widget("Overlay").unwrap();
            let eye = pos2(card.right() - 17., if compact { card.center().y } else { card.top() + 18. });
            h.click(eye);
            assert_eq!(h.scene().id, first);
            assert_eq!(h.app.live.as_ref().unwrap().off.contains(&layer), !compact);
        }
    }

    #[test]
    fn audio_header_opens_input_menu_and_kick_meters_adjust_thresholds() {
        let Some((_gpu, engine)) = super::test_engine() else { return };
        let mut h = Harness::new();
        h.app.run("node.add", json!({"kind":velo_core::AUDIO,"pos":[-190,-215]}));
        h.app.run("node.add", json!({"kind":velo_core::BEAT_KICK,"pos":[40,-215]}));
        let kick = h.scene().nodes.last().unwrap().id.clone();
        h.app.live = Some(crate::live::Live::new(std::rc::Rc::new(engine), std::rc::Rc::default()));
        h.ctx.enable_accesskit();
        for _ in 0..4 {
            h.frame(vec![]);
        }
        h.click(h.widget("Audio source").unwrap().center());
        assert!(egui::Popup::is_any_open(&h.ctx));
        h.key(Key::Escape, NONE);
        h.frame(vec![]);
        for (label, key) in [("Minimum strength", "threshold"), ("Trigger threshold", "trigger_level")] {
            let b = h.widget(label).unwrap();
            h.drag(b.center(), b.center() + vec2(b.width() * 0.25, 0.));
            let n = h.scene().nodes.iter().find(|n| n.id == kick).unwrap();
            assert!((n.params[key][0] - 0.75).abs() < 0.02);
        }
    }

    #[test]
    fn live_pads_launch_without_editing_the_studio_scene() {
        let Some((_gpu, engine)) = super::test_engine() else { return };
        let mut h = Harness::new();
        let first = h.scene().id.clone();
        h.app.run("scene.add", json!({"name":"Second pad"}));
        h.app.run("node.add", json!({"kind":"velo.noise"}));
        h.app.run("scene.set_launch", json!({"transition":"Cut","quantize":"Off"}));
        let second = h.scene().id.clone();
        h.app.run("scene.select", json!({"scene":first}));
        h.app.live = Some(crate::live::Live::new(std::rc::Rc::new(engine), std::rc::Rc::default()));
        h.ctx.enable_accesskit();
        until_scene(&mut h, "first scene", &first, |h| &h.app, Harness::frame);
        h.click(h.widget("Live").unwrap().center());
        for _ in 0..4 {
            h.frame(Vec::new());
        }
        assert!(h.app.live.as_ref().unwrap().program_monitor);
        let start = std::time::Instant::now();
        while !h.app.live.as_ref().unwrap().mix_ready() {
            assert!(start.elapsed().as_secs() < 30, "waiting for cue: {}", h.app.live.as_ref().unwrap().mix_state());
            h.frame(Vec::new());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        h.frame(Vec::new());
        let fader = h.widget("Manual transition").unwrap();
        h.drag(fader.left_center() + vec2(12., 0.), fader.center());
        assert!((h.app.live.as_ref().unwrap().mix - 0.5).abs() < 0.03);
        h.click(h.widget("Cancel").unwrap().center());
        assert_eq!(h.app.live.as_ref().unwrap().mix, 0.);
        h.click(h.widget("Second pad").unwrap().center());
        until_scene(&mut h, "pad on air", &second, |h| &h.app, Harness::frame);
        assert_eq!(h.scene().id, first);
        h.click(h.widget("Studio").unwrap().center());
        h.frame(Vec::new());
        assert_eq!(h.app.live.as_ref().unwrap().live_scene(), Some(second.as_str()));
        assert!(!h.app.live.as_ref().unwrap().program_monitor);
    }

    #[test]
    fn number_keys_and_a_space_tap_launch_scenes_on_the_engine() {
        let Some((_gpu, engine)) = super::test_engine() else { return };
        let mut h = Harness::new();
        let first = h.scene().id.clone();
        // a second scene that goes out at once, never built before its key is pressed
        h.app.run("scene.add", json!({ "name": "Drop" }));
        h.app.run("node.add", json!({ "kind": "velo.noise" }));
        h.app.run("scene.set_launch", json!({ "transition": "Cut", "quantize": "Off" }));
        let second = h.scene().id.clone();
        h.app.run("scene.select", json!({ "scene": first }));
        h.app.live = Some(crate::live::Live::new(std::rc::Rc::new(engine), std::rc::Rc::default()));
        // at start the selected scene goes live; the other isn't built (a launch builds it first)
        until_scene(&mut h, "the first scene live", &first, |h| &h.app, Harness::frame);
        h.key(Key::Num2, NONE);
        until_scene(&mut h, "scene 2 launched by its key", &second, |h| &h.app, Harness::frame);
        // the first scene, selected and not live: its preview, and Space launches it…
        h.app.run("scene.set_launch", json!({ "scene": first, "transition": "Cut", "quantize": "Off" }));
        h.frame(Vec::new());
        assert_eq!(h.app.session.active_scene.as_deref(), Some(first.as_str()));
        h.key(Key::Space, NONE);
        until_scene(&mut h, "a Space tap launching the selected scene", &first, |h| &h.app, Harness::frame);
        // …but not when it's held to pan the canvas
        h.app.run("scene.select", json!({ "scene": second }));
        let at = Harness::center();
        h.frame(vec![Event::Key { key: Key::Space, physical_key: Some(Key::Space), pressed: true, repeat: false, modifiers: NONE }]);
        h.drag(at, at + vec2(40.0, 0.0));
        h.frame(vec![Event::Key { key: Key::Space, physical_key: Some(Key::Space), pressed: false, repeat: false, modifiers: NONE }]);
        for _ in 0..20 {
            h.frame(Vec::new());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(h.app.live.as_ref().unwrap().live_scene(), Some(first.as_str()), "a pan isn't a launch");
        // 3 has no scene: nothing happens
        h.key(Key::Num3, NONE);
        h.frame(Vec::new());
        assert_eq!(h.app.live.as_ref().unwrap().live_scene(), Some(first.as_str()));
    }
}

#[cfg(test)]
mod midi_tests {
    use std::time::Instant;

    use eframe::egui::{self, Event, RawInput};
    use eframe::egui::{Key, Modifiers, PointerButton, Pos2, Rect, Vec2, pos2, vec2};
    use serde_json::json;
    use velo_core::{Behavior, Control, MidiMsg, RelMode, Takeover, Target};

    use crate::App;
    use crate::midi::Event as Midi;

    const SCREEN: Vec2 = vec2(1280.0, 800.0);

    /// The whole UI, headless, with one scene; MIDI comes in through the app's queue.
    struct Ui {
        ctx: egui::Context,
        app: App,
        time: f64,
        access: Option<egui::accesskit::TreeUpdate>,
    }

    impl Ui {
        fn new() -> Self {
            let ctx = egui::Context::default();
            crate::theme::install_fonts(&ctx);
            ctx.enable_accesskit();
            let mut app = App::for_tests();
            app.theme.apply(&ctx);
            app.run("scene.add", json!({}));
            app.run("node.add", json!({ "kind": "velo.kaleido" }));
            let mut ui = Self { ctx, app, time: 0.0, access: None };
            ui.frame(Vec::new());
            ui.frame(Vec::new());
            ui
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 1.0 / 60.0;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)), time: Some(self.time), events, ..Default::default() };
            let (ctx, app) = (&self.ctx, &mut self.app);
            let mut out = ctx.run_ui(input, |ui| app.draw(ui));
            self.access = out.platform_output.accesskit_update.take();
            out.drop_without_applying_deltas();
        }

        fn widget(&self, label: &str) -> Rect {
            let (_, node) = self.access.as_ref().and_then(|a| a.nodes.iter().find(|(_, n)| n.label() == Some(label))).unwrap_or_else(|| panic!("no widget {label:?}"));
            let b = node.bounds().unwrap();
            Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32))
        }

        fn click(&mut self, p: Pos2) {
            self.frame(vec![Event::PointerMoved(p)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
            }
        }

        fn key(&mut self, key: Key) {
            for pressed in [true, false] {
                self.frame(vec![Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Modifiers::NONE }]);
            }
        }

        /// A message from a controller, then a frame to take it.
        fn midi(&mut self, channel: u8, msg: MidiMsg, value: u8) {
            self.app.midi.sender().send(Midi { port: "Knobs".into(), at: Instant::now(), channel, msg, value }).unwrap();
            self.frame(Vec::new());
        }

        fn macro_value(&self, i: usize) -> f32 {
            self.app.session.active().unwrap().macros[i].value
        }
    }

    #[test]
    fn osc_moves_macros_selects_scenes_and_runs_operators() {
        use crate::osc::{Arg, Message};
        let mut h = Ui::new();
        let m = |address: &str, args: Vec<Arg>| Message { address: address.into(), args, at: Instant::now() };
        assert!(h.app.apply_osc(&m("/velo/scene/macro/1", vec![Arg::Float(0.9)]), 1.0));
        assert!((h.macro_value(0) - 0.9).abs() < 1e-6, "{}", h.macro_value(0));
        assert!(!h.app.apply_osc(&m("/velo/scene/macro/9", vec![Arg::Float(0.5)]), 1.0), "there are 8 macros");
        // anything, over the network: only once allowed
        h.app.settings.osc.ops = true;
        assert!(h.app.apply_osc(&m("/velo/op/scene.add", vec![Arg::Str(r#"{"name": "From OSC"}"#.into())]), 1.0));
        assert_eq!(h.app.session.active().map(|s| s.name.as_str()), Some("From OSC"));
        assert!(h.app.apply_osc(&m("/velo/scene/select", vec![Arg::Int(1)]), 1.0));
        assert_eq!(h.app.session.active_scene, h.app.session.project.scenes.first().map(|s| s.id.clone()));
        assert!(h.app.apply_osc(&m("/velo/scene/select", vec![Arg::Str("from osc".into())]), 1.0), "by name, any case");
        assert!(!h.app.apply_osc(&m("/velo/op/rm.rf", vec![]), 1.0), "only operators");
        assert!(!h.app.apply_osc(&m("/velo/nothing", vec![]), 1.0));
    }

    #[test]
    fn an_endless_encoder_is_learned_as_one_and_turns_by_clicks() {
        let mut h = Ui::new();
        h.key(Key::L);
        h.click(h.widget("Macro 1 0 %").center());
        // three clicks clockwise in two's complement: only an encoder sends that
        for _ in 0..3 {
            h.midi(0, MidiMsg::Cc(30), 1);
        }
        let b = h.app.session.project.bindings.first().expect("bound");
        assert_eq!(b.behavior, Behavior::Relative { mode: RelMode::TwosComplement, step: 1.0 / 128.0 });
        h.key(Key::Escape);
        assert_eq!(h.macro_value(0), 0.0, "the learning turn moved nothing");
        for _ in 0..8 {
            h.midi(0, MidiMsg::Cc(30), 2);
        }
        assert!((h.macro_value(0) - 16.0 / 128.0).abs() < 1e-6, "8 messages of 2 clicks: {}", h.macro_value(0));
        h.midi(0, MidiMsg::Cc(30), 127);
        assert!((h.macro_value(0) - 15.0 / 128.0).abs() < 1e-6, "one click back");
    }

    #[test]
    fn learn_binds_the_clicked_control_to_the_first_knob_that_moves() {
        let mut h = Ui::new();
        h.key(Key::L);
        assert!(h.app.learn.on, "L starts learn mode");
        h.click(h.widget("Macro 1 0 %").center());
        assert_eq!(h.app.learn.target, Some(Target::Macro(0)), "a click picks the control, it doesn't turn it");
        // jitter of one step doesn't count; two steps bind
        h.midi(0, MidiMsg::Cc(21), 64);
        h.midi(0, MidiMsg::Cc(21), 65);
        assert!(h.app.session.project.bindings.is_empty());
        h.midi(0, MidiMsg::Cc(21), 66);
        let b = h.app.session.project.bindings.first().expect("bound");
        assert_eq!(b.control, Control::Midi { port: Some("Knobs".into()), channel: 0, msg: MidiMsg::Cc(21) });
        assert_eq!((&b.target, b.behavior), (&Target::Macro(0), Behavior::Absolute { takeover: Takeover::Pickup }));
        assert_eq!(h.app.learn.target, None, "learn mode goes on to the next control");
        assert_eq!(h.macro_value(0), 0.0, "the learning move moved nothing");
        // a pad on a scene card: a note-on binds it
        h.click(h.widget("Scene 1").center());
        h.midi(9, MidiMsg::Note(36), 0);
        assert_eq!(h.app.session.project.bindings.len(), 1, "a note-off isn't a press");
        h.midi(9, MidiMsg::Note(36), 100);
        assert_eq!(h.app.session.project.binding(&Target::LaunchScene(0)).map(|b| b.behavior), Some(Behavior::Trigger));
        h.key(Key::Escape);
        assert!(!h.app.learn.on);
        // the knob is at 66 (52 %), the macro at 0: it picks up only once it gets there
        h.midi(0, MidiMsg::Cc(21), 70);
        assert_eq!(h.macro_value(0), 0.0, "soft takeover: not yet");
        h.midi(0, MidiMsg::Cc(21), 0);
        h.midi(0, MidiMsg::Cc(21), 50);
        assert!((h.macro_value(0) - 50.0 / 127.0).abs() < 1e-6, "picked up, then followed: {}", h.macro_value(0));
        h.midi(0, MidiMsg::Cc(21), 60);
        assert_eq!(h.app.session.undo_label(), Some("Set Macro"));
        h.app.run("edit.undo", json!({}));
        assert_eq!(h.macro_value(0), 0.0, "a sweep from a controller is one undo step");
        // a variation on a pad, bound by the operator: each press recalls it
        h.app.run("macro.set", json!({ "index": 0, "value": 0.25 }));
        h.app.run("variation.store", json!({}));
        h.app.run("macro.set", json!({ "index": 0, "value": 1.0 }));
        h.app.run("binding.add", json!({ "control": { "Midi": { "port": null, "channel": 0, "msg": { "Note": 40 } } }, "target": { "Variation": 0 }, "behavior": "Trigger" }));
        h.midi(0, MidiMsg::Note(40), 127);
        assert_eq!(h.macro_value(0), 0.25, "any port: the pad recalls A");
    }

    #[test]
    fn a_key_is_learned_and_flips_a_macro_and_a_parameter_between_their_ends() {
        let mut h = Ui::new();
        h.key(Key::L);
        h.click(h.widget("Macro 1 0 %").center());
        h.key(Key::Num4);
        let b = h.app.session.project.bindings.first().expect("bound").clone();
        assert_eq!((b.control, b.target, b.behavior), (Control::Key("4".into()), Target::Macro(0), Behavior::Toggle));
        assert_eq!(h.macro_value(0), 0.0, "the learning press moved nothing");
        assert!(h.app.learn.on && h.app.learn.target.is_none(), "learn mode goes on to the next control");
        assert_eq!(h.app.binding_label(&Target::Macro(0)).as_deref(), Some("Key 4"), "its badge");
        // L is never learned: with a control waiting it still leaves learn mode
        h.click(h.widget("Macro 2 0 %").center());
        assert_eq!(h.app.learn.target, Some(Target::Macro(1)));
        h.key(Key::L);
        assert!(!h.app.learn.on && h.app.learn.target.is_none() && h.app.session.project.bindings.len() == 1);
        // each press flips the macro; a held key's repeats, its release and Shift+4 don't
        let four = |pressed: bool, modifiers: Modifiers| vec![Event::Key { key: Key::Num4, physical_key: Some(Key::Num4), pressed, repeat: false, modifiers }];
        h.frame(four(true, Modifiers::NONE));
        assert_eq!(h.macro_value(0), 1.0);
        // (egui marks a press of a key that is still down as a repeat)
        h.frame(four(true, Modifiers::NONE));
        h.frame(four(false, Modifiers::NONE));
        h.frame(four(true, Modifiers::SHIFT));
        h.frame(four(false, Modifiers::SHIFT));
        assert_eq!(h.macro_value(0), 1.0);
        h.key(Key::Num4);
        assert_eq!(h.macro_value(0), 0.0);
        // a parameter on a function key, bound by the operator: from one end of its range to the other
        let node = h.app.session.active().unwrap().nodes[0].id.clone();
        let target = Target::Param { node: node.clone(), param: "zoom".into() };
        h.app.run("binding.add", json!({ "control": { "Key": "F5" }, "target": { "Param": { "node": node, "param": "zoom" } }, "behavior": "Toggle" }));
        let end = if h.app.travel(&target).expect("a parameter") >= 0.5 { 0.0 } else { 1.0 };
        h.key(Key::F5);
        assert!((h.app.travel(&target).unwrap() - end).abs() < 1e-4, "{:?}", h.app.travel(&target));
        let p = h.app.param_ref(&node, "zoom").unwrap();
        assert!((p.value[p.axis] - if end == 1.0 { p.info.max } else { p.info.min }).abs() < 1e-4, "its end, in its units: {}", p.value[p.axis]);
        h.key(Key::F5);
        assert!((h.app.travel(&target).unwrap() - (1.0 - end)).abs() < 1e-4);
        // Forget, from the control's menu, is the operator: undoable
        h.app.run("binding.remove", json!({ "target": { "Macro": 0 } }));
        h.key(Key::Num4);
        assert_eq!(h.macro_value(0), 0.0, "forgotten");
        h.app.run("edit.undo", json!({}));
        h.key(Key::Num4);
        assert_eq!(h.macro_value(0), 1.0);
    }

    #[test]
    fn a_project_key_wins_over_the_keymap_and_typing_fires_nothing() {
        let mut h = Ui::new();
        // P is the keymap's: it hides the preview
        h.key(Key::P);
        assert!(h.app.settings.hide_preview);
        // bound in the project (here over OSC, as an outside tool would), it's the project's
        let bind = r#"{"control": {"Key": "P"}, "target": {"Macro": 0}, "behavior": "Toggle"}"#;
        let op = crate::osc::Message { address: "/velo/op/binding.add".into(), args: vec![crate::osc::Arg::Str(bind.into())], at: Instant::now() };
        assert!(!h.app.apply_osc(&op, 1.0), "anything over the network: off until allowed");
        h.app.settings.osc.ops = true;
        assert!(h.app.apply_osc(&op, 1.0));
        h.key(Key::P);
        assert!(h.app.settings.hide_preview && h.macro_value(0) == 1.0, "the binding, not the command");
        // with a dialog open neither runs
        h.app.show_help = true;
        h.key(Key::P);
        h.app.show_help = false;
        assert!(h.app.settings.hide_preview && h.macro_value(0) == 1.0, "a dialog has the keyboard");
        // nor while typing in a field (the canvas' search)
        h.app.command("canvas.find");
        h.frame(Vec::new());
        h.frame(Vec::new());
        assert!(h.ctx.text_edit_focused(), "the search field has the keyboard");
        h.frame(vec![Event::Key { key: Key::P, physical_key: Some(Key::P), pressed: true, repeat: false, modifiers: Modifiers::NONE }, Event::Text("p".into())]);
        h.frame(vec![Event::Key { key: Key::P, physical_key: Some(Key::P), pressed: false, repeat: false, modifiers: Modifiers::NONE }]);
        assert!(h.app.settings.hide_preview && h.macro_value(0) == 1.0, "typing is typing");
        h.app.canvas.find = None;
        h.frame(Vec::new());
        h.frame(Vec::new());
        assert!(!h.ctx.text_edit_focused());
        // unbound, the key is the keymap's again
        h.app.run("binding.remove", json!({ "target": { "Macro": 0 } }));
        h.key(Key::P);
        assert!(!h.app.settings.hide_preview && h.macro_value(0) == 1.0);
        // an agent binds it back through the bridge: the same control as JSON
        let call = json!({ "id": "binding.add", "props": { "control": { "Key": "P" }, "target": { "Macro": 0 }, "behavior": "Toggle" } });
        h.app.agent_call("run_operator", &call, true).expect("the agents' bridge takes a key");
        h.key(Key::P);
        assert!(!h.app.settings.hide_preview && h.macro_value(0) == 0.0);
    }

    #[test]
    fn momentary_holds_while_held_and_feedback_sends_only_changes_never_echoes() {
        let mut h = Ui::new();
        let bind = |h: &mut Ui, msg: serde_json::Value, target: serde_json::Value, behavior: serde_json::Value| {
            h.app.run("binding.add", json!({ "control": { "Midi": { "port": null, "channel": 0, "msg": msg } }, "target": target, "behavior": behavior }));
        };
        // held: on while the pad is down, off at its note-off, a note-on at 0, a CC under the middle
        bind(&mut h, json!({ "Note": 36 }), json!({ "Macro": 0 }), json!("Momentary"));
        bind(&mut h, json!({ "Cc": 40 }), json!({ "Macro": 1 }), json!("Momentary"));
        h.midi(0, MidiMsg::Note(36), 100);
        assert_eq!(h.macro_value(0), 1.0);
        h.midi(0, MidiMsg::Note(36), 0);
        assert_eq!(h.macro_value(0), 0.0, "let go");
        h.midi(0, MidiMsg::Cc(40), 127);
        h.midi(0, MidiMsg::Cc(40), 127);
        assert_eq!(h.macro_value(1), 1.0, "held, not flipped back");
        h.midi(0, MidiMsg::Cc(40), 0);
        assert_eq!(h.macro_value(1), 0.0);
        // feedback, once asked for and the controller's output is open: everything once, then only changes
        h.frame(Vec::new());
        assert!(h.app.midi.sent().is_empty(), "off until asked for");
        h.app.settings.midi_feedback = true;
        *h.app.midi.outs.lock().unwrap() = vec!["Knobs".into()];
        h.frame(Vec::new());
        assert_eq!(h.app.midi.sent(), [[0x90, 36, 0], [0xB0, 40, 0]]);
        h.frame(Vec::new());
        assert!(h.app.midi.sent().is_empty(), "only what changes");
        // a toggle: the press isn't echoed back; once let go, the pad is lit to say it's on
        bind(&mut h, json!({ "Note": 37 }), json!({ "Macro": 2 }), json!("Toggle"));
        h.frame(Vec::new());
        assert_eq!(h.app.midi.sent(), [[0x90, 37, 0]]);
        h.midi(0, MidiMsg::Note(37), 127);
        assert_eq!((h.macro_value(2), h.app.midi.sent()), (1.0, vec![]), "what came in isn't sent back");
        h.midi(0, MidiMsg::Note(37), 0);
        assert_eq!(h.app.midi.sent(), [[0x90, 37, 127]]);
        // a knob: its own move isn't echoed; a change from elsewhere (the mouse, an agent) is sent
        bind(&mut h, json!({ "Cc": 21 }), json!({ "Macro": 3 }), json!({ "Absolute": { "takeover": "Jump" } }));
        h.frame(Vec::new());
        h.app.midi.sent();
        h.midi(0, MidiMsg::Cc(21), 64);
        assert!((h.macro_value(3) - 64.0 / 127.0).abs() < 1e-6 && h.app.midi.sent().is_empty());
        h.app.run("macro.set", json!({ "index": 3, "value": 1.0 }));
        h.frame(Vec::new());
        assert_eq!(h.app.midi.sent(), [[0xB0, 21, 127]]);
        // a port of another controller gets nothing; off again, nothing more goes out
        h.app.run("binding.add", json!({ "control": { "Midi": { "port": "Pads", "channel": 0, "msg": { "Note": 50 } } }, "target": "Freeze", "behavior": "Toggle" }));
        h.app.settings.midi_feedback = false;
        h.app.run("macro.set", json!({ "index": 3, "value": 0.0 }));
        h.frame(Vec::new());
        assert!(h.app.midi.sent().is_empty());
        // on again: everything once more (the controller may have been reset meanwhile)
        h.app.settings.midi_feedback = true;
        h.frame(Vec::new());
        assert_eq!(h.app.midi.sent().len(), 4);
    }

    #[test]
    fn an_osc_address_is_learned_and_drives_what_its_bound_to() {
        use crate::osc::{Arg, Message};
        let mut h = Ui::new();
        let m = |address: &str, value: f64| Message { address: address.into(), args: vec![Arg::Float(value)], at: Instant::now() };
        assert!(!h.app.apply_osc(&m("/1/fader1", 0.5), 1.0), "unknown until bound");
        // learn: a fader moved two steps binds it as a knob
        h.key(Key::L);
        h.click(h.widget("Macro 1 0 %").center());
        h.app.apply_osc(&m("/1/fader1", 0.51), 1.0);
        assert!(h.app.session.project.bindings.is_empty(), "less than two steps");
        h.app.apply_osc(&m("/1/fader1", 0.6), 1.0);
        let b = h.app.session.project.bindings.first().expect("bound").clone();
        assert_eq!((b.control, b.behavior), (Control::Osc("/1/fader1".into()), Behavior::Absolute { takeover: Takeover::Pickup }));
        assert_eq!(h.macro_value(0), 0.0, "the learning move moved nothing");
        // a button pressed binds as a pad: it flips the macro
        h.click(h.widget("Macro 2 0 %").center());
        h.app.apply_osc(&m("/1/push1", 1.0), 1.0);
        assert_eq!(h.app.session.project.binding(&Target::Macro(1)).map(|b| b.behavior), Some(Behavior::Toggle));
        h.key(Key::Escape);
        // the fader picks the macro up once it gets there, then follows
        assert!(h.app.apply_osc(&m("/1/fader1", 0.3), 2.0));
        assert_eq!(h.macro_value(0), 0.0, "soft takeover: not yet");
        h.app.apply_osc(&m("/1/fader1", 0.0), 2.0);
        h.app.apply_osc(&m("/1/fader1", 0.25), 2.0);
        assert!((h.macro_value(0) - 0.25).abs() < 1e-6, "{}", h.macro_value(0));
        // the button: a press flips, a release doesn't; held as Momentary, its release lets go
        h.app.apply_osc(&m("/1/push1", 0.0), 2.0);
        h.app.apply_osc(&m("/1/push1", 1.0), 2.0);
        h.app.apply_osc(&m("/1/push1", 0.0), 2.0);
        assert_eq!(h.macro_value(1), 1.0);
        h.app.run("binding.add", json!({ "control": { "Osc": "/1/push1" }, "target": { "Macro": 1 }, "behavior": "Momentary" }));
        h.app.apply_osc(&m("/1/push1", 1.0), 2.0);
        h.app.apply_osc(&m("/1/push1", 0.0), 2.0);
        assert_eq!(h.macro_value(1), 0.0);
    }

    #[test]
    fn a_key_bound_to_a_scene_launches_it_where_the_keymap_would_launch_another() {
        let Some((_gpu, engine)) = super::test_engine() else { return };
        let mut h = Ui::new();
        let first = h.app.session.active().unwrap().id.clone();
        h.app.run("node.add", json!({ "kind": "velo.output" }));
        // a second scene that goes out at once
        h.app.run("scene.add", json!({ "name": "Drop" }));
        h.app.run("node.add", json!({ "kind": "velo.noise" }));
        h.app.run("scene.set_launch", json!({ "transition": "Cut", "quantize": "Off" }));
        let second = h.app.session.active().unwrap().id.clone();
        h.app.run("scene.select", json!({ "scene": first }));
        h.app.live = Some(crate::live::Live::new(std::rc::Rc::new(engine), std::rc::Rc::default()));
        super::until_scene(&mut h, "the first scene live", &first, |h| &h.app, Ui::frame);
        // the first scene's pad, lit while it plays
        h.app.run("binding.add", json!({ "control": { "Midi": { "port": null, "channel": 0, "msg": { "Note": 36 } } }, "target": { "LaunchScene": 0 }, "behavior": "Trigger" }));
        h.app.settings.midi_feedback = true;
        *h.app.midi.outs.lock().unwrap() = vec!["Knobs".into()];
        h.frame(Vec::new());
        assert_eq!(h.app.midi.sent(), [[0x90, 36, 127]], "the playing scene's pad lit");
        // 1 is the keymap's "launch scene 1"; this project makes it launch scene 2
        h.app.run("binding.add", json!({ "control": { "Key": "1" }, "target": { "LaunchScene": 1 }, "behavior": "Trigger" }));
        h.key(Key::Num1);
        super::until_scene(&mut h, "scene 2 launched by the project's key", &second, |h| &h.app, Ui::frame);
        h.frame(Vec::new());
        assert_eq!(h.app.midi.sent(), [[0x90, 36, 0]], "dark once another plays");
        // the keymap's 1 would have left the first scene on; and B, bound to nothing, is still Blackout
        h.key(Key::B);
        assert!(h.app.live.as_ref().unwrap().blackout);
        // a key takes blackout over, and flips it
        h.app.run("binding.add", json!({ "control": { "Key": "X" }, "target": "Blackout", "behavior": "Toggle" }));
        h.key(Key::X);
        assert!(!h.app.live.as_ref().unwrap().blackout);
    }

    #[test]
    fn a_stopped_loop_gives_the_macro_its_own_value_back() {
        let Some((_gpu, engine)) = super::test_engine() else { return };
        let mut h = Ui::new();
        let scene = h.app.session.active().unwrap().id.clone();
        h.app.live = Some(crate::live::Live::new(std::rc::Rc::new(engine), std::rc::Rc::default()));
        super::until_scene(&mut h, "the scene live", &scene, |h| &h.app, Ui::frame);
        let own = h.app.session.active().unwrap().macros[0].value;
        // a bar recorded with the macro at 0.9, then left at its own value: the loop plays 0.9
        let mut playing = crate::looper::Loop::new(1, 0.0, 0.9);
        assert!(playing.step(0.9, 4.0 - 1e-9) && playing.step(own, 4.0));
        let key = (scene.clone(), 0);
        h.app.live.as_mut().unwrap().loops.insert(key.clone(), playing);
        let sent = |h: &Ui| h.app.live.as_ref().unwrap().sent_macros(&scene).unwrap()[0];
        h.frame(Vec::new());
        assert_eq!(sent(&h), 0.9, "moved with no edit");
        h.app.live.as_mut().unwrap().loops.remove(&key);
        h.frame(Vec::new());
        assert_eq!(sent(&h), own, "stopped with no edit");
    }

    #[test]
    fn a_knob_osc_and_the_tempo_menu_set_the_master_speed() {
        use crate::osc::{Arg, Message};
        let Some((_gpu, engine)) = super::test_engine() else { return };
        let mut h = Ui::new();
        h.app.live = Some(crate::live::Live::new(std::rc::Rc::new(engine), std::rc::Rc::default()));
        let speed = |h: &Ui| h.app.live.as_ref().unwrap().speed;
        // a knob's top is the most, its middle about 1x
        h.app.run("binding.add", json!({ "control": { "Midi": { "port": null, "channel": 0, "msg": { "Cc": 22 } } }, "target": "Speed", "behavior": { "Absolute": { "takeover": "Jump" } } }));
        h.midi(0, MidiMsg::Cc(22), 127);
        assert_eq!(speed(&h), velo_core::MAX_SPEED);
        h.midi(0, MidiMsg::Cc(22), 64);
        assert!((speed(&h) - 1.0).abs() < 0.05, "{}", speed(&h));
        // OSC sets it as it is
        assert!(h.app.apply_osc(&Message { address: "/velo/speed".into(), args: vec![Arg::Float(0.5)], at: Instant::now() }, 1.0));
        assert_eq!(speed(&h), 0.5);
        // the tempo chip's menu puts it back to 1x
        h.frame(Vec::new());
        let chip = h.access.as_ref().and_then(|a| a.nodes.iter().find(|(_, n)| n.label().is_some_and(|l| l.contains(" BPM")))).and_then(|(_, n)| n.bounds()).expect("the tempo chip");
        h.click(pos2(((chip.x0 + chip.x1) / 2.0) as f32, ((chip.y0 + chip.y1) / 2.0) as f32));
        h.frame(Vec::new());
        h.click(h.widget("Back to 1×").center());
        assert_eq!(speed(&h), 1.0);
    }
}
