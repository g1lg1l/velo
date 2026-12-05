//! Our event loop (spike S1): eframe runs as an `ApplicationHandler` inside it
//! (`eframe::create_native`), so the output windows are ours: one per display the picture goes
//! to, and a plain window. The main thread creates output
//! windows and their surfaces; the render thread configures and presents them, and the main
//! thread never waits for it. Fullscreen is a stage window (borderless, covering the display,
//! above other windows), not the OS fullscreen, which on macOS is a Space with an animation.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use eframe::{UserEvent, wgpu};
use velo_engine::projection::{self, Projection};
use velo_engine::{Command, Engine};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId, WindowLevel};

/// Where the output goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A plain window, for trying things out on one screen.
    Window,
    /// A stage window covering the display with this name.
    Display(String),
}

/// A display, as the output menu lists it.
#[derive(Clone, Debug)]
pub struct Display {
    pub name: String,
    /// In pixels.
    pub size: [u32; 2],
    pub hz: Option<f32>,
}

/// UI → event loop: windows can only be made there.
pub enum Request {
    /// An output there too (one already there is picked for the projection's settings).
    Open(Target),
    /// That output closed, or every one (None).
    Close(Option<Target>),
    /// List the displays again (the output menu opened).
    Displays,
    /// Start the engine again (the GPU was lost, or the render thread stopped drawing): the
    /// outputs reopen where they were.
    Restart,
}

/// What the UI and the event loop share. Both live on the main thread.
#[derive(Default)]
pub struct Shared {
    pub requests: Vec<Request>,
    pub displays: Vec<Display>,
    /// Where the outputs are now, in the order they opened: set by the event loop once each
    /// window exists.
    pub outputs: Vec<Target>,
    /// The output whose projection the Output menu sets and adjusting moves (the last opened
    /// unless another is picked): see [`Shared::current`].
    pub picked: Option<Target>,
    /// A restarted engine, for the UI to take up (or why it didn't start).
    pub fresh: Option<Result<Rc<Engine>, String>>,
    /// A display an output was on, unplugged: that output closed, for the UI to say.
    pub unplugged: Option<String>,
    /// That display plugged back in where it was: its output opened again, for the UI to say.
    pub reopened: Option<String>,
    /// Each output's corner pin and masks, by where it goes ([`key`]): the UI keeps them with
    /// the preferences, the event loop sends the one in use to the engine.
    pub projections: std::collections::BTreeMap<String, Projection>,
    /// Adjusting the projection: handles on the output, moved with the mouse and keys there.
    pub adjust: Option<Adjust>,
    /// Outputs closed by hand since the UI last looked, by [`key`]: not opened again at the next
    /// start, as one whose display went is.
    pub closed: Vec<String>,
    /// A Mapping node's corners placed on the outputs, while its editor has them there.
    pub corners: Option<Corners>,
}

impl Shared {
    /// The output whose projection is set up: the one picked while it's open, else the last opened.
    pub fn current(&self) -> Option<&Target> {
        self.picked.as_ref().filter(|p| self.outputs.contains(p)).or(self.outputs.last())
    }

    /// That output set up from now on: a mask being drawn or a handle picked on the one before
    /// ends there, so clicks and arrows never land on another output's points.
    pub fn pick(&mut self, target: Target) {
        if self.current() != Some(&target) {
            self.finish(false);
        }
        self.picked = Some(target);
    }

    /// The current output's projection, made if it has none.
    pub fn projection(&mut self) -> Option<&mut Projection> {
        let key = key(self.current()?).to_string();
        Some(self.projections.entry(key).or_default())
    }

    /// Stops adjusting, or drawing a mask: one left with under three points goes.
    pub fn finish(&mut self, stop: bool) {
        if let Some(p) = self.projection() {
            p.masks.retain(|m| m.len() >= 3);
        }
        if stop {
            self.adjust = None;
        } else if let Some(a) = &mut self.adjust {
            (a.drawing, a.selected) = (false, None);
        }
    }

    /// Starts a new mask: clicks on the output add its points.
    pub fn draw_mask(&mut self) {
        self.finish(false);
        if let Some(p) = self.projection().filter(|p| p.masks.len() < projection::MAX_MASKS) {
            p.masks.push(Vec::new());
            self.adjust = Some(Adjust { drawing: true, ..Default::default() });
        }
    }
}

