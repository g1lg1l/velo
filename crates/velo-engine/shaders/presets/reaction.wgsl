/*{
  "name": "Reaction",
  "category": "generator",
  "description": "Two chemicals feeding and eating each other: glossy coral grows, divides and creeps by itself, lit from one side as a relief with a rim of a second color and a glow on the ground round it, growing back wherever a drop falls in and clears a patch; the bass fattens it, the kick lights its edges and drops a big one",
  "buffers": [{ "id": "s0", "scale": 0.25 }, { "id": "s1", "scale": 0.25 }, { "id": "s2", "scale": 0.25 }, { "id": "s3", "scale": 0.25 }],
  "params": [
    { "id": "feed", "type": "float", "default": 0.055, "min": 0.01, "max": 0.1 },
    { "id": "kill", "type": "float", "default": 0.062, "min": 0.045, "max": 0.07 },
    { "id": "drops", "type": "float", "default": 1.0, "min": 0.0, "max": 8.0 },
    { "id": "relief", "type": "float", "default": 1.0, "min": 0.0, "max": 3.0 },
    { "id": "tint", "type": "color", "default": [1.0, 0.22, 0.06, 1.0] },
    { "id": "rim", "type": "color", "default": [0.1, 0.6, 1.0, 1.0] },
    { "id": "shine", "type": "color", "default": [1.0, 0.95, 0.85, 1.0] },
    { "id": "background", "type": "color", "default": [0.0, 0.004, 0.012, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

// Gray-Scott: u (fed in) turns to v (which eats it) where v is already. Four buffers make four
// steps a frame: s0 steps what s3 held last frame, s1 steps s0, and so on. A buffer holds
// (1 - u, v), so one nothing has drawn in yet is all u and no v.

fn hash(n: f32) -> f32 {
    return fract(sin(n * 127.1) * 43758.5453);
}

fn at(t: texture_2d<f32>, uv: vec2f) -> vec2f {
    return textureSampleLevel(t, smp, uv, 0.0).xy;
}

fn react(t: texture_2d<f32>, uv: vec2f) -> vec2f {
    let e = 1.0 / vec2f(textureDimensions(t));
    let c = at(t, uv);
    // the 3 × 3 laplacian: sides 0.2, corners 0.05, the middle -1
    var l = -c;
    l += 0.2 * (at(t, uv + vec2f(e.x, 0.0)) + at(t, uv - vec2f(e.x, 0.0)) + at(t, uv + vec2f(0.0, e.y)) + at(t, uv - vec2f(0.0, e.y)));
    l += 0.05 * (at(t, uv + e) + at(t, uv - e) + at(t, uv + vec2f(e.x, -e.y)) + at(t, uv + vec2f(-e.x, e.y)));
    let u = 1.0 - c.x;
    let v = c.y;
    let eaten = u * v * v;
    // a slow tide in how fast v dies moves the border between spots and stripes across the
    // picture, so the pattern never comes to rest; with the bass v dies slower and it all fattens
    let tide = 0.0016 * sin(uv.x * 7.0 + g.time * 0.11) * sin(uv.y * 5.0 - g.time * 0.13) - 0.003 * audio * g.bass;
    // u's laplacian is minus the stored one's
    let next_u = u - l.x - eaten + feed * (1.0 - u);
    let next_v = v + 0.5 * l.y + eaten - (feed + kill + tide) * v;
    return vec2f(1.0 - clamp(next_u, 0.0, 1.0), clamp(next_v, 0.0, 1.0));
}

// what a drop does where it lands: x clears the patch (all u, no v), y puts v at its heart, so
// the pattern grows back into it and never comes to rest. One place a drop, the frame it
// falls; each kick's somewhere new, bigger
fn drip(uv: vec2f) -> vec2f {
    let round = vec2f(g.aspect, 1.0);
    var d = vec2f(0.0);
    let tick = floor(g.time * drops);
    if drops > 0.0 && tick != floor((g.time - g.step) * drops) {
        let place = 0.1 + 0.8 * vec2f(hash(tick), hash(tick + 17.0));
        let far = length((uv - place) * round);
        d = vec2f(1.0 - smoothstep(0.1, 0.14, far), 1.0 - smoothstep(0.0, 0.03, far));
    }
    // (the kick stays high a few frames: the same place for all of them)
    let beat = floor(g.time * 4.0);
    let far = length((uv - 0.15 - 0.7 * vec2f(hash(beat + 3.0), hash(beat + 41.0))) * round);
    let hit = step(0.01, audio) * step(0.9, g.kick);
    let reach = 0.1 + 0.05 * audio;
    return max(d, hit * vec2f(1.0 - smoothstep(reach, reach + 0.04, far), 1.0 - smoothstep(0.0, 0.035, far)));
}

fn buffer_s0(uv: vec2f, px: vec2f) -> vec4f {
    var s = react(s3, uv);
    // nothing drawn yet (a buffer starts as zeros): spots of v all over, so the pattern is
    // there within seconds, not only where drops have fallen
    if textureSampleLevel(s3, smp, uv, 0.0).a < 0.5 {
        // one in each cell of a coarse grid, each anywhere in its cell and its own size; the grid
        // is in the buffer's own pixels, as the pattern is, so a spot is never too small to live
        // (and the smallest canvas still has a few)
        let q = uv * max(vec2f(textureDimensions(s3)) / 22.0, vec2f(2.0));
        let cell = floor(q);
        let id = cell.x * 7.3 + cell.y * 31.7;
        let spot = 0.3 + 0.4 * vec2f(hash(id + 1.0), hash(id + 2.0));
        s = vec2f(0.0, 1.0 - smoothstep(0.12, 0.16 + 0.12 * hash(id + 3.0), length(fract(q) - spot)));
    }
    let d = drip(uv);
    s = mix(s, vec2f(0.0), d.x);
    return vec4f(s.x, max(s.y, d.y), 0.0, 1.0);
}

fn buffer_s1(uv: vec2f, px: vec2f) -> vec4f {
    return vec4f(react(s0, uv), 0.0, 1.0);
}

fn buffer_s2(uv: vec2f, px: vec2f) -> vec4f {
    return vec4f(react(s1, uv), 0.0, 1.0);
}

fn buffer_s3(uv: vec2f, px: vec2f) -> vec4f {
    return vec4f(react(s2, uv), 0.0, 1.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let e = 1.0 / vec2f(textureDimensions(s3));
    let c = at(s3, uv);
    let bass = audio * g.bass;
    // v is the coral's height; the bass swells it
    let swell = 1.0 + 0.6 * bass;
    let v = c.y * swell;
    let slope = vec2f(at(s3, uv + vec2f(e.x, 0.0)).y - at(s3, uv - vec2f(e.x, 0.0)).y, at(s3, uv + vec2f(0.0, e.y)).y - at(s3, uv - vec2f(0.0, e.y)).y) * swell;
    let n = normalize(vec3f(-slope * relief * 5.0, 1.0));
    let body = smoothstep(0.03, 0.1, v);
    // a key light from the top left, glossy, and a rim light of another color from the other side
    let key = normalize(vec3f(-0.55, -0.6, 0.58));
    let diffuse = max(dot(n, key), 0.0);
    let gloss = pow(max(dot(n, normalize(key + vec3f(0.0, 0.0, 1.0))), 0.0), 48.0);
    let back = pow(max(dot(n, normalize(vec3f(0.7, 0.6, 0.25))), 0.0), 2.0);
    // deeper in color down its sides, paler on top
    let top = smoothstep(0.08, 0.42, v);
    let flesh = tint.rgb * mix(0.35, 1.0, top);
    var coral = flesh * (0.1 + 1.3 * diffuse * diffuse + 0.3 * top) + shine.rgb * gloss * 1.3 + rim.rgb * back * 0.9;
    // the kick lights its edges
    coral += rim.rgb * audio * g.kick * (1.0 - top);
    // the ground: dark, glowing where the coral has eaten it bare, in the coral's shadow toward
    // the bottom right
    let shade = 1.0 - 0.8 * smoothstep(0.03, 0.2, at(s3, uv + key.xy * e * 5.0).y * swell);
    let ground = background.rgb + rim.rgb * 0.22 * smoothstep(0.1, 0.6, c.x) * shade + tint.rgb * 0.05 * smoothstep(0.25, 0.6, c.x);
    let col = mix(ground, coral, body) * (1.0 + 0.3 * bass);
    return vec4f(1.0 - exp(-1.7 * col), 1.0);
}
