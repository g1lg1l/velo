//! An audio file as the input (docs/audio.md §1): an MP3 decoded whole, played on the default
//! output over and over, and heard from where the output is in it, so the picture is in time with
//! what you hear. With no output (or none wanted), a clock plays it silently. The timeline's music
//! (docs/scenes.md §4) is one that plays once and jumps where it's told.

use std::cell::Cell;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

/// A decoded file: its samples, the channels side by side, at its own rate.
pub struct Track {
    pub samples: Vec<i16>,
    pub channels: usize,
    pub rate: f32,
    pub name: String,
    /// Silence before its start and after its end, instead of going round.
    pub once: bool,
}

/// The loudest sample of a stretch of a track, and its RMS level (0 to 255): what its waveform
/// is drawn from.
pub type Peak = [u8; 2];

impl Track {
    /// The file decoded; why not, in words for the top bar.
    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if !nanomp3::detect(&bytes) {
            return Err(format!("{name} isn't an MP3: that's the kind of audio file Velo plays"));
        }
        let decoded = nanomp3::decode_all::<i16>(&bytes);
        let channels = match decoded.channels {
            Some(nanomp3::Channels::Mono) => 1,
            _ => 2,
        };
        if decoded.samples.len() < channels || decoded.sample_rate == 0 {
            return Err(format!("{name} has no sound in it"));
        }
        Ok(Self { samples: decoded.samples, channels, rate: decoded.sample_rate as f32, name, once: false })
    }

    /// Any audio file, to play once: an MP3 as [`Self::load`] reads it, the rest through `ffmpeg`
    /// where there's one.
    pub fn decode(path: &std::path::Path, ffmpeg: Option<&std::path::Path>) -> Result<Self, String> {
        const RATE: u32 = 48_000;
        let mp3 = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp3"));
        let Some(ffmpeg) = ffmpeg.filter(|_| !mp3) else { return Self::load(path).map(|t| Self { once: true, ..t }) };
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut c = std::process::Command::new(ffmpeg);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
        c.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"]).arg(path);
        c.args(["-map", "0:a:0", "-f", "s16le", "-ac", "2", "-ar", &RATE.to_string(), "-"]);
        let out = c.output().map_err(|e| format!("ffmpeg didn't start: {e}"))?;
        let samples: Vec<i16> = out.stdout.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
        if samples.len() < 2 {
            return Err(format!("{name} has no sound Velo can read"));
        }
        Ok(Self { samples, channels: 2, rate: RATE as f32, name, once: true })
    }

    /// Velo's own beat: sixteen beats of [`crate::synth::techno`] at 128 BPM, so it goes round on
    /// a beat. Something to move the pictures with no music at hand and no permission asked.
    pub fn beat(name: String) -> Self {
        const RATE: f32 = 48_000.0;
        let samples = crate::synth::techno(RATE, 128.0, 7.5, 7).samples.iter().map(|s| (s * 32_767.0) as i16).collect();
        Self { samples, channels: 1, rate: RATE, name, once: false }
    }

    /// How many frames (a sample a channel) it holds.
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }

    /// How long it lasts, in seconds.
    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / f64::from(self.rate)
    }

    /// The samples of frame `at`, one a channel: round again past its ends, or none there when it
    /// plays once.
    fn frame(&self, at: i64) -> Option<&[i16]> {
        let frames = self.frames() as i64;
        let i = if self.once { Some(at).filter(|a| (0..frames).contains(a))? } else { at.rem_euclid(frames) } as usize;
        Some(&self.samples[i * self.channels..][..self.channels])
    }

    /// `out` filled with its frames from `at` on, as left and right (a mono file on both): what
    /// a recording takes.
    pub fn stereo(&self, at: i64, out: &mut [[f32; 2]]) {
        for (o, i) in out.iter_mut().zip(at..) {
            *o = self.frame(i).map_or([0.0; 2], |f| [f[0], f[self.channels - 1]].map(|s| f32::from(s) / 32_768.0));
        }
    }

    /// `out` filled with its frames from `at` on, the channels mixed to one: what the analysis hears.
    pub fn mono(&self, at: i64, out: &mut [f32]) {
        let scale = 1.0 / (32_768.0 * self.channels as f32);
        for (o, i) in out.iter_mut().zip(at..) {
            *o = self.frame(i).map_or(0.0, |f| f.iter().map(|&s| f32::from(s)).sum::<f32>() * scale);
        }
    }

    /// Its waveform, a [`Peak`] every `per` frames.
    pub fn peaks(&self, per: usize) -> Vec<Peak> {
        self.samples
            .chunks(per.max(1) * self.channels)
            .map(|c| {
                let top = c.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
                let rms = (c.iter().map(|&s| f64::from(s) * f64::from(s)).sum::<f64>() / c.len() as f64).sqrt();
                [(top >> 7).min(255) as u8, (rms as u16 >> 7).min(255) as u8]
            })
            .collect()
    }

    /// When the kicks hit in the 16 seconds where the bass is loudest, by the drum model.
    fn kicks(&self) -> Vec<f64> {
        const KICKS_S: f64 = 16.0;
        let long = (KICKS_S / crate::parts::HOP_S) as usize;
        let bass: Vec<f32> = self.bands().iter().map(|b| b[0]).collect();
        let loud = |from: usize| bass[from..].iter().take(long).sum::<f32>();
        let from = (0..bass.len()).step_by(long / 2).max_by(|&a, &b| loud(a).total_cmp(&loud(b))).unwrap_or(0) as f64 * crate::parts::HOP_S;
        let mut heard = vec![0.0; (KICKS_S.min(self.seconds() - from).max(0.0) * f64::from(self.rate)) as usize];
        self.mono((from * f64::from(self.rate)) as i64, &mut heard);
        let mut kicks = Vec::new();
        crate::Analyzer::with(self.rate, crate::Settings { mode: crate::Mode::Model, ..Default::default() }).push(&heard, |hop| {
            if hop.onsets[0].is_some() {
                kicks.push(from + hop.heard);
            }
        });
        kicks
    }

    /// Its tempo and the second of its first beat once the music is in, from its first minutes;
    /// none when no steady beat is heard. The bar's first beat is a guess: most tracks begin on it.
    pub fn grid(&self) -> Option<(f32, f64)> {
        const HEARD_S: f64 = 120.0;
        // (the drums told apart by the model cost ten times the rest, and the tempo needs none of it)
        let mut analyzer = crate::Analyzer::with(self.rate, crate::Settings { mode: crate::Mode::Simple, ..Default::default() });
        let mut tempo = crate::Tempo::new(self.rate);
        let (mut chunk, mut heard) = (vec![0.0f32; 4096], Vec::<(f32, f64)>::new());
        let mut first = None;
        for at in (0..(self.seconds().min(HEARD_S) * f64::from(self.rate)) as i64).step_by(chunk.len()) {
            self.mono(at, &mut chunk);
            analyzer.push(&chunk, |hop| {
                if hop.level_db > -40.0 {
                    first.get_or_insert(hop.time);
                }
                if let Some(e) = tempo.push(hop.strength, hop.heard).filter(|e| e.confidence >= 0.3) {
                    heard.push((e.bpm, e.beat_at));
                }
            });
        }
        // the tempo heard the most: a guess at the start or in a breakdown isn't the track's
        let near = |bpm: f32| heard.iter().filter(move |h| (h.0 - bpm).abs() <= 1.0);
        let bpm = heard.iter().map(|h| h.0).max_by_key(|&b| near(b).count())?;
        let beats: Vec<f64> = near(bpm).map(|h| h.1).collect();
        // a beat heard every half second is off by milliseconds; the line through all of them, a
        // minute long and more, has the tempo to a hundredth
        let (&start, &end) = (beats.first()?, beats.last()?);
        let mut period = 60.0 / f64::from(bpm);
        if beats.len() < 8 || end - start < 4.0 * period {
            return None;
        }
        let mut n = 0.0;
        let points: Vec<(f64, f64)> = beats
            .iter()
            .scan(start, |was, &b| {
                // (in quarters: with only off-beat hats left, the beat is heard on them)
                n += ((b - *was) / period * 4.0).round() / 4.0;
                *was = b;
                Some((n, b))
            })
            .collect();
        let mean = |f: fn(&(f64, f64)) -> f64| points.iter().map(f).sum::<f64>() / points.len() as f64;
        let (x, y) = (mean(|p| p.0), mean(|p| p.1));
        let spread = points.iter().map(|p| (p.0 - x).powi(2)).sum::<f64>();
        if spread <= 0.0 {
            return None;
        }
        period = points.iter().map(|p| (p.0 - x) * (p.1 - y)).sum::<f64>() / spread;
        // music is made at whole tempos, or halves
        let heard = 60.0 / period;
        let whole = (heard * 2.0).round() / 2.0;
        let bpm = if (heard - whole).abs() < 0.06 { whole } else { (heard * 100.0).round() / 100.0 };
        let beat = 60.0 / bpm;
        // on the beat most of them were heard on
        let on = |quarter: i64| points.iter().filter(move |p| (p.0 * 4.0) as i64 % 4 == quarter).count();
        let quarter = (0..4).max_by_key(|&q| on(q)).unwrap_or(0) as f64 / 4.0;
        let (mut phase, first) = (y + (quarter - x) * beat, first.unwrap_or(0.0));
        // unless the kicks are clearly on another quarter: loud off-beat hats or an off-beat bass
        // pull the beat onto them
        let kicks = self.kicks();
        let count = |quarter: f64| kicks.iter().filter(|&&k| (((k - phase) / beat - quarter + 0.5).rem_euclid(1.0) - 0.5).abs() < 0.125).count();
        let quarter = [0.0, 0.25, 0.5, 0.75].into_iter().max_by_key(|&q| count(q)).filter(|&q| 2 * count(q) > 3 * count(0.0));
        phase += quarter.unwrap_or(0.0) * beat;
        Some((bpm as f32, (phase + ((first - phase) / beat - 0.25).ceil() * beat).max(0.0)))
    }
}