/// The displays left to right (then top to bottom), each under a name no other has: two
/// projectors of one model, both "EPSON PJ", are "EPSON PJ" and "EPSON PJ (2)", so each opens and
/// keeps its own projection. Ordered by where they stand, the names hold while nothing is moved.
// shortcut: when the first of two goes, the second takes its name (and its projection), and
// the menu shows it unticked while its output, kept by its handle, stays open; winit has no
// identity for a display that holds across every platform and restart to key them by instead
fn monitors(event_loop: &ActiveEventLoop) -> Vec<(String, winit::monitor::MonitorHandle)> {
    let mut all: Vec<_> = event_loop.available_monitors().collect();
    all.sort_by_key(|m| (m.position().x, m.position().y));
    unique(all.iter().map(|m| m.name().unwrap_or_default())).into_iter().zip(all).collect()
}

/// Names made unique in order: the second "EPSON PJ" is "EPSON PJ (2)".
fn unique(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    names
        .into_iter()
        .map(|name| {
            let before = seen.iter().filter(|s| **s == name).count();
            seen.push(name.clone());
            if before == 0 { name } else { format!("{name} ({})", before + 1) }
        })
        .collect()
}

/// Where a display stands and how large it is, in pixels: with its name, what tells a display
/// plugged back in from another of the same model, which takes the first's name when it goes.
type Spot = ([i32; 2], [u32; 2]);

fn spot(m: &winit::monitor::MonitorHandle) -> Spot {
    let (at, size) = (m.position(), m.size());
    ([at.x, at.y], [size.width, size.height])
}

/// The displays in `lost` that are `here` again, by name and spot, taken off `lost`.
fn returned(lost: &mut Vec<(String, Spot)>, here: &[(String, Spot)]) -> Vec<String> {
    lost.extract_if(.., |l| here.contains(l)).map(|l| l.0).collect()
}

/// What a projection is kept under: the display's name ("" for a window).
pub fn key(target: &Target) -> &str {
    match target {
        Target::Window => "",
        Target::Display(name) => name,
    }
}

/// Where a projection's key ([`key`]) goes.
pub fn target(key: &str) -> Target {
    if key.is_empty() { Target::Window } else { Target::Display(key.to_string()) }
}

/// Cmd+Q (the app menu's Quit) closes the UI's `window` as its close button does, so unsaved
/// work and outputs showing are asked about first: winit's Quit ends Velo at once, asking nothing.
#[cfg(target_os = "macos")]
pub fn quit_asks(window: &impl winit::raw_window_handle::HasWindowHandle) {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send, sel};
    let Ok(winit::raw_window_handle::RawWindowHandle::AppKit(handle)) = window.window_handle().map(|h| h.as_raw()) else { return };
    // SAFETY: on the main thread (eframe makes the app there), with the window's own view; a
    // message to nil answers nil (0 items), and no index is asked for past the items there
    unsafe {
        let view: *mut AnyObject = handle.ns_view.as_ptr().cast();
        let window: *mut AnyObject = msg_send![view, window];
        // winit's delegate: its windowShouldClose: is the close button's, asking the app
        let delegate: *mut AnyObject = msg_send![window, delegate];
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let menu: *mut AnyObject = msg_send![app, mainMenu];
        let menus: isize = msg_send![menu, numberOfItems];
        if delegate.is_null() || menus < 1 {
            return;
        }
        let first: *mut AnyObject = msg_send![menu, itemAtIndex: 0isize];
        let items: *mut AnyObject = msg_send![first, submenu];
        let count: isize = msg_send![items, numberOfItems];
        if count < 1 {
            return;
        }
        // winit's app menu ends with Quit
        let quit: *mut AnyObject = msg_send![items, itemAtIndex: count - 1];
        let action: Option<objc2::runtime::Sel> = msg_send![quit, action];
        if action == Some(sel!(terminate:)) {
            let () = msg_send![quit, setTarget: delegate];
            let () = msg_send![quit, setAction: sel!(windowShouldClose:)];
        }
    }
}

/// Adjusting the projection, on the output window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Adjust {
    /// The handle picked ([`Projection::handles`]' order): the arrow keys move it.
    pub selected: Option<usize>,
    /// Clicks add points to the last mask.
    pub drawing: bool,
    /// The mouse holds the picked handle.
    pub dragging: bool,
}

