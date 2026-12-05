/*{
  "name": "Thermal",
  "category": "effect",
  "description": "A heat camera: the picture's brightness as its temperature, what moves running warmer, through an iron, rainbow or white-hot palette, soft and a little noisy; with music up the bass heats it.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "buffers": [{ "id": "heat", "scale": 0.25 }],
  "params": [
    { "id": "palette", "type": "int", "default": 0, "names": ["Iron", "Rainbow", "White Hot"] },
    { "id": "gain", "type": "float", "default": 1.0, "min": 0.2, "max": 3.0 },
    { "id": "motion", "type": "float", "default": 0.4, "min": 0.0, "max": 1.0 },
    { "id": "soft", "type": "float", "default": 0.6, "min": 0.0, "max": 1.0 },
    { "id": "noise", "type": "float", "default": 0.3, "min": 0.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn thermal_luma(c: vec4f) -> f32 {
    // under its opacity: the picture comes premultiplied
    return dot(c.rgb, vec3f(0.2126, 0.7152, 0.0722)) / max(c.a, 0.001);
}

// At a quarter size: in x the brightness of the 4 x 4 pixels under it, which drawn back at full
// size is the soft picture a heat camera sees; in y how much it changed lately, heat that comes
// at once and cools over about half a second; in w 1 once drawn, so the first frame isn't all
// change
fn buffer_heat(uv: vec2f, px: vec2f) -> vec4f {
    let t = 1.0 / vec2f(textureDimensions(heat));
    // four taps between pixels, a quarter of a texel off its middle, read the 4 x 4 of them
    var c = vec4f(0.0);
    for (var i = 0; i < 4; i++) {
        c += textureSampleLevel(src, smp, uv + (vec2f(f32(i % 2), f32(i / 2)) - 0.5) * 0.5 * t, 0.0);
    }
    let l = thermal_luma(c * 0.25);
    let last = textureSampleLevel(heat, smp, uv, 0.0);
    let moved = max(min(abs(l - last.x) * 8.0, 1.0) * last.w, last.y * exp(-g.delta / 0.4));
    return vec4f(l, moved, 0.0, 1.0);
}

// six stops, black to hottest, evenly spaced
fn thermal_palette(t: f32) -> vec3f {
    if palette == 2 {
        return vec3f(pow(t, 0.8));
    }
    var stops = array<vec3f, 6>(vec3f(0.0), vec3f(0.15, 0.0, 0.45), vec3f(0.6, 0.0, 0.55), vec3f(0.92, 0.25, 0.1), vec3f(1.0, 0.65, 0.0), vec3f(1.0, 1.0, 0.85));
    if palette == 1 {
        stops = array<vec3f, 6>(vec3f(0.0), vec3f(0.1, 0.0, 0.75), vec3f(0.0, 0.65, 0.95), vec3f(0.1, 0.9, 0.15), vec3f(1.0, 0.85, 0.0), vec3f(1.0, 0.1, 0.0));
    }
    let x = t * 5.0;
    let i = min(i32(x), 4);
    return mix(stops[i], stops[i + 1], x - f32(i));
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let c = textureSample(src, smp, uv);
    let h = textureSample(heat, smp, uv);
    var t = mix(thermal_luma(c), h.x, soft);
    // what moves runs warm against the still room around it
    t = mix(t, 0.55 + 0.45 * t, motion * h.y);
    let bass = music * g.bass;
    t = t * gain * (1.0 + 0.5 * bass) + 0.15 * bass;
    // the sensor's grain, new every frame
    t += noise * 0.15 * (fract(sin(dot(px + fract(g.time * 7.13) * 397.0, vec2f(12.9898, 78.233))) * 43758.5453) - 0.5);
    return vec4f(thermal_palette(clamp(t, 0.0, 1.0)) * c.a, c.a);
}
