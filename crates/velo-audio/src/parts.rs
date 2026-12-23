//! A track's parts (docs/scenes.md §4): where it goes from one stretch to another, bar by bar on
//! its beat grid, and what each one is. The whole file is there, so each bar is measured against
//! the track's own loudest, and a change is told from what comes after it as from what came before.

use crate::track::Track;

/// Seconds each of [`Track::bands`]' measures lasts.
pub const HOP_S: f64 = 0.02;
/// The bars compared on each side of a change, and the fewest a part has.
const PHRASE: usize = 4;
/// How much the three bands together change where a part begins, in dB.
const CHANGE: f32 = 8.0;
/// How far under the track's loudest bars the bass is gone, in dB.
const GONE: f32 = 6.0;
/// How much the mids and the highs climb over a build, in dB each.
const CLIMB: f32 = 2.0;
/// The quietest a bar counts as, under the loudest, in dB.
const FLOOR: f32 = 30.0;

/// What a stretch of a track is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Intro,
    /// The bass is out and the rest climbs.
    Build,
    /// The bass comes in, or back.
    Drop,
    /// The bass goes on.
    Groove,
    /// The bass is out.
    Break,
    Outro,
}

/// A stretch of a track: from which bar (0 is the grid's first), how many, what it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub bar: usize,
    pub bars: usize,
    pub kind: Kind,
}

impl Track {
    /// The power of the bass (under about 150 Hz), of the mids and of the highs (over about
    /// 5 kHz), every [`HOP_S`].
    pub fn bands(&self) -> Vec<[f32; 3]> {
        let hop = ((f64::from(self.rate) * HOP_S) as usize).max(1);
        let pole = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / self.rate).exp();
        let (low, high) = (pole(150.0), pole(5000.0));
        let (mut bass, mut body) = ([0.0f32; 2], 0.0f32);
        self.samples
            .chunks(hop * self.channels)
            .map(|chunk| {
                let mut sum = [0.0f32; 3];
                for frame in chunk.chunks(self.channels) {
                    let v = frame.iter().map(|&s| f32::from(s)).sum::<f32>() / (32_768.0 * frame.len() as f32);
                    // (twice: the mids leak less into the bass)
                    bass[0] += low * (v - bass[0]);
                    bass[1] += low * (bass[0] - bass[1]);
                    body += high * (v - body);
                    for (s, v) in sum.iter_mut().zip([bass[1], body - bass[1], v - body]) {
                        *s += v * v;
                    }
                }
                sum.map(|s| s * self.channels as f32 / chunk.len() as f32)
            })
            .collect()
    }
}

