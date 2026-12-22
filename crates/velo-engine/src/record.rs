//! Recording the program to a movie: the frames the outputs show, read back like a share's
//! (runtime.rs), go to ffmpeg at the project's frame rate as H.264 (the GPU's encoder on a Mac);
//! the audio Velo hears ([`Tap`], handed over by the audio thread) is kept in a WAV beside it and
//! put in when the recording stops, as late as the speakers play it. ffmpeg isn't bundled: the
//! app gives the one to use, installed ([`ffmpeg`] finds it: Homebrew's, MacPorts', on the PATH)
//! or fetched when the user agreed to (crates/velo/src/ffmpeg.rs).
//!
//! A still is one picture of the same read-back, as a PNG ([`Still`]). A replay buffer
//! ([`Replay`]) is a recording that keeps only its last minute, as short segments ffmpeg writes
//! over in a folder of its own, saved to a movie when asked ([`save_replay`]).

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;

use serde::{Deserialize, Serialize};

/// What to record, and where.
#[derive(Clone)]
pub struct Spec {
    pub path: PathBuf,
    /// The canvas's size and frame rate: the movie's, whatever is live when it starts.
    pub size: [u32; 2],
    pub fps: u32,
    /// The audio, when it's wanted: what the audio thread hands over.
    pub audio: Option<Arc<Tap>>,
    /// The ffmpeg that encodes it.
    pub ffmpeg: PathBuf,
    /// The part of the picture kept.
    pub framing: Framing,
    /// A replay buffer instead of a movie at `path`: its segments go to its folder.
    pub replay: Option<Arc<Replay>>,
    /// When the movie begins: what comes before is left out, while the encoder gets going (it
    /// takes some tenths of a second). None: with the first frame.
    pub from: Option<Instant>,
}

/// The encoder is the GPU's (on a Mac): only then can a replay buffer run all show long without
/// taking several CPU cores from the show.
pub const HARDWARE: bool = cfg!(target_os = "macos");

/// The part of the picture a recording or a still keeps: all of it, or a frame in the middle
/// in a phone's shape (9:16, 1:1, 4:5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Framing {
    #[default]
    Full,
    Portrait,
    Square,
    Tall,
}

impl Framing {
    pub const ALL: [Framing; 4] = [Framing::Full, Framing::Portrait, Framing::Square, Framing::Tall];

    /// The part of a `w`×`h` picture it keeps: x, y, width and height, in the middle. Its sides
    /// are even, as the encoder's 4:2:0 needs them.
    pub fn crop(self, [w, h]: [u32; 2]) -> [u32; 4] {
        let (a, b) = match self {
            Framing::Full => return [0, 0, w, h],
            Framing::Portrait => (9, 16),
            Framing::Square => (1, 1),
            Framing::Tall => (4, 5),
        };
        // the whole height when the picture is wider than the frame, else the whole width
        let (cw, ch) = if u64::from(w) * b > u64::from(h) * a { ((u64::from(h) * a / b) as u32, h) } else { (w, (u64::from(w) * b / a) as u32) };
        let (cw, ch) = (cw & !1, ch & !1);
        [(w - cw) / 2, (h - ch) / 2, cw, ch]
    }
}

/// Where the audio thread hands over what it hears, while a recording takes it, and the last
/// minute of it while a replay keeps it (nothing is copied otherwise).
#[derive(Default)]
pub struct Tap {
    to: Mutex<Option<mpsc::Sender<Heard>>>,
    kept: Mutex<Option<Kept>>,
}

/// Audio as it came: when, its rate, how late the pictures react to it, its frames.
struct Heard {
    at: Instant,
    rate: u32,
    lag: f32,
    frames: Vec<[f32; 2]>,
}

impl Tap {
    /// Whether a recording or a replay takes the audio now.
    pub fn wanted(&self) -> bool {
        // a kept ring held by a save is still wanted; the audio thread never waits on it
        self.to.lock().is_ok_and(|to| to.is_some()) || self.kept.try_lock().map_or(true, |k| k.is_some())
    }

    /// `frames` (left, right) just heard at `rate`; the pictures follow them `lag` seconds late
    /// (speakers that lag, Settings → Speaker lag), and so does the recording's sound.
    pub fn push(&self, rate: f32, lag: f32, frames: &[[f32; 2]]) {
        let at = Instant::now();
        // never waits: a save copying the ring out costs the replay this chunk, not the callback its time
        if let Ok(mut kept) = self.kept.try_lock()
            && let Some(kept) = &mut *kept
        {
            kept.push(at, rate as u32, lag, frames);
        }
        if let Ok(to) = self.to.lock()
            && let Some(to) = &*to
        {
            let _ = to.send(Heard { at, rate: rate as u32, lag, frames: frames.to_vec() });
        }
    }

