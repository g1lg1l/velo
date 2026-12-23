//! The lights (docs/control.md §8): DMX fixtures that take their colours from the picture going
//! out and their brightness from the music, sent as Art-Net from a thread of their own, which
//! goes on while the UI is busy. The fixtures are the project's ([`velo_core::Light`]); where
//! they're sent, and whether, is this computer's.

use crate::timeline::Edit;
use crate::{App, icons, kit, theme::Theme};
use eframe::egui::{self, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use velo_core::{Channel, LAST_UNIVERSE, LIGHTS, Light, SOURCES, UNIVERSE, channels};
use velo_engine::runtime::{GLANCE, Glance, SharedFeatures, Status};

/// The port every Art-Net node listens on.
const PORT: u16 = 6454;
/// How often the lights are sent: a DMX wire carries 44 frames a second at most.
const EVERY: Duration = Duration::from_millis(25);
/// Fixtures as they're usually sold, by their channels.
const KINDS: [(&str, &str); 5] = [("RGB", "R G B"), ("RGBW", "R G B W"), ("Dimmer RGB", "D R G B"), ("Dimmer RGBW", "D R G B W"), ("Dimmer", "D")];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub send: bool,
    /// The Art-Net node's name or address, with a port if it isn't the usual one; the address
    /// every device on the network hears, to start with.
    pub host: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { send: false, host: "255.255.255.255".into() }
    }
}

/// Where a light's brightness is read.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Level {
    Full,
    /// One of the audio's, by its place in them.
    Heard(usize),
    Beat,
    Bar,
    /// An output of the shared signals, by its slot.
    Shared(usize),
    /// A signal that's gone.
    Gone,
}

/// What the thread sends, until the next one.
#[derive(Clone, Default, PartialEq)]
struct Plan {
    lights: Arc<Vec<Light>>,
    levels: Vec<Level>,
    /// None: nothing goes out, the lights are only worked out for the panel.
    host: Option<String>,
    dark: bool,
    frozen: bool,
    /// One held at full white, to find it in the room.
    find: Option<usize>,
    /// The panel shows the picture they take their colours from.
    watched: bool,
}

/// What the thread shows the panel.
#[derive(Default)]
struct Seen {
    colors: Vec<[f32; 3]>,
    picture: Vec<u8>,
    trouble: Option<String>,
}

/// The thread, for as long as it's kept: let go of, it puts the lights out.
pub struct Rig {
    tx: Sender<Plan>,
    sent: Plan,
    seen: Arc<Mutex<Seen>>,
}

impl Rig {
    fn start(glance: Glance, status: Arc<Status>, features: Arc<SharedFeatures>) -> std::io::Result<Self> {
        let (tx, plans) = channel();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let shown = seen.clone();
        std::thread::Builder::new().name("velo lights".into()).spawn(move || run(&plans, &glance, &status, &features, &shown))?;
        Ok(Self { tx, sent: Plan::default(), seen })
    }
}