/// A Mapping node's corners placed on the outputs: the UI lists them every frame, the mouse and
/// keys on an output window move them, and the UI puts each move through the operator its own
/// editor uses, so it undoes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Corners {
    /// Each corner on the picture (0..1 of it), in the editor's order.
    pub points: Vec<[f32; 2]>,
    /// The picture's size, in pixels.
    pub picture: [u32; 2],
    /// The corner picked: the arrow keys move it.
    pub selected: Option<usize>,
    /// The mouse holds the picked corner.
    pub dragging: bool,
    /// What happened on an output since the UI last looked: where corners went, the one
    /// picked there, a drag let go (its undo step closes), and Esc (placing them there ends).
    pub moves: Vec<(usize, [f32; 2])>,
    pub picked: Option<usize>,
    pub dropped: bool,
    pub ended: bool,
}

/// An output a Mapping's corners are moved on: its projection and its size in pixels.
struct On {
    projection: Projection,
    output: [u32; 2],
}

impl Corners {
    /// Corner `i` put where `px` (pixels of the output) reads the picture, kept on it: listed as
    /// a move for the UI, and moved here at once so the next key starts from where it is.
    fn put(&mut self, on: &On, i: usize, px: [f32; 2]) {
        let [w, h] = on.output.map(|v| v as f32);
        let q = on.projection.to_picture([px[0] / w, px[1] / h], on.output, self.picture).map(|v| v.clamp(0.0, 1.0));
        if let Some(point) = self.points.get_mut(i) {
            *point = q;
            self.moves.push((i, q));
        }
    }

    /// Where corner `i` shows on the output, in its pixels.
    fn shown(&self, on: &On, i: usize) -> [f32; 2] {
        let o = on.projection.to_output(self.points[i], on.output, self.picture);
        [o[0] * on.output[0] as f32, o[1] * on.output[1] as f32]
    }

    /// The mouse pressed at `px` on the output: the corner within reach picked and held.
    fn press(&mut self, on: &On, px: [f32; 2]) {
        // as far as the projection's own handles reach
        let reach = (16.0 * on.output[1] as f32 / 1080.0).max(8.0);
        let far = |i: usize| {
            let o = self.shown(on, i);
            (o[0] - px[0]).hypot(o[1] - px[1])
        };
        if let Some(i) = (0..self.points.len()).filter(|&i| far(i) < reach).min_by(|&a, &b| far(a).total_cmp(&far(b))) {
            (self.selected, self.picked, self.dragging) = (Some(i), Some(i), true);
        }
    }

    /// The picked corner moved by `by` pixels of the output.
    fn nudge(&mut self, on: &On, by: [f32; 2]) {
        if let Some(i) = self.selected.filter(|&i| i < self.points.len()) {
            let o = self.shown(on, i);
            self.put(on, i, [o[0] + by[0], o[1] + by[1]]);
        }
    }
}

/// An open output: where it goes, its window and the engine's id for it.
struct Open {
    target: Target,
    window: Arc<Window>,
    id: u64,
    /// Where its display stood when it opened, and the display (None: a window): one unplugged
    /// closes it. Not its name, which two of one model trade when the first goes.
    monitor: Option<(Spot, winit::monitor::MonitorHandle)>,
    /// The projection the engine has for it, with its handles: untouched and none to begin with,
    /// as the engine attaches an output.
    sent: (Projection, Option<Option<usize>>),
}

pub struct Host<'a> {
    pub eframe: eframe::EframeWinitApplication<'a>,
    pub engine: Option<Rc<Engine>>,
    pub shared: Rc<RefCell<Shared>>,
    outputs: Vec<Open>,
    /// Closed outputs by id, dropped here on the main thread once the render thread let go of them.
    closing: Vec<(u64, Arc<Window>)>,
    /// The next output's id.
    next: u64,
    /// When the outputs' displays were last looked for.
    looked: std::time::Instant,
    /// Displays unplugged under an open output, by name and spot: plugged back in, it opens again.
    lost: Vec<(String, Spot)>,
    /// The mouse on an output window, in pixels, and Shift held there.
    cursor: [f32; 2],
    shift: bool,
}

impl<'a> Host<'a> {
    pub fn new(eframe: eframe::EframeWinitApplication<'a>, engine: Option<Rc<Engine>>, shared: Rc<RefCell<Shared>>) -> Self {
        Self { eframe, engine, shared, outputs: Vec::new(), closing: Vec::new(), next: 1, looked: std::time::Instant::now(), lost: Vec::new(), cursor: [0.0; 2], shift: false }
    }

