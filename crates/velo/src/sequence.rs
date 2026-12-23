//! The sequence played on the beat clock, and written down from a performance (docs/scenes.md
//! §4). What it plays is the project's ([`velo_core::Sequence`]); where it is, is this session's.

use crate::{App, shell::Tone};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use velo_core::{Launch, Layer, MACROS, Quantize, STEP_BARS, STEPS, Sequence, Step};

/// Beats in a bar, as the beat clock counts them.
const BAR: f64 = 4.0;

/// The bar `beats` is in: the beat it starts on.
fn bar(beats: f64) -> f64 {
    (beats / BAR).floor() * BAR
}

/// The block the sequence is on.
pub struct At {
    pub step: usize,
    /// How many times it has come through the repeated run, this one in (from 1).
    pub pass: u32,
    /// The beat of the clock its block starts on, always a bar.
    pub start: f64,
    /// The scene it put out: another one launched since is a hand's.
    sent: String,
    /// The block's macros are set.
    set: bool,
    /// The block as last seen: the sequence edited, undone or set by an agent, it's found by it.
    block: Step,
    /// The scene last put up as Live's next.
    cued: String,
}

/// How the beat clock and the timeline line up, in beats: they run together, and a loop, a block
/// skipped or a place picked moves one against the other.
#[derive(Default)]
pub struct Line {
    /// The clock's beat it counts from.
    from: f64,
    /// How far the clock is ahead of the timeline from there on.
    shift: f64,
    /// And before it; none when the timeline waits for that beat, still.
    was: Option<f64>,
    /// The music has been told.
    told: bool,
}

impl Line {
    /// The timeline's beat at the clock's `beats`.
    fn place(&self, beats: f64) -> f64 {
        match self.was {
            Some(was) if beats < self.from => beats - was,
            _ => beats.max(self.from) - self.shift,
        }
    }
}

/// What the sequence asks for this frame, blocks by their place.
#[derive(Debug, Default, PartialEq)]
pub struct Act {
    pub launch: Option<(usize, Quantize)>,
    /// A block's macros set, over so many beats.
    pub macros: Option<(usize, f32)>,
    pub stop: Option<Stop>,
    /// A scene launched by hand over the music: it stays until the next block.
    pub hand: bool,
}

#[derive(Debug, PartialEq)]
pub enum Stop {
    /// A scene that isn't the next one was launched by hand: the show is the performer's.
    ByHand,
    /// After the last block (or with none that can play).
    End,
}

#[derive(Default)]
pub struct Player {
    pub at: Option<At>,
    /// The playhead: the timeline's beat it's on, or plays from next.
    pub head: f64,
    /// It was playing last frame: else it puts the block under the playhead out again.
    pub rolling: bool,
    /// The block goes on until let go.
    pub hold: bool,
    /// A performance being written down.
    pub take: Option<Take>,
    line: Line,
    /// When the clock's beat 0 fell by the music that plays (seconds since `epoch`), and the
    /// second of the file it was just sent to, until it's heard there.
    origin: Option<f64>,
    landing: Option<f64>,
    epoch: Option<Instant>,
}

impl Player {
    /// One frame of it: `plays` says which blocks can (their scene is there, and no layer),
    /// `launched` is the scene last launched, by anyone, and `drop` that the music just dropped.
    /// Laid over music, the timeline never waits: a hand's scene stays until the next block, and
    /// a block that waits for the drop is as long as it's drawn.
    pub fn step(&mut self, q: &Sequence, plays: impl Fn(usize) -> bool, beats: f64, launched: Option<&str>, drop: bool) -> Act {
        if !self.rolling || self.at.is_none() {
            return self.start(q, &plays, beats, launched);
        }
        let music = q.audio.is_some();
        if music {
            if let Some(act) = self.edited(q, &plays, beats) {
                return act;
            }
        } else {
            self.follow(q);
        }
        let Some(at) = self.at.as_mut().filter(|a| a.step < q.steps.len() && plays(a.step)) else {
            self.head = self.head.min(f64::from(q.bar_of(q.steps.len())) * BAR);
            return self.start(q, &plays, beats, launched);
        };
        let (step, pass) = (at.step, at.pass);
        let next = next(q, &plays, step, pass);
        // the clock set back (a resync): its bar starts now
        if !music && at.start - beats > BAR {
            at.start = bar(beats);
            self.line = Line { from: at.start, shift: at.start - f64::from(q.bar_of(step)) * BAR, was: None, told: true };
        }
        let place = self.line.place(beats).max(0.0);
        self.head = if beats < self.line.from { place } else { place.min(f64::from(q.bar_of(step + 1)) * BAR) };
        if launched != Some(at.sent.as_str()) {
            // by hand: what comes next anyway goes on from there, anything else is the performer's
            if !music {
                return match next.filter(|n| launched == Some(q.steps[n.0].scene.as_str())) {
                    Some(_) => self.go(q, next, beats, launched, Quantize::Bar),
                    None => self.stop(Stop::ByHand),
                };
            }
            at.sent = launched.unwrap_or_default().into();
            return Act { hand: true, ..Act::default() };
        }
        // another block is in its place now
        if !music && at.sent != q.steps[step].scene {
            return self.go(q, Some((step, pass)), beats, launched, Quantize::Bar);
        }
        let block = &q.steps[step];
        let length = f64::from(block.bars.max(1)) * BAR;
        let end = at.start + length;
        let waits = block.until_drop && !music;
        if waits {
            if drop && beats >= at.start && !self.hold {
                return self.go(q, next, beats, launched, Quantize::Beat);
            }
        } else if self.hold {
            // round again, a beat early too: let go, it ends with the round it's in
            if beats >= end - 1.0 {
                at.start = end;
                self.line = Line { from: end, shift: self.line.shift + length, was: Some(self.line.shift), told: false };
            }
        } else if next.is_some() && beats >= end - 1.0 {
            // a beat early, so the launch lands on the block's bar
            return self.go(q, next, beats, launched, Quantize::Bar);
        } else if beats >= end - if q.goes_on && !music { 1.0 } else { 0.0 } {
            // (a beat early with a timeline to go on to, so that one starts on the bar)
            return self.stop(Stop::End);
        }
        if at.set || beats < self.line.from {
            return Act::default();
        }
        at.set = true;
        Act { macros: Some((step, if block.glide { (end - beats).max(0.0) as f32 } else { 0.0 })), ..Act::default() }
    }

