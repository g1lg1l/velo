/*{
  "name": "Bendoscope",
  "category": "effect",
  "description": "A kaleidoscope wrapping the picture round the centre in mirrored wedges, repeated outwards back and forth, bent into a spiral that curls more further out and turning; the kick jolts it round.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "wedges", "type": "int", "default": 6, "min": 2, "max": 24 },
    { "id": "zoom", "type": "float", "default": 2.0, "min": 0.5, "max": 8.0 },
    { "id": "bend", "type": "float", "default": 0.5, "min": -2.0, "max": 2.0 },
    { "id": "turn", "type": "float", "default": 0.05, "min": -1.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// back and forth between 0 and 1: 1 at whole numbers, 0 halfway
fn bendoscope_fold(x: f32) -> f32 {
    return abs(fract(x) * 2.0 - 1.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    let r = length(p);
    // in turns: the spin, a jolt on the kick, and the bend, which grows with the square of the
    // radius so the wedges curl more the further out they reach
    let spin = turn * g.time + 0.06 * music * g.kick;
    let a = atan2(p.y, p.x) / 6.2831853 + bend * r * r - spin;
    // across each wedge the picture's width, mirrored at the wedge's middle so any count closes
    let x = bendoscope_fold(a * f32(wedges));
    // outwards its height, back and forth
    let y = bendoscope_fold(r * zoom * 0.5);
    return textureSampleLevel(src, smp, vec2f(x, y), 0.0);
}
