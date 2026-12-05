/*{
  "name": "Gradient ASCII",
  "category": "generator",
  "description": "A current of mint and amber type flows across a black terminal, rising into dense glyphs on the bass as the highs strike individual keys",
  "params": [
    { "id": "size", "type": "float", "default": 21.0, "min": 4.0, "max": 40.0 },
    { "id": "weight", "type": "float", "default": 0.09, "min": 0.03, "max": 0.14 },
    { "id": "speed", "type": "float", "default": 0.55, "min": 0.0, "max": 3.0 },
    { "id": "color_a", "type": "color", "default": [0.09, 0.86, 0.66, 1.0] },
    { "id": "color_b", "type": "color", "default": [1.0, 0.67, 0.29, 1.0] },
    { "id": "background", "type": "color", "default": [0.005, 0.009, 0.016, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

// Each hex digit draws one row of a four-column type block.
const GLYPHS = array<u32, 8>(0x00040u, 0x04040u, 0x00124u, 0x02720u, 0x06060u, 0x69896u, 0x5f5f5u, 0x6bd87u);

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let unit = max(1.0, floor(size * g.resolution.y / (540.0 * 5.0) + 0.5));
    let cell = vec2f(5.0, 7.0) * unit;
    let key = floor(px / cell);
    let p = ((key + 0.5) * cell - g.resolution * 0.5) / g.resolution.y;
    let t = g.time * speed;
    let wind = 3.1 * p.x + 0.8 * sin(p.y * 3.6 - t * 0.6) + t * 0.55;
    let field = p.y * 6.0 + 2.25 * sin(wind) + 0.9 * sin(p.x * 5.5 - t);
    let ridge = 0.5 + 0.5 * cos(field + 0.6 * sin(field * 1.9 + t * 0.35));
    let eddy = 0.5 + 0.5 * cos(field * 2.2 - wind - t * 0.4);
    let bright = smoothstep(0.17 - 0.19 * audio * g.bass, 0.96, max(ridge, 0.63 * eddy * eddy));
    let seed = bitcast<vec2u>(vec2i(key));
    let n = (seed.x * 73856093u ^ seed.y * 19349663u ^ u32(floor(g.time * 8.0)) * 83492791u) * 2654435761u;
    let spark = select(0.0, min(1.0, audio * max(g.high, g.hat)), (n >> 25u) < 11u);
    let index = u32(min(7.0, floor((bright + spark) * 7.99)));
    let dot_pos = fract(px / cell) * vec2f(5.0, 7.0);
    let col = u32(dot_pos.x);
    let row = u32(dot_pos.y);
    let bits = GLYPHS[index];
    let filled = col < 4u && row >= 1u && row <= 5u && ((bits >> (4u * (5u - min(row, 5u)) + 3u - min(col, 3u))) & 1u) != 0u;
    let inset = max(abs(fract(dot_pos.x) - 0.5), abs(fract(dot_pos.y) - 0.5));
    let radius = 0.21 + 2.4 * weight;
    let aa = 0.45 / unit;
    let ink = select(0.0, (1.0 - smoothstep(radius - aa, radius + aa, inset)) * min(1.0, 2.1 * radius), filled);
    let gold = smoothstep(0.82, 0.97, bright);
    let pigment = mix(color_a.rgb, color_b.rgb, max(gold, spark));
    let energy = 0.16 + 1.05 * bright + 1.2 * spark;
    return vec4f(background.rgb + pigment * energy * (ink + 0.023 * bright), 1.0);
}