    /// From the playhead: on the next bar, or at once with music, which puts the clock where it is.
    fn start(&mut self, q: &Sequence, plays: &impl Fn(usize) -> bool, beats: f64, launched: Option<&str>) -> Act {
        let music = q.audio.is_some();
        let head = if music { self.head } else { bar(self.head) };
        let under = q.block_at(head / BAR).map_or(0, |b| b.0);
        // the block there, or the first after it that plays (round again from the first one)
        let Some(step) = (under..q.steps.len()).chain(0..under).find(|&i| plays(i)) else { return self.stop(Stop::End) };
        let first = f64::from(q.bar_of(step)) * BAR;
        let inside = head >= first && head < f64::from(q.bar_of(step + 1)) * BAR;
        self.head = if inside { head } else { first };
        let shift = if music { ((beats - self.head) / BAR).round() * BAR } else { bar(beats) + BAR - self.head };
        self.line = Line { from: self.head + shift, shift, was: None, told: false };
        self.put(q, (step, 1), first + shift, launched, if music { Quantize::Off } else { Quantize::Bar })
    }

    /// On to the next block now, playing or not.
    pub fn skip(&mut self, q: &Sequence, plays: impl Fn(usize) -> bool, beats: f64, launched: Option<&str>, quantize: Quantize) -> Act {
        self.follow(q);
        let to = match self.at.as_ref().filter(|a| self.rolling && a.step < q.steps.len()) {
            Some(a) => next(q, &plays, a.step, a.pass),
            None => q.block_at(self.head / BAR).and_then(|(i, _)| next(q, &plays, i, 1)).or_else(|| (0..q.steps.len()).find(|&i| plays(i)).map(|i| (i, 1))),
        };
        let rolling = self.rolling;
        let mut act = self.go(q, to, beats, launched, quantize);
        self.rolling &= rolling;
        // paused, no frame comes to set its macros on its bar: now
        if !self.rolling
            && let Some(at) = &mut self.at
        {
            self.head = f64::from(q.bar_of(at.step)) * BAR;
            if !at.set {
                at.set = true;
                act.macros = Some((at.step, if at.block.glide { at.block.bars as f32 * BAR as f32 } else { 0.0 }));
            }
        }
        act
    }

    /// Block `to` out: on the next bar, or in the bar it's in when it can't wait.
    fn go(&mut self, q: &Sequence, to: Option<(usize, u32)>, beats: f64, launched: Option<&str>, quantize: Quantize) -> Act {
        let Some(to) = to else { return self.stop(Stop::End) };
        let start = match quantize {
            Quantize::Bar => bar(beats) + BAR,
            // on the coming beat or at once: its first bar is the one nearest
            Quantize::Beat => bar(beats.floor() + 1.0 + BAR / 2.0),
            _ => bar(beats + BAR / 2.0),
        };
        // (a block that waited past its end: still, there, until the next one's bar; over music, one
        // asked for now takes the music there now)
        let was = if q.audio.is_some() && quantize != Quantize::Bar {
            None
        } else if beats < self.line.from {
            self.line.was
        } else {
            Some(self.line.shift).filter(|was| self.head >= beats - was - 1e-6)
        };
        self.line = Line { from: start, shift: start - f64::from(q.bar_of(to.0)) * BAR, was, told: false };
        self.put(q, to, start, launched, quantize)
    }

    /// Block `step` is the one it's on, from beat `start`: its scene launched if it isn't out.
    fn put(&mut self, q: &Sequence, (step, pass): (usize, u32), start: f64, launched: Option<&str>, quantize: Quantize) -> Act {
        let block = &q.steps[step];
        let another = launched != Some(block.scene.as_str());
        // a scene comes in with its macros in place; the one already out moves them on its bar,
        // or at once when it doesn't wait for one
        let set = !block.glide && (another || quantize != Quantize::Bar);
        self.at = Some(At { step, pass, start, sent: block.scene.clone(), set, block: block.clone(), cued: String::new() });
        self.rolling = true;
        Act { launch: another.then_some((step, quantize)), macros: set.then_some((step, 0.0)), ..Act::default() }
    }

    /// It's known when its first beat falls.
    pub fn coming(&self) -> bool {
        self.rolling && self.landing.is_none()
    }

    /// The playhead put on beat `head` of the timeline; playing, it goes on from there.
    pub fn seek(&mut self, head: f64) {
        self.head = head.max(0.0);
        self.rolling = false;
    }

    /// Stays on its block when the sequence changes: the block moved, or others came or went
    /// before it. One changed where it is, is still it.
    fn follow(&mut self, q: &Sequence) {
        let Some(at) = self.at.as_mut().filter(|_| self.rolling) else { return };
        if q.steps.get(at.step) != Some(&at.block) {
            if let Some(i) = (0..q.steps.len()).filter(|&i| q.steps[i] == at.block).min_by_key(|i| i.abs_diff(at.step)) {
                at.step = i;
            } else if let Some(block) = q.steps.get(at.step) {
                at.set &= block.macros == at.block.macros;
                at.block = block.clone();
            }
        }
        // (the playhead with it, wherever it went)
        self.line.shift = at.start - f64::from(q.bar_of(at.step)) * BAR;
    }