/// Where a player is told to go on from: once it comes to the first second, from the second one
/// (at once, with the first behind it). Done, it's gone.
pub type Jump = Arc<Mutex<Option<[f64; 2]>>>;

/// The jump due at frame `at`, taken: the frame it leaves and the one it lands on.
fn jumped(jump: &mut Option<[f64; 2]>, at: f64, rate: f64) -> Option<[f64; 2]> {
    let [from, to] = jump.map(|j| j.map(|s| s * rate)).filter(|j| at >= j[0])?;
    *jump = None;
    Some([if from.is_finite() { from } else { at }, to])
}

/// Where a player is: the frame, never wrapped, and the last jump that took it there, until heard of.
struct Spot {
    at: f64,
    went: Option<[f64; 2]>,
}

/// A track playing: on the default output, or silently on a clock.
pub struct Player {
    _stream: Option<cpal::Stream>,
    played: Arc<Mutex<Spot>>,
    start: Instant,
    rate: f32,
    /// The frame it started from (moved by a jump, with no output).
    first: Cell<f64>,
    jump: Jump,
}

/// When the last player started, and how far into its track (seconds): what a film of the app
/// needs to put the same sound under its picture.
pub static STARTED: std::sync::Mutex<Option<(Instant, f64)>> = std::sync::Mutex::new(None);

