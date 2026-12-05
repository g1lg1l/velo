/*{
  "name": "Liquid Chrome",
  "category": "generator",
  "description": "A skin of liquid metal filling the picture, folding and flowing, mirroring a studio: a white horizon between a blue sky and a warm floor, and long boxes of light; the bass speeds the flow and swells a dome in the middle, the kick deepens the waves and flashes the lights",
  "params": [
    { "id": "scale", "type": "float", "default": 1.0, "min": 0.3, "max": 3.0 },
    { "id": "flow", "type": "float", "default": 0.6, "min": 0.0, "max": 1.0 },
    { "id": "relief", "type": "float", "default": 0.5, "min": 0.0, "max": 1.5 },
    { "id": "speed", "type": "float", "default": 0.3, "min": 0.0, "max": 2.0 },
    { "id": "tint", "type": "color", "default": [0.94, 0.96, 1.0, 1.0] },
    { "id": "sky", "type": "color", "default": [0.12, 0.42, 1.0, 1.0] },
    { "id": "glow", "type": "color", "default": [1.0, 0.45, 0.1, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

// how high the metal stands at p: a few waves, each pushing the next ones aside, so it folds
// like a liquid; all sines, so its slope is smooth however close you look
fn metal(p0: vec2f, t: f32) -> f32 {
    var p = p0;
    let bend = flow * (1.0 + 0.4 * audio * g.bass);
    for (var i = 1; i < 6; i++) {
        let f = f32(i);
        p += bend * 0.5 / f * vec2f(sin(f * 1.5 * p.y + t * (0.7 + 0.13 * f) + 1.7 * f), cos(f * 1.3 * p.x - t * (0.5 + 0.17 * f) + 2.3 * f));
    }
    // the bass swells a dome in the middle
    return 0.5 * (sin(1.4 * p.x + 0.3 * t) + cos(1.4 * p.y - 0.2 * t)) + 0.2 * sin(2.6 * (p.x + p.y) + 0.4 * t) + 0.8 * audio * g.bass * exp(-0.5 * dot(p0, p0));
}

// the studio the metal mirrors, by how high the mirrored ray points. From the floor up: black,
// a long box of light, black warming toward a white horizon, the sky's color deepening to
// black, a wide white box and a thin strip near the top, with two more thin strips on the way: each edge a line drawn on the metal
fn studio(d: vec3f, flash: f32) -> vec3f {
    let y = d.y;
    let ground = glow.rgb * (1.6 * exp(7.5 * y) + 0.02) + vec3f(0.5, 0.56, 0.66) * smoothstep(0.075, 0.06, abs(y + 0.52)) * smoothstep(1.0, 0.4, abs(d.x - 0.2));
    let above = mix(vec3f(1.0), sky.rgb, smoothstep(0.0, 0.2, y)) * (0.1 + 0.9 * smoothstep(0.5, 0.05, y));
    var col = mix(ground, above, smoothstep(-0.012, 0.012, y)) + vec3f(1.5) * exp(-1200.0 * y * y);
    let boxes = smoothstep(0.115, 0.1, abs(y - 0.55)) * smoothstep(1.0, 0.5, abs(d.x + 0.15)) + 0.8 * smoothstep(0.025, 0.018, abs(y - 0.84)) * smoothstep(0.7, 0.3, abs(d.x - 0.3)) + 0.5 * smoothstep(0.014, 0.008, abs(y - 0.3)) * smoothstep(0.8, 0.3, abs(d.x - 0.1)) + 0.4 * smoothstep(0.016, 0.01, abs(y + 0.26)) * smoothstep(0.8, 0.3, abs(d.x + 0.2));
    return col + vec3f(1.9, 1.95, 2.0) * boxes * flash;
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let q = (uv - 0.5) * vec2f(g.aspect, -1.0);
    let t = g.time * speed + 0.35 * audio * g.bass_time;
    let p = q * 3.2 / scale;
    // the slope from three heights a little apart
    let e = 0.004;
    let h = metal(p, t);
    let slope = vec2f(metal(p + vec2f(e, 0.0), t) - h, metal(p + vec2f(0.0, e), t) - h) / e;
    let deep = relief * (1.0 + 0.5 * audio * g.kick);
    let n = normalize(vec3f(-slope * deep, -1.0));
    // seen from in front, a little from above, so the flat parts mirror the horizon and the sky
    let rd = normalize(vec3f(q * 0.6, 1.0));
    let m = reflect(rd, n);
    let up = vec3f(m.x, 0.94 * m.y - 0.34 * m.z, 0.34 * m.y + 0.94 * m.z);
    let flash = 1.0 + 0.8 * audio * g.kick;
    var col = tint.rgb * studio(up, flash);
    // a white sun in the sky, and the hollows a little darker
    col += vec3f(4.0) * flash * pow(max(dot(m, normalize(vec3f(-0.35, 0.55, -0.75))), 0.0), 220.0);
    col *= 0.72 + 0.28 * smoothstep(-1.0, 0.6, h);
    // a grain under what the eye sees, so the dark gradients don't band on an 8-bit screen
    let n2 = bitcast<vec2u>(vec2i(px));
    var k = (n2.x * 1597334677u) ^ (n2.y * 3812015801u);
    k = (k ^ (k >> 16u)) * 2246822519u;
    col = 1.0 - exp(-1.25 * col);
    return vec4f(col + (f32(k >> 8u) / 16777216.0 - 0.5) / 255.0, 1.0);
}
