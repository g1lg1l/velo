/*{
  "name": "Micro Slats",
  "category": "generator",
  "description": "A floor of thin mirror slats running to the horizon, each rocking as a slow sea rolls through them: they catch a light of one color from one side, of another from the other, and a white strip overhead as they pass level, and every beat a bar of light runs over them from the horizon; the bass raises the swell, the kick flashes the bar",
  "params": [
    { "id": "density", "type": "float", "default": 26.0, "min": 6.0, "max": 60.0 },
    { "id": "speed", "type": "float", "default": 0.4, "min": 0.0, "max": 3.0 },
    { "id": "swell", "type": "float", "default": 1.0, "min": 0.0, "max": 3.0 },
    { "id": "gap", "type": "float", "default": 0.3, "min": 0.05, "max": 0.7 },
    { "id": "horizon", "type": "float", "default": 0.28, "min": -0.3, "max": 0.5 },
    { "id": "tint", "type": "color", "default": [0.0, 0.55, 1.0, 1.0] },
    { "id": "glow", "type": "color", "default": [1.0, 0.1, 0.45, 1.0] },
    { "id": "glint", "type": "color", "default": [1.0, 0.95, 0.9, 1.0] },
    { "id": "background", "type": "color", "default": [0.0, 0.003, 0.012, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

// Velo's own, after React Bits' Micro Slats (its code isn't used: MIT + Commons Clause).

// a random number 0..1 for each whole cell
fn hash(c: vec2f) -> f32 {
    let n = bitcast<vec2u>(vec2i(floor(c)));
    var h = (n.x * 1597334677u) ^ (n.y * 3812015801u);
    h = (h ^ (h >> 16u)) * 2246822519u;
    return f32(h ^ (h >> 13u)) / 4294967296.0;
}

// the sea's height at a place on the floor, -1..1
fn sea(w: vec2f, t: f32) -> f32 {
    return 0.5 * sin(w.y * 0.7 + t + 0.8 * sin(w.x * 0.3 + t * 0.4)) + 0.3 * sin(w.y * 1.3 - w.x * 0.5 + t * 1.3) + 0.2 * sin(w.x * 0.9 + t * 0.7);
}

// how brightly a face turned by `turn` catches a light that stands at `light`
fn catches(turn: f32, light: f32, wide: f32) -> f32 {
    return exp(-(turn - light) * (turn - light) / (wide * wide));
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    // y up
    let s = vec2f((uv.x - 0.5) * g.aspect, 0.5 - uv.y);
    let down = horizon - s.y;
    let kick = audio * g.kick;
    // the lights' glow along the horizon, one color from each side
    let dawn = mix(tint.rgb, glow.rgb, smoothstep(-0.9, 0.9, s.x)) * (0.3 + 0.3 * kick);
    if down <= 0.0 {
        return vec4f(1.0 - exp(-1.6 * (background.rgb + dawn * (exp(down * 16.0) + 0.2 * exp(down * 3.0)))), 1.0);
    }
    // the floor: z grows toward the horizon; slats six times as long as wide, each row set off
    // from the next
    let z = 0.35 / down;
    var q = vec2f(s.x * z, z / 6.0) * density;
    let row = floor(q.y);
    let shift = 0.5 * row + 0.3 * hash(vec2f(row, 7.0));
    q.x += shift;
    let id = vec2f(floor(q.x), row);
    let f = fract(q) - 0.5;
    let t = g.time * speed * 2.0;
    // how much of a slat one pixel covers, across and in depth: far ones melt into a sheen
    let foot = vec2f(density * z, density / 6.0 * z * z / 0.35) / g.resolution.y;
    let far = smoothstep(0.07, 0.3, max(foot.x, foot.y));
    // each slat rocks about its length with the sea at its middle (far off, the sea under the
    // pixel)
    let middle = vec2f(id.x + 0.5 - shift, (id.y + 0.5) * 6.0);
    let at = mix(middle, vec2f(s.x * z, z) * density, far) / density * 5.0;
    let rock = 0.75 * sea(at, t) * swell * (1.0 + 0.6 * audio * g.bass);
    // a slat is rounded across, so a light shows on it as a line that runs over it as it rocks;
    // far off the lines of many slats blur into one sheen. Seen from the side it shows the
    // light of that side sooner
    let turn = rock + 0.7 * f.x * (1.0 - far) + 0.3 * s.x;
    let wide = mix(0.08, 0.2, far);
    // a wall of light on each side, each its own color: the line it draws and a softer sheen
    // round it
    let left = catches(turn, -0.42, wide) * 0.08 / wide + 0.14 * catches(turn, -0.42, 0.4);
    let right = catches(turn, 0.42, wide) * 0.08 / wide + 0.14 * catches(turn, 0.42, 0.4);
    var col = (tint.rgb * left + glow.rgb * right) * 2.6 * (0.5 + hash(id + 3.0) * (1.0 - far) + 0.5 * far);
    // every beat a bar of white light comes down the picture from the horizon over them
    let front = down - g.beat_phase * (horizon + 0.55);
    let bar = exp(-front * front / (0.0004 + 0.004 * down * down));
    col += glint.rgb * bar * (0.6 + 0.9 * kick + 0.3 * audio) * (0.15 + 1.6 * catches(turn, 0.0, 0.25));
    // and the kick flashes a strip of it overhead, a line on every slat lying flat
    col += glint.rgb * kick * catches(turn, 0.0, wide) * 0.1 / wide;
    // and the crests of the sea glint
    col += glint.rgb * pow(clamp(rock * 1.6, 0.0, 1.0), 4.0) * catches(f.x, 0.3, 0.05) * (1.0 - far);
    let half = 0.5 - gap * 0.5;
    let ends = 0.5 - gap / 12.0;
    let slat = (1.0 - smoothstep(half - foot.x, half + foot.x, abs(f.x))) * (1.0 - smoothstep(ends - foot.y, ends + foot.y, abs(f.y)));
    let cover = mix(slat, (1.0 - gap) * (1.0 - gap / 6.0), far);
    // the far end sinks into the dark, the glow of the horizon over it
    col = background.rgb + col * cover * exp(-z * 0.14);
    return vec4f(1.0 - exp(-1.6 * (col + dawn * (exp(-down * 16.0) + 0.06 * exp(-down * 3.0)))), 1.0);
}
