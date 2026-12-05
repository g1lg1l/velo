//! Where the music is in a track (docs/graph.md §3, the Section node): a drop, a build, a
//! breakdown, a chill stretch, or not known. It hears the raw bands ([`crate::SharedWave::band`],
//! each 0..1 over 60 dB), never the auto-gained features, which read a build or a quiet stretch
//! as full within seconds; each band is measured against where it has been loud lately, so any
//! input gain labels alike.

/// The bands it hears, in Hz: the kick and the sub, the body (pads, vocals, leads), the top
/// (hats, risers, noise sweeps).
pub const BANDS: [(f32, f32); 3] = [(30.0, 150.0), (300.0, 3000.0), (5000.0, 16_000.0)];
const BASS: usize = 0;
const MID: usize = 1;
const HIGH: usize = 2;

/// How far under its loud reference a band reads as gone: 6 dB (the bands span 60 dB).
const GONE: f32 = 0.1;
/// How much the mids or highs rise over 4 bars in a build, and the bass falls for it to thin: 3 dB.
const RISE: f32 = 0.05;
/// How near its loud reference the bass comes back in a drop: within 3 dB.
const BACK: f32 = 0.05;
/// The least bass that counts as loud material: under it the input is too quiet to tell from hiss.
const LOUD: f32 = 0.2;
/// Bars of low bass that make a breakdown, and that a drop comes after.
const GONE_BARS: u32 = 2;
/// Bars with the mids and highs low that make a chill stretch.
const CHILL_BARS: u32 = 16;
/// The first bars heard only set the references: the spectrum and the beat clock are still
/// settling, and the first bar is often only part of one.
const SETTLE_BARS: u32 = 4;
/// The fast bass follower's time (s): a kick's pulse evened out, a single stab not enough.
const FAST_S: f32 = 0.15;
/// The references' times (s): up quickly with loud material, down over a minute, so a long
/// breakdown stays under them.
const UP_S: f32 = 2.0;
const DOWN_S: f32 = 60.0;
/// About how long after the bass comes back a drop is heard (s): the spectrum's window and the
/// fast follower's climb, which a kick's peak crosses on the first kick (a steady bass in 0.2 s).
pub const LAG_S: f32 = 0.1;

/// What the music is doing; the Section node's outputs are the four after None, one-hot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    /// Not known: the music as it has been since the start, or nothing heard yet.
    #[default]
    None,
    /// The bass back strong after a stretch without it, until it goes again.
    Drop,
    /// The mids or highs rising over several bars while the bass is low or thinning.
    Build,
    /// The bass gone for 2 bars or more after loud material.
    Breakdown,
    /// The mids and highs low too, for 16 bars or more.
    Chill,
}

/// The music labeled bar by bar on the beat clock, and a drop caught at frame rate. Fixed size:
/// a frame never allocates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sections {
    section: Section,
    /// The bar being heard (`floor(beats / 4)`), its bands summed over its time so far (s).
    bar: i64,
    sum: [f32; 3],
    time: f32,
    /// Each band where it has been loud lately: up in seconds, down over a minute.
    reference: [f32; 3],
    /// The last 4 bars' bands, by bars heard.
    past: [[f32; 3]; 4],
    heard: u32,
    /// Bars in a row with the bass low, and the bass they had; bars with the mids and highs low.
    quiet: u32,
    quiet_bass: f32,
    calm: u32,
    /// A bar with the bass loud has been heard: what a breakdown and a drop come after.
    loud: bool,
    /// The bass followed fast, for a drop within a beat of it.
    fast: f32,
    /// The bar the last drop came in.
    drop_bar: Option<i64>,
    /// How many bars of low bass the last drop came after.
    pub after: u32,
}

impl Sections {
    /// One frame, `dt` seconds on: the bands ([`BANDS`]) as heard now, and the beat clock.
    pub fn step(&mut self, bands: [f32; 3], beats: f64, dt: f32) -> Section {
        let bar = (beats / 4.0).floor() as i64;
        if bar != self.bar {
            if self.time > 0.0 {
                self.close();
            }
            (self.bar, self.sum, self.time) = (bar, [0.0; 3], 0.0);
        }
        for (s, b) in self.sum.iter_mut().zip(bands) {
            *s += b * dt;
        }
        self.time += dt;
        self.fast += (bands[BASS] - self.fast) * (1.0 - (-dt / FAST_S).exp());
        // the bass back near where it was loud and well over the quiet stretch's: at frame
        // rate, not at the bar's end
        if self.loud && self.quiet >= GONE_BARS && self.section != Section::Drop && self.fast > (self.reference[BASS] - BACK).max(self.quiet_bass + GONE) {
            (self.section, self.drop_bar, self.after) = (Section::Drop, Some(bar), self.quiet);
        }
        self.section
    }

