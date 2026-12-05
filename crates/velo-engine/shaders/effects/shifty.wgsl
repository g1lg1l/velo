/*{
  "name": "Shifty",
  "category": "effect",
  "description": "The picture cut into bands, two in three of them gliding along to a new place every so many beats and wrapping round; with music up the kick shoves them further.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "bands", "type": "float", "default": 8.0, "min": 2.0, "max": 32.0 },
    { "id": "shift", "type": "float", "default": 0.25, "min": 0.0, "max": 1.0 },
    { "id": "every", "type": "float", "default": 1.0, "min": 0.25, "max": 8.0 },
    { "id": "glide", "type": "float", "default": 0.3, "min": 0.0, "max": 1.0 },
    { "id": "way", "type": "int", "default": 0, "names": ["Sideways", "Up and down"] },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn shifty_hash(p: vec2f) -> f32 {
    return fract(sin(dot(p, vec2f(12.9898, 78.233))) * 43758.5453);
}

// where band b stands after step k: a third of the bands stay put each step
fn shifty_place(b: f32, k: f32) -> f32 {
    let moves = step(0.33, shifty_hash(vec2f(b, k + 0.5)));
    return (shifty_hash(vec2f(b, k)) - 0.5) * 2.0 * moves;
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    // across the bands and along them
    let q = select(uv, uv.yx, way == 1);
    let b = floor(q.y * floor(bands));
    let t = g.beats / max(every, 0.01);
    let k = floor(t);
    // each step starts on its beat and glides for `glide` of the wait, eased in and out
    let s = smoothstep(0.0, max(glide, 0.001), fract(t));
    let push = shift * (1.0 + 2.0 * music * g.kick);
    let along = mix(shifty_place(b, k - 1.0), shifty_place(b, k), s) * push;
    let r = vec2f(fract(q.x + along), q.y);
    return textureSampleLevel(src, smp, select(r, r.yx, way == 1), 0.0);
}
