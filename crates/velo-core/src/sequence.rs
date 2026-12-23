//! The sequence (docs/scenes.md §4): the show's scenes as blocks played in order, a run of them
//! repeated, the whole of it over again. Pure data: Velo plays it on the beat clock.

use serde::{Deserialize, Serialize};

use crate::{MACROS, Scene, is_default};

/// Blocks a sequence holds at most.
pub const STEPS: usize = 256;
/// Bars a block lasts at most.
pub const STEP_BARS: u32 = 64;
/// Times a run of blocks plays at most.
pub const REPEATS: u32 = 99;

/// One block: a scene for some bars.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// The scene's id.
    pub scene: String,
    #[serde(default = "eight")]
    pub bars: u32,
    /// It lasts until the music drops, however long that takes (`bars` is then only how long
    /// `glide` takes and how wide it's drawn).
    #[serde(default, skip_serializing_if = "is_default")]
    pub until_drop: bool,
    /// Where it puts the scene's eight macros; none leaves them where they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macros: Option<[f32; MACROS]>,
    /// The macros travel there over the block instead of being there from its start.
    #[serde(default, skip_serializing_if = "is_default")]
    pub glide: bool,
}

/// The blocks `from` to `to` (both in) play `times` times before the one after them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repeat {
    pub from: usize,
    pub to: usize,
    pub times: u32,
}

/// The music the blocks are laid over: an audio file, its tempo and where its bar 1 is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Soundtrack {
    pub path: String,
    pub bpm: f32,
    /// Where in the file the sequence's first beat is, in seconds (under 0: the music comes in
    /// that much later).
    #[serde(default)]
    pub at: f64,
}

impl Soundtrack {
    /// The second of the file heard on `beat` of the sequence.
    pub fn second(&self, beat: f64) -> f64 {
        self.at + beat * 60.0 / f64::from(self.bpm)
    }