fn run(plans: &Receiver<Plan>, glance: &Glance, status: &Status, features: &SharedFeatures, seen: &Mutex<Seen>) {
    let mut plan = Plan::default();
    let mut picture = vec![0u8; (GLANCE[0] * GLANCE[1] * 4) as usize];
    let mut points = vec![[0.0f32; 3]; (GLANCE[0] * GLANCE[1]) as usize];
    let linear: [f32; 256] = std::array::from_fn(|v| to_linear(v as f32 / 255.0));
    let mut wire = Wire::default();
    let mut bright = Vec::new();
    loop {
        let began = Instant::now();
        loop {
            match plans.try_recv() {
                Ok(next) => plan = next,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return wire.send(None, BTreeMap::new()),
            }
        }
        glance.take(|rgba| {
            picture.copy_from_slice(rgba);
            for (p, c) in points.iter_mut().zip(rgba.as_chunks::<4>().0) {
                *p = [linear[c[0] as usize], linear[c[1] as usize], linear[c[2] as usize]];
            }
        });
        // (in a freeze the picture stands still by itself; what they pulse with is held here)
        if !plan.frozen || bright.len() != plan.lights.len() {
            let (heard, [_, beat, bar]) = (features.load(), status.clock());
            bright.clear();
            bright.extend(plan.lights.iter().zip(&plan.levels).map(|(l, level)| {
                let k = match *level {
                    Level::Full => 1.0,
                    Level::Heard(i) => heard[i],
                    Level::Beat => beat,
                    Level::Bar => bar,
                    Level::Shared(i) => status.shared(i),
                    Level::Gone => 0.0,
                };
                if k.is_finite() { k.clamp(0.0, 1.0) * l.level } else { 0.0 }
            }));
        }
        let color = |(i, (l, k)): (usize, (&Light, &f32))| match plan.find {
            _ if plan.dark => [0.0; 3],
            Some(found) if found == i => [1.0; 3],
            _ => l.color.unwrap_or_else(|| color_of(&points, l.zone)).map(|v| v * k),
        };
        let colors: Vec<[f32; 3]> = plan.lights.iter().zip(&bright).enumerate().map(color).collect();
        let mut universes: BTreeMap<u16, [u8; UNIVERSE as usize]> = BTreeMap::new();
        for (l, &color) in plan.lights.iter().zip(&colors) {
            let data = universes.entry(l.universe).or_insert([0; UNIVERSE as usize]);
            write(&channels(&l.channels).unwrap_or_default(), color, &mut data[usize::from(l.address) - 1..]);
        }
        wire.send(plan.host.as_deref(), universes);
        if let Ok(mut s) = seen.lock() {
            s.colors = colors;
            s.trouble.clone_from(&wire.trouble);
            if plan.watched {
                s.picture.clone_from(&picture);
            }
        }
        std::thread::sleep(EVERY.saturating_sub(began.elapsed()));
    }
}

/// Art-Net to one node, or to everyone.
#[derive(Default)]
struct Wire {
    host: String,
    to: Option<(UdpSocket, SocketAddr)>,
    /// When a host that couldn't be found is looked up again.
    again: Option<Instant>,
    /// The universes as they last went out.
    out: BTreeMap<u16, [u8; UNIVERSE as usize]>,
    count: u8,
    trouble: Option<String>,
}

impl Wire {
    /// `universes` to `host`; whatever went out before and isn't in them any more goes dark.
    fn send(&mut self, host: Option<&str>, mut universes: BTreeMap<u16, [u8; UNIVERSE as usize]>) {
        if host != Some(self.host.as_str()) {
            // off, or somewhere else from now on: dark where it was
            for data in self.out.values_mut() {
                *data = [0; UNIVERSE as usize];
            }
            self.flush();
            *self = Self { host: host.unwrap_or_default().into(), count: self.count, ..Self::default() };
        }
        let Some(host) = host else { return };
        if self.to.is_none() && self.again.is_none_or(|at| Instant::now() >= at) {
            match open(host) {
                Ok(to) => (self.to, self.trouble) = (Some(to), None),
                Err(e) => (self.again, self.trouble) = (Some(Instant::now() + Duration::from_secs(3)), Some(e)),
            }
        }
        if self.to.is_none() {
            return;
        }
        let gone: Vec<u16> = self.out.keys().filter(|u| !universes.contains_key(u)).copied().collect();
        for &u in &gone {
            universes.insert(u, [0; UNIVERSE as usize]);
        }
        self.out = universes;
        self.flush();
        self.out.retain(|u, _| !gone.contains(u));
    }

    fn flush(&mut self) {
        let Some((socket, to)) = &self.to else { return };
        self.count = self.count % 255 + 1;
        let sent: Result<Vec<_>, _> = self.out.iter().map(|(&universe, data)| socket.send_to(&packet(universe, self.count, data), to)).collect();
        self.trouble = sent.err().map(|e| e.to_string());
    }
}

fn open(host: &str) -> Result<(UdpSocket, SocketAddr), String> {
    let host = host.trim();
    let found = if host.contains(':') { host.to_socket_addrs() } else { (host, PORT).to_socket_addrs() };
    // (Art-Net is IPv4's)
    let to = found.map_err(|e| e.to_string())?.find(SocketAddr::is_ipv4).ok_or_else(|| tr!("{} has no address", host))?;
    let socket = UdpSocket::bind(("0.0.0.0", 0)).and_then(|s| s.set_broadcast(true).map(|()| s)).map_err(|e| e.to_string())?;
    Ok((socket, to))
}