impl Player {
    /// From `from` seconds in. `aloud`: on the default output device; false (or no such device)
    /// keeps it silent.
    pub fn start(track: Arc<Track>, aloud: bool, from: f64, jump: Jump) -> Self {
        let first = from * f64::from(track.rate);
        let played = Arc::new(Mutex::new(Spot { at: first, went: None }));
        let stream = aloud.then(|| output(track.clone(), played.clone(), first, jump.clone()).map_err(|e| eprintln!("velo-audio: the file plays silently: {e}")).ok()).flatten();
        let start = Instant::now();
        if let Ok(mut started) = STARTED.lock() {
            *started = Some((start, from.max(0.0)));
        }
        Self { _stream: stream, played, start, rate: track.rate, first: Cell::new(first), jump }
    }

    /// The frame it's at (the output's own count, or the clock's), and the jump it made since it
    /// was last asked: the frame it left and the one it landed on.
    pub fn position(&self) -> (i64, Option<[i64; 2]>) {
        let frames = |went: Option<[f64; 2]>| went.map(|w| w.map(|f| f.floor() as i64));
        if self._stream.is_some() {
            return self.played.lock().map_or((0, None), |mut s| (s.at.floor() as i64, frames(s.went.take())));
        }
        let at = self.first.get() + self.start.elapsed().as_secs_f64() * f64::from(self.rate);
        let went = self.jump.lock().ok().and_then(|mut j| jumped(&mut j, at, f64::from(self.rate)));
        // (never a hair before where it landed: what's from there on is new)
        let to = went.map_or(at, |[from, to]| to + (at - from));
        self.first.set(self.first.get() + to - at);
        (to.floor() as i64, frames(went))
    }
}

