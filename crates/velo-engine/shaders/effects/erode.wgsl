/*{
  "name": "Erode",
  "category": "effect",
  "description": "The dark parts of the picture grown over the bright with a round brush, or with grow over 0 the bright over the dark; with music up the bass widens the brush.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "buffers": [{ "id": "rows", "scale": 1.0 }],
  "params": [
    { "id": "grow", "type": "float", "default": -0.3, "min": -1.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// the brush's radius in pixels: up to a fortieth of the height, half again with the bass
fn erode_radius() -> f32 {
    return abs(grow) * g.resolution.y * 0.025 * (1.0 + 0.5 * music * g.bass);
}

// the brighter of two colors channel by channel, or the darker when the dark grows
fn erode_pick(a: vec4f, b: vec4f) -> vec4f {
    return select(min(a, b), max(a, b), grow > 0.0);
}

// whole pixels, the edge ones repeated past the edge
fn erode_load(t: texture_2d<f32>, at: vec2i) -> vec4f {
    return textureLoad(t, clamp(at, vec2i(0), vec2i(textureDimensions(t)) - 1), 0);
}

// first two rows at a time: the pick over those two and a third of the radius either side
fn buffer_rows(uv: vec2f, px: vec2f) -> vec4f {
    let h = i32(ceil(erode_radius() / 3.0));
    let at = vec2i(px);
    var v = erode_pick(erode_load(src, at), erode_load(src, at + vec2i(0, 1)));
    for (var x = 1; x <= h; x++) {
        for (var y = 0; y <= 1; y++) {
            v = erode_pick(v, erode_pick(erode_load(src, at + vec2i(x, y)), erode_load(src, at + vec2i(-x, y))));
        }
    }
    return v;
}

// three runs side by side over the pair of rows from `top`, together as wide as the circle is at
// `near` rows out (a run in the middle and one at each end, overlapping); a row narrower than a
// run takes the run's width, so the brush's top and bottom are a little flat
fn erode_pair(at: vec2i, top: i32, near: f32, r: f32, h: f32) -> vec4f {
    let reach = i32(round(max(sqrt(max(r * r - near * near, 0.0)) - h, 0.0)));
    let row = at + vec2i(0, top);
    return erode_pick(erode_load(rows, row), erode_pick(erode_load(rows, row - vec2i(reach, 0)), erode_load(rows, row + vec2i(reach, 0))));
}

// then down the columns, two rows a step: the middle pair, and the pairs above and below it from
// the outside in, mirrored, each as wide as the circle at its inner row
fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let r = erode_radius();
    let at = vec2i(px);
    // under a pixel, nothing to grow
    if r < 1.0 {
        return erode_load(src, at);
    }
    let h = ceil(r / 3.0);
    var v = erode_pair(at, -1, 0.0, r, h);
    for (var y = i32(r); y >= 1; y -= 2) {
        v = erode_pick(v, erode_pick(erode_pair(at, -y, f32(y - 1), r, h), erode_pair(at, y - 1, f32(y - 1), r, h)));
    }
    return v;
}
