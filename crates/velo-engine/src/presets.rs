//! Ready-made code for a Shader node (docs/plugins.md §2): generators in Velo's own format, to
//! play as they are or to start from. Each moves with the music through its `audio` param.

/// A table of shaders as (slug, source) from their slugs, a line a group: each one's file in `shaders/<dir>` has its slug for a name.
macro_rules! shaders {
    ($dir:literal; $($slug:literal),* $(,)?) => {
        [$(($slug, include_str!(concat!("../shaders/", $dir, "/", $slug, ".wgsl")))),*]
    };
}
pub(crate) use shaders;

/// The presets as (slug, source), in the order a menu shows them, group by group ([`GROUPS`]):
/// Tunnel (the new node's own code) first.
pub const PRESETS: [(&str, &str); 73] = shaders!(
    "presets";
    "tunnel", "truchet_tunnel", "corridor", "grid_scan", "hyperspace",
    "plasma", "liquid", "mesh_gradient", "ramp", "iridescence", "marble", "silk", "paint_swirl", "color_bends", "plasma_wave", "molten_metal", "gradient_waves", "dark_veil", "dither_waves", "pattern_waves",
    "clouds", "aurora", "caustics", "fire", "ripples", "reaction", "metaballs", "topography",
    "light_rays", "v_beams", "lasers", "beams", "light_pillar", "prism", "orb", "laser_room", "scanner",
    "galaxy", "nebula", "swarm", "synapse",
    "fractal", "deep_zoom", "fractal_world", "mandelbox", "menger", "gyroid", "apollonian", "ferrofluid", "liquid_chrome", "fluid_sphere", "wireframe",
    "web_threads", "magnet_lines", "line_waves", "traces", "chladni", "micro_slats", "gradient_blinds",
    "rings", "spiral", "voronoi", "truchet", "hex_grid", "dot_grid", "stripes", "moire", "ripple_grid", "acid_squares", "phyllotaxis", "pixel_blast", "radar", "gradient_ascii",
);

/// The menu's groups over [`PRESETS`], in its order: each one's name and how many presets it holds.
pub const GROUPS: [(&str, usize); 8] = [("Tunnels", 5), ("Color fields", 15), ("Nature", 8), ("Light", 9), ("Space", 4), ("Fractals and 3D", 11), ("Lines", 7), ("Patterns", 14)];

/// The group the `index`th of a list is in, by `groups`' counts ("" past them).
pub fn group(groups: &[(&'static str, usize)], index: usize) -> &'static str {
    let mut end = 0;
    groups
        .iter()
        .find(|g| {
            end += g.1;
            index < end
        })
        .map_or("", |g| g.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ShaderNode;

    #[test]
    fn every_preset_and_effect_is_in_a_group() {
        assert_eq!(GROUPS.iter().map(|g| g.1).sum::<usize>(), PRESETS.len());
        assert_eq!(crate::effects::EFFECT_GROUPS.iter().map(|g| g.1).sum::<usize>(), crate::effects::EFFECT_PRESETS.len());
        assert_eq!((group(&GROUPS, 0), group(&GROUPS, 5), group(&GROUPS, PRESETS.len() - 1), group(&GROUPS, PRESETS.len())), ("Tunnels", "Color fields", "Patterns", ""));
    }

    #[test]
    fn every_preset_is_a_generator_that_compiles() {
        let mut slugs = std::collections::HashSet::new();
        for (slug, source) in PRESETS {
            assert!(slugs.insert(slug), "{slug} is in the list twice");
            let node = ShaderNode::parse(source).unwrap_or_else(|e| panic!("{slug}: {e}"));
            if let Err(e) = node.validate() {
                panic!("{slug}: {e}");
            }
            assert_eq!(node.category, "generator", "{slug}");
            assert!(node.inputs.is_empty() && !node.feedback, "{slug} reads no texture");
            assert!(!node.name.is_empty() && !node.description.is_empty(), "{slug} has a name and a description");
            // a handful to play with; a look with more to it (Crystal Ball) shows them all
            let own = node.params.iter().filter(|p| p.id != "opacity").count();
            assert!((3..=17).contains(&own), "{slug} has {own} params");
            assert!(node.params.iter().any(|p| p.id == "audio"), "{slug} moves with the music");
        }
    }
}
