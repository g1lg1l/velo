/*{
  "name": "Luma Blur",
  "category": "effect",
  "description": "Blurs the picture as much as a second one, its map, is bright there: a focus that moves, a blur that follows a shape; with nothing in map, everywhere",
  "inputs": [{ "id": "src", "type": "texture" }, { "id": "map", "type": "texture" }],
  "params": [
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "radius", "type": "float", "default": 12.0, "min": 0.0, "max": 64.0 },
    { "id": "invert", "type": "bool", "default": false }
  ]
}*/

// Constant indices let the compiler fold all 41 sunflower offsets.
fn disc(uv: vec2f, r: f32, i: f32) -> vec4f {
    let a = i * 2.39996;
    let off = vec2f(cos(a), sin(a)) * sqrt((i + 0.5) / 41.0) * r / g.resolution;
    return textureSampleLevel(src, smp, uv + off, 0.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    // how much blur here: the map's brightness (all of it while nothing's wired), the kick more
    var k = 1.0;
    if textureDimensions(map).x > 1u {
        k = dot(textureSample(map, smp, uv).rgb, vec3f(0.2126, 0.7152, 0.0722));
    }
    if invert {
        k = 1.0 - k;
    }
    let r = clamp(k, 0.0, 1.0) * radius * (1.0 + 2.0 * music * g.kick);
    // Blur's sunflower of taps, 41 of them for the larger radius
    var sum = vec4f(0.0);
    sum += disc(uv, r, 0.0);
    sum += disc(uv, r, 1.0);
    sum += disc(uv, r, 2.0);
    sum += disc(uv, r, 3.0);
    sum += disc(uv, r, 4.0);
    sum += disc(uv, r, 5.0);
    sum += disc(uv, r, 6.0);
    sum += disc(uv, r, 7.0);
    sum += disc(uv, r, 8.0);
    sum += disc(uv, r, 9.0);
    sum += disc(uv, r, 10.0);
    sum += disc(uv, r, 11.0);
    sum += disc(uv, r, 12.0);
    sum += disc(uv, r, 13.0);
    sum += disc(uv, r, 14.0);
    sum += disc(uv, r, 15.0);
    sum += disc(uv, r, 16.0);
    sum += disc(uv, r, 17.0);
    sum += disc(uv, r, 18.0);
    sum += disc(uv, r, 19.0);
    sum += disc(uv, r, 20.0);
    sum += disc(uv, r, 21.0);
    sum += disc(uv, r, 22.0);
    sum += disc(uv, r, 23.0);
    sum += disc(uv, r, 24.0);
    sum += disc(uv, r, 25.0);
    sum += disc(uv, r, 26.0);
    sum += disc(uv, r, 27.0);
    sum += disc(uv, r, 28.0);
    sum += disc(uv, r, 29.0);
    sum += disc(uv, r, 30.0);
    sum += disc(uv, r, 31.0);
    sum += disc(uv, r, 32.0);
    sum += disc(uv, r, 33.0);
    sum += disc(uv, r, 34.0);
    sum += disc(uv, r, 35.0);
    sum += disc(uv, r, 36.0);
    sum += disc(uv, r, 37.0);
    sum += disc(uv, r, 38.0);
    sum += disc(uv, r, 39.0);
    sum += disc(uv, r, 40.0);
    return sum / 41.0;
}