    /// Over music the playhead stays where it is, and whatever block an edit put under it plays;
    /// none when nothing changed there.
    fn edited(&mut self, q: &Sequence, plays: &impl Fn(usize) -> bool, beats: f64) -> Option<Act> {
        let at = self.at.as_mut().filter(|_| beats >= self.line.from)?;
        let end = at.start + f64::from(at.block.bars.max(1)) * BAR;
        let to = if q.steps.get(at.step) == Some(&at.block) && f64::from(q.bar_of(at.step)) * BAR + self.line.shift == at.start {
            // late (a dialog held the frames): the music has gone on into the block after it; a
            // jump is still to be made
            let (step, pass) = next(q, plays, at.step, at.pass).filter(|n| beats >= end && n.0 == at.step + 1)?;
            at.pass = pass;
            Some((step, q.bar_of(step)))
        } else {
            q.block_at((beats - self.line.shift) / BAR)
        };
        let Some((step, first)) = to else { return Some(self.stop(Stop::End)) };
        let block = &q.steps[step];
        let another = block.scene != at.block.scene && block.scene != at.sent && plays(step);
        at.set &= !another && block.macros == at.block.macros;
        if another {
            at.sent = block.scene.clone();
        }
        (at.step, at.start, at.block) = (step, f64::from(first) * BAR + self.line.shift, block.clone());
        at.cued.clear();
        another.then(|| Act { launch: Some((step, Quantize::Beat)), ..Act::default() })
    }

    /// The block's macros set once more: an undo took them back with the edit.
    pub fn set_again(&mut self) {
        if let Some(at) = &mut self.at {
            at.set = false;
        }
    }

    fn stop(&mut self, why: Stop) -> Act {
        (self.rolling, self.hold) = (false, false);
        if why == Stop::End {
            (self.at, self.head) = (None, 0.0);
        }
        Act { stop: Some(why), ..Act::default() }
    }

    /// The clock's beat by the music that plays, `bpm` its tempo; where it starts, until it's
    /// heard there. None with no music.
    fn heard_beats(&self, bpm: f64) -> Option<f64> {
        let now = self.epoch?.elapsed().as_secs_f64();
        Some(self.origin.map_or(self.line.from, |origin| (now - origin) * bpm / 60.0))
    }

    /// The music is at the timeline's beat `heard`: the clock's beat that makes, to follow. It
    /// comes in chunks of some milliseconds, and the clock must run even: each reading moves it
    /// a little, one far off at once.
    fn hear_music(&mut self, heard: f64, bpm: f64) -> f64 {
        const FAR_S: f64 = 0.1;
        let now = self.epoch.get_or_insert_with(Instant::now).elapsed().as_secs_f64();
        let origin = |shift: f64| now - (heard + shift) * 60.0 / bpm;
        let at = match self.origin {
            None => origin(self.line.shift),
            // (about to jump or just jumped: on whichever side of it the clock is)
            Some(was) => {
                let near = [self.line.shift, self.line.was.unwrap_or(self.line.shift)].map(origin).into_iter().min_by(|a, b| (a - was).abs().total_cmp(&(b - was).abs()));
                let near = near.unwrap_or(was);
                if (near - was).abs() < FAR_S { was + (near - was) * 0.05 } else { near }
            }
        };
        self.origin = Some(at);
        (now - at) * bpm / 60.0
    }
}

/// The next block that can play after `step`, and its pass.
pub fn next(q: &Sequence, plays: &impl Fn(usize) -> bool, step: usize, pass: u32) -> Option<(usize, u32)> {
    // (with none at all, one that starts over would never end)
    (0..q.steps.len()).any(plays).then(|| std::iter::successors(q.after(step, pass), |&(i, p)| q.after(i, p)).find(|&(i, _)| plays(i)))?
}

/// How far off a straight line the macros may wander in a block that glides.
const STRAIGHT: f32 = 0.06;
/// A macro that moves this far in one frame was set (a variation, a pad), not turned.
const JUMP: f32 = 0.2;

/// One bar of a performance: what was out, and its macros as it began and ended.
#[derive(Clone)]
struct Bar {
    n: i64,
    scene: String,
    from: [f32; MACROS],
    to: [f32; MACROS],
    /// Something changed at once in its second half: the next bar's.
    over: bool,
}

/// A performance written down bar by bar, to become blocks.
pub struct Take {
    /// The beat it starts on: the bar nearest where Rec was pressed.
    start: f64,
    bars: Vec<Bar>,
}

impl Take {
    pub fn new(beats: f64) -> Self {
        Self { start: (beats / BAR).round() * BAR, bars: Vec::new() }
    }

    /// Whole bars taken so far.
    pub fn bars(&self) -> usize {
        self.bars.len()
    }

    /// One frame: the scene out, and where its macros are.
    pub fn hear(&mut self, beats: f64, scene: &str, macros: [f32; MACROS]) {
        // (the clock set back, a resync: it goes on from the bar it's in)
        if beats < self.start && self.bars.is_empty() && self.start - beats <= BAR {
            return;
        }
        let n = (beats / BAR).floor() as i64;
        let fresh = Bar { n, scene: scene.into(), from: macros, to: macros, over: false };
        let Some(last) = self.bars.last_mut() else { return self.bars.push(fresh) };
        if last.n != n {
            // bars no frame came in: as the last one ended
            let (still, missed) = (Bar { from: last.to, ..last.clone() }, (n - last.n - 1).clamp(0, 64));
            self.bars.extend(std::iter::repeat_n(still, missed as usize));
            return self.bars.push(fresh);
        }
        if last.scene != scene || off(&last.to, &macros) > JUMP {
            // changed at once: from this bar's start, or the next one's, whichever is nearer
            if !last.over && beats.rem_euclid(BAR) < BAR / 2.0 { *last = fresh } else { last.over = true }
        } else if !last.over {
            last.to = macros;
        }
    }

