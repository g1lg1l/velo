/*{
  "name": "Tilt Shift",
  "category": "effect",
  "description": "A miniature: one band across the picture sharp and the rest ever more blurred, bright spots opening into soft discs, the colors boosted like a toy's; the band breathes with the bass.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "buffers": [{ "id": "small", "scale": 0.5 }, { "id": "soft", "scale": 0.5 }],
  "params": [
    { "id": "center", "type": "float", "default": 0.55, "min": 0.0, "max": 1.0 },
    { "id": "width", "type": "float", "default": 0.15, "min": 0.0, "max": 1.0 },
    { "id": "blur", "type": "float", "default": 0.015, "min": 0.0, "max": 0.05 },
    { "id": "saturate", "type": "float", "default": 0.4, "min": 0.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn tilt_shift_toy(c: vec4f) -> vec4f {
    let gray = dot(c.rgb, vec3f(0.2126, 0.7152, 0.0722));
    return vec4f(max(mix(vec3f(gray), c.rgb, 1.0 + saturate), vec3f(0.0)), c.a);
}

// the blur's radius in heights: none in the band, growing the further out of it
fn tilt_shift_radius(y: f32) -> f32 {
    let half_band = 0.5 * width + 0.08 * music * g.bass;
    return blur * min(max(abs(y - center) - half_band, 0.0) * 4.0, 1.5);
}

// the picture at half size, one tap between four pixels averaging them, so the disc's taps
// never step over a thin line
fn buffer_small(uv: vec2f, px: vec2f) -> vec4f {
    return textureSampleLevel(src, smp, uv, 0.0);
}

// the blurred picture at half size: 48 taps on a golden-angle disc, turned per pixel so the
// gaps between taps turn to fine grain; bright taps weigh far more, so highlights open into discs
fn buffer_soft(uv: vec2f, px: vec2f) -> vec4f {
    let r = tilt_shift_radius(uv.y);
    if r * g.resolution.y < 0.5 {
        return textureSampleLevel(src, smp, uv, 0.0);
    }
    let cell = floor(uv * g.resolution * 0.5);
    let turn = fract(52.9829189 * fract(dot(cell, vec2f(0.06711056, 0.00583715)))) * 6.2831853;
    var sum = vec4f(0.0);
    var total = 0.0;
    for (var i = 0; i < 48; i++) {
        let k = (f32(i) + 0.5) / 48.0;
        let a = f32(i) * 2.39996323 + turn;
        let o = vec2f(cos(a), sin(a)) * sqrt(k) * r / vec2f(g.aspect, 1.0);
        let c = textureSampleLevel(small, smp, uv + o, 0.0);
        let l = dot(c.rgb, vec3f(0.2126, 0.7152, 0.0722));
        let w = 1.0 + 8.0 * l * l * l * l;
        sum += c * w;
        total += w;
    }
    return sum / total;
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    // sharp in the band, the half-size blur once it is a couple of pixels wide
    let r = tilt_shift_radius(uv.y) * g.resolution.y;
    let c = mix(textureSample(src, smp, uv), textureSample(soft, smp, uv), smoothstep(0.5, 2.5, r));
    return tilt_shift_toy(c);
}
