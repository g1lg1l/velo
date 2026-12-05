/*{
  "name": "Gyroid",
  "category": "generator",
  "description": "A flight through two gyroid lattices wound through each other on black, one in each color: sleek rods of polished metal, their sheen shifting along the curves, their edges catching the light; the bass thickens them and shells of light run down them on the beat, flashing with the kick",
  "buffers": [{ "id": "lattice", "scale": 0.5 }],
  "params": [
    { "id": "speed", "type": "float", "default": 0.6, "min": 0.0, "max": 4.0 },
    { "id": "cells", "type": "float", "default": 1.5, "min": 0.8, "max": 3.0 },
    { "id": "thickness", "type": "float", "default": 0.22, "min": 0.08, "max": 0.4 },
    { "id": "glow", "type": "float", "default": 1.0, "min": 0.0, "max": 2.0 },
    { "id": "tint", "type": "color", "default": [0.05, 0.6, 1.0, 1.0] },
    { "id": "rim", "type": "color", "default": [1.0, 0.15, 0.6, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

// the gyroid: a film where this is 0, and two mazes of channels either side of it, one where
// it's high and one where it's low. The rods run down the middles of the channels
fn gyroid_at(p: vec3f) -> f32 {
    let q = p * cells;
    return dot(sin(q), cos(q.yzx));
}

fn buffer_lattice(uv: vec2f, px: vec2f) -> vec4f {
    let t = g.time * speed;
    // the rods fill their channels from the middle (1.5) out: the bass thickens them
    let skin = 1.5 - thickness * (1.0 + 0.4 * audio * g.bass);
    // straight down a line the field never passes 1 on: no rod ever stands in the way
    let eye = vec3f(vec2f(1.5707963) / cells, t);
    let look = normalize(vec3f(0.35 * sin(0.17 * t), 0.25 * sin(0.13 * t + 1.0), 1.0));
    let right = normalize(vec3f(look.z, 0.0, -look.x));
    let roll = 0.15 * t;
    let s = mat2x2f(cos(roll), sin(roll), -sin(roll), cos(roll)) * ((uv - 0.5) * vec2f(g.aspect, -1.0));
    let rd = normalize(0.9 * look + s.x * right + s.y * cross(look, right));
    var travel = 0.0;
    var d = 0.0;
    var halo = 0.0;
    // nothing shows this near the eye: a rod brushing past is cut open, not a wall across the picture
    var near = true;
    for (var i = 0; i < 56; i++) {
        // the field's slope is √3 at most
        d = (skin - abs(gyroid_at(eye + rd * travel))) / (1.74 * cells);
        if near {
            near = d < 0.0 || travel < 0.7;
            travel += max(abs(d), 0.03);
            continue;
        }
        if d < 0.001 * travel || travel > 14.0 {
            break;
        }
        halo += exp(-14.0 * d - 0.25 * travel);
        travel += d;
    }
    var col = vec3f(0.0);
    if travel < 14.0 {
        let p = eye + rd * travel;
        let q = p * cells;
        let sq = sin(q);
        let cq = cos(q);
        let side = sign(dot(sq, cq.yzx));
        let slope = cq * cq.yzx - sq.zxy * sq;
        let steep = length(slope);
        let n = -side * slope / steep;
        let facing = clamp(dot(n, -rd), 0.0, 1.0);
        let edge = pow(1.0 - facing, 3.0);
        // each lattice its color, a sheen of the other shifting along it with the curve and the angle
        let own = select(rim.rgb, tint.rgb, side > 0.0);
        let other = select(tint.rgb, rim.rgb, side > 0.0);
        let sheen = 0.5 - 0.5 * cos(6.2831853 * (1.6 * steep + 0.8 * facing));
        let metal = mix(own, other, 0.4 * sheen);
        let lamp = normalize(vec3f(-0.4, 0.6, -0.5));
        let shade = max(dot(n, lamp), 0.0);
        let shine = pow(max(dot(n, normalize(lamp - rd)), 0.0), 60.0);
        // shells of light running away from the eye: with the music a step a beat
        let clock = mix(0.5 * g.time, g.beats + smoothstep(0.0, 0.4, g.beat_phase), clamp(audio, 0.0, 1.0));
        let shell = pow(1.0 - abs(2.0 * fract(0.16 * travel - 0.5 * clock) - 1.0), 8.0);
        col = metal * (0.03 + 0.35 * shade + 1.2 * edge * (1.0 + audio * g.kick) + shell * (0.6 * glow + 1.5 * audio * g.kick)) + mix(vec3f(1.0), own, 0.3) * 1.5 * shine;
        col *= exp(-0.2 * travel);
    }
    // the air glows a little round the rods
    col += mix(tint.rgb, rim.rgb, 0.5) * 0.012 * glow * halo;
    return vec4f(col, 1.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    return vec4f(1.0 - exp(-1.5 * textureSampleLevel(lattice, smp, uv, 0.0).rgb), 1.0);
}
