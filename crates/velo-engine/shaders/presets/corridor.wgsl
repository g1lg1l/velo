/*{
  "name": "Corridor",
  "category": "generator",
  "description": "Glowing floor and ceiling tiles stream out of the dark. A different handful of panels lights up on every beat.",
  "params": [
    { "id": "speed", "type": "float", "default": 2.4, "min": 0.0, "max": 8.0 },
    { "id": "cells", "type": "float", "default": 3.0, "min": 1.0, "max": 7.0 },
    { "id": "walls", "type": "bool", "default": true },
    { "id": "tint", "type": "color", "default": [0.19, 0.65, 1.0, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

fn corridor_hash(cell: vec2f, beat: f32) -> f32 {
    let v = fract(vec3f(cell.xyx + vec3f(19.0, beat * 0.73, 41.0)) * vec3f(0.1031, 0.1137, 0.1379));
    let h = v + dot(v, v.yzx + 33.3);
    return fract((h.x + h.y) * h.z);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv * 2.0 - 1.0) * vec2f(g.aspect, 1.0);
    let eye = vec2f(0.19 * sin(g.time * speed * 0.21), 0.04);
    let ray = p + vec2f(0.055 * sin(g.time * speed * 0.26), -0.025);
    let safe = max(abs(ray), vec2f(0.0001));
    let hit = (vec2f(1.95, 1.0) - sign(ray) * eye) / safe;
    let side = walls && hit.x < hit.y;
    let depth = select(hit.y, hit.x, side);
    let at = eye + ray * depth;
    let across = select(at.x, at.y, side);
    let coord = vec2f(across, depth + g.time * speed) * cells;
    let cell = floor(coord);
    let d = abs(fract(coord + 0.5) - 0.5);
    // Distant rows eventually fit in one pixel. Fade their edges into the tile color.
    let footprint = max(fwidth(coord), vec2f(0.0001));
    let ink = (1.0 - smoothstep(vec2f(0.004), 0.016 + footprint * 0.7, d)) * min(vec2f(1.0), 0.031 / footprint);
    let halo = exp(-d * 18.0);
    let grid = max(ink.x, ink.y) + 0.34 * max(halo.x, halo.y);
    let face = select(sign(ray.y), 3.0 * sign(ray.x), side);
    let seed = cell + vec2f(face * 103.0, 0.0);
    let pulse = max(exp(-3.2 * g.beat_phase), g.kick);
    let panel = smoothstep(0.80, 0.97, corridor_hash(seed, floor(g.beats))) * pulse * audio;
    let hue = mix(tint.rgb, tint.brg, select(0.03, 0.58, face < 0.0));
    let tile = 0.17 + 0.12 * corridor_hash(seed, 0.0);
    let light = hue * (tile + grid * 0.88) + mix(hue, vec3f(1.0), 0.48) * panel * (0.35 + 0.7 * g.kick);
    return vec4f(light * exp(-0.17 * depth), 1.0);
}