    /// The last minute heard kept for replay `owner` from now on (its ring made here, not on the
    /// audio thread), or no longer: only by the replay that has it, as an old one can go after
    /// a new one came.
    fn keep(&self, owner: u32, on: bool) {
        if let Ok(mut kept) = self.kept.lock() {
            if on {
                *kept = Some(Kept::new(KEPT_FRAMES, owner));
            } else if kept.as_ref().is_some_and(|k| k.owner == owner) {
                *kept = None;
            }
        }
    }
}

/// The audio a replay keeps: [`REPLAY_SECS`] and a little more at 48 kHz.
// shortcut: a 96 kHz input keeps half as long (the replay's end only), size it by the rate if one shows up
const KEPT_FRAMES: usize = (REPLAY_SECS as usize + 4) * 48_000;

/// A ring of the frames last heard. Each frame's time is counted back from the last chunk's,
/// so the device's clock never drifts from the pictures however long it runs; an input that
/// stalled is silence there, as in a recording's WAV.
struct Kept {
    frames: Vec<[f32; 2]>,
    /// Frames put in so far, and when the last of them was heard.
    written: u64,
    at: Option<Instant>,
    rate: u32,
    lag: f32,
    /// The replay it keeps for.
    owner: u32,
}

impl Kept {
    fn new(capacity: usize, owner: u32) -> Self {
        Self { frames: vec![[0.0; 2]; capacity.max(1)], written: 0, at: None, rate: 0, lag: 0.0, owner }
    }

    fn put(&mut self, frame: [f32; 2]) {
        let len = self.frames.len() as u64;
        self.frames[(self.written % len) as usize] = frame;
        self.written += 1;
    }

    fn push(&mut self, at: Instant, rate: u32, lag: f32, frames: &[[f32; 2]]) {
        // another input at another rate: what was kept can't be timed against it
        if rate != self.rate {
            (self.written, self.at, self.rate) = (0, None, rate);
        }
        if let Some(last) = self.at {
            let missing = at.saturating_duration_since(last).as_secs_f64() * f64::from(rate) - frames.len() as f64;
            // a little late is the input's own buffering, not a gap
            if missing > f64::from(rate) / 10.0 {
                // filled in two slices, not frame by frame: after a long stall that is the whole ring,
                // on the audio thread
                let (len, missing) = (self.frames.len(), missing as u64);
                let start = (self.written % len as u64) as usize;
                let n = missing.min(len as u64) as usize;
                let first = n.min(len - start);
                self.frames[start..start + first].fill([0.0; 2]);
                self.frames[..n - first].fill([0.0; 2]);
                self.written += missing;
            }
        }
        for &f in frames {
            self.put(f);
        }
        (self.at, self.lag) = (Some(at), lag);
    }

    /// `n` frames heard from `from` on, silence where none were kept.
    fn window(&self, from: Instant, n: usize) -> Vec<[f32; 2]> {
        let Some(at) = self.at else { return vec![[0.0; 2]; n] };
        let ago = if from <= at { at.duration_since(from).as_secs_f64() } else { -from.duration_since(at).as_secs_f64() };
        let first = self.written as i64 - (ago * f64::from(self.rate)).round() as i64;
        let oldest = self.written.saturating_sub(self.frames.len() as u64) as i64;
        (first..first + n as i64).map(|k| if k >= oldest && k < self.written as i64 { self.frames[(k as u64 % self.frames.len() as u64) as usize] } else { [0.0; 2] }).collect()
    }
}

/// How long a replay keeps, and its segments: a ring of files ffmpeg writes over, two more than
/// a minute needs (the one being written, and the next, which a save may still be reading).
pub const REPLAY_SECS: u32 = 60;
const SEGMENT_SECS: u32 = 2;
const SEGMENTS: u32 = REPLAY_SECS / SEGMENT_SECS + 2;
/// ffmpeg's list of the finished segments, oldest first.
const LIST: &str = "list.csv";

/// A replay buffer: a recording that keeps its last minute as segments in a folder of its own,
/// and what was heard meanwhile. Its folder goes when it does.
pub struct Replay {
    pub dir: PathBuf,
    id: u32,
    /// When its first picture went to ffmpeg: the segments' time 0.
    first: Mutex<Option<Instant>>,
    tap: Option<Arc<Tap>>,
}

