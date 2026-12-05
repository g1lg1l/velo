/*{
  "name": "Droste",
  "category": "effect",
  "description": "The picture inside itself without end, a ring of it within each ring, zooming through the levels and with spiral twisting round like an Escher print; the kick pushes the zoom on.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "scale", "type": "float", "default": 0.5, "min": 0.1, "max": 0.9 },
    { "id": "speed", "type": "float", "default": 0.25, "min": -2.0, "max": 2.0 },
    { "id": "spiral", "type": "int", "default": 0, "min": -3, "max": 3 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// One level is the ring between radius 0.5 * scale and 0.5 (in heights, from the centre). In
// log-polar space that ring is a band `period` wide, repeated inwards and outwards.

// the picture at a log radius (0 at the ring's outer edge) and an angle
fn droste_at(lr: f32, a: f32) -> vec4f {
    let q = vec2f(cos(a), sin(a)) * 0.5 * exp(lr);
    return textureSampleLevel(src, smp, q / vec2f(g.aspect, 1.0) + 0.5, 0.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    let period = -log(scale);
    let lr = log(max(length(p), 1e-6) / 0.5);
    let a = atan2(p.y, p.x);
    // the spiral multiplies (lr, a) as a complex number: once round the centre then lands
    // `spiral` levels further in, so the picture meets itself with no seam
    let c = f32(spiral) * period / 6.2831853;
    let zoom = (g.time * speed + 0.4 * music * g.kick) * period;
    let lw = lr + a * c - zoom;
    let aw = a - lr * c;
    // folded into one level, -period..0
    let m = (fract(lw / period) - 1.0) * period;
    // near the outer edge, cross into what the next level shows there, so the levels meet softly
    let seam = smoothstep(-0.12 * period, 0.0, m);
    return mix(droste_at(m, aw), droste_at(m - period, aw), seam);
}
