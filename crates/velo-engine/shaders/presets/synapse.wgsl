/*{
  "name": "Synapse",
  "category": "generator",
  "description": "A bright star appears on each beat and sends fine threads to its nearest older stars. The oldest constellations fade into the blue.",
  "buffers": [{ "id": "stars", "scale": 0.125 }, { "id": "sky", "scale": 0.5 }],
  "params": [
    { "id": "reach", "type": "float", "default": 1.0, "min": 0.55, "max": 1.35 },
    { "id": "lifetime", "type": "int", "default": 24, "min": 5, "max": 24 },
    { "id": "glow", "type": "float", "default": 1.0, "min": 0.2, "max": 2.0 },
    { "id": "tint", "type": "color", "default": [0.29, 0.78, 1.0, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

fn synapse_node(beat: f32) -> vec2f {
    // Integer mixing keeps old stars at the same positions throughout a long set.
    var h = bitcast<u32>(i32(beat)) * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    return (vec2f(f32(h & 65535u), f32(h >> 16u)) / 32767.5 - 1.0) * vec2f(g.aspect, 1.0) * (0.9 * reach);
}

fn buffer_stars(uv: vec2f, px: vec2f) -> vec4f {
    let dims = textureDimensions(stars);
    let xy = vec2u(uv * vec2f(dims));
    let age = i32(xy.y * dims.x + xy.x);
    if (age >= lifetime) { return vec4f(0.0); }
    let birth = floor(g.beats) - f32(age);
    let a = synapse_node(birth);
    var distances = vec2f(10000.0);
    var links = vec2f(1.0, 2.0);
    // Choose neighbours once per birth, before drawing any pixels of the threads.
    for (var j = 1; j < 24; j++) {
        if (j >= lifetime) { break; }
        let delta = synapse_node(birth - f32(j)) - a;
        let d = dot(delta, delta);
        if (d < distances.x) {
            distances = vec2f(d, distances.x);
            links = vec2f(f32(j), links.x);
        } else if (d < distances.y) {
            distances.y = d;
            links.y = f32(j);
        }
    }
    return vec4f(a, links);
}

fn buffer_sky(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv * 2.0 - 1.0) * vec2f(g.aspect, 1.0) + 0.045 * vec2f(sin(g.time * 0.41), cos(g.time * 0.37));
    let dims = vec2i(textureDimensions(stars));
    let count = min(lifetime, dims.x * dims.y);
    let phase = max(fract(g.beats), g.beat_phase);
    let pixel = 2.0 / f32(textureDimensions(sky).y);
    var nodes = vec3f(0.0);
    var threads = 0.0;
    for (var i = 0; i < 24; i++) {
        if (i >= count) { break; }
        let record = textureLoad(stars, vec2i(i % dims.x, i / dims.x), 0);
        let delta = p - record.xy;
        let age = f32(i) + phase;
        let fade = 1.0 - smoothstep(f32(count) * 0.2, f32(count), age);
        let d2 = dot(delta, delta);
        let hot = exp(-age * 1.65) * (0.6 + 1.8 * audio * g.kick);
        let size = 0.010 + 0.006 * fade + 0.012 * hot;
        let core = 1.0 - smoothstep(max(0.0, size - pixel), size + pixel, sqrt(d2));
        let halo = 1.0 / (1.0 + d2 * 240.0);
        let hue = mix(tint.rgb, vec3f(1.0, 0.48, 0.23), clamp(hot, 0.0, 1.0));
        nodes += fade * (mix(hue, vec3f(1.0), 0.64) * core + hue * glow * (0.65 + hot) * halo * (0.25 + 0.75 * halo));
        let grow = smoothstep(0.0, 0.78, age);
        for (var k = 0; k < 2; k++) {
            let older = record[2 + k];
            let end_fade = 1.0 - smoothstep(f32(count) * 0.45, f32(count), age + older);
            if (end_fade <= 0.0) { continue; }
            let edge = synapse_node(floor(g.beats) - f32(i) - older) - record.xy;
            let u = clamp(dot(delta, edge) / max(dot(edge, edge), 0.000001), 0.0, grow);
            let d = length(delta - edge * u);
            let ink = (1.0 - smoothstep(0.0010, 0.0030 + pixel, d)) * min(1.0, 0.005 / pixel + 0.38);
            threads += end_fade * grow * (0.78 * ink + 0.19 / (1.0 + 4500.0 * d * d));
        }
    }
    let night = vec3f(0.045, 0.085, 0.17) / (1.0 + 0.55 * dot(p, p));
    return vec4f(night + nodes + tint.rgb * threads, 1.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    return vec4f(textureSampleLevel(sky, smp, uv, 0.0).rgb, 1.0);
}
