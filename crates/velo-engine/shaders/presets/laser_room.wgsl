/*{
  "name": "Laser Room",
  "category": "generator",
  "description": "Two lamps sweep fans of fine laser light through haze. Each kick tilts the fans and brightens their cores.",
  "params": [
    { "id": "beams", "type": "int", "default": 12, "min": 3, "max": 32 },
    { "id": "spread", "type": "float", "default": 0.76, "min": 0.2, "max": 1.3 },
    { "id": "speed", "type": "float", "default": 0.85, "min": 0.0, "max": 4.0 },
    { "id": "haze", "type": "float", "default": 0.65, "min": 0.0, "max": 1.5 },
    { "id": "tint", "type": "color", "default": [1.0, 0.75, 0.05, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

fn laser_room_fan(p: vec2f, side: f32, smoke: f32) -> vec3f {
    let source = vec2f(side * 0.63, -0.51);
    let offset = p - source;
    let r = max(0.0001, length(offset));
    let beat = fract(sin(floor(g.beats) * 31.7 + side) * 14679.3);
    let swing = 0.36 * sin(g.time * speed + side * 0.9) + (beat - 0.5) * 0.85 * audio * g.kick;
    let direction = -side * 0.41 + swing;
    let spacing = 2.0 * spread / f32(beams - 1);
    let angle = atan2(offset.x, offset.y + 0.000001);
    let index = clamp(round((angle - direction + spread) / spacing), 0.0, f32(beams - 1));
    let delta = angle - (direction - spread + index * spacing);
    // Compare with the closest ray only; the haze between neighbours stays soft.
    let d = abs(sin(delta)) * r;
    let forward = smoothstep(0.0, 0.24, cos(delta));
    let pixel = 2.0 / g.resolution.y;
    let width = 0.0016 + r * 0.0011;
    let core = (1.0 - smoothstep(max(0.0, width - pixel * 0.5), width + pixel, d)) * min(1.0, width * 2.0 / pixel);
    let halo = exp(-d / (0.008 + 0.01 * r));
    let cone = exp(-2.2 * pow(abs(delta) / spacing, 2.0));
    let fog = exp(-0.49 * r) * (0.70 + 0.30 * smoke);
    let hue = mix(tint.rgb, tint.brg, select(0.04, 0.81, side > 0.0));
    let flare = exp(-r * 50.0) + 0.35 * exp(-r * 12.0);
    let flash = 1.0 + 0.65 * audio * g.kick;
    let light = (core * mix(hue, vec3f(1.0), 0.36) + hue * haze * (0.72 * halo + 0.21 * cone)) * forward * fog;
    return (light + mix(hue, vec3f(1.0), 0.6) * flare) * flash;
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv * 2.0 - 1.0) * vec2f(g.aspect, 1.0);
    let t = g.time * 0.33;
    let smoke = 0.5 + 0.5 * sin(4.0 * p.y - t + 2.1 * sin(2.6 * p.x + t) + sin(5.2 * p.x - p.y));
    let back = max(abs(p.x) - 0.84, abs(p.y + 0.05) - 0.53);
    let corners = abs((abs(p.x) - 0.84) * 0.53 - (abs(p.y + 0.05) - 0.53) * 0.84);
    let frame = exp(-90.0 * abs(back)) + smoothstep(0.0, 0.04, back) * exp(-100.0 * corners);
    let room = vec3f(0.05, 0.076, 0.125) * (0.55 + haze * smoke + frame);
    return vec4f(room + laser_room_fan(p, -1.0, smoke) + laser_room_fan(p, 1.0, smoke), 1.0);
}
