//! The lights (docs/control.md §8): each a fixture on the DMX wire that takes its colour from a
//! part of the picture, and how bright it is from the music. Pure data: Velo sends them.

use serde::{Deserialize, Serialize};

use crate::is_default;

/// Lights a show holds at most.
pub const LIGHTS: usize = 256;
/// Channels in a universe.
pub const UNIVERSE: u16 = 512;
/// The last universe Art-Net can name (its port address has 15 bits).
pub const LAST_UNIVERSE: u16 = 32_767;

/// What one channel of a fixture does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Dimmer,
    Red,
    Green,
    Blue,
    White,
    /// Always at this value: a mode, a strobe held open.
    Fixed(u8),
}

/// A fixture's channels as they're written: "D R G B W", a number for one that stays there
/// ("R G B 0 255"). None when it says anything else, or nothing.
pub fn channels(text: &str) -> Option<Vec<Channel>> {
    let one = |word: &str| {
        Some(match word {
            "D" | "d" => Channel::Dimmer,
            "R" | "r" => Channel::Red,
            "G" | "g" => Channel::Green,
            "B" | "b" => Channel::Blue,
            "W" | "w" => Channel::White,
            n => Channel::Fixed(n.parse().ok()?),
        })
    };
    let all: Vec<Channel> = text.split_whitespace().map(one).collect::<Option<_>>()?;
    (1..=usize::from(UNIVERSE)).contains(&all.len()).then_some(all)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Light {
    pub name: String,
    /// Its universe (Art-Net counts them from 0) and its first channel there (from 1).
    pub universe: u16,
    pub address: u16,
    /// Its channels in order ([`channels`]).
    pub channels: String,
    /// The part of the picture it takes its colour from: left, top, width, height, 0 to 1.
    pub zone: [f32; 4],
    /// One colour of its own instead (red, green, blue, 0 to 1).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 3]>,
    /// How bright, 1 as its colour is; up to 2 lifts a dark picture's.
    pub level: f32,
    /// What it's as bright as: a source by name ("kick") or an output of the shared signals
    /// ("shared:n_ab12/0"); none, as bright as its colour.
    #[serde(skip_serializing_if = "is_default")]
    pub source: String,
}

impl Default for Light {
    fn default() -> Self {
        Self { name: String::new(), universe: 0, address: 1, channels: "R G B".into(), zone: [0.375, 0.375, 0.25, 0.25], color: None, level: 1.0, source: String::new() }
    }
}

impl Light {
    /// Kept to what can be sent: its channels inside the universe, its zone inside the picture.
    pub(crate) fn check(mut self) -> Result<Self, String> {
        let Some(all) = channels(&self.channels) else { return Err(format!("channels are D, R, G, B, W or a number up to 255, a space between them, not {:?}", self.channels)) };
        let finite = self.zone.iter().chain(self.color.iter().flatten()).chain([&self.level]).all(|v| v.is_finite());
        if !finite {
            return Err("a light's numbers must be finite".into());
        }
        self.universe = self.universe.min(LAST_UNIVERSE);
        self.address = self.address.clamp(1, UNIVERSE + 1 - all.len() as u16);
        let [x, y, w, h] = self.zone;
        let (w, h) = (w.clamp(0.02, 1.0), h.clamp(0.02, 1.0));
        self.zone = [x.clamp(0.0, 1.0 - w), y.clamp(0.0, 1.0 - h), w, h];
        self.color = self.color.map(|c| c.map(|v| v.clamp(0.0, 1.0)));
        self.level = self.level.clamp(0.0, 2.0);
        Ok(self)
    }
}

/// The lights as they can be sent, or what's wrong with them.
pub(crate) fn check(lights: Vec<Light>) -> Result<Vec<Light>, String> {
    if lights.len() > LIGHTS {
        return Err(format!("{LIGHTS} lights at most"));
    }
    lights.into_iter().map(Light::check).collect()
}
