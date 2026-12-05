/*{
  "name": "Tunnel Wrap",
  "category": "effect",
  "description": "The picture on the walls of a round tunnel rushing towards you, dark in the distance, once round or in mirrored copies, twisting as it comes; the kick and the bass drive it forward.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "segments", "type": "int", "default": 2, "min": 1, "max": 12 },
    { "id": "speed", "type": "float", "default": 0.4, "min": -2.0, "max": 2.0 },
    { "id": "twist", "type": "float", "default": 0.0, "min": -1.0, "max": 1.0 },
    { "id": "fog", "type": "float", "default": 0.5, "min": 0.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    let r = max(length(p), 1e-4);
    // how far down the tunnel this point of the wall is: 1 at the picture's top and bottom
    let depth = 0.5 / r;
    let run = speed * g.time + music * (0.5 * g.bass_time + 0.3 * g.kick);
    // round the wall from straight down, so with an odd count the copies meet on the floor
    let around = (atan2(p.x, -p.y) / 6.2831853 + 0.5 + twist * depth) * f32(segments);
    // every other copy mirrored; along the tunnel the picture repeats back and forth
    let x = 1.0 - abs(1.0 - fract(around * 0.5) * 2.0);
    let y = 1.0 - abs(1.0 - fract((depth + run) * 0.5) * 2.0);
    let c = textureSampleLevel(src, smp, vec2f(x, y), 0.0);
    // the far end fades into the dark
    let light = exp(-fog * 0.6 * max(depth - 1.0, 0.0));
    return vec4f(c.rgb * light, c.a);
}
