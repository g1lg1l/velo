/*{
  "name": "Iris",
  "category": "effect",
  "description": "The picture seen only through a shape in the middle, nothing round it: every so many beats the shape snaps smaller and opens again, and with music up every kick snaps it.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "size", "type": "float", "default": 0.4, "min": 0.0, "max": 1.0 },
    { "id": "shape", "type": "int", "default": 0, "names": ["Circle", "Diamond", "Square", "Hexagon", "Slot"] },
    { "id": "every", "type": "float", "default": 1.0, "min": 0.25, "max": 4.0 },
    { "id": "snap", "type": "float", "default": 0.4, "min": 0.0, "max": 1.0 },
    { "id": "edge", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// how far p lies out in each shape, scaled so they look about the same size at the same radius
fn iris_reach(p: vec2f) -> f32 {
    let a = abs(p);
    switch shape {
        case 1: { return (a.x + a.y) * 0.75; }
        case 2: { return max(a.x, a.y) * 1.1; }
        case 3: { return max(a.x * 0.866 + a.y * 0.5, a.y) * 1.05; }
        case 4: { return max(a.x * 0.45, a.y * 1.6); }
        default: { return length(p); }
    }
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let c = textureSample(src, smp, uv);
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    // snapped shut on the beat, then opening over half a beat
    let since = fract(g.beats / max(every, 0.01)) * every;
    let hit = max(exp(-6.0 * since), music * g.kick);
    // `size` 1 reaches the corners, whatever the shape
    let r = size * iris_reach(vec2f(g.aspect, 1.0) * 0.5) * (1.0 - snap * hit);
    let d = iris_reach(p);
    let pixel = 1.0 / g.resolution.y;
    let inside = (1.0 - smoothstep(r - pixel, r + pixel, d)) * step(0.0001, r);
    // a thin bright rim round the opening
    let rim = edge * (1.0 - smoothstep(0.0, pixel * 2.5, abs(d - r))) * step(0.001, r);
    return c * inside + vec4f(vec3f(rim), rim) * (1.0 - inside * c.a);
}
