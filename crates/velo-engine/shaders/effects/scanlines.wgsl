/*{
  "name": "Scanlines",
  "category": "effect",
  "description": "The picture redrawn as thin horizontal lines that rise where it is bright, the old video-synthesizer look, on nothing; with music up the bass lifts them higher.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "lines", "type": "float", "default": 80.0, "min": 16.0, "max": 240.0 },
    { "id": "height", "type": "float", "default": 0.1, "min": 0.0, "max": 0.4 },
    { "id": "width", "type": "float", "default": 1.2, "min": 0.5, "max": 4.0 },
    { "id": "color", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn scanlines_luma(c: vec4f) -> f32 {
    return dot(c.rgb, vec3f(0.2126, 0.7152, 0.0722));
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let n = floor(lines);
    // shortcut: a line rises at most 46 rows, so the search below always finds it; past that
    // (many lines, high) it's capped, which only a bigger loop would lift
    let lift = min(height * (1.0 + 1.5 * music * g.bass), 46.0 / n);
    let dx = 1.0 / g.resolution.x;
    // the lines that can reach this pixel: from the one just above it to those resting up to
    // `lift` below it
    let first = floor(uv.y * n - 0.5) - 1.0;
    let last = floor((uv.y + lift) * n);
    var out = vec3f(0.0);
    for (var i = 0; i < 48; i++) {
        let j = first + f32(i);
        if j > last {
            break;
        }
        let rest = (j + 0.5) / n;
        let c = textureSampleLevel(src, smp, vec2f(uv.x, rest), 0.0);
        let l = clamp(scanlines_luma(c), 0.0, 1.0);
        let l2 = clamp(scanlines_luma(textureSampleLevel(src, smp, vec2f(uv.x + dx, rest), 0.0)), 0.0, 1.0);
        let y = rest - lift * l;
        // the distance across the line, not straight down, so steep slopes stay as thick
        let slope = lift * (l - l2) * g.resolution.y;
        let d = abs(uv.y - y) * g.resolution.y / sqrt(1.0 + slope * slope);
        let on = (1.0 - smoothstep(width * 0.5, width * 0.5 + 1.0, d)) * c.a;
        let hue = mix(vec3f(1.0), c.rgb / max(max(c.r, max(c.g, c.b)), 0.001), color);
        out = max(out, hue * on * (0.35 + 0.65 * l) * step(0.0, rest) * step(rest, 1.0));
    }
    let a = clamp(max(out.r, max(out.g, out.b)), 0.0, 1.0);
    return vec4f(min(out, vec3f(a)), a);
}
