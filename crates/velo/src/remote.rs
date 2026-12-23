//! The show in a phone's browser (docs/control.md §10): a page of Velo's own over HTTP on the
//! local network, off until Preferences → Control turns it on. The page is opened by the code
//! shown there, which carries a key: without it the page shows nothing and moves nothing. What
//! it does goes through the same actions as OSC, those that play the show and no others: it
//! can't change or delete the project.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText, Sense, Ui, vec2};
use qrcodegen::{QrCode, QrCodeEcc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use velo_core::Layer;

use crate::osc::{Arg, Message};
use crate::shell::Tone;
use crate::theme::Theme;
use crate::{App, icons, kit, midi, osc};

const PAGE: &str = include_str!("remote.html");
/// The most of a request that is read, and the most connections at once (a phone keeps a few).
const HEAD: u64 = 8 * 1024;
const BODY: usize = 4 * 1024;
/// What the phones asked for that waits for the next frame, at most: more is a flood.
const QUEUE: usize = 256;
// shortcut: someone on the network who keeps them all busy keeps the phones out; share them out
// by address if that ever happens
const CONNECTIONS: usize = 24;
/// A connection that says nothing for this long is closed; a phone that asks for nothing for
/// this long isn't there.
const IDLE: Duration = Duration::from_secs(5);
/// How often what the page shows is written again, while someone looks.
const EVERY: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub enabled: bool,
    pub port: u16,
    /// What a phone must show to be let in; empty until it's first turned on.
    key: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { enabled: false, port: 7320, key: String::new() }
    }
}

fn new_key() -> Result<String, String> {
    let bytes = ring::rand::generate::<[u8; 16]>(&ring::rand::SystemRandom::new()).map_err(|e| e.to_string())?;
    Ok(bytes.expose().iter().map(|b| format!("{b:02x}")).collect())
}

/// What the connections and the UI thread share.
struct Shared {
    key: Mutex<String>,
    /// What the page shows, as JSON, and the pictures it names.
    state: Mutex<String>,
    pictures: Mutex<Pictures>,
    /// When each phone last asked for something.
    seen: Mutex<HashMap<IpAddr, Instant>>,
    stop: AtomicBool,
    open: AtomicUsize,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The scenes' pictures, by the names the page asks for them by.
type Pictures = HashMap<String, Arc<egui::ColorImage>>;

/// The port's server, while it's on.
pub struct Remote {
    port: u16,
    rx: Receiver<Message>,
    shared: Arc<Shared>,
    written: Option<Instant>,
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
        // (accept is waiting: a knock lets it see that it's over)
        let _ = TcpStream::connect_timeout(&([127, 0, 0, 1], self.port).into(), Duration::from_millis(200));
    }
}

/// The addresses a phone may play: never one that changes the project's making or its files.
fn plays(address: &str) -> bool {
    ["/velo/scene/launch", "/velo/tempo/tap", "/velo/blackout", "/velo/freeze", "/velo/timeline/play", "/velo/timeline/hold", "/velo/drop"].contains(&address)
        || ["/velo/scene/macro/", "/velo/variation/", "/velo/layer/"].iter().any(|a| address.starts_with(a))
}

impl Remote {
    fn start(prefs: &Prefs, ctx: &egui::Context) -> Result<Self, String> {
        let listener = TcpListener::bind(("0.0.0.0", prefs.port)).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let shared = Arc::new(Shared { key: Mutex::new(prefs.key.clone()), state: Mutex::new("{}".into()), pictures: Mutex::default(), seen: Mutex::default(), stop: AtomicBool::new(false), open: AtomicUsize::new(0) });
        let (tx, rx) = sync_channel(QUEUE);
        let (to, ctx) = (shared.clone(), ctx.clone());
        std::thread::Builder::new()
            .name("velo remote".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if to.stop.load(Relaxed) {
                        return;
                    }
                    let Ok(stream) = stream else {
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    };
                    if to.open.load(Relaxed) >= CONNECTIONS {
                        continue;
                    }
                    to.open.fetch_add(1, Relaxed);
                    let (shared, tx, ctx) = (to.clone(), tx.clone(), ctx.clone());
                    let serving = std::thread::Builder::new().name("velo remote phone".into()).spawn(move || {
                        let _ = serve(stream, &shared, &tx, &ctx);
                        shared.open.fetch_sub(1, Relaxed);
                    });
                    if serving.is_err() {
                        to.open.fetch_sub(1, Relaxed);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { port, rx, shared, written: None })
    }

    /// How many phones are there now.
    fn phones(&self) -> usize {
        let mut seen = lock(&self.shared.seen);
        seen.retain(|_, at| at.elapsed() < IDLE);
        seen.len()
    }
}

/// A connection that is read until a moment, however slowly it sends.
struct Until {
    stream: TcpStream,
    end: Instant,
}

impl Read for Until {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buf)
    }
}

