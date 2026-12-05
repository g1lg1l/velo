/*{
  "name": "Beat Hold",
  "category": "effect",
  "description": "A stutter on the beat: every so many beats the picture stops dead for a quarter, a half or a whole beat and lets go; with music up a kick grabs a hold too.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "buffers": [{ "id": "clock", "scale": 0.0625 }, { "id": "held" }],
  "params": [
    { "id": "hold", "type": "int", "default": 1, "names": ["1/4 Beat", "1/2 Beat", "1 Beat"] },
    { "id": "every", "type": "float", "default": 1.0, "min": 0.25, "max": 16.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// The clock, the same in every texel: in x the beats since the last hold began (kept short, as
// the buffer is half floats), in y the kick as it was, in z where it was in its `every` beats
// (0..1), in w 1 once drawn (so nothing is held before the first grab) and 2 on the frame a
// hold begins
fn buffer_clock(uv: vec2f, px: vec2f) -> vec4f {
    let last = textureLoad(clock, vec2i(0), 0);
    let dt = g.delta * g.bpm / 60.0;
    // a turn is that phase starting over as the clock really moved: a stopped clock never turns,
    // and the half way margin keeps half-float rounding from reading as one
    let phase = fract(g.beats / max(every, 0.01));
    let turn = last.z - phase > 0.5;
    // a kick lands when the envelope jumps, even one still high from the last
    let kicked = music * g.kick > 0.5 && g.kick > last.y + 0.15;
    let grab = (turn || kicked) && last.w > 0.0;
    let since = select(select(4.0, min(last.x + dt, 4.0), last.w > 0.0), 0.0, grab);
    return vec4f(since, g.kick, phase, select(1.0, 2.0, grab));
}

// what's shown: the picture, kept as it was the frame a hold began until the hold is over
fn buffer_held(uv: vec2f, px: vec2f) -> vec4f {
    let c = textureLoad(clock, vec2i(0), 0);
    if c.w > 1.5 || c.x >= 0.25 * exp2(f32(hold)) {
        return textureSampleLevel(src, smp, uv, 0.0);
    }
    return textureSampleLevel(held, smp, uv, 0.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    return textureSample(held, smp, uv);
}