    /// The blocks it comes to: a new one where the scene changes, the macros jump, or a turn of
    /// theirs starts, ends or bends.
    pub fn blocks(mut self, beats: f64) -> Vec<Step> {
        // stopped early in a bar: the bar before was the last
        if self.bars.len() > 1 && beats.rem_euclid(BAR) < BAR / 2.0 {
            self.bars.pop();
        }
        let mut steps = Vec::new();
        let mut rest = &self.bars[..];
        while let Some(first) = rest.first() {
            let most = rest.len().min(STEP_BARS as usize);
            let len = (2..=most).take_while(|&n| one_block(&rest[..n])).last().unwrap_or(1);
            let to = rest[len - 1].to;
            let block = |bars: usize, to, glide| Step { scene: first.scene.clone(), bars: bars as u32, macros: Some(to), glide, until_drop: false };
            // shortcut: one bar alone that moves plays only from where it's left; blocks need a
            // start of their own if recordings lose too much to it
            let glide = off(&first.from, &to) > 0.0;
            // a glide starts where the scene's macros are, and that's where its last block left
            // them: when the hand started elsewhere, a bar there first
            let left = steps.iter().rev().find(|s: &&Step| s.scene == first.scene).and_then(|s| s.macros);
            if glide && len > 1 && left.is_none_or(|m| off(&m, &first.from) > STRAIGHT) {
                steps.extend([block(1, first.from, false), block(len - 1, to, true)]);
            } else {
                steps.push(block(len, to, glide));
            }
            rest = &rest[len..];
        }
        steps
    }
}