    pub fn section(&self) -> Section {
        self.section
    }

    /// The bar just heard, labeled against the references and the bar 4 before it.
    fn close(&mut self) {
        let m = self.sum.map(|s| s / self.time);
        let settled = self.heard >= SETTLE_BARS;
        if !settled {
            self.reference = m;
        }
        let r = self.reference;
        // the bar a drop came in is the drop's, however quiet its start
        let dropped = self.drop_bar == Some(self.bar);
        let low = settled && m[BASS] < r[BASS] - GONE && !dropped;
        if low {
            self.quiet_bass += (m[BASS] - self.quiet_bass) / (self.quiet + 1) as f32;
            self.quiet += 1;
        } else {
            self.quiet = 0;
            self.loud |= settled && m[BASS] > LOUD;
        }
        // the mids and the highs low too: a breakdown keeps its pads, a chill stretch doesn't
        self.calm = if m[MID] < r[MID] - GONE && m[HIGH] < r[HIGH] - GONE { self.calm + 1 } else { 0 };
        // against the bars 2 and 4 before: a build rises in both halves, not in one step (the
        // pads coming in as the bass goes)
        let (full, two, four) = (self.heard >= 4, self.past[(self.heard as usize + 2) % 4], self.past[self.heard as usize % 4]);
        let up = |a: [f32; 3], b: [f32; 3]| (a[MID] - b[MID]).max(a[HIGH] - b[HIGH]);
        let rising = full && up(m, two) > RISE / 2.0 && up(two, four) > RISE / 2.0;
        let thinning = low || (full && m[BASS] < four[BASS] - RISE);
        // a drop lasts through a bar's stop; a build through its top, until the bass is back
        self.section = if dropped || (self.section == Section::Drop && self.quiet < GONE_BARS) {
            Section::Drop
        } else if thinning && (rising || (self.section == Section::Build && full && up(m, four) > -RISE)) {
            Section::Build
        } else if self.calm >= CHILL_BARS {
            Section::Chill
        } else if self.quiet >= GONE_BARS && self.loud {
            Section::Breakdown
        } else {
            Section::None
        };
        self.past[self.heard as usize % 4] = m;
        self.heard += 1;
        for (r, m) in self.reference.iter_mut().zip(m) {
            *r += (m - *r) * (1.0 - (-self.time / if m > *r { UP_S } else { DOWN_S }).exp());
        }
    }
}