/// One connection: its requests, one after the other, until it goes or falls silent.
fn serve(stream: TcpStream, shared: &Shared, tx: &SyncSender<Message>, ctx: &egui::Context) -> std::io::Result<()> {
    stream.set_write_timeout(Some(IDLE))?;
    stream.set_nodelay(true)?;
    let from = stream.peer_addr()?.ip();
    let mut out = stream.try_clone()?;
    let mut read = BufReader::new(Until { stream, end: Instant::now() });
    loop {
        read.get_mut().end = Instant::now() + IDLE;
        let mut head = Vec::new();
        let mut line = (&mut read).take(HEAD);
        let (mut length, mut key) = (0, None);
        // the request line, then the headers, to the empty one
        while line.read_until(b'\n', &mut head)? > 0 && !head.ends_with(b"\r\n\r\n") {
            if !head.ends_with(b"\n") {
                return Ok(());
            }
        }
        if !head.ends_with(b"\r\n\r\n") {
            return Ok(());
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        let mut lines = head.lines();
        let mut request = lines.next().unwrap_or_default().split(' ');
        let (method, path) = (request.next().unwrap_or_default(), request.next().unwrap_or_default());
        for (name, value) in lines.filter_map(|l| l.split_once(':')) {
            match name.to_ascii_lowercase().as_str() {
                "content-length" => length = value.trim().parse().unwrap_or(usize::MAX),
                "x-velo-key" => key = Some(value.trim()),
                _ => {}
            }
        }
        let known = key.is_some_and(|k| !k.is_empty() && k == *lock(&shared.key));
        if !known && (method, path) != ("GET", "/") {
            return answer(&mut out, "403 Forbidden", "text/plain", b"");
        }
        if length > BODY {
            return answer(&mut out, "413 Payload Too Large", "text/plain", b"");
        }
        let mut body = vec![0; length];
        read.read_exact(&mut body)?;
        if shared.stop.load(Relaxed) {
            return Ok(());
        }
        if known {
            lock(&shared.seen).insert(from, Instant::now());
        }
        match (method, path) {
            ("GET", "/") => answer(&mut out, "200 OK", "text/html; charset=utf-8", PAGE.as_bytes())?,
            ("GET", "/state") => {
                ctx.request_repaint();
                let state = lock(&shared.state).clone();
                answer(&mut out, "200 OK", "application/json", state.as_bytes())?;
            }
            ("GET", _) if path.starts_with("/picture/") => {
                let picture = lock(&shared.pictures).get(&path["/picture/".len()..]).cloned();
                match picture.and_then(|p| jpeg(&p)) {
                    Some(jpeg) => answer(&mut out, "200 OK", "image/jpeg", &jpeg)?,
                    None => answer(&mut out, "404 Not Found", "text/plain", b"")?,
                }
            }
            // [["/velo/scene/macro/1", 0.5], ["/velo/tempo/tap"]]
            ("POST", "/do") => {
                let at = Instant::now();
                for m in serde_json::from_slice::<Vec<Vec<Value>>>(&body).unwrap_or_default() {
                    let Some(address) = m.first().and_then(Value::as_str).filter(|a| plays(a)) else { continue };
                    let args = m.get(1).and_then(Value::as_f64).map(Arg::Float).into_iter().collect();
                    let _ = tx.try_send(Message { address: address.into(), args, at });
                }
                ctx.request_repaint();
                answer(&mut out, "200 OK", "text/plain", b"")?;
            }
            _ => answer(&mut out, "404 Not Found", "text/plain", b"")?,
        }
    }
}

fn answer(out: &mut TcpStream, status: &str, kind: &str, body: &[u8]) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src blob:\r\n\r\n",
        body.len()
    );
    out.write_all(&[head.as_bytes(), body].concat())
}

