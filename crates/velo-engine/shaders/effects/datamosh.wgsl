/*{
  "name": "Datamosh",
  "category": "effect",
  "description": "Broken video: the old picture is dragged along by the new one's movement in blocks, smearing until a fresh frame lands every so many beats, or on the kick with music up; a still picture stays clean.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "buffers": [{ "id": "motion", "scale": 0.0625 }, { "id": "mosh" }, { "id": "last" }],
  "params": [
    { "id": "every", "type": "float", "default": 4.0, "min": 0.0, "max": 16.0 },
    { "id": "reach", "type": "float", "default": 16.0, "min": 2.0, "max": 48.0 },
    { "id": "drag", "type": "float", "default": 1.5, "min": 0.5, "max": 4.0 },
    { "id": "leak", "type": "float", "default": 0.1, "min": 0.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn datamosh_luma(c: vec4f) -> f32 {
    return dot(c.rgb, vec3f(0.299, 0.587, 0.114));
}

// One texel a block (16 pixels at full size): where the block came from since the last frame,
// found by trying 7 × 7 moves up to `reach` pixels and keeping the one whose old picture
// matches best (xy, in uv); in z whether a kick landed this frame, in w the kick, to tell
// next frame. `last` is still the last frame's picture here: it's drawn after this pass.
fn buffer_motion(uv: vec2f, px: vec2f) -> vec4f {
    let block = 1.0 / vec2f(textureDimensions(motion));
    let step_uv = reach / 3.0 / g.resolution;
    var now: array<f32, 9>;
    for (var n = 0; n < 9; n++) {
        let at = uv + vec2f(f32(n % 3 - 1), f32(n / 3 - 1)) * block * 0.33;
        now[n] = datamosh_luma(textureSampleLevel(src, smp, at, 0.0));
    }
    var best = vec2f(0.0);
    var best_err = 1e9;
    for (var j = -3; j <= 3; j++) {
        for (var i = -3; i <= 3; i++) {
            let d = vec2f(f32(i), f32(j)) * step_uv;
            var err = 0.0;
            for (var n = 0; n < 9; n++) {
                let at = uv + vec2f(f32(n % 3 - 1), f32(n / 3 - 1)) * block * 0.33;
                err += abs(now[n] - datamosh_luma(textureSampleLevel(last, smp, at - d, 0.0)));
            }
            // a nudge towards standing still, so flat areas don't wander
            err += length(d * g.resolution) * 0.002;
            if err < best_err {
                best_err = err;
                best = d;
            }
        }
    }
    let before = textureLoad(motion, vec2i(uv / block), 0).w;
    // a kick lands when the envelope jumps, even one still high from the last
    let kicked = select(0.0, 1.0, music > 0.0 && g.kick > 0.6 && g.kick > before + 0.15);
    return vec4f(best, kicked, g.kick);
}

// The moshed picture: last frame's, each block carried along by its move; a fresh frame on
// the clock's turn or a kick
fn buffer_mosh(uv: vec2f, px: vec2f) -> vec4f {
    let dims = vec2f(textureDimensions(motion));
    let m = textureLoad(motion, vec2i(clamp(uv * dims, vec2f(0.0), dims - 1.0)), 0);
    let now = textureSampleLevel(src, smp, uv, 0.0);
    let moved = textureSampleLevel(mosh, smp, uv - m.xy * drag, 0.0);
    let before = g.beats - g.delta * g.bpm / 60.0;
    let turn = every > 0.0 && floor(g.beats / max(every, 0.01)) != floor(before / max(every, 0.01));
    if turn || m.z > 0.5 || moved.a == 0.0 {
        return now;
    }
    // a little of the real picture seeps in, so the smear never goes stale for good
    return mix(moved, now, 1.0 - exp(-g.delta * leak * 4.0));
}

fn buffer_last(uv: vec2f, px: vec2f) -> vec4f {
    return textureSampleLevel(src, smp, uv, 0.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    return textureSample(mosh, smp, uv);
}
