/*{
  "name": "Chladni",
  "category": "generator",
  "description": "Sand on a ringing plate, grain by grain: it gathers in glowing lines where the plate stays still, the figure swaying all the while; every few beats the note changes, the sand scatters and runs into a new figure; the bass swells the lines, the kick shakes the grains and lights the plate where it moves most",
  "params": [
    { "id": "every", "type": "float", "default": 4.0, "min": 0.5, "max": 16.0 },
    { "id": "detail", "type": "float", "default": 6.0, "min": 3.0, "max": 14.0 },
    { "id": "width", "type": "float", "default": 1.0, "min": 0.2, "max": 4.0 },
    { "id": "sand", "type": "float", "default": 0.7, "min": 0.0, "max": 1.0 },
    { "id": "glow", "type": "float", "default": 0.6, "min": 0.0, "max": 2.0 },
    { "id": "sway", "type": "float", "default": 0.5, "min": 0.0, "max": 1.0 },
    { "id": "tint", "type": "color", "default": [1.0, 0.82, 0.5, 1.0] },
    { "id": "halo", "type": "color", "default": [1.0, 0.4, 0.08, 1.0] },
    { "id": "plate", "type": "color", "default": [0.02, 0.07, 0.16, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

fn chladni_hash(x: f32) -> f32 {
    return fract(sin(x * 127.1 + 311.7) * 43758.5453);
}

// two random numbers 0..1 for each grain
fn chladni_grain(c: vec2f, seed: f32) -> vec2f {
    let n = bitcast<vec2u>(vec2i(c));
    var h = (n.x * 1597334677u) ^ (n.y * 3812015801u) ^ (u32(seed) * 668265263u);
    h = (h ^ (h >> 16u)) * 2246822519u;
    h = h ^ (h >> 13u);
    return vec2f(f32(h & 0xffffu), f32(h >> 16u)) / 65536.0;
}

// the plate's two modes for figure k, from 2 to `detail`, never the same twice (one alone
// draws a plain grid, and 1 against anything little more than diagonals)
fn chladni_modes(k: f32) -> vec2f {
    let top = max(floor(detail), 3.0);
    let n = 2.0 + floor(chladni_hash(k) * (top - 1.0));
    let m = 2.0 + floor(chladni_hash(k + 0.37) * (top - 2.0));
    return vec2f(n, select(m, m + 1.0, m >= n));
}

// how the plate stands at p (xyz: its height, and how fast it changes across and down): the
// sand lies where the height is 0. `weigh` weighs the mode against itself turned a quarter:
// as it sways the figure bends from one shape to another
fn chladni_plate(p: vec2f, nm: vec2f, weigh: vec2f) -> vec3f {
    let a = 3.14159265 * nm.x * p;
    let b = 3.14159265 * nm.y * p;
    let h = weigh.x * cos(a.x) * cos(b.y) - weigh.y * cos(b.x) * cos(a.y);
    let dx = -weigh.x * 3.14159265 * nm.x * sin(a.x) * cos(b.y) + weigh.y * 3.14159265 * nm.y * sin(b.x) * cos(a.y);
    let dy = -weigh.x * 3.14159265 * nm.y * cos(a.x) * sin(b.y) + weigh.y * 3.14159265 * nm.x * cos(b.x) * sin(a.y);
    return vec3f(h, dx, dy);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    // the plate runs -1..1 down the picture and as far across as the picture is wide
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0) * 2.0;
    let turn = g.beats / max(every, 0.01);
    let k = floor(turn);
    // the new note sounds on the beat and the sand takes a third of the wait to settle
    let settle = smoothstep(0.0, 0.33, fract(turn));
    let lean = 0.7853982 + sway * 0.5 * sin(g.time * 0.23 + 0.5 * audio * g.mid_time);
    let weigh = vec2f(cos(lean), sin(lean)) * 1.4142;
    let s = mix(chladni_plate(p, chladni_modes(k - 1.0), weigh), chladni_plate(p, chladni_modes(k), weigh), settle);
    // how far from the still line, in plate units: the height over how steeply it changes
    let d = abs(s.x) / max(length(s.yz), 1.5);
    // the sand: thick on the line, thinning away from it; scattered wide while a new note settles
    let loose = 1.0 - settle;
    let reach = 0.011 * width * (1.0 + 0.7 * audio * g.bass) * (1.0 + 5.0 * loose * loose);
    let pile = exp(-d * d / (reach * reach)) / (1.0 + 2.5 * loose * loose);
    // the grains, a pixel and a half at 1080p; the kick shakes them into new places
    let size = max(g.resolution.y / 720.0, 1.0);
    let shake = floor(g.time * 12.0) * step(0.25, audio * g.kick);
    let grain = chladni_grain(floor(px / size), k + shake);
    let dust = 0.015 + 0.05 * loose;
    let lit = step(grain.x, pile * 1.15 + dust * exp(-d * 6.0)) * (0.45 + 0.75 * grain.y);
    let light = mix(pile, lit, sand);
    let flash = 1.0 + 0.9 * audio * g.kick;
    // the plate: dark metal lit from the middle, and a faint light where it moves most
    var col = plate.rgb * (0.5 - 0.3 * smoothstep(0.0, 1.9, length(p)) + (0.35 + 1.5 * audio * g.kick) * s.x * s.x * 0.25);
    // the sand's glow on the plate round the lines, then the sand, whiter where it's thick
    col += halo.rgb * glow * (0.3 * exp(-d / (reach * 5.0)) + 0.45 * pile) * flash;
    col += mix(tint.rgb, vec3f(1.0), 0.5 * pile * pile) * light * flash;
    return vec4f(1.0 - exp(-1.5 * col), 1.0);
}