fn jpeg(picture: &egui::ColorImage) -> Option<Vec<u8>> {
    let rgb: Vec<u8> = picture.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
    let mut out = Vec::new();
    let [w, h] = picture.size.map(|v| v as u32);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 80).encode(&rgb, w, h, image::ExtendedColorType::Rgb8).ok()?;
    Some(out)
}

fn hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

impl App {
    /// Keeps the server in step with the preferences, does what the phones asked since the last
    /// frame and writes what they show.
    pub fn poll_remote(&mut self, ctx: &egui::Context, now: f64) {
        let prefs = &mut self.settings.remote;
        if prefs.enabled && prefs.key.is_empty() {
            match new_key() {
                Ok(key) => prefs.key = key,
                Err(e) => {
                    prefs.enabled = false;
                    return self.say(Tone::Error, tr!("The phone remote can't start: {}", e));
                }
            }
        }
        let prefs = prefs.clone();
        if self.remote.as_ref().is_some_and(|r| !prefs.enabled || r.port != prefs.port) {
            self.remote = None;
        }
        if prefs.enabled && self.remote.is_none() {
            match Remote::start(&prefs, ctx) {
                Ok(remote) => self.remote = Some(remote),
                Err(e) => {
                    self.settings.remote.enabled = false;
                    self.say(Tone::Error, tr!("The phone remote can't use port {}: {}", prefs.port, e));
                }
            }
        }
        let Some(remote) = &self.remote else { return };
        // (a new code: whoever has the old one is out from their next word)
        if *lock(&remote.shared.key) != prefs.key {
            lock(&remote.shared.key).clone_from(&prefs.key);
            lock(&remote.shared.seen).clear();
        }
        let messages: Vec<Message> = remote.rx.try_iter().take(QUEUE).collect();
        self.play_osc(messages, now);
        let Some(mut remote) = self.remote.take() else { return };
        if remote.phones() > 0 && remote.written.is_none_or(|at| at.elapsed() >= EVERY) {
            remote.written = Some(Instant::now());
            let mut pictures = Pictures::new();
            let state = self.remote_state(&mut pictures).to_string();
            *lock(&remote.shared.state) = state;
            *lock(&remote.shared.pictures) = pictures;
        }
        self.remote = Some(remote);
    }

    /// What the page shows.
    fn remote_state(&self, pictures: &mut Pictures) -> Value {
        let project = &self.session.project;
        let (live, stage) = (self.live.as_ref(), self.stage_scene());
        let mut scenes = Vec::new();
        for s in &project.scenes {
            let picture = live.and_then(|l| l.picture_of(&s.id)).map(|(image, turn)| {
                let name = format!("{}.{turn}", s.id);
                pictures.insert(name.clone(), image.clone());
                name
            });
            let (layer, off) = (s.layer != Layer::Scene, live.is_some_and(|l| l.off.contains(&s.id)));
            scenes.push(json!({
                "name": s.name,
                "picture": picture,
                "layer": layer,
                "on": if layer { !off } else { stage.as_deref() == Some(&s.id) },
                "armed": live.is_some_and(|l| l.armed(&s.id).is_some()),
                "opacity": s.opacity.unwrap_or(1.0),
            }));
        }
        let on_air = stage.as_deref().and_then(|id| project.scene(id));
        let macros: Vec<Value> = on_air.map_or_else(Vec::new, |s| s.macros.iter().enumerate().filter(|(_, m)| !m.targets.is_empty()).map(|(i, m)| json!({ "n": i + 1, "name": midi::macro_name(m, i), "value": m.value })).collect());
        json!({
            "scenes": scenes,
            "macros": macros,
            "variations": on_air.map_or(0, |s| s.variations.len()),
            "bpm": live.map(|l| l.clock()[0]),
            "beat": live.map(|l| l.beats().rem_euclid(4.0)),
            "blackout": live.is_some_and(|l| l.blackout),
            "frozen": live.is_some_and(|l| l.frozen),
            "timeline": !project.sequence.steps.is_empty(),
            "playing": self.sequence.at.is_some(),
            "held": self.sequence.hold,
            "lang": if self.settings.language == crate::i18n::Lang::Italian { "it" } else { "en" },
            "accent": hex(self.theme.accent),
            "words": {
                "scenes": tr!("Scenes"), "layers": tr!("Layers"), "macros": tr!("Macros"), "variations": tr!("Variations"), "timeline": tr!("Timeline"),
                "tap": tr!("Tap"), "drop": tr!("Drop"), "play": tr!("Play"), "pause": tr!("Pause"), "hold": tr!("Hold"), "freeze": tr!("Freeze"), "blackout": tr!("Blackout"),
                "lost": tr!("Velo doesn't answer. Is it open, and this phone on the same network?"),
            },
        })
    }

