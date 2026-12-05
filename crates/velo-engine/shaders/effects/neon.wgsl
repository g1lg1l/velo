/*{
  "name": "Neon",
  "category": "effect",
  "description": "The picture's edges bent into neon tubes over the dark, a white-hot core in a wide colored halo, colored by the picture, a tint or both; with music up the glow pulses and flickers on the kick.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "buffers": [{ "id": "tubes", "scale": 0.25 }, { "id": "wide", "scale": 0.25 }, { "id": "halo", "scale": 0.25 }],
  "params": [
    { "id": "width", "type": "float", "default": 1.5, "min": 0.5, "max": 4.0 },
    { "id": "threshold", "type": "float", "default": 0.1, "min": 0.0, "max": 0.6 },
    { "id": "glow", "type": "float", "default": 1.5, "min": 0.0, "max": 4.0 },
    { "id": "tint", "type": "color", "default": [1.0, 0.2, 0.7, 1.0] },
    { "id": "picture", "type": "float", "default": 1.0, "min": 0.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

// The edge at uv, from the brightness of the 3 x 3 taps `d` apart: in x how lit its tube is
// (past the threshold, 0..1), in yzw the tube's color: the brighter side's at full strength,
// so a dark picture still lights bright tubes, and the tint as far as that is grey
fn neon_edge(uv: vec2f, d: vec2f) -> vec4f {
    var l: array<f32, 9>;
    var top = vec4f(0.0);
    for (var k = 0; k < 9; k++) {
        let c = textureSampleLevel(src, smp, uv + vec2f(f32(k % 3 - 1), f32(k / 3 - 1)) * d, 0.0);
        l[k] = dot(c.rgb, vec3f(0.2126, 0.7152, 0.0722));
        top = select(top, c, l[k] > dot(top.rgb, vec3f(0.2126, 0.7152, 0.0722)));
    }
    let gx = l[2] + 2.0 * l[5] + l[8] - l[0] - 2.0 * l[3] - l[6];
    let gy = l[6] + 2.0 * l[7] + l[8] - l[0] - 2.0 * l[1] - l[2];
    // a black to white step is 1
    let e = smoothstep(threshold, threshold + 0.25, length(vec2f(gx, gy)) * 0.25);
    let hue = top.rgb / max(max(top.r, max(top.g, top.b)), 0.001);
    return vec4f(e, mix(tint.rgb, hue, picture * (1.0 - min(hue.r, min(hue.g, hue.b)))));
}

// at a quarter size, the tubes again, a quarter pixel apart, for the halo
fn buffer_tubes(uv: vec2f, px: vec2f) -> vec4f {
    let e = neon_edge(uv, 1.0 / vec2f(textureDimensions(tubes)));
    return vec4f(e.yzw * e.x, 1.0);
}

// the halo blurred one way and then the other, about a twentieth of the height across,
// wider on the kick; the 13 weights add up to 6.62
fn neon_reach() -> f32 {
    return 0.012 * (1.0 + 0.6 * music * g.kick);
}

fn buffer_wide(uv: vec2f, px: vec2f) -> vec4f {
    var sum = vec3f(0.0);
    for (var i = -6; i <= 6; i++) {
        let s = f32(i) / 6.0;
        sum += textureSampleLevel(tubes, smp, uv + vec2f(s * 2.0 * neon_reach() / g.aspect, 0.0), 0.0).rgb * exp(-2.5 * s * s);
    }
    return vec4f(sum / 6.62, 1.0);
}

fn buffer_halo(uv: vec2f, px: vec2f) -> vec4f {
    var sum = vec3f(0.0);
    for (var i = -6; i <= 6; i++) {
        let s = f32(i) / 6.0;
        sum += textureSampleLevel(wide, smp, uv + vec2f(0.0, s * 2.0 * neon_reach()), 0.0).rgb * exp(-2.5 * s * s);
    }
    return vec4f(sum / 6.62, 1.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let e = neon_edge(uv, width / g.resolution);
    // the gas buzzes: on a kick each frame a little brighter or dimmer than the last
    let flicker = fract(sin(floor(g.time * 30.0) * 91.3458) * 43758.5453);
    let pulse = 1.0 + music * g.kick * (0.5 + 1.5 * flicker);
    // the tube's own color, going white where it's lit hardest, and its halo
    let core = mix(e.yzw, vec3f(1.0), 0.6 * smoothstep(0.6, 1.0, e.x)) * e.x;
    let light = core * (0.75 + 0.25 * pulse) + textureSample(halo, smp, uv).rgb * glow * pulse;
    // over the dark: what's see-through stays so, but for the light itself
    let a = textureSample(src, smp, uv).a;
    return vec4f(light, max(a, clamp(max(light.r, max(light.g, light.b)), 0.0, 1.0)));
}
