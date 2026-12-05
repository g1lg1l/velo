/*{
  "name": "Traces",
  "category": "generator",
  "description": "Violet circuit traces grow from etched dies and fork into plated contacts as amber signals race down the branches on each beat",
  "params": [
    { "id": "style", "type": "int", "default": 0, "names": ["Lines", "Boxes"] },
    { "id": "lines", "type": "int", "default": 20, "min": 1, "max": 48 },
    { "id": "rate", "type": "float", "default": 0.5, "min": 0.05, "max": 4.0 },
    { "id": "reach", "type": "float", "default": 0.8, "min": 0.1, "max": 1.0 },
    { "id": "wiggle", "type": "float", "default": 0.55, "min": 0.0, "max": 1.0 },
    { "id": "width", "type": "float", "default": 1.4, "min": 0.2, "max": 4.0 },
    { "id": "glow", "type": "float", "default": 0.95, "min": 0.0, "max": 2.0 },
    { "id": "tint", "type": "color", "default": [0.41, 0.34, 1.0, 1.0] },
    { "id": "color_b", "type": "color", "default": [1.0, 0.64, 0.15, 1.0] },
    { "id": "background", "type": "color", "default": [0.009, 0.009, 0.023, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let v = (uv - 0.5) * vec2f(g.aspect, 1.0);
    let t = g.time * rate;
    let board = vec2f(0.96 * v.x + 0.28 * v.y, -0.28 * v.x + 0.96 * v.y) * 1.28 + vec2f(0.33 + 0.033 * t, 0.60 - 0.019 * t);
    let tile = floor(board);
    let p = fract(board) - 0.5;
    let seed = fract(dot(tile, vec2f(0.618, 0.414)));
    let horizontal = abs(p.x) > abs(p.y);
    let x = max(abs(p.x), abs(p.y));
    let y = min(abs(p.x), abs(p.y));
    let side = select(0.0, 2.0, horizontal) + select(0.0, 1.0, p.x * p.y < 0.0);
    let tracks = ceil(sqrt(f32(lines)) * 1.36);
    let pitch = 0.13 / tracks;
    let bend = 0.245 + 0.04 * wiggle * sin(side * 3.8 + seed * 8.0);
    // Invert the fan-out to find the nearest pin in its straight, diagonal or outer run.
    let pin = min(y, max(y / 2.7, (y - x + bend) * 0.5));
    let lane = floor(pin / pitch);
    let origin = (lane + 0.5) * pitch;
    let fan = clamp(x - bend + origin, 0.0, 1.7 * origin);
    let offset = y - origin - fan;
    let route = fract(lane * 0.618 + seed + side * 0.321);
    let linked = fract(lane / 3.0) > 0.6;
    let end = select(0.22 + reach * (0.17 + 0.15 * route), 0.54, linked);
    let fork = min(end - 0.045, bend + origin + 0.022);
    let branch = min(max(x - fork, 0.0), 0.97 * pitch);
    let spur = min(end, 0.22 + reach * 0.26) - 0.023 - 0.016 * route;
    let d_main = length(vec2f(max(0.0, x - end), offset));
    let d_spur = length(vec2f(max(fork - x, max(x - spur, 0.0)), offset - branch));
    let d = min(d_main, d_spur);
    let hole = select(vec2f(x - end, offset), vec2f(x - spur, offset - branch), linked);
    let via = select(length(hole), max(abs(hole.x), abs(hole.y)), style == 1);
    let aa = 1.28 / g.resolution.y;
    let w = min(0.19 * pitch, 0.0016 * width);
    let track = 1.0 - smoothstep(w, w + aa, d);
    let plating = 1.0 - smoothstep(w * 0.55, w * 0.55 + aa, abs(via - 0.33 * pitch));
    let phase = fract(t * 0.21 + route);
    let growth = mix(0.13, end + 0.023, smoothstep(0.0, 0.37, phase));
    let draw = (1.0 - smoothstep(growth, growth + aa, x)) * (1.0 - smoothstep(0.83, 1.0, phase));
    let visible = draw * select(0.0, 1.0, lane < tracks);
    let distance = x - 0.135 + fan * 0.414 + select(0.0, branch * 0.414, d_spur < d_main);
    let leap = audio * (floor(g.beats) + smoothstep(0.0, 0.22, g.beat_phase)) * 0.23;
    let behind = fract(t * 0.83 + leap + route - distance * 2.8);
    let pulse = exp(-behind * 10.0) * (1.0 + audio * g.kick);
    let copper = max(track, plating);
    let spill = exp(-d / (w + 0.007)) * glow;
    let substrate = select(0.0, 0.19 * copper, linked && lane < tracks);
    var col = background.rgb + tint.rgb * substrate + visible * (tint.rgb * (0.53 * copper + 0.24 * spill) + color_b.rgb * pulse * (1.55 * copper + 0.70 * spill));

    // The bond pads and die share the pin pitch, so every trace meets a visible terminal.
    let pads = (1.0 - smoothstep(0.17 * pitch, 0.17 * pitch + aa, abs(y - origin))) * (1.0 - smoothstep(0.011, 0.011 + aa, abs(x - 0.143))) * select(0.0, 1.0, lane < tracks);
    let bevel = exp(-abs(x - 0.13) / (0.0015 + aa)) + 0.5 * exp(-abs(x - 0.111) / (0.001 + aa));
    let die = max(x, (abs(p.x) + abs(p.y)) * 0.61);
    let cell = fract((p + 0.12) * 38.0) - 0.5;
    let gates = smoothstep(0.08, 0.32, min(abs(cell.x), abs(cell.y))) * (1.0 - smoothstep(0.075, 0.08, die));
    let load = 0.5 + 0.5 * cos(floor((p.x + 0.12) * 38.0) * 0.9 - t * 2.7 + seed * 8.0);
    let die_color = tint.rgb * (0.046 + 0.45 * bevel + 0.33 * gates) + color_b.rgb * gates * load * load;
    col = mix(col, die_color, 1.0 - smoothstep(0.13, 0.13 + aa, x));
    col += pads * mix(tint.rgb, color_b.rgb, min(1.0, pulse * 0.72)) * 0.8;
    return vec4f(col, 1.0);
}
