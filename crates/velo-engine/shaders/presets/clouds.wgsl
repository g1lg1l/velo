/*{
  "name": "Clouds",
  "category": "generator",
  "description": "A storm at dusk seen from under it: heavy clouds rolling in overhead, their bellies and far edges lit by the last light on the horizon, stars in the gaps, and lightning inside them lighting them from within, now and then by itself and on every kick; the bass thickens them",
  "params": [
    { "id": "scale", "type": "float", "default": 1.0, "min": 0.3, "max": 4.0 },
    { "id": "speed", "type": "float", "default": 0.15, "min": 0.0, "max": 1.0 },
    { "id": "cover", "type": "float", "default": 0.55, "min": 0.0, "max": 1.0 },
    { "id": "storm", "type": "float", "default": 0.5, "min": 0.0, "max": 1.0 },
    { "id": "sky", "type": "color", "default": [0.05, 0.08, 0.3, 1.0] },
    { "id": "glow", "type": "color", "default": [1.0, 0.3, 0.12, 1.0] },
    { "id": "flash", "type": "color", "default": [0.7, 0.8, 1.0, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

// a random number 0..1 for each whole cell
fn hash(c: vec2f) -> f32 {
    let n = bitcast<vec2u>(vec2i(floor(c)));
    var h = (n.x * 1597334677u) ^ (n.y * 3812015801u);
    h = (h ^ (h >> 16u)) * 2246822519u;
    return f32(h ^ (h >> 13u)) / 4294967296.0;
}

fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2f(1.0, 0.0)), u.x), mix(hash(i + vec2f(0.0, 1.0)), hash(i + vec2f(1.0, 1.0)), u.x), u.y);
}

// octaves of noise, each turned a little so no grid shows, the small ones churning faster
fn fbm(start: vec2f, t: f32, octaves: i32) -> f32 {
    var p = start;
    var sum = 0.0;
    var amp = 0.5;
    for (var i = 0; i < octaves; i++) {
        sum += amp * noise(p);
        p = mat2x2f(1.6, 1.2, -1.2, 1.6) * p + vec2f(1.7, 9.2 + t);
        amp *= 0.5;
    }
    return sum;
}

// a stroke of lightning inside the clouds (xy: where on the cloud deck, z: how bright now)
fn stroke(id: f32, bright: f32) -> vec3f {
    let depth = 1.3 + 3.5 * hash(vec2f(id, 11.0));
    return vec3f((hash(vec2f(id, 3.0)) - 0.5) * 1.3 * depth, depth, bright);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    // looking up and ahead, y up: the horizon just under the picture, the sun gone down behind it
    let s = vec2f((uv.x - 0.5) * g.aspect, 0.5 - uv.y);
    let d = normalize(vec3f(s.x, s.y + 0.62, 1.0));
    let t = g.time * speed;
    let bass = audio * g.bass;
    // where this ray meets the bottom of the cloud deck
    let deck = d.xz / d.y;
    let low = exp(-d.y * 5.0);
    let sunward = exp(-d.x * d.x * 2.5);

    // the sky behind: night overhead, the afterglow low down, stars
    var col = sky.rgb * (0.16 + 0.7 * low) + glow.rgb * low * low * (2.4 * sunward + 0.15) + sqrt(glow.rgb) * pow(low, 6.0) * sunward;
    let star = hash(floor(px * 0.5 * 1080.0 / g.resolution.y));
    col += vec3f(0.8, 0.9, 1.0) * step(0.997, star) * (0.5 + 0.5 * sin(g.time * 3.0 + star * 4000.0)) * (1.0 - low);

    // the storm clouds rolling in, their billows pushed about by a slower noise
    var q = deck * scale * 1.4 + vec2f(t * 0.3, t);
    q += 0.5 * vec2f(noise(q * 0.6 + vec2f(3.1, t * 0.4)), noise(q * 0.6 + vec2f(8.7, -t * 0.3))) - 0.25;
    let n = fbm(q, t * 0.5, 6);
    let edge = 0.68 - 0.42 * (cover + 0.15 * bass);
    let dense = smoothstep(edge, edge + 0.1, n);
    // lit by the horizon ahead: the sides where the cloud thins toward it glow, those turned
    // away and its thick middle are dark against the sky; and the light shines through its
    // thin edges
    let slope = (n - fbm(q + vec2f(0.0, 0.14), t * 0.5, 5)) * 8.0;
    let lit = clamp(0.3 + slope, 0.0, 1.0) * (0.45 + 0.55 * low) * (1.0 - 0.6 * smoothstep(edge + 0.1, edge + 0.3, n));
    let thin = dense * (1.0 - dense) * 4.0;
    var cloud = sky.rgb * (0.12 + 0.5 * clamp(0.5 - slope, 0.0, 1.0)) + glow.rgb * (1.9 * lit * lit * (0.4 + 0.6 * lit) + 1.4 * thin * (0.15 + 0.85 * low * sunward));

    // lightning: one stroke now and then, flickering as it dies, and one on the kick, each beat's
    // somewhere new; it lights the cloud from inside, its thick lobes dark against the glow
    let tick = g.time * 0.7;
    let since = fract(tick);
    let own = step(hash(vec2f(floor(tick), 5.0)), storm) * exp(-since * 5.0) * (0.55 + 0.45 * cos(since * 60.0));
    let s1 = stroke(floor(tick), own);
    let s2 = stroke(floor(g.beats) + 0.5, audio * g.kick);
    let bolt = s1.z / (1.0 + 1.5 * dot(deck - s1.xy, deck - s1.xy)) + s2.z / (1.0 + 1.5 * dot(deck - s2.xy, deck - s2.xy));
    let lobes = 1.0 - smoothstep(edge + 0.05, edge + 0.35, n);
    cloud += flash.rgb * bolt * (0.45 + 2.7 * lobes * lobes);

    // far off they sink into the haze
    let haze = exp(-length(deck) * 0.07);
    cloud = mix(sky.rgb * 0.4 + glow.rgb * 0.5 * low * sunward, cloud, haze);
    col = mix(col, cloud, dense * 0.95) + flash.rgb * bolt * 0.05;
    return vec4f(1.0 - exp(-1.5 * col), 1.0);
}
