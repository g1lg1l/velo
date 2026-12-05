/*{
  "name": "Oil Paint",
  "category": "effect",
  "description": "The picture as thick paint: flat dabs of color that keep its edges crisp, the strokes swelling with the bass.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "size", "type": "float", "default": 8.0, "min": 2.0, "max": 24.0 },
    { "id": "saturate", "type": "float", "default": 0.3, "min": 0.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// Kuwahara: of the four squares meeting at the pixel, the color of the calmest. Sampled on a
// 5 x 5 grid `size` pixels out, not every pixel, so a big brush costs what a small one does;
// each tap between four pixels, averaging them, so the gaps skip less.

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let stride = size * (1.0 + 0.8 * music * g.bass) / 2.0 / g.resolution;
    let at = uv + 0.5 / g.resolution;
    var mean: array<vec3f, 4>;
    var sq: array<vec3f, 4>;
    for (var j = -2; j <= 2; j++) {
        for (var i = -2; i <= 2; i++) {
            let c = textureSampleLevel(src, smp, at + vec2f(f32(i), f32(j)) * stride, 0.0).rgb;
            let cc = c * c;
            // the middle row and column belong to both squares beside them
            if i <= 0 && j <= 0 { mean[0] += c; sq[0] += cc; }
            if i >= 0 && j <= 0 { mean[1] += c; sq[1] += cc; }
            if i <= 0 && j >= 0 { mean[2] += c; sq[2] += cc; }
            if i >= 0 && j >= 0 { mean[3] += c; sq[3] += cc; }
        }
    }
    // each square weighed by how calm it is, so sharply that the calmest all but wins, yet
    // without the blocks a hard pick leaves where two are near alike
    var color = vec3f(0.0);
    var total = 0.0;
    for (var k = 0; k < 4; k++) {
        let m = mean[k] / 9.0;
        let v = sq[k] / 9.0 - m * m;
        let w = 1.0 / pow(1e-4 + max(v.r + v.g + v.b, 0.0), 4.0);
        color += m * w;
        total += w;
    }
    color /= total;
    let gray = dot(color, vec3f(0.2126, 0.7152, 0.0722));
    let original = textureSample(src, smp, uv);
    // never more color than cover: the picture comes premultiplied
    return vec4f(min(max(mix(vec3f(gray), color, 1.0 + saturate), vec3f(0.0)), vec3f(original.a)), original.a);
}