fn output(track: Arc<Track>, played: Arc<Mutex<Spot>>, first: f64, jump: Jump) -> Result<cpal::Stream, String> {
    let device = cpal::default_host().default_output_device().ok_or("no audio output")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let stream = match config.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config.into(), track, played, first, jump),
        SampleFormat::I16 => build::<i16>(&device, config.into(), track, played, first, jump),
        SampleFormat::I32 => build::<i32>(&device, config.into(), track, played, first, jump),
        other => Err(format!("{other} samples aren't supported yet")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn build<T: SizedSample + FromSample<f32>>(device: &cpal::Device, config: cpal::StreamConfig, track: Arc<Track>, played: Arc<Mutex<Spot>>, first: f64, jump: Jump) -> Result<cpal::Stream, String> {
    let channels = usize::from(config.channels).max(1);
    // the file's rate into the device's: a step through the file for each frame out
    let step = f64::from(track.rate) / f64::from(config.sample_rate);
    let (mut at, mut went) = (first, None);
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                // (never waited for: one being written this moment is heard of with the next chunk)
                let mut jump = jump.try_lock().ok();
                for frame in data.chunks_exact_mut(channels) {
                    if let Some([from, to]) = jump.as_mut().and_then(|j| jumped(j, at, f64::from(track.rate))) {
                        at += to - from;
                        went = Some([from, to]);
                    }
                    // between the two frames it falls on, each channel its own (a mono file on both sides)
                    let (i, k) = (at.floor() as i64, (at - at.floor()) as f32);
                    let (one, two) = (track.frame(i), track.frame(i + 1));
                    for (c, out) in frame.iter_mut().enumerate() {
                        let side = c.min(track.channels - 1);
                        let (a, b) = (one.map_or(0.0, |f| f32::from(f[side])), two.map_or(0.0, |f| f32::from(f[side])));
                        *out = T::from_sample((a + (b - a) * k) / 32_768.0);
                    }
                    at += step;
                }
                if let Ok(mut spot) = played.try_lock() {
                    spot.at = at;
                    spot.went = went.take().or(spot.went);
                }
            },
            |e| eprintln!("velo-audio: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_is_heard_as_one_channel_and_goes_round() {
        // a stereo file of three frames: left and right, mixed, and the fourth frame the first again
        let track = Track { samples: vec![16_384, 0, 0, -16_384, 32_767, 32_767], channels: 2, rate: 44_100.0, name: "t".into(), once: false };
        let mut heard = [0.0f32; 4];
        track.mono(0, &mut heard);
        assert_eq!(track.frames(), 3);
        assert!((heard[0] - 0.25).abs() < 1e-4 && (heard[1] + 0.25).abs() < 1e-4 && (heard[2] - 1.0).abs() < 1e-3, "{heard:?}");
        assert_eq!(heard[3], heard[0], "round again");
        // silent, a clock plays it: it has gone on a little by now
        let player = Player::start(Arc::new(track), false, 1.0, Jump::default());
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!((44_500..60_000).contains(&player.position().0), "a second in, and a little more: {}", player.position().0);
        // what isn't an MP3 says so
        let path = std::env::temp_dir().join("velo-not-an-mp3.txt");
        std::fs::write(&path, "words").unwrap();
        assert!(Track::load(&path).err().is_some_and(|e| e.contains("isn't an MP3")));
        assert!(Track::load(std::path::Path::new("/nowhere/at/all.mp3")).is_err());
    }

    #[test]
    fn a_timelines_music_is_silent_past_its_ends_and_jumps_on_the_frame() {
        let track = Track { samples: vec![16_384; 1000], channels: 1, rate: 1000.0, name: "t".into(), once: true };
        let mut heard = [9.0f32; 4];
        track.mono(-2, &mut heard);
        assert_eq!(heard, [0.0, 0.0, 0.5, 0.5]);
        track.mono(998, &mut heard);
        assert_eq!(heard, [0.5, 0.5, 0.0, 0.0]);
        assert_eq!((track.peaks(500), track.seconds()), (vec![[128, 128]; 2], 1.0));
        // half a frame past where it leaves, and only once
        let mut jump = Some([0.8, 0.2]);
        assert_eq!(jumped(&mut jump, 799.0, 1000.0), None);
        assert_eq!((jumped(&mut jump, 800.5, 1000.0), jump), (Some([800.0, 200.0]), None));
        assert_eq!(jumped(&mut Some([f64::NEG_INFINITY, 0.3]), 5.0, 1000.0), Some([5.0, 300.0]), "at once");
        // silent, the clock's own position jumps too
        let to = Jump::default();
        let player = Player::start(Arc::new(track), false, -1.0, to.clone());
        assert!((-1000..-900).contains(&player.position().0));
        *to.lock().unwrap() = Some([f64::NEG_INFINITY, 0.5]);
        let (at, went) = player.position();
        assert!((500..600).contains(&at) && went.is_some_and(|[from, to]| from < -800 && to == 500), "{at} {went:?}");
        assert!((500..600).contains(&player.position().0) && player.position().1.is_none());
    }

    #[test]
    fn a_tracks_tempo_is_found_to_the_hundredth_and_its_first_beat() {
        // a whole tempo and an odd one, the music in after 0.7 s of silence
        std::thread::scope(|s| {
            for (bpm, breakdown) in [(128.0, false), (173.3, false), (128.0, true)] {
                s.spawn(move || {
                    const RATE: f32 = 44_100.0;
                    let mut samples = vec![0i16; (RATE * 0.7) as usize];
                    samples.extend(crate::synth::techno(RATE, bpm, 45.0, 3).samples.iter().map(|s| (s * 32_767.0) as i16));
                    // eight seconds heard half a beat late, as when only the off-beat hats are left
                    if breakdown {
                        let (from, long, late) = ((RATE * 20.0) as usize, (RATE * 8.0) as usize, (RATE * 30.0 / bpm) as usize);
                        samples.copy_within(from - late..from - late + long, from);
                    }
                    let (heard, at) = Track { samples, channels: 1, rate: RATE, name: "t".into(), once: true }.grid().expect("a beat");
                    let off = ((at - 0.7) * f64::from(bpm) / 60.0 + 0.5).rem_euclid(1.0) - 0.5;
                    assert!((heard - bpm).abs() < 0.03 && off.abs() < 0.08 && (at - 0.7).abs() < 0.4, "{bpm}: {heard} from {at:.3} s, {off:.3} beats off");
                });
            }
        });
        let silence = Track { samples: vec![0; 480_000], channels: 1, rate: 48_000.0, name: "s".into(), once: true };
        assert!(silence.grid().is_none());
    }
}