    /// Preferences → Control → the phone remote: its switch, and the code that opens it.
    pub fn prefs_remote(&mut self, ui: &mut Ui, t: &Theme) {
        kit::card(ui, t, tr!("Phone remote"), |ui| {
            let p = &mut self.settings.remote;
            kit::setting(ui, t, tr!("Play from a phone"), tr!("The scenes, layers and macros in the browser of a phone or a tablet on this network. Nothing to install."), |ui| kit::switch(ui, t, &mut p.enabled, tr!("Play from a phone")));
            let Some(remote) = self.remote.as_ref().filter(|_| p.enabled) else { return };
            kit::divider(ui, t);
            let Some(ip) = osc::local_ip() else {
                kit::callout(ui, t, icons::WARNING, tr!("This computer is on no network: join the phone's Wi-Fi."), t.warn);
                return;
            };
            let url = format!("http://{ip}:{}/#{}", remote.port, p.key);
            let mut change = false;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = t.pad * 1.5;
                code(ui, &url, 168.0).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, tr!("The code that opens the remote")));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = t.gap + 2.0;
                    ui.label(RichText::new(tr!("Point the phone's camera here")).font(t.body()).color(t.fg_text));
                    let phones = remote.phones();
                    let there = match phones {
                        0 => tr!("No phone yet").to_string(),
                        1 => tr!("1 phone connected").to_string(),
                        n => tr!("{} phones connected", n),
                    };
                    ui.label(RichText::new(there).small().color(if phones > 0 { t.accent } else { t.fg_muted }));
                    kit::hint(ui, t, tr!("Whoever has this code can play the show, not change it. If the phone can't open it, let Velo through this computer's firewall."));
                    ui.horizontal_wrapped(|ui| {
                        if kit::button(ui, t, Some(icons::COPY), tr!("Copy the link"), false).clicked() {
                            ui.ctx().copy_text(url.clone());
                        }
                        change = kit::button(ui, t, Some(icons::ARROW_CLOCKWISE), tr!("New code"), false).on_hover_text(tr!("The phones that have the old one are out")).clicked();
                    });
                });
            });
            ui.add_space(t.gap);
            kit::divider(ui, t);
            kit::setting(ui, t, tr!("Port"), "", |ui| kit::number(ui, t, Some(icons::HASH), egui::DragValue::new(&mut p.port).range(1024..=65535), 110.0));
            if change {
                p.key.clear();
            }
        });
    }
}

