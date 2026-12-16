/*{
  "name": "Blur",
  "category": "effect",
  "description": "Round, horizontal, vertical or zoom blur",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "radius", "type": "float", "default": 4.0, "min": 0.0, "max": 32.0 },
    { "id": "kind", "type": "int", "default": 0, "names": ["Round", "Horizontal", "Vertical", "Zoom"] },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// Keep the tap indices constant so the compiler can fold the sunflower's
// angles and lengths and schedule texture reads together.
fn disc(uv: vec2f, texel: vec2f, i: f32) -> vec4f {
    let a = i * 2.39996;
    let off = vec2f(cos(a), sin(a)) * sqrt((i + 0.5) / 25.0) * radius * texel;
    return textureSampleLevel(src, smp, uv + off, 0.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    if radius == 0.0 { return textureSampleLevel(src, smp, uv, 0.0); }
    let texel = (1.0 + 2.0 * music * g.kick) / g.resolution;
    var sum = vec4f(0.0);
    if kind == 0 {
        sum += disc(uv, texel, 0.0);
        sum += disc(uv, texel, 1.0);
        sum += disc(uv, texel, 2.0);
        sum += disc(uv, texel, 3.0);
        sum += disc(uv, texel, 4.0);
        sum += disc(uv, texel, 5.0);
        sum += disc(uv, texel, 6.0);
        sum += disc(uv, texel, 7.0);
        sum += disc(uv, texel, 8.0);
        sum += disc(uv, texel, 9.0);
        sum += disc(uv, texel, 10.0);
        sum += disc(uv, texel, 11.0);
        sum += disc(uv, texel, 12.0);
        sum += disc(uv, texel, 13.0);
        sum += disc(uv, texel, 14.0);
        sum += disc(uv, texel, 15.0);
        sum += disc(uv, texel, 16.0);
        sum += disc(uv, texel, 17.0);
        sum += disc(uv, texel, 18.0);
        sum += disc(uv, texel, 19.0);
        sum += disc(uv, texel, 20.0);
        sum += disc(uv, texel, 21.0);
        sum += disc(uv, texel, 22.0);
        sum += disc(uv, texel, 23.0);
        sum += disc(uv, texel, 24.0);
    } else {
        // A line either way, or toward the center.
        var axis = vec2f(2.0 * radius * texel.x, 0.0);
        if kind == 2 { axis = vec2f(0.0, 2.0 * radius * texel.y); }
        if kind == 3 { axis = (uv - 0.5) * radius * 0.02; }
        for (var i = 0; i < 25; i++) {
            let t = (f32(i) + 0.5) / 25.0;
            sum += textureSampleLevel(src, smp, uv + axis * (t - 0.5), 0.0);
        }
    }
    return sum / 25.0;
}
