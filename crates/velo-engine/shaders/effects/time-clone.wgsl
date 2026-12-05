/*{
  "name": "Time Clone",
  "category": "effect",
  "description": "Smaller copies of the picture, the first one now and each next one further back in time, so what moves runs from copy to copy; in a row, a ring or a grid, the lighter showing where they overlap. They swell on the kick with music up.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "history": true,
  "params": [
    { "id": "copies", "type": "float", "default": 4.0, "min": 2.0, "max": 8.0 },
    { "id": "size", "type": "float", "default": 0.25, "min": 0.1, "max": 1.0 },
    { "id": "gap", "type": "float", "default": 8.0, "min": 1.0, "max": 30.0 },
    { "id": "arrange", "type": "int", "default": 0, "names": ["Row", "Ring", "Grid"] },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// where copy i of n stands, in picture heights from the middle
fn time_clone_place(i: f32, n: f32, s: f32) -> vec2f {
    let w = s * g.aspect;
    if arrange == 1 {
        let a = 6.2831853 * i / n + g.time * 0.15;
        return vec2f(cos(a) * (0.5 * g.aspect - 0.5 * w), sin(a) * (0.5 - 0.5 * s)) * 0.9;
    }
    if arrange == 2 {
        let cols = ceil(sqrt(n));
        let rows = ceil(n / cols);
        let at = vec2f(i % cols, floor(i / cols));
        return (at - (vec2f(cols, rows) - 1.0) * 0.5) * vec2f(g.aspect / cols, 1.0 / rows);
    }
    return vec2f(mix(-0.5 * g.aspect + 0.5 * w, 0.5 * g.aspect - 0.5 * w, i / max(n - 1.0, 1.0)), 0.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    let n = floor(copies);
    let s = size * (1.0 + 0.15 * music * g.kick);
    // the last copy no further back than the frames kept
    let back = min(gap, 119.0 / max(n - 1.0, 1.0));
    var out = vec4f(0.0);
    for (var k = 0; k < 8; k++) {
        let i = f32(k);
        if i >= n {
            break;
        }
        let local = (p - time_clone_place(i, n, s)) / s / vec2f(g.aspect, 1.0) + 0.5;
        let inside = step(0.0, local.x) * step(local.x, 1.0) * step(0.0, local.y) * step(local.y, 1.0);
        // the first copy is the picture itself, sharp; the rest come from the kept frames
        var c = textureSampleLevel(src, smp, clamp(local, vec2f(0.0), vec2f(1.0)), 0.0);
        if k > 0 {
            c = past_frame(clamp(local, vec2f(0.0), vec2f(1.0)), i * back);
        }
        out = max(out, c * inside);
    }
    return out;
}
