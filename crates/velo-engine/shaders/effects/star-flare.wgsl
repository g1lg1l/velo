/*{
  "name": "Star Flare",
  "category": "effect",
  "description": "Bright points and lines grow thin star flares, four, six or eight arms streaking out from whatever is over the threshold; the flares reach further and burn brighter on the kick.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "buffers": [{ "id": "bright", "scale": 0.25 }, { "id": "flare", "scale": 0.25 }],
  "params": [
    { "id": "arms", "type": "int", "default": 0, "names": ["4", "6", "8"] },
    { "id": "length", "type": "float", "default": 0.25, "min": 0.02, "max": 0.6 },
    { "id": "angle", "type": "float", "default": 0.4, "min": -3.14159, "max": 3.14159 },
    { "id": "strength", "type": "float", "default": 1.0, "min": 0.0, "max": 4.0 },
    { "id": "threshold", "type": "float", "default": 0.75, "min": 0.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// what of a color is over the threshold, a white point in full whatever the threshold
fn star_flare_over(c: vec3f) -> vec3f {
    let l = max(c.r, max(c.g, c.b));
    return c * clamp((l - threshold) / max(1.0 - threshold, 0.05), 0.0, 1.0);
}

// at a quarter size: what of the 4 x 4 pixels under it is bright (each pixel on its own, so a
// thin line isn't averaged away before the threshold), less what is bright all around it, so
// points and lines flare and the inside of a wide bright area doesn't
fn buffer_bright(uv: vec2f, px: vec2f) -> vec4f {
    let dims = vec2f(textureDimensions(src));
    let base = vec2i(floor(uv * dims)) - 2;
    let last = vec2i(dims) - 1;
    var here = vec3f(0.0);
    for (var j = 0; j < 4; j++) {
        for (var i = 0; i < 4; i++) {
            here += star_flare_over(textureLoad(src, clamp(base + vec2i(i, j), vec2i(0), last), 0).rgb);
        }
    }
    let o = 12.0 / dims;
    var around = vec3f(0.0);
    for (var i = 0; i < 8; i++) {
        let a = f32(i) * 0.7853982;
        around += star_flare_over(textureSampleLevel(src, smp, uv + vec2f(cos(a), sin(a)) * o, 0.0).rgb);
    }
    return vec4f(max(here / 16.0 - around / 8.0, vec3f(0.0)), 1.0);
}

// the arms: along each line through the pixel, the bright picture summed both ways, fading
// with the distance; the taps closer together near the middle, where the arm is brightest
fn buffer_flare(uv: vec2f, px: vec2f) -> vec4f {
    let lines = 2 + arms;
    let reach = length * (1.0 + 0.5 * music * g.kick);
    // each pixel's taps a little further along, so the gaps between them turn to fine grain
    let jitter = fract(sin(dot(px, vec2f(12.9898, 78.233))) * 43758.5453);
    var sum = vec3f(0.0);
    for (var k = 0; k < 4; k++) {
        if k >= lines {
            break;
        }
        let a = angle + f32(k) * 3.14159265 / f32(lines);
        let d = vec2f(cos(a), sin(a)) * reach / vec2f(g.aspect, 1.0);
        for (var i = 0; i < 32; i++) {
            let s = (f32(i) + jitter) / 32.0;
            let fade = (1.0 - s) * (1.0 - s);
            // s * s spaces the taps; 2 s is how much arm each one stands for
            let w = fade * 2.0 * s;
            // taps off the picture count for nothing, or the edge's own light would streak
            let ahead = uv + d * s * s;
            let behind = uv - d * s * s;
            let on_a = f32(all(ahead >= vec2f(0.0)) && all(ahead <= vec2f(1.0)));
            let on_b = f32(all(behind >= vec2f(0.0)) && all(behind <= vec2f(1.0)));
            sum += (textureSampleLevel(bright, smp, ahead, 0.0).rgb * on_a + textureSampleLevel(bright, smp, behind, 0.0).rgb * on_b) * w;
        }
    }
    // in quarter-size pixels of arm: a point a pixel or two across makes an arm about as bright
    return vec4f(sum / 32.0 * reach * g.resolution.y * 0.25 / 3.0, 1.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let original = textureSample(src, smp, uv);
    let glow = textureSample(flare, smp, uv).rgb * strength * (1.0 + 0.3 * music * g.kick);
    // an arm reaching into a see-through part brings its own cover
    return vec4f(original.rgb + glow, max(original.a, clamp(max(glow.r, max(glow.g, glow.b)), 0.0, 1.0)));
}