/// The whole beats (-2 to 2) that put the beat nearest `beats` on a bar's first: a drop heard
/// there moves the count, never the phase.
pub fn downbeat_shift(beats: f64) -> f64 {
    let r = beats.round().rem_euclid(4.0);
    if r <= 2.0 { -r } else { 4.0 - r }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FPS: f64 = 60.0;
    /// 120 BPM: a beat is half a second, a bar two.
    const BPS: f64 = 2.0;

    /// The music as bands, `bars` bars from `from` (in beats), a frame each 1/60 s: the label
    /// each frame.
    fn play(s: &mut Sections, from: f64, bars: f64, bands: impl Fn(f64) -> [f32; 3]) -> Vec<(f64, Section)> {
        let frames = (bars * 4.0 / BPS * FPS) as usize;
        (0..frames)
            .map(|i| {
                let beats = from + i as f64 * BPS / FPS;
                (beats, s.step(bands(beats), beats, (1.0 / FPS) as f32))
            })
            .collect()
    }

    /// 16 bars of a groove, 8 of a breakdown (pads, no bass), then the bass back on a downbeat:
    /// the labels, and the beat each first came in. `shift` moves every band by as much (a lower
    /// input gain).
    fn track(shift: f32) -> (Sections, Vec<(f64, Section)>) {
        let at = |b: [f32; 3]| b.map(|v| v + shift);
        let mut s = Sections::default();
        let mut heard = play(&mut s, 0.0, 16.0, |_| at([0.85, 0.6, 0.5]));
        heard.extend(play(&mut s, 64.0, 8.0, |_| at([0.3, 0.65, 0.5])));
        heard.extend(play(&mut s, 96.0, 4.0, |_| at([0.85, 0.6, 0.55])));
        let changes = heard.windows(2).filter(|w| w[0].1 != w[1].1).map(|w| w[1]).collect();
        (s, changes)
    }

    #[test]
    fn a_bass_slam_after_a_breakdown_is_a_drop_within_a_beat() {
        let (s, changes) = track(0.0);
        assert_eq!(changes.iter().map(|c| c.1).collect::<Vec<_>>(), [Section::Breakdown, Section::Drop], "{changes:?}");
        assert!((70.0..=72.0).contains(&changes[0].0), "a breakdown after 2 bars without bass: {changes:?}");
        let late = (changes[1].0 - 96.0) / BPS;
        assert!(late > 0.0 && late < 1.0 / BPS && (late - f64::from(LAG_S)).abs() < 0.2, "the drop {late:.2} s after the bass");
        assert_eq!((s.section(), s.after), (Section::Drop, 8), "held after, and the 8 quiet bars it came after");
        // the same music 15 dB quieter labels the same
        let (_, quieter) = track(-0.25);
        assert_eq!(quieter.iter().map(|c| c.1).collect::<Vec<_>>(), changes.iter().map(|c| c.1).collect::<Vec<_>>());
        // the groove from the start never drops: nothing to come back from
        let mut steady = Sections::default();
        assert!(play(&mut steady, 0.0, 32.0, |_| [0.85, 0.6, 0.5]).iter().all(|f| f.1 == Section::None));
    }

    #[test]
    fn the_first_bars_only_set_the_references() {
        // a first bar caught on a kick's peak, then the groove as it is: no breakdown
        let mut s = Sections::default();
        play(&mut s, 0.0, 1.0, |_| [0.85, 0.6, 0.5]);
        assert!(play(&mut s, 4.0, 16.0, |_| [0.6, 0.6, 0.5]).iter().all(|f| f.1 == Section::None));
    }

    #[test]
    fn a_stab_in_a_breakdown_is_no_drop_and_silence_turns_chill() {
        let mut s = Sections::default();
        play(&mut s, 0.0, 8.0, |_| [0.85, 0.6, 0.5]);
        // a tenth of a second of bass on the downbeat of each bar
        let stab = play(&mut s, 32.0, 8.0, |b| [if b.rem_euclid(4.0) < 0.2 { 0.85 } else { 0.3 }, 0.6, 0.5]);
        assert!(stab.iter().all(|f| f.1 != Section::Drop), "{:?}", stab.iter().find(|f| f.1 == Section::Drop));
        assert_eq!(s.section(), Section::Breakdown);
        let silence = play(&mut s, 64.0, 20.0, |_| [0.0; 3]);
        assert_eq!(silence.last().unwrap().1, Section::Chill);
    }

    #[test]
    fn rising_highs_over_a_thinning_bass_are_a_build_then_the_drop() {
        let mut s = Sections::default();
        play(&mut s, 0.0, 16.0, |_| [0.85, 0.6, 0.4]);
        // the bass filtered away, the riser up 1.5 dB a bar, the snare roll filling the mids
        let build = play(&mut s, 64.0, 8.0, |b| {
            let k = ((b - 64.0) / 4.0).floor() as f32;
            [0.85 - 0.08 * k, 0.6 + 0.01 * k, 0.4 + 0.025 * k]
        });
        assert!(build.iter().any(|f| f.1 == Section::Build) && build.last().unwrap().1 == Section::Build, "{:?}", build.last());
        let drop = play(&mut s, 96.0, 2.0, |_| [0.85, 0.6, 0.45]);
        assert!(drop.iter().take((FPS / BPS) as usize).any(|f| f.1 == Section::Drop), "within a beat");
    }

    #[test]
    fn the_shift_puts_the_nearest_beat_on_a_bar_without_moving_the_phase() {
        for (beats, shift) in [(8.1, 0.0), (9.0, -1.0), (10.2, -2.0), (11.4, 1.0), (11.6, 0.0), (-1.0, 1.0), (13.49, -1.0)] {
            let s = downbeat_shift(beats);
            assert_eq!(s, shift, "at {beats}");
            assert_eq!((beats + s).round().rem_euclid(4.0), 0.0);
            assert_eq!(s.fract(), 0.0);
        }
    }
}
