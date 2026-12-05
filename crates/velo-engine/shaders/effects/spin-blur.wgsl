/*{
  "name": "Spin Blur",
  "category": "effect",
  "description": "The picture smeared round a point as if it spun, more the farther from it; with music up the kick swings it further.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "angle", "type": "float", "default": 0.04, "min": 0.0, "max": 0.5 },
    { "id": "center", "type": "vec2", "default": [0.0, 0.0], "min": -1.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let c = 0.5 + center * 0.5;
    // in square units, so the arc stays round whatever the picture's shape
    let p = (uv - c) * vec2f(g.aspect, 1.0);
    // the arc in radians, half either side of the pixel so the picture stays where it is
    let arc = angle * (1.0 + 2.0 * music * g.kick) * 6.2831853;
    // a copy every six pixels along it (at most 48): few near the point, more out where the arc is long
    let n = clamp(i32(ceil(arc * length(p) * g.resolution.y / 6.0)), 1, 48);
    // each pixel starts at its own fraction of a step, so the copies melt into one smear
    let jitter = fract(52.9829189 * fract(dot(px, vec2f(0.06711056, 0.00583715))));
    let stride = arc / f32(n);
    let a0 = stride * jitter - arc * 0.5;
    var q = vec2f(p.x * cos(a0) - p.y * sin(a0), p.x * sin(a0) + p.y * cos(a0));
    let turn = vec2f(cos(stride), sin(stride));
    var sum = vec4f(0.0);
    for (var i = 0; i < n; i++) {
        sum += textureSampleLevel(src, smp, q / vec2f(g.aspect, 1.0) + c, 0.0);
        q = vec2f(q.x * turn.x - q.y * turn.y, q.x * turn.y + q.y * turn.x);
    }
    return sum / f32(n);
}
