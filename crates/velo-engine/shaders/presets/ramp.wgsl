/*{
  "name": "Ramp",
  "category": "generator",
  "description": "Two to eight colors in a row, evenly spaced, along a line, around a center or in a diamond; blended or in hard bands, repeated, scrolling",
  "params": [
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 },
    { "id": "count", "type": "int", "default": 4, "min": 2, "max": 8 },
    { "id": "color_1", "type": "color", "default": [0.0, 0.02, 0.1, 1.0] },
    { "id": "color_2", "type": "color", "default": [0.0, 0.25, 0.6, 1.0] },
    { "id": "color_3", "type": "color", "default": [0.0, 0.75, 0.7, 1.0] },
    { "id": "color_4", "type": "color", "default": [0.8, 1.0, 0.55, 1.0] },
    { "id": "color_5", "type": "color", "default": [1.0, 0.85, 0.3, 1.0] },
    { "id": "color_6", "type": "color", "default": [1.0, 0.5, 0.15, 1.0] },
    { "id": "color_7", "type": "color", "default": [0.9, 0.15, 0.2, 1.0] },
    { "id": "color_8", "type": "color", "default": [0.95, 0.95, 1.0, 1.0] },
    { "id": "shape", "type": "int", "default": 0, "names": ["Linear", "Radial", "Angular", "Diamond"] },
    { "id": "angle", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "repeat", "type": "int", "default": 1, "min": 1, "max": 16 },
    { "id": "mirror", "type": "bool", "default": false },
    { "id": "scroll", "type": "float", "default": 0.0, "min": -2.0, "max": 2.0 },
    { "id": "hard", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// The Gradient node's two colors made a row of up to eight. Lookup reads its palette along x,
// so at the default angle this is a palette for it too. Stops are evenly spaced: positions of
// their own would take eight more params.

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    let a = angle * 6.2831853;
    let along = vec2f(cos(a), sin(a));
    // the linear ramp spans the canvas edge to edge at any angle, so every stop shows
    var t = dot(p, along) / (abs(along.x) * g.aspect + abs(along.y)) + 0.5;
    if shape == 1 {
        t = length(p) * 2.0;
    } else if shape == 2 {
        t = fract((atan2(p.y, p.x) - a) / 6.2831853 + 1.0);
    } else if shape == 3 {
        t = (abs(dot(p, along)) + abs(dot(p, vec2f(-along.y, along.x)))) * 2.0;
    }
    // audio: the bass pushes the colors along
    t = t * f32(repeat) + g.time * scroll + 0.25 * audio * g.bass;
    if mirror {
        t = 1.0 - abs(fract(t * 0.5) * 2.0 - 1.0);
    } else if repeat > 1 || scroll != 0.0 {
        t = fract(t);
    }
    var stops = array<vec4f, 8>(color_1, color_2, color_3, color_4, color_5, color_6, color_7, color_8);
    let n = clamp(count, 2, 8);
    let at = clamp(t, 0.0, 1.0) * f32(n - 1);
    let k = min(i32(at), n - 2);
    // hard turns the blend between two stops into a cut halfway
    let f = clamp((at - f32(k) - 0.5) / max(1.0 - hard, 0.001) + 0.5, 0.0, 1.0);
    let c = mix(stops[k], stops[k + 1], f);
    // and the kick flashes it
    return vec4f(c.rgb * c.a * (1.0 + 0.5 * audio * g.kick), c.a);
}
