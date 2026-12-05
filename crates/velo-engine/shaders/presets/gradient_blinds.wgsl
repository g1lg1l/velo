/*{
  "name": "Gradient Blinds",
  "category": "generator",
  "description": "A bank of indigo shutters catches a band of apricot light as a wave rolls through the slats and the bass opens the gaps",
  "params": [
    { "id": "count", "type": "float", "default": 9.0, "min": 4.0, "max": 60.0 },
    { "id": "angle", "type": "float", "default": 0.025, "min": 0.0, "max": 1.0 },
    { "id": "speed", "type": "float", "default": 0.58, "min": 0.0, "max": 2.0 },
    { "id": "tilt", "type": "float", "default": 0.9, "min": 0.0, "max": 1.0 },
    { "id": "spot", "type": "float", "default": 1.0, "min": 0.0, "max": 2.0 },
    { "id": "color_a", "type": "color", "default": [0.24, 0.22, 0.98, 1.0] },
    { "id": "color_b", "type": "color", "default": [1.0, 0.48, 0.17, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    let a = angle * 6.2831853;
    let axis = vec2f(cos(a), sin(a));
    let x = dot(p, axis);
    let y = dot(p, vec2f(-axis.y, axis.x));
    let lane = floor(x * count + 0.5);
    let hinge = lane / count;
    let u = x * count - lane;
    let t = g.time * speed;
    let turn = sin(hinge * 4.2 + y * 2.7 - 1.5 * t);
    let opening = clamp(0.08 + tilt * (0.42 + 0.36 * turn) + audio * g.bass * (0.20 + 0.17 * turn), 0.03, 0.95);
    let span = 0.49 - 0.43 * opening;
    let edge = abs(u) - span;
    let aa = 0.55 * count / g.resolution.y;
    let cover = 1.0 - smoothstep(-aa, aa, edge);
    let face = clamp(0.5 + 0.5 * u / span, 0.0, 1.0);
    // The projected light bends on each vane and continues through the gap behind it.
    let height = y + hinge * 0.28 + 0.19 * sin(hinge * 3.6 - t) - 0.16 * sin(t * 0.78);
    let beam = (height + (face - 0.5) * 0.15 * turn) * 5.2;
    let light = exp(-beam * beam) * spot;
    let copper = color_b.rgb * light * (0.25 + 0.9 * face);
    let bounce = exp(-abs(height + 0.30 - 0.09 * turn) * 7.0);
    let enamel = color_a.rgb * (0.12 + 0.74 * face * face) * (0.6 + 0.25 * turn + 0.68 * bounce);
    let lip = exp(-abs(u - span) / (aa + 0.017));
    let shine = mix(color_b.rgb, vec3f(1.0), 0.42) * light * (1.0 + 0.45 * audio * g.kick);
    let back = color_b.rgb * (0.012 + 0.52 * exp(-abs(height - 0.15) * 13.0) * opening * spot);
    return vec4f(mix(back, copper + enamel, cover) + lip * (0.32 * color_a.rgb + shine), 1.0);
}
