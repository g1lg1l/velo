/*{
  "name": "Slices",
  "category": "effect",
  "description": "The picture cut into bands of chance widths, rows, columns or both, that jump along the cut by chance amounts, their colors split along the jump; new cuts every so many beats, and with music up on the kick, further.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "bands", "type": "float", "default": 12.0, "min": 2.0, "max": 64.0 },
    { "id": "shift", "type": "float", "default": 0.15, "min": 0.0, "max": 0.5 },
    { "id": "every", "type": "float", "default": 1.0, "min": 0.25, "max": 16.0 },
    { "id": "split", "type": "float", "default": 0.4, "min": 0.0, "max": 1.0 },
    { "id": "cut", "type": "int", "default": 0, "names": ["Rows", "Columns", "Both"] },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// 0..1 from two whole numbers; on integers, so a show hours long still deals fresh cuts
fn slices_hash(a: f32, b: f32) -> f32 {
    var h = (bitcast<u32>(i32(a)) * 0x27d4eb2du) ^ (bitcast<u32>(i32(b)) * 0x165667b1u);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    return f32(h ^ (h >> 15u)) / 4294967295.0;
}

// how far the band at y (0..1 across the cuts) jumps, in the cut dealt by seed s (s + 0.5
// deals the columns a cut of their own)
fn slices_jump(y: f32, s: f32) -> f32 {
    let n = floor(bands);
    let b = floor(y * n);
    // each band cut again at a chance point, so they come in uneven widths
    let band = b * 2.0 + step(slices_hash(b, s * 6.0), fract(y * n));
    // two in five stay where they are
    let moves = step(0.4, slices_hash(band, s * 6.0 + 1.0));
    return (slices_hash(band, s * 6.0 + 2.0) * 2.0 - 1.0) * shift * moves;
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    // a cut for each turn of the clock; with music up, one for each quarter beat a kick is in,
    // counted down from -1 so the two never meet
    var s = floor(g.beats / max(every, 0.01));
    if music * g.kick > 0.5 {
        s = -1.0 - floor(g.beats * 4.0);
    }
    let reach = 1.0 + music * g.kick;
    var d = vec2f(0.0);
    if cut != 1 {
        d.x = slices_jump(uv.y, s) * reach;
    }
    if cut != 0 {
        d.y = slices_jump(uv.x, s + 0.5) * reach;
    }
    let q = fract(uv + d);
    // the colors split along the jump, as many pixels whatever the way; none where nothing moved
    let ch = sign(d) * split * 0.02 * vec2f(1.0, g.aspect) * reach;
    let r = textureSampleLevel(src, smp, fract(q + ch), 0.0);
    let c = textureSampleLevel(src, smp, q, 0.0);
    let b = textureSampleLevel(src, smp, fract(q - ch), 0.0);
    return vec4f(r.r, c.g, b.b, max(c.a, max(r.a, b.a)));
}
