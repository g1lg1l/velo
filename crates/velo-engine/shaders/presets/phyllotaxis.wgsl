/*{
  "name": "Phyllotaxis",
  "category": "generator",
  "description": "Golden-angle seeds spiral out past the corners and slowly turn. A wave rolls out of the centre on the kick, swelling each seed it passes.",
  "params": [
    { "id": "spacing", "type": "float", "default": 0.086, "min": 0.045, "max": 0.16 },
    { "id": "size", "type": "float", "default": 0.64, "min": 0.25, "max": 1.0 },
    { "id": "speed", "type": "float", "default": 0.13, "min": -1.0, "max": 1.0 },
    { "id": "tint", "type": "color", "default": [1.0, 0.7, 0.23, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv * 2.0 - 1.0) * vec2f(g.aspect, 1.0);
    let tau = 6.2831853;
    let golden = 0.381966011;
    let radius = length(p) / spacing;
    let n = radius * radius;
    let anchor = floor(n);
    let theta = atan2(p.y, p.x + 0.0000001) / tau - g.time * speed / tau;
    let angle = fract(theta - fract(anchor * golden) + 0.5) - 0.5;

    // Consecutive Fibonacci strides follow the two crossing spirals near this radius.
    // In their coordinates the seed under a pixel is at most one neighbour away.
    var stride = vec2f(1.0, 2.0);
    var turn = vec2f(golden, 2.0 * golden - 1.0);
    for (var k = 0; k < 14; k++) {
        if (stride.y * stride.y > 6.0 * n + 4.0) { break; }
        stride = vec2f(stride.y, stride.x + stride.y);
        turn = vec2f(turn.y, turn.x + turn.y);
    }
    let det = stride.x * turn.y - stride.y * turn.x;
    let ij = round(vec2f(turn.y * fract(n) - stride.y * angle, stride.x * angle - turn.x * fract(n)) / det);
    var best = 100.0;
    var bead = anchor;
    let twist = g.time * speed;
    for (var i = 0; i < 9; i++) {
        let offset = ij + vec2f(f32(i % 3 - 1), f32(i / 3 - 1));
        let id = anchor + dot(stride, offset);
        if (id < 0.0) { continue; }
        let a = tau * fract(anchor * golden + dot(turn, offset)) + twist;
        let axis = vec2f(cos(a), sin(a));
        let delta = p / spacing - sqrt(id) * axis;
        let local = vec2f(dot(delta, axis) * 0.88, dot(delta, vec2f(-axis.y, axis.x)) * 1.13);
        let d2 = dot(local, local);
        if (d2 < best) { best = d2; bead = id; }
    }
    let r = sqrt(best);
    let wave = (length(p) - (1.0 - g.kick) * 2.1) / 0.16;
    let bump = audio * sqrt(g.kick) * exp(-wave * wave);
    let halfwidth = (0.50 + 0.09 * cos(bead * 0.35)) * size * (1.0 + 0.85 * bump);
    let pixel = 2.0 / (spacing * g.resolution.y);
    let disk = 1.0 - smoothstep(max(0.0, halfwidth - pixel), halfwidth + pixel, r);
    let spiral = 0.5 + 0.5 * cos(tau * (bead / 34.0) + sqrt(bead) * 0.31);
    let hue = mix(tint.rgb, tint.brg, 0.66 * spiral);
    let pearl = mix(hue, vec3f(1.0, 0.95, 0.85), 0.48 * exp(-5.0 * best));
    let light = pearl * disk + hue * (0.064 + 0.31 * exp(-2.8 * best) + 0.20 * bump);
    return vec4f(light, 1.0);
}
