/*{
  "name": "Image",
  "category": "generator",
  "description": "A picture from a file: a still, an animated GIF, a folder of frames or a HAP movie",
  "inputs": [{ "id": "src", "type": "texture" }, { "id": "hap_alpha", "type": "texture" }],
  "params": [
    { "id": "fit", "type": "int", "default": 0, "names": ["Fill", "Fit", "Stretch"] },
    { "id": "speed", "type": "float", "default": 1.0, "min": 0.0, "max": 4.0 },
    { "id": "rotate", "type": "float", "default": 0.0, "min": -1.0, "max": 1.0 },
    { "id": "zoom", "type": "float", "default": 1.0, "min": 0.1, "max": 10.0 },
    { "id": "position", "type": "vec2", "default": [0.0, 0.0], "min": -1.0, "max": 1.0 },
    { "id": "crop_left", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "crop_right", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "crop_top", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "crop_bottom", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "flip_x", "type": "bool", "default": false },
    { "id": "flip_y", "type": "bool", "default": false },
    { "id": "loop_start", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "loop_end", "type": "float", "default": 1.0, "min": 0.0, "max": 1.0 },
    { "id": "direction", "type": "int", "default": 0, "names": ["Forward", "Reverse", "Ping-pong"] },
    { "id": "cue", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "scrub", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "length", "type": "int", "default": 0, "names": ["Free", "1 bar", "2 bars", "4 bars", "8 bars", "16 bars", "32 bars"] },
    { "id": "at_the_end", "type": "int", "default": 0, "names": ["Loop", "Hold", "Stop"] },
    { "id": "_stop", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// a HAP movie whose channels need turning gets this shader with its format here: Hap Q (0x0F),
// Hap Q Alpha (0x0D, its alpha in hap_alpha) or Hap Alpha-Only (0x01, a white matte)
const HAP_FORMAT: i32 = 0;

// scaled YCoCg (Co, Cg, scale, Y) to RGB, as HAP's reference shader does it
fn ycocg(c: vec4f) -> vec4f {
    let s = c.z * (255.0 / 8.0) + 1.0;
    let co = (c.x - 0.50196078) / s;
    let cg = (c.y - 0.50196078) / s;
    // the compression's error can step just past 0 or 1: kept in range (feedback adds up)
    return vec4f(clamp(vec3f(c.w + co - cg, c.w + cg, c.w - co - cg), vec3f(0.0), vec3f(1.0)), 1.0);
}

// src is the file's frame (the engine binds it, it's not a port). The engine reads the playback
// parameters (media.rs, Transport): speed, how fast a GIF, a folder of frames or a movie plays
// (1 as made, 0 holds the frame); direction, forward, reverse or ping-pong through the loop
// (smooth on GIFs, frame folders and HAP, whose frames read in any order; an H.264 or HEVC movie
// opens again at every frame going back and stutters); cue, each rise past a half starts playback
// over from scrub; scrub, where in the loop playback runs from, added to the clock (at speed 0 it
// is the playhead); length, Free at speed, else a pass through the loop in so many bars of the
// beat clock; at_the_end, loop, hold the last frame or stop. _stop is the engine's: stopped
fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    // stopped at its end: nothing, as with no file
    if _stop > 0.5 {
        return vec4f(0.0);
    }
    // the part of the picture kept, its edges cropped off
    let lo = vec2f(crop_left, crop_top);
    let hi = max(vec2f(1.0 - crop_right, 1.0 - crop_bottom), lo + 0.001);
    let size = vec2f(textureDimensions(src)) * (hi - lo);
    // the picture's aspect over the canvas': fill (cover), fit (contain) or stretch
    let k = (size.x / max(size.y, 1.0)) / g.aspect;
    var scale = vec2f(1.0);
    if fit == 0 {
        scale = select(vec2f(1.0, k), vec2f(1.0 / k, 1.0), k > 1.0);
    } else if fit == 1 {
        scale = select(vec2f(1.0 / k, 1.0), vec2f(1.0, k), k > 1.0);
    }
    // moved, turned (a half turn at 1) and zoomed about the middle, in the canvas' proportions so
    // a turn doesn't skew it
    let a = rotate * 3.14159265;
    let p = (uv - 0.5 - position * 0.5) * vec2f(g.aspect, 1.0);
    var q = (mat2x2f(cos(a), sin(a), -sin(a), cos(a)) * p) / max(zoom, 0.01) / vec2f(g.aspect, 1.0) * scale + 0.5;
    if flip_x {
        q.x = 1.0 - q.x;
    }
    if flip_y {
        q.y = 1.0 - q.y;
    }
    if any(q < vec2f(0.0)) || any(q > vec2f(1.0)) {
        return vec4f(0.0);
    }
    let coord = mix(lo, hi, q);
    let c = textureSample(src, smp, coord);
    if HAP_FORMAT == 0x01 {
        return vec4f(c.r);
    }
    if HAP_FORMAT == 0x0D {
        return ycocg(c) * textureSample(hap_alpha, smp, coord).r;
    }
    if HAP_FORMAT == 0x0F {
        return ycocg(c);
    }
    return c;
}
