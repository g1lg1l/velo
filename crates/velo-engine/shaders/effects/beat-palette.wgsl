/*{
  "name": "Beat Palette",
  "category": "effect",
  "description": "The picture recolored by its brightness from a neon palette that changes every so many beats, black kept black; with music up the kick flares the colors.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "every", "type": "float", "default": 2.0, "min": 0.25, "max": 16.0 },
    { "id": "bands", "type": "float", "default": 1.0, "min": 0.25, "max": 4.0 },
    { "id": "fade", "type": "float", "default": 0.15, "min": 0.0, "max": 1.0 },
    { "id": "keep", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn beat_palette_hash(x: f32) -> f32 {
    return fract(sin(x * 91.3458 + 47.123) * 43758.5453);
}

// palette k as a cosine palette: saturated, each channel on its own phase
fn beat_palette_at(l: f32, k: f32) -> vec3f {
    let phase = vec3f(beat_palette_hash(k), beat_palette_hash(k + 1.7), beat_palette_hash(k + 3.1));
    let spread = 0.6 + 0.8 * beat_palette_hash(k + 5.3);
    return 0.5 + 0.5 * cos(6.2831853 * (l * bands * spread + phase));
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let c = textureSample(src, smp, uv);
    // the color as it is under its opacity: the picture comes premultiplied
    let l = dot(c.rgb / max(c.a, 0.0001), vec3f(0.2126, 0.7152, 0.0722));
    let t = g.beats / max(every, 0.01);
    let k = floor(t);
    let s = smoothstep(0.0, max(fade, 0.001), fract(t));
    var col = mix(beat_palette_at(l, k - 1.0), beat_palette_at(l, k), s);
    // as bright as the picture was, so its dark stays dark
    col *= smoothstep(0.0, 0.6, l) * (1.0 + 0.6 * music * g.kick);
    return vec4f(mix(col * c.a, c.rgb, keep), c.a);
}
