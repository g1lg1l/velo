/*{
  "name": "Radar",
  "category": "generator",
  "description": "A sea-green sweep picks out contour lines on a phosphor chart, with amber echoes that flare on the kick and linger behind the beam",
  "params": [
    { "id": "speed", "type": "float", "default": 0.157, "min": -2.0, "max": 2.0 },
    { "id": "rings", "type": "int", "default": 5, "min": 1, "max": 10 },
    { "id": "contacts", "type": "int", "default": 12, "min": 0, "max": 24 },
    { "id": "afterglow", "type": "float", "default": 0.64, "min": 0.05, "max": 1.0 },
    { "id": "size", "type": "float", "default": 0.79, "min": 0.1, "max": 1.0 },
    { "id": "tint", "type": "color", "default": [0.14, 0.92, 0.73, 1.0] },
    { "id": "color_b", "type": "color", "default": [1.0, 0.58, 0.19, 1.0] },
    { "id": "background", "type": "color", "default": [0.005, 0.019, 0.024, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv - vec2f(0.44, 0.54)) * vec2f(g.aspect, 1.0) / size;
    let r = length(p);
    let tau = 6.2831853;
    let bearing = atan2(p.y, p.x) / tau;
    let sweep = g.time * speed - 0.18;
    let direction = select(1.0, -1.0, speed < 0.0);
    let age = fract((sweep - bearing) * direction);
    let aa = 1.0 / (size * g.resolution.y);
    let trail = exp(-age * 5.0 / afterglow);
    let beam_dist = min(age, 1.0 - age) * tau * r;
    let beam = exp(-beam_dist / (0.002 + aa)) + 0.35 * exp(-beam_dist * 65.0);
    let scope = 1.0 - smoothstep(0.98, 1.0, r);
    let n = f32(rings);
    let range = abs(fract(r * n + 0.5) - 0.5) / n;
    let ring = 1.0 - smoothstep(0.001, 0.001 + aa, range);
    let ticks = abs(fract(bearing * 120.0 + 0.5) - 0.5);
    let major = abs(fract(bearing * 24.0 + 0.5) - 0.5) < 0.07;
    let ticks_band = 1.0 - smoothstep(0.001, aa + 0.001, abs(r - 1.0) - select(0.009, 0.024, major));
    let inner_scale = (1.0 - smoothstep(0.004, 0.004 + aa, abs(r - 0.6))) * (1.0 - smoothstep(0.08, 0.14, ticks));
    let bezel = ticks_band * (1.0 - smoothstep(0.09, 0.12 + aa * 16.0, ticks));
    let grid = abs(fract(p * 4.0 + 0.5) - 0.5);
    let crosses = (1.0 - smoothstep(0.005, 0.005 + aa * 4.0, min(grid.x, grid.y))) * (1.0 - smoothstep(0.05, 0.07, max(grid.x, grid.y)));

    // The survey contours stay on the glass between passes of the sweep.
    let bend = sin(p.y * 5.1 + 1.4 * cos(p.x * 4.0));
    let land = sin(p.x * 7.4 + bend * 2.1) + 0.54 * cos(p.y * 6.6 - 1.7 * bend) + 0.21 * sin(p.x * 16.0 + p.y * 10.0);
    let contour = abs(fract(land * 2.0 + 0.5) - 0.5);
    let iso = 1.0 - smoothstep(0.02, 0.02 + max(fwidth(land), 0.008) * 1.5, contour);
    let coast = smoothstep(-0.2, 0.25, land) * (0.17 + 0.83 * iso);
    let grit = fract(52.9829 * fract(dot(floor(px), vec2f(0.06711, 0.00584))));
    var green = 0.09 * crosses + 0.32 * inner_scale + 0.61 * bezel + 0.27 * exp(-abs(r - 0.973) / (aa + 0.001));
    green += coast * (0.19 + 0.78 * trail * scope) + scope * (0.29 * ring + trail * (0.15 + 0.13 * grit) + beam * 0.9);
    green += 0.74 * exp(-abs(r - 0.018) / (aa + 0.001));
    green += grit * (0.015 + 0.025 * audio * g.hat);

    // One return per angular sector bounds the work even at the maximum contact count.
    let sectors = f32(max(contacts, 1));
    let sector = floor(fract(bearing) * sectors);
    let drift = 0.12 * sin(g.time * 0.24 + sector * 1.81);
    let way = (sector + 0.5 + drift) / sectors;
    let radius = 0.28 + 0.62 * fract(0.17 + sector * 0.618034);
    let delta = p - radius * vec2f(cos(tau * way), sin(tau * way));
    let d = length(delta);
    let echo = exp(-fract((sweep - way) * direction) * 2.6 / afterglow);
    let hit = audio * g.kick * (0.35 + 0.65 * fract(sector * 0.75488 + 0.23));
    let blip = (0.12 + echo + hit) * (1.3 * exp(-d / (0.006 + aa)) + 0.44 * exp(-d * 41.0));
    let ripple = (echo + hit) * exp(-abs(d - 0.017 - 0.036 * (1.0 - min(1.0, echo + hit))) / (0.002 + aa));
    let col = background.rgb + tint.rgb * green + color_b.rgb * select(0.0, blip + 0.65 * ripple, contacts > 0);
    return vec4f(col, 1.0);
}