/// How far apart two sets of macros are, at the macro furthest off.
fn off(a: &[f32; MACROS], b: &[f32; MACROS]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

/// Whether bars are one block: one scene, no jump between them, the macros on a straight line.
fn one_block(bars: &[Bar]) -> bool {
    let (first, last) = (&bars[0], &bars[bars.len() - 1]);
    let straight = bars.iter().enumerate().all(|(i, b)| {
        let k = (i + 1) as f32 / bars.len() as f32;
        let line = std::array::from_fn(|m| first.from[m] + (last.to[m] - first.from[m]) * k);
        off(&b.to, &line) <= STRAIGHT
    });
    straight && bars.windows(2).all(|w| w[1].scene == first.scene && off(&w[0].to, &w[1].from) <= STRAIGHT)
}

impl App {
    /// The autopilot plays the sequence: that's its order, and there's one to play.
    pub fn sequence_leads(&self) -> bool {
        self.settings.autopilot.sequence && !self.session.project.sequence.steps.is_empty()
    }

    /// The clock's beat the sequence goes by: the engine's, or the music's own while it plays.
    pub fn sequence_beats(&self) -> f64 {
        let Some(live) = &self.live else { return 0.0 };
        let audio = live.audio.timeline.as_ref().and(self.session.project.sequence.audio.as_ref());
        let ahead = f64::from(self.settings.lead_ms / 1000.0);
        audio.and_then(|a| Some(self.sequence.heard_beats(a.bpm.into())? + ahead * f64::from(a.bpm) / 60.0)).unwrap_or_else(|| live.beats())
    }

    /// How long until the timeline starts, as heard; nothing once it has.
    pub fn until_start(&self) -> Duration {
        let beats = (self.sequence.line.from - self.sequence_beats()) * 60.0 / self.timeline_bpm();
        Duration::from_secs_f64((beats + f64::from(self.settings.lead_ms / 1000.0)).max(0.0))
    }

    /// The sequence's frame, while the autopilot plays it.
    pub fn play_sequence(&mut self, drop: bool) {
        // (its music being read: in a moment)
        let Some(q) = self.sequence_now() else { return };
        let beats = self.sequence_beats();
        let project = &self.session.project;
        let plays = |i: usize| project.scene(&q.steps[i].scene).is_some_and(|s| s.layer == Layer::Scene);
        let Some(live) = &mut self.live else { return };
        let act = self.sequence.step(&q, plays, beats, live.launched_scene(), drop);
        // the next scene built ahead of its turn and shown as Live's next, once: a hand may put
        // another there
        if act == Act::default()
            && live.mix == 0.0
            && live.engine.status.armed().is_none()
            && live.live_scene() == live.launched_scene()
            && let Some(at) = &mut self.sequence.at
            && let Some(scene) = next(&q, &plays, at.step, at.pass).and_then(|(i, _)| project.scene(&q.steps[i].scene))
            && at.cued != scene.id
        {
            at.cued = scene.id.clone();
            live.prepare(scene);
        }
        self.sequence_act(act, None);
    }

    /// On to the next block now, `launch`'s way or its scene's own.
    pub fn skip_block(&mut self, launch: Option<Launch>) {
        let Some(q) = self.sequence_now() else { return };
        let beats = self.sequence_beats();
        let project = &self.session.project;
        let plays = |i: usize| project.scene(&q.steps[i].scene).is_some_and(|s| s.layer == Layer::Scene);
        let Some(live) = &self.live else { return };
        let act = self.sequence.skip(&q, plays, beats, live.launched_scene(), launch.map_or(Quantize::Bar, |l| l.quantize));
        self.sequence_act(act, launch);
    }

    /// The timeline's music kept with it, every frame: on while it plays or a performance over it
    /// is written down, told where to jump before it gets there, and leading the beat clock.
    pub fn keep_music(&mut self) {
        self.sync_music();
        let song = self.song().map(|s| s.track.clone());
        let audio = self.session.project.sequence.audio.clone();
        let exporting = self.export.is_some();
        let Some(live) = &mut self.live else { return };
        let player = &mut self.sequence;
        let (Some(track), Some(audio)) = (song, audio.filter(|_| player.rolling || player.take.is_some())) else {
            live.audio.end();
            return;
        };
        let bpm = f64::from(audio.bpm);
        let to = audio.second(player.line.from - player.line.shift);
        let told = std::mem::replace(&mut player.line.told, true);
        match (live.audio.timeline.clone(), player.line.was) {
            (None, _) => {
                // (another input picked meanwhile: the music goes on from where it was)
                let from = if told { player.heard_beats(bpm).map_or(to, |b| audio.second(player.line.place(b))) } else { to };
                // (a movie of it: a second before, for the encoder to be on at the first beat)
                let from = if exporting { from - 1.0 } else { from };
                let place = live.audio.play(track, from);
                // (the jump it was about to make, still to be made)
                let left = player.line.was.map(|was| audio.second(player.line.from - was)).filter(|&left| told && left > from && player.heard_beats(bpm).is_some_and(|b| b < player.line.from));
                if let (Some(left), Ok(mut next)) = (left, place.jump.lock()) {
                    *next = Some([left, to]);
                }
                (player.origin, player.landing) = (player.origin.filter(|_| told), Some(from));
            }
            (Some(place), was) if !told => {
                let jump = match was {
                    Some(was) => (was != player.line.shift).then(|| [audio.second(player.line.from - was), to]),
                    None => Some([f64::NEG_INFINITY, to]),
                };
                if let Ok(mut next) = place.jump.lock() {
                    *next = jump;
                }
                if was.is_none() {
                    (player.origin, player.landing) = (None, Some(to));
                }
            }
            _ => {}
        }
        player.epoch.get_or_insert_with(Instant::now);
        let Some(second) = live.audio.timeline.as_ref().and_then(|p| p.second()) else { return };
        // sent elsewhere: until it's heard there, what's heard is from before
        if player.landing.is_some_and(|to| !(-0.1..1.0).contains(&(second - to))) {
            return;
        }
        player.landing = None;
        let beat = player.hear_music(audio.beat(second - live.audio.lag()), bpm);
        live.follow(audio.bpm, Some(beat), Instant::now());
    }

    fn sequence_act(&mut self, act: Act, launch: Option<Launch>) {
        let q = self.session.project.sequence.clone();
        if let Some((i, beats)) = act.macros
            && let Some(macros) = q.steps[i].macros
        {
            self.session.play_macros(&q.steps[i].scene, macros, beats);
        }
        if let Some((i, quantize)) = act.launch
            && let (Some(live), Some(scene)) = (&mut self.live, self.session.project.scene(&q.steps[i].scene))
        {
            live.launch_with(scene, launch.unwrap_or(Launch { quantize, ..scene.launch }));
        }
        if act.stop == Some(Stop::End) && q.goes_on && !q.again && self.export.is_none() && self.next_timeline() {
            return;
        }
        if let Some(why) = act.stop {
            self.settings.autopilot.on = false;
            self.say(Tone::Action, if why == Stop::End { tr!("The timeline is over") } else { tr!("Timeline paused: you launched another scene") });
        }
        if act.hand {
            self.say(Tone::Action, tr!("Your scene stays until the next block: the music goes on"));
        }
    }

    /// The one after the timeline that ended, playing on; false when none after it has blocks.
    fn next_timeline(&mut self) -> bool {
        let p = &self.session.project;
        // (those after the open one are at its place on)
        let Some(place) = (p.timeline..p.timelines.len()).find(|&i| !p.timelines[i].steps.is_empty()) else { return false };
        self.run("sequence.open", json!({ "timeline": place + 1 }));
        self.enter_timeline();
        true
    }

    /// Another timeline is open (its tab, an undo, an agent): it waits at its start, and nothing
    /// of the last one plays on. Before the autopilot has its say in the frame.
    pub fn sync_timeline(&mut self) {
        let p = &self.session.project;
        let was = &self.timeline_open;
        if (was.0, was.1) == (p.timeline, p.timelines.len()) {
            self.timeline_open.2 = p.sequence.clone();
        } else if Arc::ptr_eq(&was.2, &p.sequence) {
            // (only its place among them changed)
            self.timeline_open = (p.timeline, p.timelines.len(), p.sequence.clone());
        } else {
            self.settings.autopilot.on &= !self.settings.autopilot.sequence;
            self.enter_timeline();
        }
    }

    /// The timeline just opened, from its start.
    pub fn enter_timeline(&mut self) {
        let p = &self.session.project;
        self.timeline_open = (p.timeline, p.timelines.len(), p.sequence.clone());
        self.sequence = Player::default();
        self.timeline = crate::timeline::View::default();
        // (a file still being read for the last one was picked for that one)
        if self.music.as_ref().is_some_and(crate::music::Music::on_its_way) {
            self.music = None;
        }
        if let Some(live) = &mut self.live {
            live.audio.end();
        }
    }

    /// Plays the sequence from the block it's on, or pauses it there.
    pub fn toggle_sequence(&mut self) {
        if self.session.project.sequence.steps.is_empty() {
            return self.say(Tone::Action, tr!("The timeline is empty: add scenes to it in its tab"));
        }
        if self.sequence_now().is_none() {
            return self.say(Tone::Action, tr!("Still reading the music…"));
        }
        let a = &mut self.settings.autopilot;
        a.on = !(a.on && a.sequence);
        a.sequence = true;
    }

    /// The performance written down as it goes, every frame.
    pub fn hear_take(&mut self) {
        let beats = self.sequence_beats();
        if let (Some(take), Some(live)) = (&mut self.sequence.take, &self.live)
            && let Some(scene) = live.live_scene().and_then(|id| self.session.project.scene(id))
        {
            self.sequence.head = self.sequence.line.place(beats);
            take.hear(beats, &scene.id, scene.macros.each_ref().map(|m| m.value));
        }
    }

    /// Starts writing down what's played, over the music from where the blocks end if there is
    /// any, or stops and puts it at the end of the sequence.
    pub fn toggle_take(&mut self) {
        if self.live.is_none() {
            return;
        }
        let beats = self.sequence_beats();
        let project = &self.session.project;
        let mut q = (*project.sequence).clone();
        let end = f64::from(q.bar_of(q.steps.len())) * BAR;
        let Some(take) = self.sequence.take.take() else {
            if self.sequence_now().is_none() {
                return self.say(Tone::Action, tr!("Still reading the music…"));
            }
            // (it would write down what it plays itself)
            if self.sequence_leads() {
                self.settings.autopilot.on = false;
            }
            self.sequence.rolling = false;
            let take = Take::new(beats);
            self.sequence.line = Line { from: take.start, shift: take.start - end, was: None, told: false };
            self.sequence.take = Some(take);
            return;
        };
        self.sequence.head = end;
        for mut step in take.blocks(beats) {
            // a scene deleted meanwhile plays no more
            let Some(scene) = project.scene(&step.scene) else { continue };
            if scene.macros.iter().all(|m| m.targets.is_empty()) {
                step.macros = None;
            }
            q.steps.push(step);
        }
        let full = q.steps.len() > STEPS;
        q.steps.truncate(STEPS);
        self.run("sequence.set", json!(q));
        if full {
            self.say(Tone::Error, tr!("The timeline is full: the end of what you played was left out"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velo_core::Repeat;

    fn block(scene: &str, bars: u32) -> Step {
        Step { scene: scene.into(), bars, ..Step::default() }
    }

    /// Frames at 120 BPM from `from` to `to`, launches heeded as the engine heeds them: what was
    /// asked for, each with its beat.
    fn play(p: &mut Player, q: &Sequence, out: &mut Option<String>, from: f64, to: f64) -> Vec<(f64, Act)> {
        let mut acts = Vec::new();
        let mut beats = from;
        while beats < to {
            let act = p.step(q, |i| q.steps[i].scene != "layer", beats, out.as_deref(), false);
            if let Some((i, _)) = act.launch {
                *out = Some(q.steps[i].scene.clone());
            }
            let stopped = act.stop.is_some();
            if act != Act::default() {
                acts.push((beats, act));
            }
            // (the app turns the autopilot off then)
            if stopped {
                break;
            }
            beats += 1.0 / 30.0;
        }
        acts
    }

    #[test]
    fn blocks_go_out_a_beat_early_and_repeat() {
        let q = Sequence { steps: vec![block("a", 2), block("layer", 4), block("b", 1)], repeat: Some(Repeat { from: 0, to: 2, times: 2 }), again: false, ..Sequence::default() };
        let (mut p, mut out) = (Player::default(), None);
        let acts = play(&mut p, &q, &mut out, 1.0, 40.0);
        // out on bar 1 (beat 4), then every launch in the beat before its bar; the layer passed over
        let launches: Vec<(usize, i64)> = acts.iter().filter_map(|(b, a)| Some((a.launch?.0, b.floor() as i64))).collect();
        assert_eq!(launches, [(0, 1), (2, 11), (0, 15), (2, 23)]);
        let (at, last) = acts.last().unwrap();
        assert!(last.stop == Some(Stop::End) && (28.0..28.1).contains(at), "over with its last block: {at}");
        assert!(!p.rolling && p.at.is_none());
    }

    #[test]
    fn macros_come_in_with_their_scene_and_glide_over_the_block() {
        let mut q = Sequence { steps: vec![block("a", 1), block("a", 2), block("b", 1)], ..Sequence::default() };
        q.steps[1].glide = true;
        let (mut p, mut out) = (Player::default(), Some("a".to_string()));
        let acts = play(&mut p, &q, &mut out, 0.5, 16.0);
        let macros: Vec<(usize, i64, i64)> = acts.iter().filter_map(|(b, a)| Some((a.macros?.0, b.floor() as i64, a.macros?.1.ceil() as i64))).collect();
        // the scene already out: on the bar; a glide: over the block; a new scene: with its launch
        assert_eq!(macros, [(0, 4, 0), (1, 8, 8), (2, 15, 0)]);
        assert_eq!(acts.iter().filter(|(_, a)| a.launch.is_some()).count(), 1, "the scene that's out isn't launched again");
    }

    #[test]
    fn a_hand_pauses_it_unless_it_launches_what_comes_next() {
        let q = Sequence { steps: vec![block("a", 4), block("b", 4), block("c", 4)], ..Sequence::default() };
        let (mut p, mut out) = (Player::default(), None);
        play(&mut p, &q, &mut out, 0.0, 6.0);
        out = Some("b".into());
        assert!(play(&mut p, &q, &mut out, 6.0, 7.0).iter().all(|(_, a)| a.stop.is_none()));
        assert_eq!(p.at.as_ref().map(|a| (a.step, a.start)), Some((1, 8.0)), "on from the next bar");
        out = Some("a".into());
        assert_eq!(p.step(&q, |_| true, 9.0, out.as_deref(), false).stop, Some(Stop::ByHand));
        assert!(!p.rolling);
        // played again: the block it was on
        assert_eq!(p.step(&q, |_| true, 21.0, out.as_deref(), false).launch, Some((1, Quantize::Bar)));
        assert_eq!(p.at.as_ref().map(|a| a.start), Some(24.0));
    }

    #[test]
    fn hold_goes_round_and_a_drop_ends_the_block_that_waits_for_it() {
        let mut q = Sequence { steps: vec![block("a", 1), block("b", 1)], ..Sequence::default() };
        q.steps[1].until_drop = true;
        let (mut p, mut out) = (Player::default(), None);
        play(&mut p, &q, &mut out, 0.0, 5.0);
        p.hold = true;
        assert!(play(&mut p, &q, &mut out, 5.0, 30.0).is_empty());
        p.hold = false;
        assert!(play(&mut p, &q, &mut out, 30.0, 33.0)[0].0 >= 31.0, "let go, it ends with its round");
        assert_eq!(out.as_deref(), Some("b"));
        assert!(play(&mut p, &q, &mut out, 33.0, 200.0).is_empty(), "no drop, no turn");
        let act = p.step(&q, |_| true, 201.5, out.as_deref(), true);
        assert_eq!((act.launch, p.at.as_ref().unwrap().start), (Some((0, Quantize::Beat)), 204.0), "in on beat 202: its bar is the one after");
        // the clock set back: it doesn't wait for beat 200
        out = Some("a".into());
        play(&mut p, &q, &mut out, 0.0, 4.0);
        assert_eq!(out.as_deref(), Some("b"));
    }

    #[test]
    fn a_sequence_that_cannot_play_stops() {
        let q = Sequence { steps: vec![block("layer", 1)], ..Sequence::default() };
        let mut p = Player::default();
        assert_eq!(p.step(&q, |_| false, 0.0, None, false).stop, Some(Stop::End));
        assert_eq!(p.skip(&q, |_| false, 0.0, None, Quantize::Bar).stop, Some(Stop::End));
        // its block edited away under it: it takes the first
        let q = Sequence { steps: vec![block("a", 4)], ..Sequence::default() };
        p.seek(20.0);
        p.rolling = true;
        assert_eq!(p.step(&q, |_| true, 1.0, Some("z"), false).launch, Some((0, Quantize::Bar)));
    }

    #[test]
    fn a_late_drop_leaves_the_next_block_its_bar() {
        let mut q = Sequence { steps: vec![block("a", 1), block("b", 1), block("c", 1)], ..Sequence::default() };
        q.steps[0].until_drop = true;
        let (mut p, mut out) = (Player::default(), None);
        play(&mut p, &q, &mut out, 0.0, 7.4);
        assert_eq!(p.step(&q, |_| true, 7.5, out.as_deref(), true).launch, Some((1, Quantize::Beat)));
        out = Some("b".into());
        let acts = play(&mut p, &q, &mut out, 7.6, 12.0);
        assert!(acts.len() == 1 && acts[0].1.launch == Some((2, Quantize::Bar)) && acts[0].0 >= 11.0, "{acts:?}");
    }

    #[test]
    fn it_stays_on_its_block_while_the_sequence_is_edited() {
        let mut q = Sequence { steps: vec![block("a", 1), block("b", 8), block("c", 1)], ..Sequence::default() };
        let (mut p, mut out) = (Player::default(), None);
        play(&mut p, &q, &mut out, 0.0, 10.0);
        assert_eq!(out.as_deref(), Some("b"));
        let at = |p: &Player| p.at.as_ref().map(|a| (a.step, a.start));
        // one before it gone, then its length changed: on it still, and not launched again
        q.steps.remove(0);
        assert!(play(&mut p, &q, &mut out, 10.0, 11.0).is_empty() && at(&p) == Some((0, 8.0)));
        q.steps[0].bars = 4;
        assert!(play(&mut p, &q, &mut out, 11.0, 12.0).is_empty() && at(&p) == Some((0, 8.0)));
        // its macros changed: set now
        q.steps[0].macros = Some([1.0; MACROS]);
        assert_eq!(play(&mut p, &q, &mut out, 12.0, 13.0).iter().filter_map(|(_, a)| a.macros).collect::<Vec<_>>(), [(0, 0.0)]);
        // gone itself: the one in its place comes out
        q.steps.remove(0);
        assert_eq!(play(&mut p, &q, &mut out, 13.0, 13.1)[0].1.launch, Some((0, Quantize::Bar)));
    }

    #[test]
    fn a_block_skipped_to_while_paused_sets_its_macros() {
        let mut q = Sequence { steps: vec![block("a", 1), block("a", 2)], ..Sequence::default() };
        (q.steps[1].macros, q.steps[1].glide) = (Some([1.0; MACROS]), true);
        let mut p = Player::default();
        p.seek(0.0);
        let act = p.skip(&q, |_| true, 5.0, Some("a"), Quantize::Bar);
        assert_eq!((act.launch, act.macros, p.rolling), (None, Some((1, 8.0)), false));
    }

    #[test]
    fn the_playhead_is_where_it_was_left_and_goes_where_its_put() {
        let q = Sequence { steps: vec![block("a", 2), block("b", 2)], repeat: Some(Repeat { from: 0, to: 0, times: 2 }), again: true, ..Sequence::default() };
        let (mut p, mut out) = (Player::default(), None);
        play(&mut p, &q, &mut out, 0.0, 3.0);
        assert_eq!(p.head, 0.0, "still until its bar");
        play(&mut p, &q, &mut out, 3.0, 9.0);
        assert!((4.9..5.0).contains(&p.head), "{}", p.head);
        play(&mut p, &q, &mut out, 9.0, 11.9);
        assert!((7.8..7.9).contains(&p.head), "to its end, the next launched already: {}", p.head);
        play(&mut p, &q, &mut out, 11.9, 13.0);
        assert!((0.9..1.0).contains(&p.head), "back, with the run: {}", p.head);
        // put on the second block, playing: from there on the next bar
        p.seek(12.0);
        assert_eq!(p.step(&q, |_| true, 13.0, out.as_deref(), false).launch, Some((1, Quantize::Bar)));
        out = Some("b".into());
        play(&mut p, &q, &mut out, 13.1, 17.0);
        assert!((12.9..13.0).contains(&p.head) && p.at.as_ref().unwrap().start == 12.0, "{}", p.head);
        // past the end: from the start
        p.seek(100.0);
        p.step(&q, |_| true, 18.0, out.as_deref(), false);
        assert_eq!(p.head, 0.0);
    }

    #[test]
    fn over_music_it_starts_at_once_and_never_waits() {
        let mut q = Sequence { steps: vec![block("a", 2), block("b", 2), block("c", 2)], again: false, ..Sequence::default() };
        q.audio = Some(velo_core::Soundtrack { path: "a.mp3".into(), bpm: 120.0, at: 0.5 });
        q.steps[1].until_drop = true;
        let (mut p, mut out) = (Player::default(), None);
        p.seek(5.0);
        assert_eq!(p.step(&q, |_| true, 30.3, None, false).launch, Some((0, Quantize::Off)), "at once");
        out = out.or(Some("a".to_string()));
        assert_eq!((p.line.from, p.line.shift, p.head), (29.0, 24.0, 5.0), "a clock's beat with the same place in the bar");
        play(&mut p, &q, &mut out, 29.0, 32.0);
        assert_eq!(out.as_deref(), Some("b"), "a beat early");
        // a hand's scene stays until the next block, and a drop doesn't move it
        out = Some("z".into());
        let act = p.step(&q, |_| true, 33.0, out.as_deref(), true);
        assert!(act.hand && act.stop.is_none() && p.rolling);
        assert!(play(&mut p, &q, &mut out, 33.0, 38.9).is_empty());
        play(&mut p, &q, &mut out, 38.9, 41.0);
        assert_eq!(out.as_deref(), Some("c"), "it's as long as it's drawn");
        // the first block longer: the playhead stays, the block under it now comes out
        q.steps[0].bars = 4;
        assert_eq!(p.step(&q, |_| true, 41.0, out.as_deref(), false).launch, Some((1, Quantize::Beat)));
        assert_eq!((p.at.as_ref().unwrap().start, p.line.shift), (40.0, 24.0));
    }

    #[test]
    fn over_music_frames_missed_skip_no_repeat_and_a_drop_is_now() {
        let mut q = Sequence { steps: vec![block("a", 1), block("b", 1), block("c", 1)], repeat: Some(Repeat { from: 0, to: 1, times: 2 }), ..Sequence::default() };
        q.audio = Some(velo_core::Soundtrack { path: "a.mp3".into(), bpm: 120.0, at: 0.0 });
        let (mut p, mut out) = (Player::default(), None);
        play(&mut p, &q, &mut out, 0.0, 2.0);
        // nothing for six beats: into the second block, then back for the run's second time
        play(&mut p, &q, &mut out, 8.5, 8.6);
        assert_eq!(p.at.as_ref().map(|a| (a.step, a.pass)), Some((0, 2)), "{:?}", out);
        assert_eq!((p.line.was, p.line.told), (None, false), "the music goes back at once");
        // the drop: the music is there with the scene, not on some later bar
        let from = p.line.from;
        play(&mut p, &q, &mut out, from, from + 2.5);
        p.skip(&q, |_| true, from + 2.5, out.as_deref(), Quantize::Off);
        assert_eq!((p.at.as_ref().unwrap().step, p.line.was, p.line.told), (1, None, false));
    }

    #[test]
    fn the_clock_follows_the_music_over_a_jump() {
        let mut p = Player { line: Line { from: 40.0, shift: 24.0, was: Some(32.0), told: true }, ..Player::default() };
        let near = |a: f64, b: f64| (a - b).abs() < 0.02;
        // picked up before the jump: on the side it's nearer to, whichever the music is on
        p.origin = Some(-(39.9 * 0.5));
        assert!(near(p.hear_music(7.9, 120.0), 39.9), "still before it");
        p.origin = Some(-(40.1 * 0.5));
        assert!(near(p.hear_music(16.1, 120.0), 40.1), "past it");
        assert!(near(p.hear_music(16.12, 120.0), 40.1), "a reading a little off hardly moves it");
        assert!(near(p.hear_music(20.0, 120.0), 44.0), "one far off does");
    }

    #[test]
    fn a_performance_becomes_blocks() {
        // from beat 3.8: two bars of a, macro 1 turned up over the next four, two bars held; then b,
        // launched a little late, its variation set in the second half of its second bar
        let turn = |b: f64| ((b - 12.0) / 16.0).clamp(0.0, 1.0) as f32;
        let mut take = Take::new(3.8);
        let mut beats = 3.8;
        while beats < 53.0 {
            let mut m = [0.0; MACROS];
            let scene = if beats < 36.4 { "a" } else { "b" };
            m[0] = if scene == "a" { turn(beats) } else { f32::from(u8::from(beats > 43.0)) };
            take.hear(beats, scene, m);
            beats += 1.0 / 30.0;
        }
        let blocks = take.blocks(beats);
        let short: Vec<(&str, u32, f32, bool)> = blocks.iter().map(|b| (b.scene.as_str(), b.bars, (b.macros.unwrap()[0] * 10.0).round() / 10.0, b.glide)).collect();
        assert_eq!(short, [("a", 2, 0.0, false), ("a", 4, 1.0, true), ("a", 2, 1.0, false), ("b", 2, 0.0, false), ("b", 2, 1.0, false)]);
        // turned from its very first bar: that bar puts it where the turn began
        let mut take = Take::new(0.0);
        for i in 0..=480 {
            take.hear(f64::from(i) / 30.0, "a", [i as f32 / 480.0; MACROS]);
        }
        let blocks = take.blocks(16.0);
        assert_eq!(blocks.iter().map(|b| (b.bars, b.macros.unwrap()[0].round(), b.glide)).collect::<Vec<_>>(), [(1, 0.0, false), (3, 1.0, true)]);
    }
}
