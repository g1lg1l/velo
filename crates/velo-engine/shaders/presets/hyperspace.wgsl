/*{
  "name": "Hyperspace",
  "category": "generator",
  "description": "A jump to light speed: hundreds of stars stretched into streaks rushing out of a glowing core, the slow far ones one color and the fast near ones another, white at their heads; the kick punches the speed and flares the core, the bass swells it",
  "params": [
    { "id": "speed", "type": "float", "default": 0.6, "min": 0.0, "max": 3.0 },
    { "id": "stretch", "type": "float", "default": 0.4, "min": 0.0, "max": 1.0 },
    { "id": "density", "type": "int", "default": 160, "min": 20, "max": 400 },
    { "id": "swirl", "type": "float", "default": 0.0, "min": -2.0, "max": 2.0 },
    { "id": "glow", "type": "float", "default": 0.6, "min": 0.0, "max": 2.0 },
    { "id": "tint", "type": "color", "default": [0.35, 0.85, 1.0, 1.0] },
    { "id": "core", "type": "color", "default": [0.5, 0.15, 1.0, 1.0] },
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

// noise round the middle (x in turns, closing on itself after `slices`) and outward
fn haze(x: f32, y: f32, slices: f32) -> f32 {
    let c = vec2f(x * slices, y);
    let i = floor(c);
    let f = fract(c);
    let u = f * f * (3.0 - 2.0 * f);
    let x0 = i.x - slices * floor(i.x / slices);
    let x1 = (i.x + 1.0) - slices * floor((i.x + 1.0) / slices);
    return mix(mix(hash(vec2f(x0, i.y)), hash(vec2f(x1, i.y)), u.x), mix(hash(vec2f(x0, i.y + 1.0)), hash(vec2f(x1, i.y + 1.0)), u.x), u.y);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    let kick = audio * g.kick;
    let bass = audio * g.bass;
    // the kick's punch: the view opens, so every star jumps outward, and the streaks lengthen
    let r = length(p) / (1.0 + 0.3 * kick);
    // (swirl winds the streaks round the middle, as down a twisting tunnel)
    let around = atan2(p.y, p.x) / 6.2831853 + 0.5 + swirl * 0.12 * log(r + 0.03);
    let reach = stretch * (1.0 + 1.5 * kick);
    let t = g.time * speed;
    var light = vec3f(0.0);
    // ten layers of stars, each on its own slices of the way round, one star a slice
    for (var layer = 0; layer < 10; layer++) {
        let l = f32(layer);
        let slices = floor(f32(density) * (0.3 + 0.14 * l));
        let x = around * slices;
        let slice = floor(x) - slices * floor(floor(x) / slices);
        let h = vec3f(hash(vec2f(slice, l * 7.0)), hash(vec2f(slice, l * 7.0 + 1.0)), hash(vec2f(slice, l * 7.0 + 2.0)));
        // a star comes from far ahead (0) to beside the ship (1), again and again, each at its
        // own pace and its own way off the ship's path: seen from the ship it speeds up outward
        let pace = 0.25 + 0.75 * h.y;
        let near = fract(h.x * 7.3 + t * 0.35 * pace);
        let aside = 0.1 + 0.5 * h.z;
        let head = aside * near / (1.0 - near);
        // its tail is where it was a moment ago
        let before = max(near - reach * 0.22 * pace * (0.3 + near), 0.0);
        let tail = aside * before / (1.0 - before);
        let along = clamp((r - tail) / max(head - tail, 0.0001), 0.0, 1.0);
        // thin far away, thicker as it nears; a few of them big
        let width = (0.0008 + 0.0035 * near * near) * (1.0 + 2.0 * step(0.92, h.z));
        let across = (fract(x) - 0.5 - 0.5 * (h.y - 0.5)) / slices * 6.2831853 * r;
        let thin = exp(-across * across / (width * width));
        let on = step(tail, r) * step(r, head) * along * along + exp(-(r - head) * (r - head) / (width * width));
        // colored by its speed, its head white hot
        let fast = smoothstep(0.1, 0.6, near * (0.35 + 0.65 * h.y));
        let color = mix(mix(core.rgb, tint.rgb, fast) * 1.4, vec3f(1.0), 0.7 * pow(along, 8.0));
        light += color * on * thin * smoothstep(0.0, 0.12, near) * (0.5 + 1.8 * near);
    }
    light *= 1.0 + 0.6 * kick;
    // the core they come out of: a hot heart, a wide glow, and haze streaming out of it
    let lift = glow * (1.0 + 0.7 * bass + 1.2 * kick);
    let out = log(r + 0.02) - t * 0.5;
    let smoke = haze(around, out * 0.9, 30.0) + haze(around + 0.37, out * 1.6 + 5.0, 80.0);
    light += core.rgb * lift * (0.4 / (1.0 + 90.0 * r * r) + 0.3 * smoke * smoke * exp(-r * 3.5) * smoothstep(0.0, 0.1, r));
    light += mix(tint.rgb, vec3f(1.0), 0.6) * lift * exp(-r * r * 500.0);
    return vec4f(1.0 - exp(-1.6 * light), 1.0);
}