/// A QR code `side` points wide: dark on light whatever the theme, as cameras read it.
fn code(ui: &mut Ui, text: &str, side: f32) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(r, 6, Color32::WHITE);
    if let Ok(qr) = QrCode::encode_text(text, QrCodeEcc::Medium) {
        // (its light border is part of it: four modules)
        let step = side / (qr.size() + 8) as f32;
        for y in 0..qr.size() {
            for x in 0..qr.size() {
                if qr.get_module(x, y) {
                    let at = r.min + vec2((x + 4) as f32, (y + 4) as f32) * step;
                    painter.rect_filled(egui::Rect::from_min_size(at, vec2(step, step) + vec2(0.3, 0.3)), 0, Color32::BLACK);
                }
            }
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(port: u16, method: &str, path: &str, key: &str, body: &str) -> (String, String) {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        write!(s, "{method} {path} HTTP/1.1\r\nHost: velo\r\nX-Velo-Key: {key}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut read = BufReader::new(s);
        let (mut head, mut length) = (String::new(), 0);
        while !head.ends_with("\r\n\r\n") {
            let from = head.len();
            assert!(read.read_line(&mut head).unwrap() > 0, "closed early: {head}");
            if let Some(n) = head[from..].strip_prefix("Content-Length: ") {
                length = n.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        read.read_exact(&mut body).unwrap();
        (head.lines().next().unwrap().to_string(), String::from_utf8(body).unwrap())
    }

    #[test]
    fn a_phone_with_the_key_plays_the_show_and_only_that() {
        let ctx = egui::Context::default();
        let mut app = App::for_tests();
        app.run("scene.add", json!({}));
        app.run("scene.add", json!({ "name": "Haze" }));
        app.run("scene.set_layer", json!({ "layer": "Top" }));
        // (a port of the system's choosing)
        let prefs = Prefs { enabled: true, port: 0, key: new_key().unwrap() };
        let remote = Remote::start(&prefs, &ctx).unwrap();
        let (port, key) = (remote.port, prefs.key.clone());
        assert_eq!(key.len(), 32);
        assert_ne!(key, new_key().unwrap());
        (app.settings.remote, app.remote) = (Prefs { port, ..prefs }, Some(remote));

        let (status, page) = ask(port, "GET", "/", "", "");
        assert!(status.contains("200") && page.contains("<title>Velo</title>") && !page.contains(&key), "the page itself is anyone's, and says nothing");
        for (method, path) in [("GET", "/state"), ("POST", "/do"), ("GET", "/picture/x")] {
            for wrong in ["", "00000000000000000000000000000000"] {
                assert!(ask(port, method, path, wrong, "").0.contains("403"), "{method} {path} without the key");
            }
        }
        // asked for once, it's written; then it's there
        ask(port, "GET", "/state", &key, "");
        app.poll_remote(&ctx, 1.0);
        let state: Value = serde_json::from_str(&ask(port, "GET", "/state", &key, "").1).unwrap();
        assert_eq!((&state["scenes"][1]["name"], &state["scenes"][1]["layer"], &state["scenes"][1]["opacity"]), (&json!("Haze"), &json!(true), &json!(1.0)));

        let scenes = app.session.project.scenes.len();
        let asked = json!([["/velo/layer/2", 0.5], ["/velo/op/scene.remove", "{}"], ["/velo/tempo/bpm", 90], ["/velo/nothing"], "x"]).to_string();
        ask(port, "POST", "/do", &key, &asked);
        ask(port, "POST", "/do", &key, &json!([["/velo/layer/2", 0.25], ["/velo/op/scene.remove", "{}"]]).to_string());
        app.settings.osc.ops = true;
        app.poll_remote(&ctx, 2.0);
        assert_eq!(app.session.project.scenes[1].opacity, Some(0.25));
        assert_eq!(app.session.project.scenes.len(), scenes, "never an operator, even where OSC may run them");
        assert!(ask(port, "POST", "/do", &key, &"x".repeat(BODY + 1)).0.contains("413"));
        assert!(ask(port, "GET", "/picture/../../etc/passwd", &key, "").0.contains("404"));
        // more than a frame takes: what is over is dropped, and the show goes on
        let many = json!(vec![["/velo/tempo/tap"]; 180]).to_string();
        for _ in 0..3 {
            assert!(ask(port, "POST", "/do", &key, &many).0.contains("200"));
        }
        app.poll_remote(&ctx, 2.5);
        assert!(app.remote.as_ref().unwrap().rx.try_recv().is_err());
        // a new code: the old one is out
        app.settings.remote.key.clear();
        app.poll_remote(&ctx, 3.0);
        assert_ne!(app.settings.remote.key, key);
        assert!(ask(port, "GET", "/state", &key, "").0.contains("403"));
        app.settings.remote.enabled = false;
        app.poll_remote(&ctx, 4.0);
        assert!(app.remote.is_none());
    }

    #[test]
    fn a_request_sent_a_drop_at_a_time_is_cut() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut slow = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let mut read = Until { stream: listener.accept().unwrap().0, end: Instant::now() + Duration::from_millis(200) };
        let sending = std::thread::spawn(move || {
            while slow.write_all(b"x").is_ok() {
                std::thread::sleep(Duration::from_millis(20))
            }
        });
        assert!(read.read_exact(&mut [0; 4096]).is_err());
        assert!(read.end.elapsed() < Duration::from_secs(1));
        drop(read);
        sending.join().unwrap();
    }
}