/// A light's part of the picture, moved and its corner pulled, kept inside it.
fn dragged([x, y, w, h]: [f32; 4], moved: egui::Vec2, pulled: egui::Vec2) -> [f32; 4] {
    let size = |at: f32, size: f32| size.clamp(0.02, (1.0 - at).max(0.02));
    let (w, h) = (size(x, w + pulled.x), size(y, h + pulled.y));
    [(x + moved.x).clamp(0.0, 1.0 - w), (y + moved.y).clamp(0.0, 1.0 - h), w, h]
}

/// One universe as Art-Net's ArtDmx.
fn packet(universe: u16, count: u8, data: &[u8; UNIVERSE as usize]) -> Vec<u8> {
    let mut p = Vec::with_capacity(18 + data.len());
    p.extend_from_slice(b"Art-Net\0");
    p.extend_from_slice(&0x5000u16.to_le_bytes());
    p.extend_from_slice(&14u16.to_be_bytes());
    p.extend_from_slice(&[count, 0]);
    p.extend_from_slice(&universe.to_le_bytes());
    p.extend_from_slice(&UNIVERSE.to_be_bytes());
    p.extend_from_slice(data);
    p
}

/// An sRGB value as light: what a lamp's channel is, near enough.
fn to_linear(v: f32) -> f32 {
    if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// The colour of a part of the picture: a point counts as much as it shines, so a beam on black
/// gives the beam's colour, not a grey, and as bright as how much of it is lit, as the eye
/// tells it (a lamp as dim as a dark picture's light would look off).
fn color_of(points: &[[f32; 3]], [x, y, w, h]: [f32; 4]) -> [f32; 3] {
    let [wide, tall] = GLANCE.map(|v| v as f32);
    let span = |from: f32, size: f32, all: f32| {
        let first = ((from * all) as usize).min(all as usize - 1);
        first..(((from + size) * all).ceil() as usize).clamp(first + 1, all as usize)
    };
    let (columns, rows) = (span(x, w, wide), span(y, h, tall));
    let count = (columns.len() * rows.len()) as f32;
    let (mut sum, mut square) = ([0.0f32; 3], 0.0f32);
    for row in rows {
        for p in &points[row * GLANCE[0] as usize..][columns.clone()] {
            let shine = p[0].max(p[1]).max(p[2]);
            square += shine * shine;
            for (s, v) in sum.iter_mut().zip(p) {
                *s += v * shine;
            }
        }
    }
    if square <= 0.0 { [0.0; 3] } else { sum.map(|s| s / square * (square / count).powf(0.25)) }
}

/// A light's channels for the colour it shows.
fn write(channels: &[Channel], color: [f32; 3], to: &mut [u8]) {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let has = |c| channels.contains(&c);
    let level = color[0].max(color[1]).max(color[2]);
    // with a dimmer the colour is at its fullest and the dimmer brings it down
    let color = if has(Channel::Dimmer) && level > 0.0 { color.map(|v| v / level) } else { color };
    let tinted = has(Channel::Red) || has(Channel::Green) || has(Channel::Blue);
    // the white lamp takes what the three have in common
    let white = match (has(Channel::White), tinted) {
        (true, true) => color[0].min(color[1]).min(color[2]),
        (true, false) => color[0].max(color[1]).max(color[2]),
        _ => 0.0,
    };
    let less = if tinted { white } else { 0.0 };
    for (c, out) in channels.iter().zip(to) {
        *out = match c {
            Channel::Dimmer => byte(level),
            Channel::Red => byte(color[0] - less),
            Channel::Green => byte(color[1] - less),
            Channel::Blue => byte(color[2] - less),
            Channel::White => byte(white),
            Channel::Fixed(v) => *v,
        };
    }
}

/// The panel: open or not, the light picked, the picture the lights see.
#[derive(Default)]
pub struct Panel {
    pub open: bool,
    picked: usize,
    find: bool,
    picture: Option<egui::TextureHandle>,
}

impl App {
    /// The lights kept as the project and the preferences have them, every frame.
    pub fn poll_lights(&mut self) {
        let lights = self.session.project.lights.clone();
        let p = &self.settings.lights;
        let Some(live) = &mut self.live else { return };
        if lights.is_empty() && !self.lights.open || !p.send && !self.lights.open {
            if live.lights.take().is_some() {
                live.engine.send(velo_engine::runtime::Command::Glance(None));
            }
            return;
        }
        let level = |l: &Light| match velo_core::shared_output(&l.source) {
            Some((node, port)) => live.shared_slot(node, port).map_or(Level::Gone, Level::Shared),
            None => match SOURCES.iter().position(|s| *s == l.source) {
                _ if l.source.is_empty() => Level::Full,
                Some(7) => Level::Beat,
                Some(8) => Level::Bar,
                // (the melody is the last of what the audio hears)
                Some(9) => Level::Heard(11),
                Some(i) => Level::Heard(i),
                None => Level::Gone,
            },
        };
        let plan = Plan {
            levels: lights.iter().map(level).collect(),
            host: p.send.then(|| p.host.trim().to_string()),
            dark: live.blackout,
            frozen: live.frozen,
            find: self.lights.find.then_some(self.lights.picked),
            watched: self.lights.open,
            lights,
        };
        if live.lights.is_none() {
            match Rig::start(live.engine.glance(), live.engine.status.clone(), live.engine.features.clone()) {
                Ok(rig) => live.lights = Some(rig),
                Err(e) => return eprintln!("velo: no thread for the lights: {e}"),
            }
        }
        if let Some(rig) = &mut live.lights
            && rig.sent != plan
        {
            rig.sent = plan.clone();
            let _ = rig.tx.send(plan);
        }
    }

    /// Why the lights aren't getting out, if they aren't.
    pub fn lights_trouble(&self) -> Option<String> {
        self.live.as_ref()?.lights.as_ref()?.seen.lock().ok()?.trouble.clone()
    }

    /// The lights' panel, while it's open: it stays over the canvas while you look at the room.
    pub fn lights_ui(&mut self, ctx: &egui::Context) {
        if !self.lights.open {
            return;
        }
        let t = self.theme.clone();
        let was = self.session.project.lights.clone();
        let mut lights = was.clone();
        let mut edit = Edit::default();
        self.lights.picked = self.lights.picked.min(lights.len().saturating_sub(1));
        let (colors, trouble) = {
            let seen = self.live.as_ref().and_then(|l| l.lights.as_ref()).and_then(|r| r.seen.lock().ok());
            if let Some(s) = seen.as_ref().filter(|s| !s.picture.is_empty()) {
                let image = egui::ColorImage::from_rgba_premultiplied(GLANCE.map(|v| v as usize), &s.picture);
                match &mut self.lights.picture {
                    Some(tex) => tex.set(image, egui::TextureOptions::LINEAR),
                    none => *none = Some(ctx.load_texture("lights", image, egui::TextureOptions::LINEAR)),
                }
            }
            seen.map(|s| (s.colors.clone(), s.trouble.clone())).unwrap_or_default()
        };
        let frame = kit::window_frame(ctx, &t).fill(t.bg_panel).inner_margin(3);
        let at = self.center_rect.map_or(pos2(260.0, 80.0), |r| r.left_top() + vec2(t.pad, t.pad));
        let mut close = false;
        egui::Window::new("lights").title_bar(false).frame(frame).default_pos(at).resizable(false).constrain(true).show(ctx, |ui| {
            ui.set_width(360.0);
            kit::bar(ui, &t, |ui| {
                kit::heading(ui, &t, icons::LIGHTBULB, tr!("LIGHTS"));
                kit::right(ui, |ui| {
                    close = kit::icon_button(ui, &t, icons::X, &self.tip(tr!("Done"), "stage.lights"), false).clicked();
                    kit::switch(ui, &t, &mut self.settings.lights.send, tr!("Send to the lights"));
                    ui.label(RichText::new(tr!("Send to the lights")).font(t.small()).color(t.fg_muted));
                });
            });
            self.lights_picture(ui, &t, &mut lights, &colors, &mut edit);
            let tall = (ctx.content_rect().height() - 2.0 * t.control_h - 4.0 * t.pad - 230.0).max(120.0);
            egui::ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).auto_shrink([false, true]).show(ui, |ui| {
                egui::Frame::new().inner_margin(t.pad).show(ui, |ui| {
                    self.light_list(ui, &t, &mut lights, &colors);
                    if !lights.is_empty() {
                        self.light_settings(ui, &t, &mut lights, &mut edit);
                    }
                    kit::section(ui, &t, icons::BROADCAST, "ART-NET", false, |ui| {
                        let host = &mut self.settings.lights.host;
                        kit::input(ui, &t, Some(icons::MONITOR), host, "255.255.255.255", ui.available_width());
                        match trouble.filter(|_| self.settings.lights.send) {
                            Some(e) => kit::warning(ui, &t, &tr!("Nothing gets out: {}", e)),
                            None => kit::hint(ui, &t, tr!("The Art-Net node's address. 255.255.255.255 reaches every node on this network.")),
                        };
                    });
                });
            });
        });
        if lights != was {
            let props = json!({ "lights": *lights });
            if edit.dragged { self.run_merge("lights.set", props, "lights") } else { self.run("lights.set", props) }
        }
        if edit.done {
            self.session.close_merge();
        }
        if close {
            self.lights.open = false;
        }
        self.lights.find &= self.lights.open;
        kit::animate(ctx);
    }

    /// The picture the lights see, each one's part of it over it: dragged, and pulled larger by
    /// its corner.
    fn lights_picture(&mut self, ui: &mut Ui, t: &Theme, lights: &mut Arc<Vec<Light>>, colors: &[[f32; 3]], edit: &mut Edit) {
        let wide = ui.available_width();
        let c = self.session.project.canvas;
        // (a drag that misses a zone mustn't move the panel)
        let (r, _) = ui.allocate_exact_size(vec2(wide, (wide * c.height.max(1) as f32 / c.width.max(1) as f32).min(wide * 0.75)), Sense::drag());
        ui.painter().rect_filled(r, 0, t.bg_field);
        if let Some(tex) = &self.lights.picture {
            egui::Image::new((tex.id(), r.size())).tint(t.picture_tint()).paint_at(ui, r);
        }
        // the picked one last, over the others
        let order = (0..lights.len()).filter(|&i| i != self.lights.picked).chain([self.lights.picked]);
        for i in order.filter(|&i| i < lights.len()).collect::<Vec<_>>() {
            let l = &lights[i];
            if l.color.is_some() {
                continue;
            }
            let [x, y, w, h] = l.zone;
            let zone = Rect::from_min_size(r.min + vec2(x, y) * r.size(), vec2(w, h) * r.size());
            let picked = i == self.lights.picked;
            let corner = Rect::from_center_size(zone.max - vec2(5.0, 5.0), vec2(12.0, 12.0));
            let body = ui.interact(zone, ui.scope_id().with(("zone", i)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Grab);
            let pull = ui.interact(corner, ui.scope_id().with(("zone corner", i)), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeNwSe);
            if body.is_pointer_button_down_on() || pull.is_pointer_button_down_on() {
                self.lights.picked = i;
            }
            let (moved, pulled) = (body.drag_delta() / r.size(), pull.drag_delta() / r.size());
            if moved != egui::Vec2::ZERO || pulled != egui::Vec2::ZERO {
                Arc::make_mut(lights)[i].zone = dragged(l.zone, moved, pulled);
            }
            edit.hear(&body);
            edit.hear(&pull);
            let line = if picked { t.accent } else { t.fg_text.gamma_multiply(0.7) };
            ui.painter().rect_stroke(zone, 2, Stroke::new(if picked { 2.0 } else { 1.0 }, line), egui::StrokeKind::Inside);
            let tag = Rect::from_min_size(zone.min, vec2(20.0, 16.0));
            let color = colors.get(i).copied().unwrap_or_default();
            ui.painter().rect_filled(tag, 2, shown(color));
            let bright = color[0] * 0.21 + color[1] * 0.72 + color[2] * 0.07 > 0.18;
            ui.painter().text(tag.center(), egui::Align2::CENTER_CENTER, i + 1, Theme::mono(t.text_xs), if bright { egui::Color32::BLACK } else { egui::Color32::WHITE });
            if picked {
                ui.painter().rect_filled(corner.shrink(3.0), 1, t.accent);
            }
        }
    }

    /// The lights in a list, with the keys that add one, copy it or take it out.
    fn light_list(&mut self, ui: &mut Ui, t: &Theme, lights: &mut Arc<Vec<Light>>, colors: &[[f32; 3]]) {
        ui.horizontal(|ui| {
            let room = lights.len() < LIGHTS;
            if ui.add_enabled_ui(room, |ui| kit::button(ui, t, Some(icons::PLUS), tr!("Add a light"), false)).inner.on_hover_text(tr!("Like the one picked, on the channels after the last")).clicked() {
                let next = after(lights, lights.get(self.lights.picked));
                Arc::make_mut(lights).push(next);
                self.lights.picked = lights.len() - 1;
            }
            kit::right(ui, |ui| {
                ui.add_enabled_ui(!lights.is_empty(), |ui| {
                    if kit::icon_button(ui, t, icons::TRASH, tr!("Remove the light picked"), false).clicked() {
                        Arc::make_mut(lights).remove(self.lights.picked);
                        self.lights.picked = self.lights.picked.min(lights.len().saturating_sub(1));
                    }
                    if kit::icon_button(ui, t, icons::ARROWS_HORIZONTAL, tr!("Spread them all in a row across the picture"), false).clicked() {
                        let n = lights.len() as f32;
                        for (i, l) in Arc::make_mut(lights).iter_mut().enumerate() {
                            l.zone = [i as f32 / n, 0.25, 1.0 / n, 0.5];
                        }
                    }
                    let r = kit::icon_button(ui, t, icons::LIGHTBULB, tr!("Hold to light it up white, to find it in the room"), self.lights.find);
                    self.lights.find = r.is_pointer_button_down_on();
                });
            });
        });
        if lights.is_empty() {
            kit::hint(ui, t, tr!("Add a light for each fixture: it takes the colour of its part of the picture, live, and can pulse with the music."));
        }
        ui.spacing_mut().item_spacing.y = 1.0;
        for (i, l) in lights.iter().enumerate() {
            let r = kit::row(ui, t, ui.scope_id().with(("light", i)), i == self.lights.picked);
            let middle = r.rect.center().y;
            let dot = Rect::from_center_size(pos2(r.rect.left() + 16.0, middle), vec2(16.0, 16.0));
            ui.painter().rect_filled(dot, 4, colors.get(i).map_or(t.bg_field, |c| shown(*c)));
            ui.painter().rect_stroke(dot, 4, Stroke::new(1.0, t.line), egui::StrokeKind::Inside);
            let name = if l.name.is_empty() { tr!("Light {}", i + 1) } else { l.name.clone() };
            let place = format!("{}.{:03}  {}", l.universe, l.address, l.channels);
            let (told, _) = kit::fit_text(ui.painter(), pos2(r.rect.right() - 8.0, middle), egui::Align2::RIGHT_CENTER, place, Theme::mono(t.text_xs), t.fg_muted, 170.0);
            kit::fit_text(ui.painter(), pos2(dot.right() + 8.0, middle), egui::Align2::LEFT_CENTER, name, t.body(), t.fg_text, told.left() - dot.right() - 16.0);
            if r.clicked() {
                self.lights.picked = i;
            }
        }
    }

    /// What the light picked is set to.
    fn light_settings(&mut self, ui: &mut Ui, t: &Theme, lights: &mut Arc<Vec<Light>>, edit: &mut Edit) {
        let i = self.lights.picked;
        let mut l = lights[i].clone();
        let half = (ui.available_width() - t.gap) / 2.0;
        ui.push_id(("light", i), |ui| {
            kit::section(ui, t, icons::SLIDERS_HORIZONTAL, tr!("FIXTURE"), false, |ui| {
                edit.hear(&kit::input(ui, t, None, &mut l.name, &tr!("Light {}", i + 1), ui.available_width()));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = t.gap;
                    let kind = KINDS.iter().position(|k| k.1 == l.channels);
                    ui.allocate_ui(vec2(half, t.control_h), |ui| {
                        let r = kit::select_named(ui, t, tr!("Kind of fixture"), kind.map_or(tr!("Custom"), |k| KINDS[k].0));
                        if let Some(k) = kit::choice_menu(ui, t, &r, kind, || KINDS.map(|k| k.0)) {
                            l.channels = KINDS[k].1.into();
                        }
                    });
                    let mut typed = l.channels.clone();
                    let r = kit::input(ui, t, None, &mut typed, "D R G B W", half).on_hover_text(tr!("Its channels in order: D dimmer, R, G, B, W, or a number for one that stays there"));
                    // (a letter that means nothing isn't taken)
                    if channels(&typed).is_some() {
                        l.channels = typed;
                    }
                    edit.hear(&r);
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = t.gap;
                    edit.hear(&kit::scrub(ui, t, tr!("UNIVERSE"), &mut l.universe, 0..=LAST_UNIVERSE, half));
                    let last = UNIVERSE + 1 - channels(&l.channels).map_or(1, |c| c.len() as u16);
                    edit.hear(&kit::scrub(ui, t, tr!("ADDRESS"), &mut l.address, 1..=last, half));
                });
                if let Some(other) = lights.iter().enumerate().position(|(n, o)| n != i && overlap(o, &l)) {
                    kit::warning(ui, t, &tr!("It shares channels with light {}", other + 1));
                }
            });
            kit::section(ui, t, icons::PALETTE, tr!("COLOR"), false, |ui| {
                if let Some(k) = kit::segmented(ui, t, usize::from(l.color.is_some()), &[tr!("From the picture"), tr!("One color")]) {
                    l.color = (k == 1).then_some([1.0; 3]);
                }
                if let Some(color) = &mut l.color {
                    let r = ui.color_edit_button_rgb(color);
                    edit.dragged |= r.changed();
                    edit.done |= !egui::Popup::is_any_open(ui.ctx());
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = t.gap;
                    let mut level = l.level * 100.0;
                    let drag = egui::DragValue::new(&mut level).range(0.0..=200.0).speed(0.5).fixed_decimals(0).suffix(" %");
                    let r = kit::scrub_with(ui, t, tr!("BRIGHTNESS"), drag, half);
                    if r.changed() {
                        l.level = level / 100.0;
                    }
                    edit.hear(&r);
                    // what it pulses with: what Velo hears, or the shared signals
                    let mut sources: Vec<(String, String)> = vec![(String::new(), tr!("Always on").into())];
                    sources.extend(SOURCES.iter().map(|s| (s.to_string(), crate::source_label(s).to_string())));
                    sources.extend(crate::shared_sources(&self.session.project));
                    let now = sources.iter().position(|s| s.0 == l.source);
                    ui.allocate_ui(vec2(half, t.control_h), |ui| {
                        let r = kit::select_named(ui, t, tr!("Pulses with"), now.map_or(tr!("A signal that's gone"), |n| &sources[n].1));
                        if let Some(n) = kit::choice_menu(ui, t, &r.on_hover_text(tr!("What makes it brighter and darker")), now, || sources.iter().map(|s| s.1.clone()).collect::<Vec<_>>()) {
                            l.source = std::mem::take(&mut sources[n].0);
                        }
                    });
                });
            });
        });
        if l != lights[i] {
            Arc::make_mut(lights)[i] = l;
        }
    }
}