    /// The beat of the sequence heard at `second` of the file.
    pub fn beat(&self, second: f64) -> f64 {
        (second - self.at) * f64::from(self.bpm) / 60.0
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sequence {
    /// What it's called among the show's timelines.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
    /// It starts over after its last block; else that scene stays out.
    #[serde(default = "yes")]
    pub again: bool,
    /// One that doesn't start over goes on to the show's next timeline.
    #[serde(default, skip_serializing_if = "is_default")]
    pub goes_on: bool,
    /// What it plays to; none, whatever the room hears.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<Soundtrack>,
}

fn eight() -> u32 {
    8
}

fn yes() -> bool {
    true
}

impl Default for Sequence {
    fn default() -> Self {
        Self { name: String::new(), steps: Vec::new(), repeat: None, again: true, goes_on: false, audio: None }
    }
}

impl Sequence {
    /// The block after `step` on its `pass` (from 1) through the repeated run, and the pass it's
    /// then on; none at the end of a sequence that doesn't start over.
    pub fn after(&self, step: usize, pass: u32) -> Option<(usize, u32)> {
        if let Some(r) = self.repeat.filter(|r| step == r.to && pass < r.times) {
            return Some((r.from, pass + 1));
        }
        let next = step + 1;
        if next >= self.steps.len() {
            return (self.again && !self.steps.is_empty()).then_some((0, 1));
        }
        let inside = self.repeat.is_some_and(|r| r.from < next && next <= r.to);
        Some((next, if inside { pass } else { 1 }))
    }

    /// The bar block `step` starts on, counted from 0 (past the last one, where they all end).
    pub fn bar_of(&self, step: usize) -> u32 {
        self.steps.iter().take(step).map(|s| s.bars.max(1)).sum()
    }

    /// The block under `bar` and the bar it starts on; none past the end.
    pub fn block_at(&self, bar: f64) -> Option<(usize, u32)> {
        let mut start = 0;
        self.steps.iter().enumerate().find_map(|(i, s)| {
            let from = start;
            start += s.bars.max(1);
            (bar < f64::from(start)).then_some((i, from))
        })
    }

    /// How many bars it plays from its first block to its last, the repeated run each time.
    pub fn played_bars(&self) -> u32 {
        let again = self.repeat.map_or(0, |r| (self.bar_of(r.to + 1) - self.bar_of(r.from)) * (r.times - 1));
        self.bar_of(self.steps.len()) + again
    }

    /// Block `step` in two, the second from its bar `at` on: a glide is halfway where it's cut.
    /// None of it when the cut isn't inside the block, or there's no room for one more.
    pub fn split(&mut self, step: usize, at: u32) -> bool {
        let Some(block) = self.steps.get(step).cloned().filter(|b| at > 0 && at < b.bars && self.steps.len() < STEPS) else { return false };
        let mut first = Step { bars: at, until_drop: false, ..block.clone() };
        if block.glide
            && let Some(to) = block.macros
        {
            let from = self.left_at(step).unwrap_or(to);
            let k = at as f32 / block.bars as f32;
            first.macros = Some(std::array::from_fn(|m| from[m] + (to[m] - from[m]) * k));
        }
        let second = Step { bars: block.bars - at, ..block };
        self.steps[step] = first;
        self.insert(step + 1, second);
        if let Some(r) = self.repeat.as_mut().filter(|r| r.to == step) {
            r.to += 1;
        }
        true
    }

    /// Where the blocks before `step` left its scene's macros.
    pub fn left_at(&self, step: usize) -> Option<[f32; MACROS]> {
        let scene = &self.steps.get(step)?.scene;
        self.steps[..step].iter().rev().filter(|s| s.scene == *scene).find_map(|s| s.macros)
    }

    /// A block put in at `step`; the repeated run keeps its blocks, and takes one put among them.
    pub fn insert(&mut self, step: usize, block: Step) {
        self.steps.insert(step, block);
        if let Some(r) = &mut self.repeat {
            r.from += usize::from(step <= r.from);
            r.to += usize::from(step <= r.to);
        }
    }

    /// A block taken out: the repeated run closes up around it, or goes with its only one.
    pub fn remove(&mut self, step: usize) {
        self.steps.remove(step);
        self.repeat = self.repeat.filter(|r| (r.from, r.to) != (step, step)).map(|mut r| {
            r.from -= usize::from(step < r.from);
            r.to -= usize::from(step <= r.to);
            r
        });
    }

    /// A block put in the repeated run (which stretches to reach it) or taken off its end.
    pub fn set_looped(&mut self, step: usize, on: bool) {
        self.repeat = match (self.repeat, on) {
            (None, true) => Some(Repeat { from: step, to: step, times: 2 }),
            (Some(r), true) => Some(Repeat { from: r.from.min(step), to: r.to.max(step), ..r }),
            (Some(r), false) if step == r.from => (r.from < r.to).then_some(Repeat { from: step + 1, ..r }),
            (Some(r), false) if r.from < step && step <= r.to => Some(Repeat { to: step - 1, ..r }),
            (r, false) => r,
        };
    }

    /// Without the blocks of a scene that's gone.
    pub fn without(&mut self, scene: &str) {
        while let Some(step) = self.steps.iter().position(|b| b.scene == scene) {
            self.remove(step);
        }
    }

    /// Whether `step` is in the repeated run.
    pub fn looped(&self, step: usize) -> bool {
        self.repeat.is_some_and(|r| (r.from..=r.to).contains(&step))
    }

    /// One read from a file, without what can't play: a block whose scene isn't there, a run past
    /// the end.
    pub(crate) fn mended(mut self, scenes: &[std::sync::Arc<Scene>]) -> Self {
        self.repeat = self.repeat.filter(|r| r.from <= r.to && r.to < self.steps.len());
        self.audio = self.audio.filter(|a| a.bpm.is_finite() && a.at.is_finite());
        for i in (0..self.steps.len()).rev() {
            let step = &self.steps[i];
            if i >= STEPS || !scenes.iter().any(|s| s.id == step.scene) || step.macros.iter().flatten().any(|v| !v.is_finite()) {
                self.remove(i);
            }
        }
        self.check(scenes).unwrap_or_default()
    }

    /// Kept to what can play: every scene one of `scenes`, every number in its range.
    pub(crate) fn check(mut self, scenes: &[std::sync::Arc<Scene>]) -> Result<Self, String> {
        if self.steps.len() > STEPS {
            return Err(format!("{STEPS} blocks at most"));
        }
        for step in &mut self.steps {
            if !scenes.iter().any(|s| s.id == step.scene) {
                return Err(format!("no scene {}", step.scene));
            }
            step.bars = step.bars.clamp(1, STEP_BARS);
            for v in step.macros.iter_mut().flatten() {
                if !v.is_finite() {
                    return Err("macros must be finite".into());
                }
                *v = v.clamp(0.0, 1.0);
            }
        }
        if let Some(audio) = &mut self.audio {
            if !audio.bpm.is_finite() || !audio.at.is_finite() {
                return Err("audio needs a tempo and a place that are finite".into());
            }
            audio.bpm = audio.bpm.clamp(20.0, 300.0);
        }
        if let Some(r) = &mut self.repeat {
            if r.from > r.to || r.to >= self.steps.len() {
                return Err("repeat goes from a block to the same one or a later one".into());
            }
            r.times = r.times.clamp(2, REPEATS);
        }
        Ok(self)
    }
}
