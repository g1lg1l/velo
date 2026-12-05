/*{
  "name": "Tracker",
  "category": "effect",
  "description": "The bright parts of the picture marked as a computer-vision tracker would: thin boxes with corner brackets and a number on each, a cross at its middle, dashed lines joining some of them; with music up the kick finds more.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "buffers": [{ "id": "heat", "scale": 0.0625 }, { "id": "boxes", "scale": 0.125 }],
  "params": [
    { "id": "cells", "type": "float", "default": 10.0, "min": 3.0, "max": 24.0 },
    { "id": "threshold", "type": "float", "default": 0.45, "min": 0.0, "max": 1.0 },
    { "id": "labels", "type": "bool", "default": true },
    { "id": "links", "type": "float", "default": 0.6, "min": 0.0, "max": 1.0 },
    { "id": "tint", "type": "color", "default": [0.85, 1.0, 0.85, 1.0] },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn tracker_hash(p: vec2f) -> f32 {
    return fract(sin(dot(p, vec2f(12.9898, 78.233))) * 43758.5453);
}

// each texel, a 16 pixel block's brightness
fn buffer_heat(uv: vec2f, px: vec2f) -> vec4f {
    let block = 1.0 / vec2f(textureDimensions(heat));
    var l = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let c = textureSampleLevel(src, smp, uv + vec2f(f32(x), f32(y)) * block * 0.33, 0.0);
            l += dot(c.rgb, vec3f(0.2126, 0.7152, 0.0722));
        }
    }
    return vec4f(l / 9.0, 0.0, 0.0, 1.0);
}

// the grid of cells, as many across as `cells` and square
// (no more than the boxes buffer holds, on a small canvas)
fn tracker_grid() -> vec2f {
    let across = floor(cells);
    return min(vec2f(across, max(round(across / g.aspect), 1.0)), vec2f(textureDimensions(boxes)));
}

// a cell's box in uv (xy: its middle, zw: half its size), or zero size when nothing in it is
// bright enough: it sits on the cell's brightest part and grows with how bright that is
fn tracker_box(cell: vec2f, grid: vec2f, level: f32) -> vec4f {
    var best = vec3f(0.0);
    for (var y = 0; y < 3; y++) {
        for (var x = 0; x < 3; x++) {
            let at = (cell + (vec2f(f32(x), f32(y)) + 0.5) / 3.0) / grid;
            let h = textureSampleLevel(heat, smp, at, 0.0).r;
            if h > best.z {
                best = vec3f(at, h);
            }
        }
    }
    if best.z < level {
        return vec4f(0.0);
    }
    let strong = clamp((best.z - level) / max(1.0 - level, 0.05), 0.0, 1.0);
    let half = (0.2 + 0.25 * strong) / grid;
    // a little tracking jitter, its own for every box
    let jitter = (vec2f(tracker_hash(cell + floor(g.time * 12.0)), tracker_hash(cell + 7.0 + floor(g.time * 12.0))) - 0.5) * 2.0 / g.resolution;
    let lo = cell / grid + half;
    let hi = (cell + 1.0) / grid - half;
    // jittered inside the cell, never into the next one, which wouldn't draw it
    return vec4f(clamp(best.xy + jitter, lo, hi), half);
}

// each cell's box once a frame, in the texel of the same place (the buffer has room for a
// 24-cell grid at any canvas size worth showing), so each pixel reads it rather than working it out
fn buffer_boxes(uv: vec2f, px: vec2f) -> vec4f {
    let grid = tracker_grid();
    let cell = floor(uv * vec2f(textureDimensions(boxes)));
    if any(cell >= grid) {
        return vec4f(0.0);
    }
    return tracker_box(cell, grid, threshold * (1.0 - 0.4 * music * g.kick));
}

fn tracker_load(cell: vec2f) -> vec4f {
    return textureLoad(boxes, vec2i(cell), 0);
}

// a 3 × 5 pixel digit: bit 14 is its top left
fn tracker_digit(d: u32, at: vec2u) -> f32 {
    var font = array<u32, 10>(31599u, 11415u, 29671u, 29647u, 23497u, 31183u, 31215u, 29266u, 31727u, 31695u);
    return f32((font[d] >> ((4u - at.y) * 3u + (2u - at.x))) & 1u);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let c = textureSample(src, smp, uv);
    let grid = tracker_grid();
    let cell = floor(uv * grid);
    let b = tracker_load(cell);
    var ink = 0.0;
    if b.z > 0.0 {
        // in pixels from the box's middle, and its half size
        let p = (uv - b.xy) * g.resolution;
        let h = b.zw * g.resolution;
        let a = abs(p);
        let outline = step(a.x, h.x) * step(a.y, h.y) * (1.0 - step(a.x, h.x - 1.0) * step(a.y, h.y - 1.0));
        let bracket = step(a.x, h.x) * step(a.y, h.y) * (1.0 - step(a.x, h.x - 3.0) * step(a.y, h.y - 3.0)) * step(h.x - 8.0, a.x) * step(h.y - 8.0, a.y);
        let cross = max(step(a.x, 0.6) * step(a.y, 5.0), step(a.y, 0.6) * step(a.x, 5.0));
        ink = max(max(outline * 0.6, bracket), cross * 0.8);
        // its number, three digits at two pixels a dot, inside the top left corner
        if labels {
            let at = p + h - vec2f(5.0, 5.0);
            if at.x >= 0.0 && at.y >= 0.0 && at.x < 23.0 && at.y < 10.0 {
                let n = u32(tracker_hash(cell * 1.3 + 0.7) * 1000.0);
                let k = u32(at.x / 8.0);
                let dot_at = vec2u(u32((at.x - f32(k) * 8.0) / 2.0), u32(at.y / 2.0));
                let digit = select(select(n % 10u, (n / 10u) % 10u, k == 1u), n / 100u, k == 0u);
                if dot_at.x < 3u {
                    ink = max(ink, tracker_digit(digit % 10u, dot_at));
                }
            }
        }
    }
    // dashed lines between pairs of boxes dealt anew every bar
    let bar = floor(g.beats / 4.0);
    for (var i = 0; i < 6; i++) {
        if f32(i) >= links * 6.0 {
            break;
        }
        let ca = floor(vec2f(tracker_hash(vec2f(f32(i), bar)), tracker_hash(vec2f(f32(i) + 0.5, bar))) * grid);
        let cb = floor(vec2f(tracker_hash(vec2f(f32(i), bar + 0.3)), tracker_hash(vec2f(f32(i) + 0.5, bar + 0.3))) * grid);
        let ba = tracker_load(ca);
        let bb = tracker_load(cb);
        if ba.z > 0.0 && bb.z > 0.0 && any(ca != cb) {
            let pa = ba.xy * g.resolution;
            let pb = bb.xy * g.resolution;
            let q = uv * g.resolution;
            let along = clamp(dot(q - pa, pb - pa) / max(dot(pb - pa, pb - pa), 1.0), 0.0, 1.0);
            let d = length(q - pa - along * (pb - pa));
            let dash = step(0.5, fract(along * length(pb - pa) / 8.0));
            ink = max(ink, (1.0 - smoothstep(0.5, 1.2, d)) * dash * 0.7);
        }
    }
    let a = ink * tint.a;
    return vec4f(tint.rgb * a, a) + c * (1.0 - a);
}