impl Replay {
    /// A replay in a new folder in the system's temporary one, with what `tap` hears if given.
    pub fn new(tap: Option<Arc<Tap>>) -> std::io::Result<Arc<Self>> {
        static N: AtomicU32 = AtomicU32::new(0);
        let temp = std::env::temp_dir();
        // what a replay left when Velo was killed: its list, rewritten every segment while it
        // runs, unchanged for ten minutes
        for old in std::fs::read_dir(&temp).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("velo-replay-")) {
            let at = std::fs::metadata(old.path().join(LIST)).or_else(|_| old.metadata()).and_then(|m| m.modified());
            if at.is_ok_and(|at| at.elapsed().is_ok_and(|e| e.as_secs() > 600)) {
                let _ = std::fs::remove_dir_all(old.path());
            }
        }
        let id = N.fetch_add(1, Relaxed);
        let dir = temp.join(format!("velo-replay-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        if let Some(tap) = &tap {
            tap.keep(id, true);
        }
        Ok(Arc::new(Self { dir, id, first: Mutex::new(None), tap }))
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        if let Some(tap) = &self.tap {
            tap.keep(self.id, false);
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The finished segments in ffmpeg's list, in its order (oldest first, whatever their numbers
/// after the ring wrapped): each file, and when it starts and ends in the replay, in seconds.
fn segments(list: &str) -> Vec<(&str, f64, f64)> {
    list.lines()
        .filter_map(|line| {
            let mut parts = line.rsplitn(3, ',');
            let end = parts.next()?.trim().parse().ok()?;
            let start = parts.next()?.parse().ok()?;
            Some((parts.next()?, start, end))
        })
        .collect()
}

/// The replay's last minute saved to a movie at `to`: its finished segments joined as they are
/// (no new encode), with the sound heard while they were drawn. Blocks: run it on a thread.
pub fn save_replay(replay: &Replay, ffmpeg: &Path, to: &Path) -> Result<PathBuf, String> {
    // ffmpeg runs in the replay's folder, which goes with it
    let to = &std::path::absolute(to).map_err(|e| e.to_string())?;
    let list = std::fs::read_to_string(replay.dir.join(LIST)).unwrap_or_default();
    // whole lines only: ffmpeg may be writing the last one
    let segments = segments(&list[..list.rfind('\n').map_or(0, |i| i + 1)]);
    let (Some(&(_, from, _)), Some(&(_, until, _))) = (segments.first(), segments.last()) else {
        return Err("nothing kept yet: the replay starts keeping a few seconds after it's on".into());
    };
    let mut c = command(ffmpeg);
    c.current_dir(&replay.dir).arg("-i").arg(format!("concat:{}", segments.iter().map(|s| s.0).collect::<Vec<_>>().join("|")));
    // the sound of those moments: heard as much earlier as the speakers lag (the pictures follow it that late, as a recording's)
    let first = replay.first.lock().ok().and_then(|f| *f);
    let sound = replay.tap.as_ref().zip(first).and_then(|(tap, first)| {
        let kept = tap.kept.lock().ok()?;
        let kept = kept.as_ref().filter(|k| k.rate > 0)?;
        // a first segment can start a little before 0 (its B-frames): no panic on what ffmpeg wrote
        let start = first + std::time::Duration::try_from_secs_f64(from).unwrap_or_default();
        let start = start.checked_sub(std::time::Duration::try_from_secs_f32(kept.lag).unwrap_or_default()).unwrap_or(start);
        Some((kept.window(start, ((until - from) * f64::from(kept.rate)) as usize), kept.rate))
    });
    let wav = match sound {
        Some((frames, rate)) => {
            let mut wav = Wav::create(replay.dir.join("replay.wav"), rate, Instant::now(), 0.0).map_err(|e| e.to_string())?;
            wav.write(&frames).map_err(|e| e.to_string())?;
            Some(wav.close().map_err(|e| e.to_string())?)
        }
        None => None,
    };
    match &wav {
        Some(wav) => c.arg("-i").arg(wav).args(["-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy", "-c:a", "aac", "-b:a", "256k"]),
        None => c.args(["-c", "copy"]),
    };
    let out = c.args(["-movflags", "+faststart"]).arg(to).stdin(Stdio::null()).output().map_err(|e| e.to_string());
    if let Some(wav) = wav {
        let _ = std::fs::remove_file(wav);
    }
    let out = out?;
    if !out.status.success() {
        return Err(format!("ffmpeg: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(to.to_path_buf())
}

/// A still: the first picture that comes, the part `framing` keeps, saved as a PNG when it's let
/// go (off the thread that reads it back).
pub struct Still {
    path: PathBuf,
    framing: Framing,
    picture: Option<image::RgbImage>,
    told: Arc<Mutex<Option<Result<PathBuf, String>>>>,
}

impl Still {
    /// `told` gets the PNG's path when it's written, or why not.
    pub fn new(path: PathBuf, framing: Framing, told: Arc<Mutex<Option<Result<PathBuf, String>>>>) -> Self {
        Self { path, framing, picture: None, told }
    }
}

impl crate::share::Sender for Still {
    fn send(&mut self, pixels: &[u8], size: [u32; 2], stride: u32) -> Result<(), String> {
        if self.picture.is_none() {
            let [x, y, w, h] = self.framing.crop(size);
            // read back as BGRA; a PNG of what the outputs show has no transparency
            self.picture = Some(image::RgbImage::from_fn(w, h, |i, j| {
                let at = ((y + j) * stride + (x + i) * 4) as usize;
                image::Rgb([pixels[at + 2], pixels[at + 1], pixels[at]])
            }));
        }
        Ok(())
    }
}

impl Drop for Still {
    fn drop(&mut self) {
        let result = match self.picture.take() {
            Some(picture) => picture.save(&self.path).map(|_| self.path.clone()).map_err(|e| e.to_string()),
            None => Err("no frame came".into()),
        };
        if let Ok(mut told) = self.told.lock() {
            *told = Some(result);
        }
    }
}

/// ffmpeg, where it's installed: an app opened from the Finder doesn't get the shell's PATH, so
/// Homebrew's and MacPorts' places are looked in too.
pub fn ffmpeg() -> Option<PathBuf> {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let path: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    path.into_iter().chain(["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"].map(PathBuf::from)).map(|dir| dir.join(name)).find(|p| p.is_file())
}

fn command(ffmpeg: &Path) -> Command {
    let mut c = Command::new(ffmpeg);
    c.args(["-hide_banner", "-loglevel", "error", "-y"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flashing up
    }
    c
}

/// A WAV of 32-bit float stereo, its sizes written when it's closed.
struct Wav {
    file: BufWriter<File>,
    path: PathBuf,
    rate: u32,
    frames: u64,
    /// When its first frame was heard, and the speakers' lag then.
    start: Instant,
    lag: f32,
}

impl Wav {
    fn create(path: PathBuf, rate: u32, start: Instant, lag: f32) -> std::io::Result<Self> {
        let mut wav = Self { file: BufWriter::new(File::create(&path)?), path, rate, frames: 0, start, lag };
        wav.header()?;
        Ok(wav)
    }

    fn header(&mut self) -> std::io::Result<()> {
        let data = (self.frames * 8).min(u64::from(u32::MAX - 36)) as u32;
        let mut h = Vec::with_capacity(44);
        h.extend(b"RIFF");
        h.extend((36 + data).to_le_bytes());
        h.extend(b"WAVEfmt ");
        // 16 bytes of format: IEEE float, 2 channels, the rate, bytes a second, a frame, bits
        h.extend(16u32.to_le_bytes());
        h.extend(3u16.to_le_bytes());
        h.extend(2u16.to_le_bytes());
        h.extend(self.rate.to_le_bytes());
        h.extend((self.rate * 8).to_le_bytes());
        h.extend(8u16.to_le_bytes());
        h.extend(32u16.to_le_bytes());
        h.extend(b"data");
        h.extend(data.to_le_bytes());
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&h)?;
        self.file.seek(SeekFrom::End(0))?;
        Ok(())
    }

    fn write(&mut self, frames: &[[f32; 2]]) -> std::io::Result<()> {
        for f in frames {
            self.file.write_all(&f[0].to_le_bytes())?;
            self.file.write_all(&f[1].to_le_bytes())?;
        }
        self.frames += frames.len() as u64;
        Ok(())
    }

    /// Up to where the clock says it should be by `now`: a stalled input (nothing came) is
    /// silence, so the sound never drifts ahead of the pictures.
    fn fill_to(&mut self, now: Instant) -> std::io::Result<()> {
        let due = (now.duration_since(self.start).as_secs_f64() * f64::from(self.rate)) as u64;
        // a little late is the input's own buffering, not a gap
        let gap = due.saturating_sub(self.frames + u64::from(self.rate) / 10);
        if gap > 0 {
            self.write(&vec![[0.0; 2]; gap as usize])?;
        }
        Ok(())
    }

    fn close(mut self) -> std::io::Result<PathBuf> {
        self.header()?;
        self.file.flush()?;
        Ok(self.path)
    }
}

/// A recording under way: what the share's thread sends each frame to.
pub struct Recorder {
    spec: Spec,
    ffmpeg: PathBuf,
    /// ffmpeg encoding the frames, and the file it writes (the movie itself with no sound, else
    /// a part put together with the sound at the end); started with the first frame.
    video: Option<(Child, PathBuf)>,
    size: [u32; 2],
    /// When the first frame came, and how many have gone out: a frame rate held whatever the
    /// render's (a late frame is sent again, an early one skipped).
    first: Option<Instant>,
    written: u64,
    rows: Vec<u8>,
    heard: Option<mpsc::Receiver<Heard>>,
    wav: Option<Wav>,
    failed: Option<String>,
    /// What came of it, for the interface: the movie, or why not.
    told: Arc<Mutex<Option<Result<PathBuf, String>>>>,
}

impl Recorder {
    /// `told` gets the movie's path when it's done, or why it failed.
    pub fn new(spec: Spec, told: Arc<Mutex<Option<Result<PathBuf, String>>>>) -> Result<Self, String> {
        let ffmpeg = spec.ffmpeg.clone();
        let heard = spec.audio.as_ref().map(|tap| {
            let (to, heard) = mpsc::channel();
            if let Ok(mut slot) = tap.to.lock() {
                *slot = Some(to);
            }
            heard
        });
        Ok(Self { spec, ffmpeg, video: None, size: [0, 0], first: None, written: 0, rows: Vec::new(), heard, wav: None, failed: None, told })
    }

    /// A file beside the movie for one of its parts while it's recorded.
    fn part(&self, ext: &str) -> PathBuf {
        let mut name = self.spec.path.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".part.{ext}"));
        self.spec.path.with_file_name(name)
    }

    fn start_video(&mut self, [w, h]: [u32; 2]) -> Result<(), String> {
        let out = if self.heard.is_some() { self.part("mp4") } else { self.spec.path.clone() };
        let fps = self.spec.fps.max(1);
        let mut c = command(&self.ffmpeg);
        c.args(["-f", "rawvideo", "-pix_fmt", "bgra", "-s", &format!("{w}x{h}"), "-framerate", &fps.to_string(), "-i", "-"]);
        // 4:2:0 needs even sides
        let [x, y, cw, ch] = self.spec.framing.crop([w, h]);
        let pad = "pad=ceil(iw/2)*2:ceil(ih/2)*2";
        let filter = if self.spec.framing == Framing::Full { pad.to_string() } else { format!("crop={cw}:{ch}:{x}:{y},{pad}") };
        c.args(["-vf", &filter, "-pix_fmt", "yuv420p"]);
        if HARDWARE {
            // the GPU's encoder, at about 0.15 bits a pixel
            let bits = (f64::from(cw) * f64::from(ch) * f64::from(fps) * 0.15) as u64;
            c.args(["-c:v", "h264_videotoolbox", "-b:v", &bits.to_string()]);
        } else {
            c.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "18"]);
        }
        match &self.spec.replay {
            // a keyframe on each segment's start, so they join cleanly; ffmpeg lists the finished ones
            Some(replay) => {
                let (secs, wrap, keep) = (SEGMENT_SECS.to_string(), SEGMENTS.to_string(), (SEGMENTS - 2).to_string());
                c.args(["-force_key_frames", &format!("expr:gte(t,n_forced*{secs})"), "-f", "segment", "-segment_time", &secs, "-segment_wrap", &wrap]);
                c.arg("-segment_list").arg(replay.dir.join(LIST)).args(["-segment_list_type", "csv", "-segment_list_size", &keep]).arg(replay.dir.join("%03d.ts"))
            }
            None => c.args(["-movflags", "+faststart"]).arg(&out),
        };
        let child = c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("ffmpeg didn't start: {e}"))?;
        self.video = Some((child, out));
        self.size = [w, h];
        Ok(())
    }

    /// What the audio thread handed over since the last frame, into the WAV.
    fn take_audio(&mut self) -> std::io::Result<()> {
        let Some(heard) = &self.heard else { return Ok(()) };
        for h in heard.try_iter() {
            if self.wav.is_none() {
                // the first frame was heard as long before this as the chunk lasts
                let start = h.at.checked_sub(std::time::Duration::from_secs_f64(h.frames.len() as f64 / f64::from(h.rate.max(1)))).unwrap_or(h.at);
                self.wav = Some(Wav::create(self.part("wav"), h.rate, start, h.lag)?);
            }
            if let Some(wav) = &mut self.wav {
                wav.write(&h.frames)?;
            }
        }
        if let Some(wav) = &mut self.wav {
            wav.fill_to(Instant::now())?;
        }
        Ok(())
    }

    fn frame(&mut self, pixels: &[u8], size: [u32; 2], stride: u32) -> Result<(), String> {
        self.take_audio().map_err(|e| format!("the sound couldn't be written: {e}"))?;
        if self.video.is_none() {
            self.start_video(size)?;
        }
        // (the engine reads the program back at the movie's size whatever the canvas becomes)
        if size != self.size {
            return Ok(());
        }
        if self.first.is_none() && self.spec.from.is_some_and(|from| Instant::now() < from) {
            return Ok(());
        }
        let first = *self.first.get_or_insert_with(|| {
            let now = Instant::now();
            if let Some(replay) = &self.spec.replay
                && let Ok(mut first) = replay.first.lock()
            {
                *first = Some(now);
            }
            now
        });
        let due = (first.elapsed().as_secs_f64() * f64::from(self.spec.fps.max(1))) as u64 + 1;
        let [w, h] = size.map(|v| v as usize);
        let packed = if stride as usize == w * 4 {
            &pixels[..w * h * 4]
        } else {
            self.rows.clear();
            for row in pixels.chunks(stride as usize).take(h) {
                self.rows.extend_from_slice(&row[..w * 4]);
            }
            &self.rows[..]
        };
        let Some((child, _)) = &mut self.video else { return Ok(()) };
        let Some(stdin) = &mut child.stdin else { return Ok(()) };
        while self.written < due {
            stdin.write_all(packed).map_err(|_| "ffmpeg stopped taking frames".to_string())?;
            self.written += 1;
        }
        Ok(())
    }

    /// The video closed, the sound put in: the movie, or why not (what was recorded is kept).
    fn finish(&mut self) -> Result<PathBuf, String> {
        if let Some(tap) = &self.spec.audio
            && let Ok(mut slot) = tap.to.lock()
        {
            *slot = None;
        }
        let _ = self.take_audio();
        let Some((mut child, video)) = self.video.take() else {
            if let Some(wav) = self.wav.take().and_then(|w| w.close().ok()) {
                let _ = std::fs::remove_file(wav);
            }
            return Err("no frame came to record".into());
        };
        drop(child.stdin.take());
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!("ffmpeg: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        if let Some(e) = self.failed.take() {
            return Err(e);
        }
        let Some(wav) = self.wav.take() else {
            // asked for sound and none came: the movie without it
            if video != self.spec.path {
                std::fs::rename(&video, &self.spec.path).map_err(|e| e.to_string())?;
            }
            return Ok(self.spec.path.clone());
        };
        let (start, lag) = (wav.start, wav.lag);
        let wav = wav.close().map_err(|e| e.to_string())?;
        // the sound's place against the pictures: when its first frame and the first picture
        // came, and the speakers' lag (the pictures follow the sound that late, on purpose)
        let first = self.first.unwrap_or(start);
        let offset = if start >= first { start.duration_since(first).as_secs_f64() } else { -first.duration_since(start).as_secs_f64() } + f64::from(lag);
        let mut c = command(&self.ffmpeg);
        c.arg("-i").arg(&video);
        if offset >= 0.0 {
            c.args(["-itsoffset", &format!("{offset:.4}")]);
        } else {
            c.args(["-ss", &format!("{:.4}", -offset)]);
        }
        c.arg("-i").arg(&wav);
        c.args(["-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy", "-c:a", "aac", "-b:a", "256k", "-movflags", "+faststart"]).arg(&self.spec.path);
        let muxed = c.stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
        if !muxed.status.success() {
            // the pictures stay, under the movie's name; the sound beside them
            let _ = std::fs::rename(&video, &self.spec.path);
            return Err(format!("the sound couldn't be put in (kept beside the movie): {}", String::from_utf8_lossy(&muxed.stderr).trim()));
        }
        let _ = std::fs::remove_file(&video);
        let _ = std::fs::remove_file(&wav);
        Ok(self.spec.path.clone())
    }
}

impl crate::share::Sender for Recorder {
    fn send(&mut self, pixels: &[u8], size: [u32; 2], stride: u32) -> Result<(), String> {
        self.frame(pixels, size, stride).inspect_err(|e| self.failed = Some(e.clone()))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        // a replay let go: ffmpeg ends, its folder goes with the replay, nothing to tell
        if self.spec.replay.is_some() {
            if let Some((mut child, _)) = self.video.take() {
                drop(child.stdin.take());
                let _ = child.wait();
            }
            return;
        }
        let result = self.finish();
        if let Ok(mut told) = self.told.lock() {
            *told = Some(result);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wav_says_its_size_and_fills_a_stalled_input_with_silence() {
        let dir = std::env::temp_dir().join(format!("velo-record-wav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let start = Instant::now() - std::time::Duration::from_secs(1);
        let mut wav = Wav::create(dir.join("a.wav"), 1000, start, 0.0).unwrap();
        wav.write(&[[0.5, -0.5]; 100]).unwrap();
        // a second gone and only a tenth of it heard: the rest is silence (less the buffering allowed)
        wav.fill_to(start + std::time::Duration::from_secs(1)).unwrap();
        assert_eq!(wav.frames, 900);
        let bytes = std::fs::read(wav.close().unwrap()).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 900 * 8, "the data's size");
        assert_eq!(bytes.len(), 44 + 900 * 8);
        assert_eq!(f32::from_le_bytes(bytes[44..48].try_into().unwrap()), 0.5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Only where ffmpeg is installed: a second of pictures and sound makes a movie with both.
    #[test]
    fn a_recording_is_a_movie_with_its_sound() {
        let Some(ffmpeg) = ffmpeg() else {
            eprintln!("no ffmpeg here: skipped");
            return;
        };
        let dir = std::env::temp_dir().join(format!("velo-record-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("take.mp4");
        let tap = Arc::new(Tap::default());
        let told = Arc::new(Mutex::new(None));
        let mut recorder = Recorder::new(Spec { path: path.clone(), size: [64, 32], fps: 30, audio: Some(tap.clone()), ffmpeg: ffmpeg.clone(), framing: Framing::Full, replay: None, from: None }, told.clone()).unwrap();
        assert!(tap.wanted());
        // 64×32, rows padded to 256 bytes as a read-back's are
        let pixels = vec![200u8; 256 * 32];
        for _ in 0..30 {
            tap.push(48_000.0, 0.0, &[[0.1, -0.1]; 1600]);
            crate::share::Sender::send(&mut recorder, &pixels, [64, 32], 256).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(33));
        }
        drop(recorder);
        assert!(!tap.wanted(), "the audio thread lets go");
        assert_eq!(told.lock().unwrap().take(), Some(Ok(path.clone())));
        let probe = Command::new(ffmpeg.with_file_name(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" })).args(["-v", "error", "-show_entries", "stream=codec_type", "-of", "csv=p=0"]).arg(&path).output();
        if let Ok(probe) = probe {
            let streams = String::from_utf8_lossy(&probe.stdout);
            assert!(streams.contains("video") && streams.contains("audio"), "{streams}");
        }
        assert!(!dir.join("take.mp4.part.mp4").exists() && !dir.join("take.mp4.part.wav").exists(), "the parts are gone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_framing_is_the_middle_of_the_picture_with_even_sides() {
        let crops = |size| Framing::ALL.map(|f| f.crop(size));
        // 16:9: the whole height, a slice of the width
        assert_eq!(crops([1920, 1080]), [[0, 0, 1920, 1080], [657, 0, 606, 1080], [420, 0, 1080, 1080], [528, 0, 864, 1080]]);
        assert_eq!(crops([1280, 720]), [[0, 0, 1280, 720], [438, 0, 404, 720], [280, 0, 720, 720], [352, 0, 576, 720]]);
        // 4:3
        assert_eq!(crops([1024, 768]), [[0, 0, 1024, 768], [296, 0, 432, 768], [128, 0, 768, 768], [205, 0, 614, 768]]);
        assert_eq!(crops([640, 480]), [[0, 0, 640, 480], [185, 0, 270, 480], [80, 0, 480, 480], [128, 0, 384, 480]]);
        // a picture already taller than the frame keeps its width; an odd side is never kept
        assert_eq!(Framing::Square.crop([1080, 1920]), [0, 420, 1080, 1080]);
        assert_eq!(Framing::Square.crop([1081, 1081]), [0, 0, 1080, 1080]);
        for size in [[1920, 1080], [1024, 768], [1081, 607]] {
            for [x, y, w, h] in crops(size).into_iter().skip(1) {
                assert!(w % 2 == 0 && h % 2 == 0 && x + w <= size[0] && y + h <= size[1], "{size:?}: {w}×{h} at {x},{y}");
            }
        }
    }

    #[test]
    fn a_still_is_the_first_picture_framed_as_a_png() {
        let path = std::env::temp_dir().join(format!("velo-still-{}.png", std::process::id()));
        let told = Arc::new(Mutex::new(None));
        let mut still = Still::new(path.clone(), Framing::Square, told.clone());
        // 8×4 BGRA, rows padded to 256 bytes: blue on the left half, red on the right
        let mut pixels = vec![0u8; 256 * 4];
        for (y, x) in (0..4).flat_map(|y| (0..8).map(move |x| (y, x))) {
            pixels[y * 256 + x * 4..][..4].copy_from_slice(if x < 4 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
        }
        crate::share::Sender::send(&mut still, &pixels, [8, 4], 256).unwrap();
        crate::share::Sender::send(&mut still, &vec![0u8; 256 * 4], [8, 4], 256).unwrap();
        drop(still);
        assert_eq!(told.lock().unwrap().take(), Some(Ok(path.clone())));
        let png = image::open(&path).unwrap().to_rgb8();
        assert_eq!(png.dimensions(), (4, 4), "the square in the middle");
        assert_eq!((png.get_pixel(0, 0).0, png.get_pixel(3, 3).0), ([0, 0, 255], [255, 0, 0]), "the first picture, its colors as they show");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_replay_joins_its_segments_in_the_lists_order_after_the_ring_wrapped() {
        // the ring wrapped: 31 came before 00, and the list says so whatever the numbers
        let list = "030.ts,60.000000,62.000000\n031.ts,62.000000,64.000000\n000.ts,64.000000,66.000000\n001.ts,66.000000,68.000000\n";
        assert_eq!(segments(list), [("030.ts", 60.0, 62.0), ("031.ts", 62.0, 64.0), ("000.ts", 64.0, 66.0), ("001.ts", 66.0, 68.0)]);
        assert!(segments("").is_empty() && segments("half,1.0").is_empty(), "nothing finished, or a line cut short");
    }

    #[test]
    fn the_kept_sound_is_the_last_frames_heard_timed_back_from_the_newest() {
        let start = Instant::now();
        let ms = |n: u64| start + std::time::Duration::from_millis(n);
        let mut kept = Kept::new(1000, 0);
        // 1 kHz, a chunk of 100 frames every 100 ms: frame k is k ms after `start`
        for c in 0..30u64 {
            let chunk: Vec<[f32; 2]> = (c * 100..c * 100 + 100).map(|k| [k as f32, 0.0]).collect();
            kept.push(ms(c * 100 + 100), 1000, 0.0, &chunk);
        }
        // only the last 1000 are kept: what's older is silence
        let got = kept.window(ms(1990), 20);
        assert_eq!(got[..10], [[0.0; 2]; 10]);
        assert_eq!(got[10..].iter().map(|f| f[0]).collect::<Vec<_>>(), (2000..2010).map(|k| k as f32).collect::<Vec<_>>());
        assert_eq!(kept.window(ms(2995), 10).iter().map(|f| f[0]).collect::<Vec<_>>()[..5], [2995.0, 2996.0, 2997.0, 2998.0, 2999.0], "and nothing after the newest");
        // the input stalled for half a second: silence there, the chunk after it in its place
        let chunk = vec![[1.0, 1.0]; 100];
        kept.push(ms(3600), 1000, 0.0, &chunk);
        assert_eq!(kept.window(ms(3400), 200).iter().map(|f| f[0]).collect::<Vec<_>>(), [vec![0.0; 100], vec![1.0; 100]].concat());
        // a stall longer than the ring: all of it silence, the newest chunk still where it was heard
        kept.push(ms(9700), 1000, 0.0, &chunk);
        assert_eq!(kept.window(ms(9500), 200).iter().map(|f| f[0]).collect::<Vec<_>>(), [vec![0.0; 100], vec![1.0; 100]].concat());
    }

    /// Only where ffmpeg is installed: a replay kept for a few seconds saves as a movie of its
    /// finished segments, with sound, and its folder goes with it.
    #[test]
    fn a_replay_saves_its_finished_segments_as_a_movie() {
        let Some(ffmpeg) = ffmpeg() else {
            eprintln!("no ffmpeg here: skipped");
            return;
        };
        let dir = std::env::temp_dir().join(format!("velo-replay-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tap = Arc::new(Tap::default());
        let replay = Replay::new(Some(tap.clone())).unwrap();
        let kept = replay.dir.clone();
        assert!(tap.wanted(), "the audio is kept");
        let told = Arc::new(Mutex::new(None));
        let spec = Spec { path: kept.clone(), size: [64, 32], fps: 30, audio: None, ffmpeg: ffmpeg.clone(), framing: Framing::Square, replay: Some(replay.clone()), from: None };
        let mut recorder = Recorder::new(spec, told.clone()).unwrap();
        let pixels = vec![200u8; 256 * 32];
        // a little over two segments
        for _ in 0..150 {
            tap.push(48_000.0, 0.0, &[[0.1, -0.1]; 1600]);
            crate::share::Sender::send(&mut recorder, &pixels, [64, 32], 256).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(33));
        }
        let path = dir.join("replay.mp4");
        assert_eq!(save_replay(&replay, &ffmpeg, &path), Ok(path.clone()));
        let probe = Command::new(ffmpeg.with_file_name(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" })).args(["-v", "error", "-show_entries", "stream=codec_type,width,height:format=duration", "-of", "csv=p=0"]).arg(&path).output();
        if let Ok(probe) = probe {
            let out = String::from_utf8_lossy(&probe.stdout);
            assert!(out.contains("video,32,32") && out.contains("audio"), "the square's middle, and the sound: {out}");
            let secs = out.lines().find_map(|l| l.parse::<f64>().ok()).unwrap_or(0.0);
            // two or three, as fast as this machine went
            assert!((3.9..=6.2).contains(&secs), "the finished segments: {secs} s");
        }
        drop(recorder);
        assert!(told.lock().unwrap().is_none(), "a replay let go tells nothing");
        drop(replay);
        assert!(!kept.exists() && !tap.wanted(), "its folder and its sound go with it");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