/// The parts of a track, from its [`Track::bands`], its tempo and the second of its first beat.
pub fn parts(bands: &[[f32; 3]], bpm: f32, at: f64) -> Vec<Part> {
    // (bar 1 set further from the music than the music is long: no bar to look at)
    if at.abs() > bands.len() as f64 * HOP_S {
        return Vec::new();
    }
    let bar_s = 240.0 / f64::from(bpm.max(1.0));
    let hop = |bar: usize| ((at + bar as f64 * bar_s).max(0.0) / HOP_S) as usize;
    // (a last bar that is mostly there counts)
    let count = ((bands.len() as f64 * HOP_S - at) / bar_s).round().max(0.0) as usize;
    let mut bars: Vec<[f32; 3]> = (0..count)
        .map(|bar| {
            let heard = &bands[hop(bar).min(bands.len())..hop(bar + 1).min(bands.len())];
            [0, 1, 2].map(|b| 10.0 * (heard.iter().map(|h| h[b]).sum::<f32>() / heard.len().max(1) as f32 + 1e-9).log10())
        })
        .collect();
    // under the loudest of each band (one odd bar isn't it)
    for b in 0..3 {
        let mut all: Vec<f32> = bars.iter().map(|v| v[b]).collect();
        all.sort_by(f32::total_cmp);
        let Some(&loud) = all.get(all.len() * 9 / 10) else { return Vec::new() };
        bars.iter_mut().for_each(|v| v[b] = (v[b] - loud).clamp(-FLOOR, 0.0));
    }
    let mean = |from: usize, to: usize, b: usize| bars[from..to].iter().map(|v| v[b]).sum::<f32>() / (to - from).max(1) as f32;
    // the bars where the music before and after differ the most, a phrase apart
    let mut changes: Vec<(f32, usize)> = (PHRASE..count.saturating_sub(PHRASE - 1))
        .map(|k| {
            let change = (0..3).map(|b| (mean(k, k + PHRASE, b) - mean(k - PHRASE, k, b)).abs()).sum::<f32>();
            // music goes in fours: of two bars that change as much, the one on them
            (if k % PHRASE == 0 { change * 1.1 } else { change }, k)
        })
        .filter(|c| c.0 >= CHANGE)
        .collect();
    changes.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut edges = vec![0, count];
    for (_, k) in changes {
        if edges.iter().all(|e| e.abs_diff(k) >= PHRASE) {
            edges.push(k);
        }
    }
    edges.sort_unstable();
    let full = |from, to| mean(from, to, 0) > -GONE;
    let mut was_full = false;
    let mut found: Vec<Part> = Vec::new();
    for (from, to) in edges.windows(2).map(|e| (e[0], e[1])).filter(|e| e.0 < e.1) {
        let quarter = (to - from).div_ceil(4);
        let climb = (1..3).map(|b| mean(to - quarter, to, b) - mean(from, from + quarter, b)).sum::<f32>();
        let kind = match (full(from, to), was_full) {
            (true, true) => Kind::Groove,
            (true, false) if from == 0 => Kind::Groove,
            (true, false) => Kind::Drop,
            (false, _) if from == 0 => Kind::Intro,
            (false, _) if to == count => Kind::Outro,
            (false, _) if climb >= 2.0 * CLIMB => Kind::Build,
            (false, _) => Kind::Break,
        };
        was_full = full(from, to);
        match found.last_mut() {
            // (a long climb changes more than once on its way, a break thins out)
            Some(last) if matches!(kind, Kind::Build | Kind::Break) && last.kind == kind => last.bars += to - from,
            _ => found.push(Part { bar: from, bars: to - from, kind }),
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bands `bars` long, each bar's power given in dB under full, at 120 BPM (2 s a bar).
    fn music(bars: impl Iterator<Item = [f32; 3]>) -> Vec<[f32; 3]> {
        bars.flat_map(|b| std::iter::repeat_n(b.map(|db| 10f32.powf(db / 10.0)), 100)).collect()
    }

    #[test]
    fn a_tracks_parts_are_found_on_their_bars() {
        let (intro, full, gone) = ([-25.0, -12.0, -10.0], [0.0; 3], [-28.0, -6.0, -14.0]);
        let climb = |k: usize| [-28.0, -8.0 + k as f32, -12.0 + 1.5 * k as f32];
        let bars = (0..72).map(|k| match k {
            0..16 => intro,
            16..40 => full,
            // (still, then climbing: one way up to the drop)
            40..48 => gone,
            48..56 => climb(k - 48),
            56..64 => full,
            _ => intro,
        });
        let found = parts(&music(bars), 120.0, 0.0);
        let is = [(0, 16, Kind::Intro), (16, 24, Kind::Drop), (40, 16, Kind::Build), (56, 8, Kind::Drop), (64, 8, Kind::Outro)];
        assert_eq!(found, is.map(|(bar, bars, kind)| Part { bar, bars, kind }));
        // the bass out with nothing climbing is a break
        let bars = (0..32).map(|k| if (12..20).contains(&k) { gone } else { full });
        assert_eq!(parts(&music(bars), 120.0, 0.0).iter().map(|p| (p.bar, p.kind)).collect::<Vec<_>>(), [(0, Kind::Groove), (12, Kind::Break), (20, Kind::Drop)]);
        // the same all along is one part; nothing is none
        assert_eq!(parts(&music((0..20).map(|_| full)), 120.0, 0.0), [Part { bar: 0, bars: 20, kind: Kind::Groove }]);
        assert!(parts(&[], 120.0, 0.0).is_empty());
        assert!(parts(&music((0..2).map(|_| full)), 120.0, 60.0).is_empty(), "a first beat past the end");
        assert!(parts(&music((0..20).map(|_| full)), 120.0, -1e9).is_empty(), "no hundreds of millions of empty bars");
    }

    /// Not a check: `VELO_TRACK=<file.mp3> cargo test -p velo-audio parts -- --ignored --nocapture`
    /// says the parts of a track, and how long finding them took.
    #[test]
    #[ignore]
    fn the_parts_of_a_file() {
        let path = std::env::var("VELO_TRACK").expect("VELO_TRACK");
        let timed = std::time::Instant::now();
        let track = Track::load(path.as_ref()).unwrap();
        println!("read in {:?}: {:.0} s", timed.elapsed(), track.seconds());
        let (bpm, at) = track.grid().expect("a steady beat");
        println!("{bpm} BPM from {at:.2} s, by {:?}", timed.elapsed());
        let bands = track.bands();
        println!("bands by {:?}", timed.elapsed());
        for p in parts(&bands, bpm, at) {
            println!("bars {}-{}: {:?}", p.bar + 1, p.bar + p.bars, p.kind);
        }
    }

    #[test]
    fn a_tone_is_in_its_own_band() {
        let tone = |hz: f32| {
            let samples = (0..48_000).map(|i| ((i as f32 / 48_000.0 * std::f32::consts::TAU * hz).sin() * 16_000.0) as i16).collect();
            let bands = Track { samples, channels: 1, rate: 48_000.0, name: String::new(), once: true }.bands();
            assert_eq!(bands.len(), 50);
            let b = bands[25];
            (0..3).max_by(|&i, &j| b[i].total_cmp(&b[j])).unwrap()
        };
        assert_eq!([tone(50.0), tone(1000.0), tone(12_000.0)], [0, 1, 2]);
    }
}