    /// The mouse and keys on the adjusted output's window while its projection is adjusted: drag
    /// a handle, click to add a mask's point, arrows nudge the picked handle a pixel (Shift:
    /// ten). True when the event was theirs.
    fn adjust(&mut self, target: &Target, window: &Window, event: &WindowEvent) -> bool {
        use winit::keyboard::{Key, NamedKey};
        let mut shared = self.shared.borrow_mut();
        let Some(mut adjust) = shared.adjust else { return false };
        // only the output being adjusted takes the mouse and keys
        if shared.current() != Some(target) {
            return false;
        }
        let size = window.inner_size();
        let [w, h] = [size.width.max(1) as f32, size.height.max(1) as f32];
        let at = [self.cursor[0] / w, self.cursor[1] / h];
        // as far as a handle reaches (the warp shader draws them 10 px across at 1080), and some
        let reach = (16.0 * h / 1080.0).max(8.0);
        let Some(p) = shared.projection() else { return false };
        let mut finish = None;
        match event {
            WindowEvent::CursorMoved { .. } => {
                if let (true, Some(i)) = (adjust.dragging, adjust.selected) {
                    p.move_handle(i, |_| at.map(|v| v.clamp(0.0, 1.0)));
                }
            }
            WindowEvent::MouseInput { state, button: winit::event::MouseButton::Left, .. } => {
                adjust.dragging = false;
                if state.is_pressed() {
                    let near = p.handles().enumerate().map(|(i, q)| (i, ((q[0] - at[0]) * w).hypot((q[1] - at[1]) * h))).filter(|n| n.1 < reach).min_by(|a, b| a.1.total_cmp(&b.1)).map(|n| n.0);
                    let last = p.masks.len().checked_sub(1);
                    match near {
                        // the mask being drawn closed on its first point
                        Some(i) if adjust.drawing && last.map(|m| p.first_of(m)) == Some(i) => finish = Some(false),
                        Some(i) => (adjust.selected, adjust.dragging) = (Some(i), true),
                        None if adjust.drawing => {
                            if p.masks.iter().map(Vec::len).sum::<usize>() < projection::MAX_POINTS
                                && let Some(m) = p.masks.last_mut()
                            {
                                m.push(at);
                                adjust.selected = Some(p.handles().count() - 1);
                            }
                        }
                        // a click inside a mask picks it (Delete removes it)
                        None => adjust.selected = p.masks.iter().rposition(|m| projection::contains(m, at)).map(|m| p.first_of(m)),
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                let step = if self.shift { 10.0 } else { 1.0 };
                let nudge = match &event.logical_key {
                    Key::Named(NamedKey::ArrowLeft) => [-step / w, 0.0],
                    Key::Named(NamedKey::ArrowRight) => [step / w, 0.0],
                    Key::Named(NamedKey::ArrowUp) => [0.0, -step / h],
                    Key::Named(NamedKey::ArrowDown) => [0.0, step / h],
                    _ => [0.0; 2],
                };
                match &event.logical_key {
                    Key::Named(NamedKey::Escape) => finish = Some(!adjust.drawing),
                    Key::Named(NamedKey::Enter) => finish = Some(false),
                    Key::Named(NamedKey::Tab) => adjust.selected = Some(adjust.selected.map_or(0, |i| i + 1) % p.handles().count()),
                    Key::Named(NamedKey::Backspace | NamedKey::Delete) => {
                        if let Some(m) = adjust.selected.and_then(|i| p.mask_of(i)) {
                            p.masks.remove(m);
                            (adjust.selected, adjust.drawing) = (None, false);
                        }
                    }
                    _ if nudge != [0.0; 2] => {
                        if let Some(i) = adjust.selected {
                            p.move_handle(i, |q| [(q[0] + nudge[0]).clamp(0.0, 1.0), (q[1] + nudge[1]).clamp(0.0, 1.0)]);
                        }
                    }
                    _ => return false,
                }
            }
            _ => return false,
        }
        shared.adjust = Some(adjust);
        if let Some(stop) = finish {
            shared.finish(stop);
        }
        true
    }

    /// The mouse and keys on an output's window while a Mapping's corners are placed there: drag
    /// a corner, arrows nudge the picked one a pixel of that output (Shift: ten), Tab picks the
    /// next, Esc ends. The pointer goes back to the picture through that output's own projection
    /// ([`Projection::to_picture`]). True when the event was theirs.
    fn corners(&mut self, target: &Target, window: &Window, event: &WindowEvent) -> bool {
        use winit::keyboard::{Key, NamedKey};
        let mut shared = self.shared.borrow_mut();
        let shared = &mut *shared;
        let Some(c) = &mut shared.corners else { return false };
        let size = window.inner_size();
        let on = On { projection: shared.projections.get(key(target)).cloned().unwrap_or_default(), output: [size.width.max(1), size.height.max(1)] };
        match event {
            WindowEvent::CursorMoved { .. } => {
                if let (true, Some(i)) = (c.dragging, c.selected) {
                    c.put(&on, i, self.cursor);
                }
            }
            WindowEvent::MouseInput { state, button: winit::event::MouseButton::Left, .. } => {
                c.dropped |= c.dragging;
                c.dragging = false;
                if state.is_pressed() {
                    c.press(&on, self.cursor);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                let step = if self.shift { 10.0 } else { 1.0 };
                match &event.logical_key {
                    Key::Named(NamedKey::Escape) => c.ended = true,
                    Key::Named(NamedKey::Tab) if !c.points.is_empty() => {
                        c.selected = Some(c.selected.map_or(0, |i| i + 1) % c.points.len());
                        c.picked = c.selected;
                    }
                    Key::Named(NamedKey::ArrowLeft) => c.nudge(&on, [-step, 0.0]),
                    Key::Named(NamedKey::ArrowRight) => c.nudge(&on, [step, 0.0]),
                    Key::Named(NamedKey::ArrowUp) => c.nudge(&on, [0.0, -step]),
                    Key::Named(NamedKey::ArrowDown) => c.nudge(&on, [0.0, step]),
                    _ => return false,
                }
            }
            _ => return false,
        }
        true
    }

    fn list(&self, event_loop: &ActiveEventLoop) {
        let displays = monitors(event_loop).into_iter().map(|(name, m)| Display { name, size: [m.size().width, m.size().height], hz: m.refresh_rate_millihertz().map(|mhz| mhz as f32 / 1000.0) }).collect();
        self.shared.borrow_mut().displays = displays;
    }

    fn open(&mut self, event_loop: &ActiveEventLoop, target: Target) {
        if let Target::Display(name) = &target {
            self.lost.retain(|l| &l.0 != name);
        }
        // already there: picked for the projection's settings
        if self.outputs.iter().any(|o| o.target == target) {
            self.shared.borrow_mut().pick(target);
            return;
        }
        let Some(engine) = self.engine.clone() else { return };
        let attributes = Window::default_attributes().with_title("Velo output");
        let monitor = match &target {
            Target::Display(name) => match monitors(event_loop).into_iter().find(|m| &m.0 == name) {
                Some((_, m)) => Some(m),
                None => return, // unplugged since the menu listed it
            },
            Target::Window => None,
        };
        let attributes = match &monitor {
            // on the main display (the menu bar's, usually Velo's own) it stays a normal window,
            // so Cmd+` brings the UI back over it; elsewhere it stays on top
            Some(m) => {
                let level = if Some(m) == event_loop.primary_monitor().as_ref() { WindowLevel::Normal } else { WindowLevel::AlwaysOnTop };
                attributes.with_decorations(false).with_position(m.position()).with_inner_size(m.size()).with_window_level(level).with_active(false)
            }
            None => {
                let attributes = attributes.with_inner_size(LogicalSize::new(640.0, 360.0));
                // screenshot runs: out of the way, like the UI window
                if std::env::var_os("VELO_CAPTURE_TO").is_some() { attributes.with_position(winit::dpi::LogicalPosition::new(-6000.0, 1000.0)).with_active(false) } else { attributes }
            }
        };
        let Ok(window) = event_loop.create_window(attributes) else { return };
        let window = Arc::new(window);
        // the surface is made here, on the main thread; the render thread configures and presents it
        let Ok(surface) = engine.instance.create_surface(window.clone()) else { return };
        let size = window.inner_size();
        let Some(mut config) = surface.get_default_config(&engine.adapter, size.width.max(1), size.height.max(1)) else { return };
        // display values go out untouched: a non-sRGB format when there is one
        config.format = surface.get_capabilities(&engine.adapter).formats.into_iter().find(|f| !f.is_srgb()).unwrap_or(config.format);
        config.present_mode = wgpu::PresentMode::Fifo;
        config.desired_maximum_frame_latency = 1;
        let millihertz = monitor.clone().or_else(|| window.current_monitor()).and_then(|m| m.refresh_rate_millihertz()).filter(|&m| m > 0).unwrap_or(60_000);
        let id = self.next;
        self.next += 1;
        engine.send(Command::Attach { id, surface, config, period: Duration::from_secs_f64(1000.0 / f64::from(millihertz)) });
        self.outputs.push(Open { target: target.clone(), window, id, monitor: monitor.map(|m| (spot(&m), m)), sent: Default::default() });
        let mut shared = self.shared.borrow_mut();
        shared.pick(target.clone());
        shared.outputs.push(target);
    }

    /// A new engine for one that stopped: its windows go at once (the old render thread may never
    /// let go of them), the outputs come back on the same displays.
    fn restart(&mut self, event_loop: &ActiveEventLoop) {
        let (targets, picked) = {
            let mut s = self.shared.borrow_mut();
            (std::mem::take(&mut s.outputs), s.picked.clone())
        };
        (self.outputs, self.closing) = (Vec::new(), Vec::new());
        let fresh = Engine::start(Some(Box::new(event_loop.owned_display_handle()))).map(Rc::new);
        self.engine = fresh.as_ref().ok().cloned();
        if fresh.is_ok() {
            for target in targets {
                self.open(event_loop, target);
            }
            // the one being set up stays so (each reopened is picked in turn)
            if let Some(p) = picked {
                self.shared.borrow_mut().pick(p);
            }
        }
        self.shared.borrow_mut().fresh = Some(fresh);
    }

    /// Closes the output going there, or every one (None).
    /// Closed on purpose (the menu, Esc or the window's own close): a display lost before isn't
    /// waited for any more, and the next start doesn't open it.
    fn close_by_hand(&mut self, target: Option<&Target>) {
        let keys: Vec<String> = match target {
            Some(t) => vec![key(t).to_string()],
            None => self.outputs.iter().map(|o| key(&o.target).to_string()).chain(self.lost.iter().map(|l| l.0.clone())).collect(),
        };
        self.lost.retain(|l| !keys.contains(&l.0));
        self.shared.borrow_mut().closed.extend(keys);
        self.close(target);
    }

    fn close(&mut self, target: Option<&Target>) {
        let gone: Vec<Open> = self.outputs.extract_if(.., |o| target.is_none_or(|t| &o.target == t)).collect();
        let mut shared = self.shared.borrow_mut();
        for o in gone {
            if let Some(engine) = &self.engine {
                engine.send(Command::Detach(o.id));
                self.closing.push((o.id, o.window));
            }
            // closing the output being adjusted ends adjusting
            if shared.adjust.is_some() && shared.current() == Some(&o.target) {
                shared.finish(true);
            }
            shared.outputs.retain(|t| t != &o.target);
        }
    }

    /// Each output's projection to the engine, when it changed; the handles on the current one
    /// while it's adjusted.
    fn send_projections(&mut self) {
        let Some(engine) = &self.engine else { return };
        let shared = self.shared.borrow();
        let (current, untouched) = (shared.current(), Projection::default());
        for o in &mut self.outputs {
            let guides = shared.adjust.filter(|_| current == Some(&o.target)).map(|a| a.selected);
            let want = shared.projections.get(key(&o.target)).unwrap_or(&untouched);
            // runs on every wake of the event loop: cloned only when it changed
            if o.sent.0 != *want || o.sent.1 != guides {
                engine.send(Command::Projection { id: o.id, projection: want.clone(), guides });
                o.sent = (want.clone(), guides);
            }
        }
    }
}

impl ApplicationHandler<UserEvent> for Host<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.eframe.resumed(event_loop);
        self.list(event_loop);
        // VELO_OUTPUT=window: a windowed output from the start (tests of the output path)
        if std::env::var("VELO_OUTPUT").as_deref() == Ok("window") && self.outputs.is_empty() {
            self.open(event_loop, Target::Window);
        }
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        self.eframe.new_events(event_loop, cause);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        self.eframe.user_event(event_loop, event);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.closing.iter().any(|w| w.1.id() == id) {
            return;
        }
        let Some((output, target, window)) = self.outputs.iter().find(|o| o.window.id() == id).map(|o| (o.id, o.target.clone(), o.window.clone())) else {
            return self.eframe.window_event(event_loop, id, event);
        };
        match &event {
            WindowEvent::CursorMoved { position, .. } => self.cursor = [position.x as f32, position.y as f32],
            WindowEvent::ModifiersChanged(m) => self.shift = m.state().shift_key(),
            _ => {}
        }
        if self.adjust(&target, &window, &event) || self.corners(&target, &window, &event) {
            return;
        }
        // an output window takes one key: Esc closes it (when it has the keyboard, so a key
        // in the main window never does)
        match event {
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() && event.logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape) => self.close_by_hand(Some(&target)),
            WindowEvent::Resized(size) => {
                if let Some(engine) = &self.engine {
                    engine.send(Command::Resize { id: output, size: [size.width, size.height] });
                }
            }
            WindowEvent::Occluded(hidden) => {
                if let Some(engine) = &self.engine {
                    engine.send(Command::Occluded { id: output, hidden });
                }
            }
            WindowEvent::CloseRequested => self.close_by_hand(Some(&target)),
            _ => {}
        }
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, device: DeviceId, event: DeviceEvent) {
        self.eframe.device_event(event_loop, device, event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.eframe.about_to_wait(event_loop);
        // once a second: an output's display unplugged closes that output (Windows would move
        // its window over the UI's, on top), and opens it again once plugged back in where it was
        if self.looked.elapsed() > Duration::from_secs(1) && (!self.lost.is_empty() || self.outputs.iter().any(|o| o.monitor.is_some())) {
            self.looked = std::time::Instant::now();
            let plugged: Vec<_> = event_loop.available_monitors().collect();
            let gone: Vec<(Target, Spot)> = self.outputs.iter().filter_map(|o| o.monitor.as_ref().filter(|m| !plugged.contains(&m.1)).map(|m| (o.target.clone(), m.0))).collect();
            for (target, at) in gone {
                self.close(Some(&target));
                if let Target::Display(name) = target {
                    self.lost.push((name.clone(), at));
                    self.shared.borrow_mut().unplugged = Some(name);
                }
            }
            if !self.lost.is_empty() {
                // a display an output is on already is not the one that went, whatever its name and
                // spot now (the one left of two of a model can take the other's when it goes)
                let held: Vec<_> = self.outputs.iter().filter_map(|o| o.monitor.as_ref().map(|m| m.1.clone())).collect();
                let here: Vec<(String, Spot)> = monitors(event_loop).iter().filter(|(_, m)| !held.contains(m)).map(|(name, m)| (name.clone(), spot(m))).collect();
                for name in returned(&mut self.lost, &here) {
                    // it comes back with its projection, kept by its name; the output set up stays so
                    let current = self.shared.borrow().current().cloned();
                    self.open(event_loop, Target::Display(name.clone()));
                    let mut shared = self.shared.borrow_mut();
                    if current.is_some() {
                        shared.picked = current;
                    }
                    if shared.outputs.contains(&Target::Display(name.clone())) {
                        shared.reopened = Some(name);
                    }
                }
            }
        }
        let requests = std::mem::take(&mut self.shared.borrow_mut().requests);
        for request in requests {
            match request {
                Request::Open(target) => self.open(event_loop, target),
                Request::Close(target) => self.close_by_hand(target.as_ref()),
                Request::Displays => self.list(event_loop),
                Request::Restart => self.restart(event_loop),
            }
        }
        self.send_projections();
        if let Some(engine) = &self.engine {
            for id in engine.detached.try_iter() {
                self.closing.retain(|w| w.0 != id);
            }
        }
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.eframe.suspended(event_loop);
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(engine) = &self.engine {
            engine.send(Command::Quit);
        }
        self.eframe.exiting(event_loop);
    }

    fn memory_warning(&mut self, event_loop: &ActiveEventLoop) {
        self.eframe.memory_warning(event_loop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mask_left_unfinished_goes_and_each_output_keeps_its_own() {
        let mut s = Shared { outputs: vec![Target::Display("EPSON PJ".into())], ..Default::default() };
        s.draw_mask();
        assert!(s.adjust.is_some_and(|a| a.drawing));
        s.projection().expect("an output").masks.last_mut().expect("the new mask").extend([[0.1, 0.1], [0.2, 0.1]]);
        s.finish(false);
        assert!(s.projections["EPSON PJ"].masks.is_empty(), "two points mask nothing: dropped");
        assert!(s.adjust.is_some_and(|a| !a.drawing), "still adjusting");
        s.projection().expect("an output").corners[0] = [0.1, 0.1];
        s.outputs.push(Target::Window);
        assert_eq!(s.projection().expect("an output").corners, projection::SQUARE, "the window, opened last, has its own");
        s.finish(true);
        assert!(s.adjust.is_none());
    }

    #[test]
    fn a_mappings_corners_are_picked_dragged_and_nudged_on_an_output_through_its_projection() {
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4;
        let mut c = Corners { points: vec![[0.25, 0.25], [0.75, 0.5]], picture: [1920, 1080], ..Default::default() };
        // an output showing the picture's right half: its second corner is in the output's middle
        let right = On { projection: Projection { crop: [0.5, 0.0, 0.5, 1.0], ..Default::default() }, output: [960, 1080] };
        c.press(&right, [100.0, 100.0]);
        assert_eq!((c.selected, c.dragging), (None, false), "nothing within reach");
        c.press(&right, [484.0, 538.0]);
        assert_eq!((c.selected, c.picked, c.dragging), (Some(1), Some(1), true));
        // dragged to the output's top left: the middle of the picture's top edge
        c.put(&right, 1, [0.0, 0.0]);
        assert!(near(c.points[1], [0.5, 0.0]) && c.moves == [(1, c.points[1])]);
        // left of this output is the picture's other half; past the picture's edge it stays on it
        c.put(&right, 1, [-96.0, 540.0]);
        assert!(near(c.points[1], [0.45, 0.5]));
        c.put(&right, 1, [-5000.0, 540.0]);
        assert!(near(c.points[1], [0.0, 0.5]));
        // on a screen hung on its side (turned once) the right arrow moves a corner right on that
        // screen, which is up the picture, by a pixel of the screen
        let turned = On { projection: Projection { turn: 1, ..Default::default() }, output: [1080, 1920] };
        c.nudge(&turned, [10.0, 0.0]);
        assert!(near(c.points[1], [0.0, 0.5 - 10.0 / 1080.0]), "{:?}", c.points[1]);
    }

    #[test]
    fn a_display_plugged_back_in_where_it_was_is_known_by_its_name_and_spot() {
        // the first of two "EPSON PJ" unplugged: the second, further right, takes its name
        let mut lost = vec![("EPSON PJ".to_string(), ([1920, 0], [1920, 1080]))];
        assert!(returned(&mut lost, &[("EPSON PJ".into(), ([3840, 0], [1920, 1080]))]).is_empty(), "another one, elsewhere");
        let back = [("EPSON PJ".into(), ([1920, 0], [1920, 1080])), ("EPSON PJ (2)".into(), ([3840, 0], [1920, 1080]))];
        assert_eq!(returned(&mut lost, &back), ["EPSON PJ"]);
        assert!(lost.is_empty(), "opened once");
    }

    #[test]
    fn displays_of_one_model_get_names_of_their_own() {
        let names = unique(["EPSON PJ", "Built-in", "EPSON PJ", "EPSON PJ"].map(String::from));
        assert_eq!(names, ["EPSON PJ", "Built-in", "EPSON PJ (2)", "EPSON PJ (3)"]);
    }

    #[test]
    fn the_projection_set_is_the_picked_outputs_while_it_is_open() {
        let [a, b] = [Target::Display("Left PJ".into()), Target::Display("Right PJ".into())];
        let mut s = Shared { outputs: vec![a.clone(), b.clone()], ..Default::default() };
        assert_eq!(s.current(), Some(&b), "the last opened");
        s.pick(a.clone());
        s.projection().expect("an output").turn = 1;
        assert_eq!((s.projections["Left PJ"].turn, s.projections.get("Right PJ").is_none_or(|p| p.turn == 0)), (1, true));
        // a mask half drawn on one ends when another is picked: no click lands on the wrong one
        s.draw_mask();
        s.projection().expect("an output").masks.last_mut().expect("the new mask").push([0.1, 0.1]);
        s.pick(b.clone());
        assert!(s.projections["Left PJ"].masks.is_empty() && s.adjust.is_some_and(|a| !a.drawing && a.selected.is_none()));
        s.pick(a.clone());
        // the picked one closed: back to the last opened
        s.outputs.retain(|t| t != &a);
        assert_eq!(s.current(), Some(&b));
        s.outputs.clear();
        assert!(s.projection().is_none());
    }
}
