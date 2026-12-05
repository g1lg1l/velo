/*{
  "name": "Nebula",
  "category": "generator",
  "description": "Drifting through clouds of glowing gas in two colors, dark dust lining them and stars shining through; the highs make the stars sparkle",
  "params": [
    { "id": "speed", "type": "float", "default": 0.3, "min": 0.0, "max": 2.0 },
    { "id": "density", "type": "float", "default": 1.0, "min": 0.0, "max": 2.0 },
    { "id": "dust", "type": "float", "default": 0.7, "min": 0.0, "max": 1.5 },
    { "id": "stars", "type": "float", "default": 1.0, "min": 0.0, "max": 2.0 },
    { "id": "color_a", "type": "color", "default": [1.0, 0.3, 0.55, 1.0] },
    { "id": "color_b", "type": "color", "default": [0.2, 0.55, 1.0, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ],
  "buffers": [{ "id": "gas", "scale": 0.25 }]
}*/

fn scramble(h0: u32) -> f32 {
    let h = (h0 ^ (h0 >> 16u)) * 2246822519u;
    return f32(h ^ (h >> 13u)) / 4294967296.0;
}

// value noise in 3D: the next cell's product is one prime more
fn noise3(p: vec3f) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let n = bitcast<vec3u>(vec3i(i));
    let x0 = n.x * 1597334677u;
    let x1 = x0 + 1597334677u;
    let y0 = n.y * 3812015801u;
    let y1 = y0 + 3812015801u;
    let z0 = n.z * 2654435761u;
    let z1 = z0 + 2654435761u;
    let a = mix(mix(scramble(x0 ^ y0 ^ z0), scramble(x1 ^ y0 ^ z0), u.x), mix(scramble(x0 ^ y1 ^ z0), scramble(x1 ^ y1 ^ z0), u.x), u.y);
    let b = mix(mix(scramble(x0 ^ y0 ^ z1), scramble(x1 ^ y0 ^ z1), u.x), mix(scramble(x0 ^ y1 ^ z1), scramble(x1 ^ y1 ^ z1), u.x), u.y);
    return mix(a, b, u.z);
}

fn fbm3(p: vec3f) -> f32 {
    var v = 0.0;
    var a = 0.5;
    var q = p;
    for (var i = 0; i < 4; i++) {
        v += a * noise3(q);
        q = q * 2.03 + vec3f(1.7, 9.2, 4.1);
        a *= 0.5;
    }
    return v;
}

// how far the eye has flown in
fn nebula_travel() -> f32 {
    return g.time * speed * 0.4;
}

// the gas, at a quarter of the canvas each way (it's soft, and the noise is most of the cost):
// a ray through sixteen slices fixed in space, so they don't swim as it flies. The gas glows and
// hides what's behind it, brighter and whiter where it's thick; the dust only hides, in clumps
// where there's gas. Its light in rgb, what gets through in alpha
fn buffer_gas(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    let travel = nebula_travel();
    let sway = vec2f(sin(travel * 0.13), cos(travel * 0.11)) * 1.5;
    let slice = 0.3;
    let first = floor(travel / slice) + 1.0;
    var light = vec3f(0.0);
    var through = 1.0;
    for (var i = 0; i < 16; i++) {
        let z = (first + f32(i)) * slice;
        let ahead = z - travel + 0.4;
        let at = vec3f(sway + p * ahead, z) * 1.6;
        // the gas pulled about by a slower field, so it comes in wisps rather than blobs
        let pull = noise3(at * 0.4 + vec3f(5.0, 1.0, 9.0));
        let n = fbm3(at + vec3f(pull * 1.6, -pull * 1.2, 0.0));
        // the near slices fade in as they come up, the far ones out into the dark
        let fade = clamp((z - travel) / (slice * 3.0), 0.0, 1.0) * (1.0 - f32(i) / 16.0);
        let glow = smoothstep(0.5, 0.78, n) * density * fade;
        let soot = dust * smoothstep(0.55, 0.75, noise3(at * 2.3 + vec3f(3.0))) * smoothstep(0.38, 0.55, n) * fade;
        let color = mix(color_a.rgb, color_b.rgb, smoothstep(0.35, 0.65, pull)) * (1.0 + 3.0 * glow * glow);
        light += color * glow * through * slice * 2.0;
        through *= exp(-(glow * 1.2 + soot * 6.0) * slice);
    }
    return vec4f(light, through);
}

// a star in this cell, or none: its place, its size and its sparkle
fn star_layer(p: vec2f, cells: f32, chance: f32, k: f32) -> vec3f {
    let s = p * cells;
    let n = bitcast<vec2u>(vec2i(floor(s) + k * 37.0));
    let x0 = n.x * 1597334677u;
    let y0 = n.y * 3812015801u;
    let h = scramble(x0 ^ y0);
    if h > chance {
        return vec3f(0.0);
    }
    let spot = vec2f(scramble((x0 + 110192069u) ^ y0), scramble(x0 ^ (y0 + 1176449659u))) * 0.6 + 0.2;
    let r = length(fract(s) - spot) / cells * g.resolution.y;
    // most faint, a few bright with a glow; some blue-white, most warm
    let bright = pow(h / chance, 4.0);
    let twinkle = 0.75 + 0.25 * sin(g.time * (2.0 + 5.0 * h) + h * 90.0);
    let sparkle = 1.0 + audio * (2.5 * g.high * step(0.5, fract(h * 13.0)) + 2.0 * g.hat * step(0.7, fract(h * 29.0)));
    let tint = mix(vec3f(1.0, 0.85, 0.7), vec3f(0.75, 0.85, 1.0), fract(h * 7.0));
    return tint * (exp(-r * r * 0.8) * (0.15 + 2.0 * bright) + 0.25 * bright * exp(-r * 0.35)) * twinkle * sparkle;
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    let cloud = textureSampleLevel(gas, smp, uv, 0.0);
    // three layers of stars, the near ones drifting past a little faster
    let travel = nebula_travel();
    var sky = vec3f(0.0);
    for (var l = 0; l < 3; l++) {
        let fl = f32(l);
        let drift = vec2f(0.02, 0.01) * travel * (1.0 + fl);
        sky += star_layer(p + drift, 60.0 - 18.0 * fl, 0.18, fl);
    }
    let back = mix(vec3f(0.004, 0.003, 0.012), vec3f(0.01, 0.006, 0.02), uv.y);
    let col = back + sky * stars * cloud.a + cloud.rgb;
    return vec4f(1.0 - exp(-col * 1.4), 1.0);
}
