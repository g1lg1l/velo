//! Input effects for the Shader node.

pub const EFFECT_PRESETS: [(&str, &str); 68] = crate::presets::shaders!(
    "effects";
    "glitch", "datamosh", "pixel-sort", "scramble", "rekt", "rolling", "crack", "delace", "speckle", "shatter", "shifty", "melt", "solitaire",
    "vhs", "crt", "scanlines", "led-wall", "ascii", "litebrite", "film-grain", "halftone", "dither", "pixelate", "hex-mosaic", "posterize",
    "gradient-map", "solarize", "thermal", "beat-palette", "chromatic-aberration", "rgb-delay", "neon", "edge-glow", "vignette",
    "bloom", "god-rays", "star-flare", "zoom-blur", "spin-blur", "tilt-shift", "strobe", "iris", "bump", "oil-paint", "reeded-glass", "erode",
    "mirror", "tile", "wave-warp", "twirl", "fisheye", "shake", "flippy", "droste", "bendoscope", "tunnel-wrap", "sphere", "cube-tiles", "hex-kaleido", "slices", "blinds",
    "motion", "ghost", "time-clone", "beat-hold", "tracker", "life", "attractor",
);

/// The menu's groups over [`EFFECT_PRESETS`], in its order: each one's name and how many effects it holds.
pub const EFFECT_GROUPS: [(&str, usize); 6] = [("Glitch", 13), ("Screens", 12), ("Color", 9), ("Light and blur", 12), ("Warp", 15), ("Time", 7)];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::EFFECT_PRESETS;
    use crate::{EFFECT_TEMPLATE, ShaderNode};

    #[test]
    fn the_effect_template_reads_its_input() {
        let node = ShaderNode::parse(EFFECT_TEMPLATE).unwrap();
        node.validate().unwrap();
        assert_eq!((node.category.as_str(), node.inputs.as_slice()), ("effect", ["src".to_string()].as_slice()));
    }

    #[test]
    fn every_effect_parses_and_validates() {
        let mut slugs = HashSet::new();
        for (slug, source) in EFFECT_PRESETS {
            assert!(slugs.insert(slug), "duplicate effect slug: {slug}");
            let node = ShaderNode::parse(source).unwrap_or_else(|e| panic!("{slug}: {e}"));
            node.validate().unwrap_or_else(|e| panic!("{slug}: {e}\n{}", node.wgsl));
            assert_eq!(node.category, "effect", "{slug}");
            // the picture, and at most an optional map after it
            assert!(node.inputs == ["src"] || node.inputs == ["src", "map"], "{slug}");

            let json = source.trim_start().strip_prefix("/*").unwrap().split_once("*/").unwrap().0;
            let header: serde_json::Value = serde_json::from_str(json).unwrap();
            assert_eq!(header["inputs"][0], serde_json::json!({ "id": "src", "type": "texture" }), "{slug}");
            assert!((2..=7).contains(&header["params"].as_array().unwrap().len()), "{slug}");
            assert!(!node.name.is_empty(), "{slug}");
            assert!(!node.description.is_empty() && !node.description.contains('\n'), "{slug}");
            assert!(node.params.iter().any(|p| p.id == "music"), "{slug}");
        }
    }
}
