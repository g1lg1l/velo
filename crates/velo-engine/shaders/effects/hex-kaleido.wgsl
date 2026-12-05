/*{
  "name": "Hex Kaleido",
  "category": "effect",
  "description": "The picture folded by three mirrors into a kaleidoscope of hexagons, twelve mirrored wedges each, turning inside them; with music up the bass draws it in and the kick turns it.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "size", "type": "float", "default": 0.35, "min": 0.05, "max": 1.5 },
    { "id": "spin", "type": "float", "default": 0.1, "min": -1.0, "max": 1.0 },
    { "id": "zoom", "type": "float", "default": 0.5, "min": 0.25, "max": 4.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    // in hexes `size` of the height across: the nearer of two offset grids' centers
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0) / size;
    let s = vec2f(1.0, 1.7320508);
    let a = (floor(p / s) + 0.5) * s;
    let b = (floor((p - s * 0.5) / s) + 0.5) * s + s * 0.5;
    let q = p - select(b, a, dot(p - a, p - a) < dot(p - b, p - b));
    // every side and every corner of a hex is a mirror, so its twelve wedges fold onto one and
    // its neighbors meet it without a seam
    let around = atan2(q.y, q.x);
    let wedge = abs(around - 1.0471976 * round(around / 1.0471976));
    // the picture's middle in each wedge, turning; the kick turns it a little, the bass draws it in
    let turn = wedge + (g.time * spin + 0.04 * music * g.kick) * 6.2831853;
    let z = zoom * (1.0 + 0.2 * music * g.bass);
    let w = length(q) * vec2f(cos(turn), sin(turn)) * size / z;
    return textureSampleLevel(src, smp, w / vec2f(g.aspect, 1.0) + 0.5, 0.0);
}