/// Light as the screen shows it.
fn shown(c: [f32; 3]) -> egui::Color32 {
    egui::Rgba::from_rgb(c[0].min(1.0), c[1].min(1.0), c[2].min(1.0)).into()
}

/// The channels a light has, counted through every universe.
fn span(l: &Light) -> std::ops::Range<u32> {
    let first = u32::from(l.universe) * u32::from(UNIVERSE) + u32::from(l.address);
    first..first + channels(&l.channels).map_or(1, |c| c.len() as u32)
}

fn overlap(a: &Light, b: &Light) -> bool {
    let (a, b) = (span(a), span(b));
    a.start < b.end && b.start < a.end
}

/// Another light like `like`, on the first channels after all of `lights`.
fn after(lights: &[Light], like: Option<&Light>) -> Light {
    let mut next = Light { name: String::new(), ..like.cloned().unwrap_or_default() };
    let len = channels(&next.channels).map_or(1, |c| c.len() as u16);
    if let Some(last) = lights.iter().max_by_key(|l| span(l).end) {
        let free = last.address + channels(&last.channels).map_or(1, |c| c.len() as u16);
        // (a fixture doesn't start in one universe and end in the next)
        let fits = free + len <= UNIVERSE + 1;
        (next.universe, next.address) = if fits { (last.universe, free) } else { ((last.universe + 1).min(LAST_UNIVERSE), 1) };
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_dragged_stays_in_the_picture() {
        // pulled to nothing, pushed into the far corner, and again from there (rounding leaves
        // less than the least size between it and the edge)
        let mut zone = [0.5, 0.5, 0.3, 0.3];
        for (moved, pulled) in [(vec2(0.0, 0.0), vec2(-1.0, -1.0)), (vec2(1.0, 1.0), vec2(0.0, 0.0)), (vec2(0.1, 0.1), vec2(0.1, 0.1)), (vec2(-3.0, 0.0), vec2(0.0, 0.0))] {
            zone = dragged(zone, moved, pulled);
            assert!(zone.iter().all(|v| (0.0..=1.0).contains(v)) && zone[0] + zone[2] < 1.001 && zone[1] + zone[3] < 1.001, "{zone:?}");
        }
        assert_eq!((zone[0], zone[2]), (0.0, 0.02));
    }

    #[test]
    fn a_light_takes_its_part_of_the_picture() {
        let wide = GLANCE[0] as usize;
        // the left half red on every other column, the right half black
        let points: Vec<[f32; 3]> = (0..wide * GLANCE[1] as usize).map(|i| if i % wide < wide / 2 && i % 2 == 0 { [0.5, 0.0, 0.0] } else { [0.0; 3] }).collect();
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
        // its colour whole, not washed out by the black in between
        assert!(near(color_of(&points, [0.0, 0.0, 0.5, 1.0]), [(0.25f32 / 2.0).powf(0.25), 0.0, 0.0]));
        assert!(near(color_of(&points, [0.5, 0.0, 0.5, 1.0]), [0.0; 3]));
        assert!(near(color_of(&vec![[0.2, 0.4, 0.6]; points.len()], [0.99, 0.99, 0.02, 0.02]), [0.258, 0.516, 0.775]));
    }

    #[test]
    fn a_fixture_gets_its_channels() {
        let sent = |kind: &str, color| {
            let mut out = [9; 8];
            write(&channels(kind).unwrap(), color, &mut out);
            out
        };
        assert_eq!(sent("R G B", [1.0, 0.5, 0.0])[..4], [255, 128, 0, 9]);
        // the dimmer brings the full colour down, the white lamp takes the grey
        assert_eq!(sent("D R G B 200", [0.5, 0.25, 0.0])[..5], [128, 255, 128, 0, 200]);
        assert_eq!(sent("R G B W", [1.0, 0.5, 0.5])[..4], [128, 0, 0, 128]);
        assert_eq!((sent("W", [0.0, 1.0, 0.0])[0], sent("D", [0.0; 3])[0]), (255, 0));
        let l = |universe, address| Light { universe, address, ..Light::default() };
        assert_eq!((after(&[l(0, 1), l(0, 4)], None).address, after(&[l(3, 510)], None).universe), (7, 4));
        assert!(overlap(&l(0, 1), &l(0, 3)) && !overlap(&l(0, 1), &l(0, 4)) && !overlap(&l(0, 1), &l(1, 1)));
    }

    #[test]
    fn a_universe_goes_out_as_art_net_and_dark_at_the_end() {
        let node = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        node.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let host = node.local_addr().unwrap().to_string();
        let mut wire = Wire::default();
        let heard = || {
            let mut b = [0u8; 600];
            let n = node.recv(&mut b).unwrap();
            assert_eq!((n, &b[..8], &b[8..12], &b[16..18]), (530, &b"Art-Net\0"[..], &[0, 0x50, 0, 14][..], &[2, 0][..]));
            (u16::from_le_bytes([b[14], b[15]]), b[18])
        };
        let full = |universes: &[u16]| universes.iter().map(|u| (*u, [255; 512])).collect::<BTreeMap<_, _>>();
        wire.send(Some(&host), full(&[0, 300]));
        assert_eq!([heard(), heard()], [(0, 255), (300, 255)]);
        // a universe with no light left goes dark once; off, all of them do
        wire.send(Some(&host), full(&[300]));
        assert_eq!([heard(), heard()], [(0, 0), (300, 255)]);
        wire.send(None, full(&[300]));
        assert_eq!(heard(), (300, 0));
        wire.send(Some("no.such.host.invalid"), full(&[1]));
        assert!(wire.trouble.is_some());
    }
}
