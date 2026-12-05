/*{
  "name": "Stripes",
  "category": "generator",
  "description": "Coral and blue foil ribbons roll through a bank of light, bending with the bass and slipping sideways on each beat",
  "params": [
    { "id": "count", "type": "float", "default": 5.5, "min": 2.0, "max": 60.0 },
    { "id": "angle", "type": "float", "default": 0.1, "min": 0.0, "max": 1.0 },
    { "id": "speed", "type": "float", "default": 0.28, "min": -2.0, "max": 2.0 },
    { "id": "wobble", "type": "float", "default": 1.0, "min": 0.0, "max": 2.0 },
    { "id": "softness", "type": "float", "default": 0.14, "min": 0.0, "max": 1.0 },
    { "id": "color_a", "type": "color", "default": [0.055, 0.43, 0.94, 1.0] },
    { "id": "color_b", "type": "color", "default": [1.0, 0.31, 0.105, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    let axis = vec2f(cos(angle * 6.2831853), sin(angle * 6.2831853));
    let x = dot(p, axis);
    let y = dot(p, vec2f(-axis.y, axis.x));
    let t = g.time * speed;
    let beat = floor(g.beats) + smoothstep(0.0, 0.18, g.beat_phase);
    let bend = wobble * (1.0 + 0.38 * audio * g.bass);
    let wave = y * 4.7 + 0.8 * sin(x * 3.1 - t) + t;
    let field = count * (x + bend * (0.18 * sin(wave) + 0.055 * sin(y * 8.0 - t))) - t - 0.37 * audio * beat;
    let lane = floor(field);
    let across = fract(field) - 0.5;
    let twist = sin(y * 4.1 + lane * 0.48 - t * 1.2);
    let span = 0.13 + 0.3 * abs(twist);
    let edge = abs(across) - span;
    let aa = max(fwidth(field) * 0.5, 0.0001) + softness * 0.018;
    let cover = 1.0 - smoothstep(-aa, aa, edge);
    let foil = select(color_a.rgb, color_b.rgb, fract(lane * 0.5) < 0.25);
    let u = clamp(across / span, -1.0, 1.0);
    let crown = sqrt(max(0.0, 1.0 - u * u));
    let n = vec2f(u, crown);
    let light_angle = 0.75 * sin(wave) + twist * 0.5;
    let spec = pow(max(dot(n, vec2f(sin(light_angle), cos(light_angle))), 0.0), 52.0);
    let lamp = 0.5 + 0.5 * cos(y * 5.0 + lane * 0.39 - t);
    let rim = exp(-abs(edge) / (0.014 + aa));
    let body = foil * max(0.035, 0.16 + 0.75 * crown * lamp + 0.32 * u * twist)
             + mix(foil, vec3f(1.0), 0.55) * spec * (0.15 + 0.8 * lamp);
    let spill = foil * (0.004 + 0.12 * lamp * exp(-max(edge, 0.0) * 23.0));
    return vec4f(mix(spill, body, cover) + foil * rim * (0.32 + audio * g.kick * 0.5), 1.0);
}
