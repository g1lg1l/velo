//! The timeline's music (docs/scenes.md §4): its file read on a thread of its own, with what its
//! waveform is drawn from and, for one just picked, its tempo and first beat.

use crate::{App, ffmpeg, shell::Tone};
use serde_json::json;
use std::path::Path;
use std::sync::{Arc, mpsc};
use velo_audio::parts::{Part, parts};
use velo_audio::track::{Peak, Track};
use velo_core::{Sequence, Soundtrack};

/// Frames a waveform's peak stands for.
pub const PEAK: usize = 256;
/// The audio files Velo reads: an MP3 by itself, the others through ffmpeg.
pub const FILES: [&str; 8] = ["mp3", "wav", "aif", "aiff", "flac", "m4a", "aac", "ogg"];

/// A file read.
pub struct Song {
    pub track: Arc<Track>,
    pub peaks: Vec<Peak>,
    /// The highest of them: a quiet track is drawn as tall as a loud one.
    pub loudest: f32,
    /// How its bass, mids and highs go, for its parts.
    bands: Vec<[f32; 3]>,
    /// Its tempo and the second of its first beat, when it was asked for and one was heard.
    grid: Option<(f32, f64)>,
}

pub enum State {
    Reading(mpsc::Receiver<Result<Song, String>>),
    Ready(Arc<Song>),
    Failed(String),
}

pub struct Music {
    pub path: String,
    pub state: State,
    /// Picked by hand: it goes under the blocks once it's read.
    picked: bool,
}

impl Music {
    /// Picked, and still being read.
    pub fn on_its_way(&self) -> bool {
        self.picked
    }
}

impl App {
    /// A file asked for, to lay the blocks over.
    pub fn pick_music(&mut self) {
        if let Some(path) = rfd::FileDialog::new().add_filter(tr!("Music"), &FILES).pick_file() {
            self.read_music(&path.to_string_lossy(), true);
        }
    }

    /// `path` read; `picked`, its tempo is found too and it goes under the blocks.
    pub fn read_music(&mut self, path: &str, picked: bool) {
        let ffmpeg = ffmpeg::find();
        if picked && ffmpeg.is_none() && !Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("mp3")) {
            let path = path.to_string();
            return self.offer_ffmpeg(move |app| app.read_music(&path, true));
        }
        self.music = Some(Self::reading(path, picked, ffmpeg));
    }

    fn reading(path: &str, picked: bool, ffmpeg: Option<std::path::PathBuf>) -> Music {
        let (to, from) = mpsc::channel();
        let file = path.to_string();
        let spawned = std::thread::Builder::new().name("velo music".into()).spawn(move || {
            let song = Track::decode(Path::new(&file), ffmpeg.as_deref()).map(|t| {
                let peaks = t.peaks(PEAK);
                Song { bands: t.bands(), loudest: peaks.iter().map(|p| p[0]).max().unwrap_or(0).max(1).into(), peaks, grid: picked.then(|| t.grid()).flatten(), track: Arc::new(t) }
            });
            let _ = to.send(song);
        });
        let state = spawned.map_or_else(|e| State::Failed(e.to_string()), |_| State::Reading(from));
        Music { path: path.into(), state, picked }
    }

    /// The file the project's blocks are laid over is the one read, every frame; one picked goes
    /// under them once it is.
    pub fn sync_music(&mut self) {
        let audio = self.session.project.sequence.audio.clone();
        if let Some(music) = &mut self.music
            && let State::Reading(from) = &music.state
            && let Ok(read) = from.try_recv()
        {
            let (path, picked) = (music.path.clone(), std::mem::take(&mut music.picked));
            music.state = match read {
                Ok(song) => State::Ready(Arc::new(song)),
                Err(e) => State::Failed(e),
            };
            match (&music.state, picked) {
                (State::Ready(song), true) => {
                    let song = song.clone();
                    let (bpm, at) = song.grid.unwrap_or_else(|| (self.live.as_ref().map_or(120.0, |l| l.clock()[0]), 0.0));
                    let q = Sequence { audio: Some(Soundtrack { path, bpm, at }), ..(*self.session.project.sequence).clone() };
                    self.run("sequence.set", json!(q));
                    match song.grid {
                        Some(_) => self.say(Tone::Done, tr!("{} is under the timeline, at {} BPM", song.track.name, bpm)),
                        None => self.say(Tone::Error, tr!("No steady beat heard in {}: set its tempo by hand", song.track.name)),
                    }
                }
                (State::Failed(e), _) => {
                    let said = tr!("The music couldn't be read: {}", e);
                    self.say(Tone::Error, said);
                }
                _ => {}
            }
            return;
        }
        // another one with a project opened, an undo, an agent; one just picked is on its way
        if self.music.as_ref().is_some_and(|m| m.picked) {
            return;
        }
        match audio {
            None => self.music = None,
            Some(a) if self.music.as_ref().is_none_or(|m| m.path != a.path) => {
                let read = self.music_ahead.take_if(|m| m.path == a.path).unwrap_or_else(|| Self::reading(&a.path, false, ffmpeg::find()));
                // (the one it was is as likely to be next again)
                self.music_ahead = self.music.replace(read);
            }
            _ => {}
        }
        // the next timeline's, once this one's is in: a show goes from one to the other at once
        let p = &self.session.project;
        let ahead = p.timelines.get(p.timeline).and_then(|q| q.audio.as_ref()).map(|a| a.path.as_str());
        let busy = self.music.as_ref().is_some_and(|m| matches!(m.state, State::Reading(_)));
        if let Some(path) = ahead.filter(|path| !busy && [&self.music, &self.music_ahead].iter().all(|m| m.as_ref().is_none_or(|m| m.path != *path))) {
            self.music_ahead = Some(Self::reading(path, false, ffmpeg::find()));
        }
    }

    /// The parts of the music under the open timeline, on its bars; none until it's read.
    pub fn track_parts(&mut self) -> Arc<[Part]> {
        let audio = self.session.project.sequence.audio.as_ref();
        if let (Some(audio), Some(song)) = (audio, self.song())
            && self.track_parts.0.as_ref() != Some(audio)
        {
            self.track_parts = (Some(audio.clone()), parts(&song.bands, audio.bpm, audio.at).into());
        }
        if audio.is_some() && audio == self.track_parts.0.as_ref() { self.track_parts.1.clone() } else { Arc::default() }
    }

    /// The music under the blocks, once it's read.
    pub fn song(&self) -> Option<&Arc<Song>> {
        match &self.music.as_ref()?.state {
            State::Ready(song) => Some(song),
            _ => None,
        }
    }

    /// The sequence as it can play now: without its music when that couldn't be read. None while
    /// it's being read.
    pub fn sequence_now(&self) -> Option<Arc<Sequence>> {
        let mut q = self.session.project.sequence.clone();
        if q.audio.is_some() && self.song().is_none() {
            if self.music.as_ref().is_none_or(|m| matches!(m.state, State::Reading(_))) {
                return None;
            }
            Arc::make_mut(&mut q).audio = None;
        }
        Some(self.exported(q))
    }
}
