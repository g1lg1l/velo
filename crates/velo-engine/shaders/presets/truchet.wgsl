/*{
  "name": "Truchet",
  "category": "generator",
  "description": "Quarter circle tiles joined into endless winding paths: bright tubes lit from one side, glowing, over a bigger and dimmer layer drifting behind them, with pulses of light running along the paths, a leap on every beat; the bass breathes the pattern and the kick swells and flashes the tubes",
  "params": [
    { "id": "scale", "type": "float", "default": 6.0, "min": 2.0, "max": 30.0 },
    { "id": "width", "type": "float", "default": 0.55, "min": 0.1, "max": 1.0 },
    { "id": "speed", "type": "float", "default": 0.3, "min": 0.0, "max": 2.0 },
    { "id": "glow", "type": "float", "default": 0.7, "min": 0.0, "max": 2.0 },
    { "id": "depth", "type": "float", "default": 0.6, "min": 0.0, "max": 1.0 },
    { "id": "color_a", "type": "color", "default": [0.008, 0.012, 0.03, 1.0] },
    { "id": "color_b", "type": "color", "default": [1.0, 0.3, 0.06, 1.0] },
    { "id": "color_c", "type": "color", "default": [0.0, 0.5, 0.6, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

// a random number 0..1 for each whole cell
fn hash(c: vec2f) -> f32 {
    let n = bitcast<vec2u>(vec2i(floor(c)));
    var h = (n.x * 1597334677u) ^ (n.y * 3812015801u);
    h = (h ^ (h >> 16u)) * 2246822519u;
    return f32(h ^ (h >> 13u)) / 4294967296.0;
}

// the tile p is in (xy: where in it, from its middle, z: -1 if it's a mirrored one, w: 1 on the
// black squares of a checkerboard)
fn tile(p: vec2f) -> vec4f {
    let cell = floor(p);
    // half the tiles mirrored: the arcs join up either way
    let mirror = select(1.0, -1.0, hash(cell) > 0.5);
    return vec4f((fract(p) - 0.5) * vec2f(mirror, 1.0), mirror, abs(cell.x + cell.y) % 2.0);
}

// one of a tile's two arcs, round the corner on side s (1 or -1) of both axes (x: how far its
// middle is, signed, y: how far along its path, a tile a unit, zw: which way x grows)
fn arc(c: vec4f, s: f32) -> vec4f {
    let v = c.xy - 0.5 * s;
    let r = length(v);
    // along the arc from the tile's side edge (0) to its top or bottom edge (1). A path goes
    // through squares of alternate colors: entering the white ones by a side edge and the black
    // ones by the top or bottom, it keeps one direction all the way, counted up to 2 and round
    let along = atan2(abs(v.x), abs(v.y)) / 1.5707963;
    return vec4f(r - 0.5, mix(along, 2.0 - along, c.w), v * vec2f(c.z, 1.0) / max(r, 1e-4));
}

// the nearer of the two
fn truchet(p: vec2f) -> vec4f {
    let c = tile(p);
    return arc(c, select(-1.0, 1.0, c.x + c.y > 0.0));
}

// the pulses running along the paths, one every two tiles, a bright head and a tail behind it
fn pulses(along: f32, run: f32) -> f32 {
    let behind = fract((run - along) * 0.5);
    return exp(-behind * 4.0) + exp(-(1.0 - behind) * 14.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let t = g.time * speed;
    let q = (uv - 0.5) * vec2f(g.aspect, 1.0);
    let zoom = scale * (1.0 - 0.06 * audio * g.bass);
    let p = q * zoom + vec2f(t * 0.5, t * 0.2);
    let aa = zoom / g.resolution.y;
    let w = width * 0.2 * (1.0 + 0.25 * audio * g.kick);

    // the layer behind: twice as big, out of focus, drifting the other way
    let far = truchet(q * zoom * 0.5 + vec2f(7.3 - t * 0.2, 3.1 + t * 0.15));
    let far_band = smoothstep(w * 0.8 + 0.05, w * 0.8 - 0.05, abs(far.x));
    var col = color_a.rgb * (1.4 - 1.1 * dot(q, q)) + color_c.rgb * depth * (0.9 * far_band + 0.2 * exp(-abs(far.x) * 5.0)) * (0.7 + 0.3 * sin(far.y * 3.14159265 - t * 2.0));

    // the tubes cast a soft shadow on it, down and to the right
    let shade = truchet(p + vec2f(-0.09, -0.09));
    col *= 1.0 - 0.5 * depth * smoothstep(w + 0.12, w - 0.04, abs(shade.x));

    // with the music the pulses leap a tile on each beat; only part of the pattern carries
    // them at a time
    let leap = floor(g.beats) + 1.0 - pow(1.0 - fract(g.beats), 3.0);
    let run = t * 2.5 + min(audio, 1.0) * leap;
    let carry = smoothstep(-0.2, 0.5, sin(p.x * 0.31 + t * 0.4) * sin(p.y * 0.37 - t * 0.3) + 0.35 * audio * g.kick) * (1.0 + 1.5 * audio * g.kick);
    let c = tile(p);
    let one = arc(c, 1.0);
    let two = arc(c, -1.0);
    let pulse = vec2f(pulses(one.y, run), pulses(two.y, run)) * carry;
    // both arcs glow on what's round them, brighter where a pulse passes
    let fall = exp(-max(abs(vec2f(one.x, two.x)) - w, vec2f(0.0)) * 8.0);
    col += color_b.rgb * glow * dot(fall, 0.3 + 0.9 * pulse) * (1.0 + 0.6 * audio * g.hat);

    let front = select(two, one, abs(one.x) < abs(two.x));
    let band = smoothstep(w + aa, w - aa, abs(front.x));
    // round like a tube: its slope across, lit from the upper left
    let across = clamp(front.x / w, -1.0, 1.0);
    let n = vec3f(front.zw * across, sqrt(1.0 - across * across));
    let lit = max(dot(n, normalize(vec3f(-0.5, -0.6, 0.62))), 0.0);
    let shine = pow(max(dot(n, normalize(vec3f(-0.3, -0.36, 0.88))), 0.0), 40.0);
    let hot = mix(color_b.rgb, vec3f(1.0, 0.95, 0.85), 0.75);
    let tube = color_b.rgb * (0.4 + 0.75 * lit) + vec3f(0.8) * shine + hot * select(pulse.y, pulse.x, abs(one.x) < abs(two.x)) * (0.4 + 0.6 * n.z) * 1.6;
    col = mix(col, tube, band);
    return vec4f(1.0 - exp(-1.6 * col), 1.0);
}
