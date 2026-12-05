/*{
  "name": "RGB Delay",
  "category": "effect",
  "description": "One color now and the other two lagging behind, so anything that moves trails red, green and blue fringes while what stands still stays whole; with music up each kick snaps them together.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "buffers": [{ "id": "late" }, { "id": "later" }],
  "params": [
    { "id": "lag", "type": "float", "default": 0.4, "min": 0.0, "max": 1.0 },
    { "id": "spread", "type": "float", "default": 0.5, "min": 0.0, "max": 1.0 },
    { "id": "now", "type": "int", "default": 0, "names": ["Red", "Green", "Blue"] },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// each lagging copy eases towards the picture: lag 1 lags about half a second, and the
// second copy `spread` times longer again, whatever the frame rate
// (a kick shortens the lag rather than jumping by a share a frame, so it's as quick at any
// frame rate)
fn rgb_delay_follow(last: vec4f, now: vec4f, seconds: f32) -> vec4f {
    let k = 1.0 - exp(-g.delta / max(seconds * (1.0 - 0.95 * music * g.kick), 0.001));
    return mix(last, now, k);
}

fn buffer_late(uv: vec2f, px: vec2f) -> vec4f {
    return rgb_delay_follow(textureSampleLevel(late, smp, uv, 0.0), textureSampleLevel(src, smp, uv, 0.0), lag * 0.5);
}

fn buffer_later(uv: vec2f, px: vec2f) -> vec4f {
    return rgb_delay_follow(textureSampleLevel(later, smp, uv, 0.0), textureSampleLevel(src, smp, uv, 0.0), lag * 0.5 * (1.0 + 3.0 * spread));
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let a = textureSample(src, smp, uv);
    let b = textureSample(late, smp, uv);
    let c = textureSample(later, smp, uv);
    var rgb = vec3f(a.r, b.g, c.b);
    if now == 1 {
        rgb = vec3f(c.r, a.g, b.b);
    } else if now == 2 {
        rgb = vec3f(b.r, c.g, a.b);
    }
    return vec4f(rgb, max(a.a, max(b.a, c.a)));
}
