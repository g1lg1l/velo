/*{
  "name": "Swarm",
  "category": "generator",
  "description": "A swarm gathers into a ring, a figure eight, a star and a spiral. Points keep drifting as the figure changes, and bass scatters them.",
  "buffers": [{ "id": "dots", "scale": 0.25 }, { "id": "sparks", "scale": 0.5 }],
  "params": [
    { "id": "every", "type": "float", "default": 4.0, "min": 1.0, "max": 16.0 },
    { "id": "speed", "type": "float", "default": 0.7, "min": 0.0, "max": 3.0 },
    { "id": "drift", "type": "float", "default": 0.6, "min": 0.0, "max": 2.0 },
    { "id": "size", "type": "float", "default": 1.0, "min": 0.5, "max": 2.0 },
    { "id": "tint", "type": "color", "default": [0.3, 1.0, 0.6, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

fn swarm_shape(shape: i32, u: f32) -> vec2f {
    let a = 6.2831853 * u;
    let circle = vec2f(cos(a), sin(a));
    switch shape {
        case 0: { return 0.72 * circle; }
        case 1: { return vec2f(1.02 * sin(a), 0.53 * sin(2.0 * a)); }
        case 2: {
            let k = floor(u * 10.0);
            let start = 0.62831853 * k - 1.5707963;
            let r = select(vec2f(0.87, 0.40), vec2f(0.40, 0.87), i32(k) % 2 == 1);
            let b = start + 0.62831853;
            return mix(r.x * vec2f(cos(start), sin(start)), r.y * vec2f(cos(b), sin(b)), fract(u * 10.0));
        }
        default: { return (0.12 + 0.80 * u) * vec2f(cos(a * 2.3), sin(a * 2.3)); }
    }
}

fn swarm_point(i: i32, count: i32) -> vec4f {
    let id = f32(i);
    let t = g.time * speed;
    let u = fract((id + 0.5) / f32(count) + t * 0.035);
    let clock = g.beats / every;
    let shape = i32(floor(clock)) % 4;
    let blend = smoothstep(0.55, 1.0, fract(clock));
    let center = mix(swarm_shape(shape, u), swarm_shape((shape + 1) % 4, u), blend);
    let seed = fract(vec3f(id * 0.754878, id * 0.56984, id * 0.618034));
    let motion = sin(t * (0.5 + seed.xy) + 32.0 * seed.yz) + 0.45 * cos(t * 1.7 + seed.zx * 42.0);
    let cloud = 0.016 + drift * (0.066 + 0.11 * sin(3.14159265 * blend)) + 0.065 * audio * g.bass;
    return vec4f(center + cloud * motion, seed.z, 0.5 + 0.5 * sin(u * 6.2831853 + t * 0.3));
}

fn buffer_dots(uv: vec2f, px: vec2f) -> vec4f {
    let dims = vec2i(textureDimensions(dots));
    let cell = vec2i(uv * vec2f(dims));
    let groups = min(16, dims.y);
    let per_group = min(8, dims.x - 1);
    if (cell.y >= groups || cell.x > per_group) { return vec4f(0.0); }
    let base = cell.y * per_group;
    let count = max(1, groups * per_group);
    if (cell.x > 0) { return swarm_point(base + cell.x - 1, count); }
    // Neighbours travel together. The first column holds their bounds so empty sky is cheap.
    var lo = vec2f(10.0);
    var hi = vec2f(-10.0);
    for (var j = 0; j < 8; j++) {
        if (j >= per_group) { break; }
        let p = swarm_point(base + j, count).xy;
        lo = min(lo, p);
        hi = max(hi, p);
    }
    return vec4f(lo, hi);
}

fn buffer_sparks(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv * 2.0 - 1.0) * vec2f(g.aspect, 1.0);
    let dims = vec2i(textureDimensions(dots));
    let groups = min(16, dims.y);
    let per_group = min(8, dims.x - 1);
    let pixel = 2.0 / f32(textureDimensions(sparks).y);
    var light = vec3f(0.0);
    for (var group = 0; group < 16; group++) {
        if (group >= groups) { break; }
        let box = textureLoad(dots, vec2i(0, group), 0);
        if (any(p < box.xy - 0.14) || any(p > box.zw + 0.14)) { continue; }
        for (var j = 0; j < 8; j++) {
            if (j >= per_group) { break; }
            let point = textureLoad(dots, vec2i(j + 1, group), 0);
            let delta = p - point.xy;
            let d2 = dot(delta, delta);
            let radius = (0.006 + 0.011 * point.z) * size;
            let core = 1.0 - smoothstep(max(0.0, radius - pixel * 0.6), radius + pixel, sqrt(d2));
            let halo = 1.0 / (1.0 + d2 * 720.0);
            let hue = mix(tint.rgb, tint.gbr, 0.74 * point.w);
            light += mix(hue, vec3f(1.0), 0.58) * core + hue * (0.29 + point.z * 0.23) * halo * halo;
        }
    }
    let air = mix(tint.brg, vec3f(0.13, 0.14, 0.32), 0.6) * (0.16 + 0.29 * exp(-2.2 * dot(p, p)));
    return vec4f(air + 1.0 - exp(-light * 1.5), 1.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    return vec4f(textureSampleLevel(sparks, smp, uv, 0.0).rgb, 1.0);
}
