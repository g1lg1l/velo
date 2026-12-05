/*{
  "name": "Bump",
  "category": "effect",
  "description": "A punch in on the beat: every so many beats the picture leaps closer, a little turned, and settles back; with music up every kick punches too.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "punch", "type": "float", "default": 0.25, "min": 0.0, "max": 1.0 },
    { "id": "every", "type": "float", "default": 1.0, "min": 0.25, "max": 4.0 },
    { "id": "decay", "type": "float", "default": 0.3, "min": 0.02, "max": 1.0 },
    { "id": "turn", "type": "float", "default": 0.0, "min": -1.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// every and decay are in beats: the hit lands on each `every`th beat and has all but settled
// `decay` beats later

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let since = fract(g.beats / max(every, 0.01)) * every;
    // never shorter than a frame, or the frame after the beat would already miss it
    let hit = max(exp(-4.0 * since / max(decay, g.delta * g.bpm / 60.0)), music * g.kick);
    let zoom = 1.0 + 1.5 * punch * hit;
    // `turn` 1 is a twelfth of a turn at the top of the hit
    let a = turn * 0.5236 * hit;
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0) / zoom;
    let q = vec2f(p.x * cos(a) - p.y * sin(a), p.x * sin(a) + p.y * cos(a)) / vec2f(g.aspect, 1.0) + 0.5;
    // a turn can reach past the edges: there the picture is mirrored
    let m = 1.0 - abs(1.0 - fract(q * 0.5) * 2.0);
    return textureSampleLevel(src, smp, m, 0.0);
}
