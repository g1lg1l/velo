/*{
  "name": "Scanner",
  "category": "generator",
  "description": "A sheet of light sweeping to and fro over a dark landscape drawn in contour lines, a pass every few beats: its line bends over the hills, the slopes facing it light up, dust glints in it and the ground it has passed keeps glowing, cooling from one color to another; the kick flares the light, the bass raises the hills",
  "params": [
    { "id": "every", "type": "float", "default": 4.0, "min": 0.5, "max": 16.0 },
    { "id": "lines", "type": "float", "default": 40.0, "min": 8.0, "max": 90.0 },
    { "id": "relief", "type": "float", "default": 1.0, "min": 0.0, "max": 2.5 },
    { "id": "afterglow", "type": "float", "default": 0.6, "min": 0.05, "max": 1.0 },
    { "id": "dust", "type": "float", "default": 0.6, "min": 0.0, "max": 1.0 },
    { "id": "tint", "type": "color", "default": [0.05, 1.0, 0.75, 1.0] },
    { "id": "glow", "type": "color", "default": [0.45, 0.1, 1.0, 1.0] },
    { "id": "beam", "type": "color", "default": [0.85, 1.0, 0.95, 1.0] },
    { "id": "background", "type": "color", "default": [0.0, 0.004, 0.008, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

// Velo's own, after React Bits' Scanner (its code isn't used: MIT + Commons Clause).

// a random number 0..1 for each whole cell
fn hash(c: vec2f) -> f32 {
    let n = bitcast<vec2u>(vec2i(floor(c)));
    var h = (n.x * 1597334677u) ^ (n.y * 3812015801u);
    h = (h ^ (h >> 16u)) * 2246822519u;
    return f32(h ^ (h >> 13u)) / 4294967296.0;
}

fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    // (the quintic curve: the slopes the light is worked out from stay smooth)
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    return mix(mix(hash(i), hash(i + vec2f(1.0, 0.0)), u.x), mix(hash(i + vec2f(0.0, 1.0)), hash(i + vec2f(1.0, 1.0)), u.x), u.y);
}

// the land's height, 0..1: broad hills, smaller ones on them, slowly drifting
fn land(p: vec2f) -> f32 {
    let t = g.time * 0.04;
    return 0.62 * noise(p + vec2f(t, 0.0)) + 0.28 * noise(p * 2.3 + vec2f(5.2, 1.3 - t * 1.7)) + 0.1 * noise(p * 5.1 + vec2f(t * 2.0, 9.1));
}

// dust in the air: one mote in some cells of a grid, each its own size, twinkling
fn motes(p: vec2f, seed: f32) -> f32 {
    let id = floor(p);
    let at = 0.5 + 0.6 * (vec2f(hash(id + seed), hash(id + seed + 31.7)) - 0.5);
    let size = 0.05 + 0.13 * hash(id + seed + 5.3);
    let twinkle = 0.6 + 0.4 * sin(g.time * (1.0 + 3.0 * hash(id + seed + 2.1)) + 40.0 * hash(id + seed + 7.7));
    return smoothstep(size, 0.0, length(fract(p) - at)) * step(0.45, hash(id + seed + 9.1)) * twinkle;
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    let kick = audio * g.kick;
    let rise = relief * (1.0 + 0.6 * audio * g.bass);
    // the land under this pixel and its slope
    let q = p * 2.1;
    let e = 0.02;
    let h = land(q);
    let slope = vec2f(land(q + vec2f(e, 0.0)) - h, land(q + vec2f(0.0, e)) - h) / e * 2.1;

    // the light goes from one side to the other in `every` beats and back, turning on the beat
    let reach = 0.47 * g.aspect;
    let sweep = fract((floor(g.beats) + g.beat_phase) / (2.0 * every)) * 2.0;
    let right = sweep < 1.0;
    let at = select(2.0 - sweep, sweep, right);
    // the sheet comes down at a slant, so its line on the ground is pushed aside by the hills
    let ground = p.x - 0.16 * rise * (h - 0.5);
    let x = clamp(ground / (2.0 * reach) + 0.5, 0.0, 1.0);
    let off = ground - (at * 2.0 - 1.0) * reach;
    // how long ago the light was here, in passes: just behind it, or since its pass before
    let age = select(select((1.0 - x) + (1.0 - at), x - at, x >= at), select(x + at, at - x, x <= at), right);
    let trail = exp(-age * 2.1 / afterglow);
    let heat = mix(tint.rgb, glow.rgb * 1.6, smoothstep(0.03, 0.4, age * 0.5 / afterglow));

    // the contour lines: rows the hills push up the picture, as a land seen from in front
    let v = (p.y + 0.5) * lines - h * rise * lines * 0.2;
    let per_pixel = max(fwidth(v), 0.0001);
    let thick = 0.5 * max(g.resolution.y / 540.0, 1.0);
    let row = (1.0 - smoothstep(thick, thick + 1.0, abs(fract(v) - 0.5) / per_pixel)) * (1.0 - smoothstep(0.3, 0.6, per_pixel));

    // the light is a bar low over the ground: slopes turned to it are lit, those turned away dark
    let n = normalize(vec3f(-slope * rise * 0.5, 1.0));
    let to_light = normalize(vec3f(-off, 0.0, 0.07));
    let near = 1.0 / (1.0 + off * off * 14.0);
    let lit = max(dot(n, to_light), 0.0) * near * (1.0 + 1.5 * kick);

    var col = background.rgb;
    // the ground itself, dark, and warm a while where the light has been
    col += mix(beam.rgb, tint.rgb, 0.35) * lit * 0.22 + heat * trail * (0.03 + 0.14 * h);
    col += row * (beam.rgb * lit * 1.8 + heat * trail * (1.2 + 0.8 * kick) + tint.rgb * 0.05);
    // the light's line on the ground, white hot, and its halo
    let line = exp(-off * off * 60000.0 / (1.0 + 3.0 * kick)) + 0.35 * exp(-abs(off) * 45.0) + 0.06 * exp(-abs(off) * 7.0);
    col += beam.rgb * line * (1.0 + 2.0 * kick);
    // dust in the sheet of light, which stands straight in the air
    let air = p.x - (at * 2.0 - 1.0) * reach;
    let drift = g.time * vec2f(0.02, -0.03);
    let mote = motes((p + drift) * 14.0, 0.0) + 0.6 * motes((p - drift * 1.7) * 31.0, 50.0);
    col += beam.rgb * mote * dust * (2.0 * exp(-abs(air) * 14.0) + 0.5 * trail * exp(-abs(air) * 3.0)) * (1.0 + kick);

    col *= 1.0 - 0.7 * dot(uv - 0.5, uv - 0.5);
    return vec4f(1.0 - exp(-1.5 * col), 1.0);
}
