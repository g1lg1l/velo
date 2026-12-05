/*{
  "name": "Ferrofluid",
  "category": "generator",
  "description": "A pool of glossy black ferrofluid over a magnet: spikes stand up along the field's lines, tallest over the magnet and leaning outward round it, mirroring the lights of a studio; the bass pulls them taller and wider, the kick snaps them sharp",
  "params": [
    { "id": "size", "type": "float", "default": 1.0, "min": 0.3, "max": 1.4 },
    { "id": "spikes", "type": "float", "default": 0.7, "min": 0.0, "max": 1.0 },
    { "id": "count", "type": "float", "default": 8.0, "min": 3.0, "max": 16.0 },
    { "id": "sharpness", "type": "float", "default": 1.8, "min": 1.0, "max": 5.0 },
    { "id": "speed", "type": "float", "default": 0.3, "min": 0.0, "max": 2.0 },
    { "id": "spin", "type": "float", "default": 0.02, "min": -1.0, "max": 1.0 },
    { "id": "position", "type": "vec2", "default": [0.0, 0.0], "min": -1.0, "max": 1.0 },
    { "id": "color", "type": "color", "default": [0.01, 0.01, 0.015, 1.0] },
    { "id": "shine", "type": "color", "default": [1.0, 0.97, 0.92, 1.0] },
    { "id": "rim", "type": "color", "default": [0.05, 0.75, 1.0, 1.0] },
    { "id": "glow", "type": "color", "default": [1.0, 0.3, 0.08, 1.0] },
    { "id": "background", "type": "color", "default": [0.0, 0.0, 0.0, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

// the field now (x: how far it reaches, y: how tall its spikes stand, z: how sharp they are,
// w: the turn of their lattice)
fn magnet() -> vec4f {
    let pull = audio * g.bass;
    let snap = audio * g.kick;
    let reach = size * (1.0 + 0.2 * pull);
    let tall = size * 0.65 * min(spikes + 0.45 * pull + 0.3 * snap, 1.5);
    return vec4f(reach, tall, sharpness * (1.0 + 0.6 * snap), 6.2831853 * spin * g.time + 0.4);
}

// the fluid over the point where the field line through p leaves the pool (x: its height,
// y: how tall a spike may stand there, z: how far up its spike it is, 0 in the valleys)
fn fluid(p: vec3f, m: vec4f) -> vec3f {
    let t = g.time * speed;
    // the lines fan out of the magnet, under the pool: higher up, the spikes lean outward
    let depth = 1.5 * size;
    let q = p.xz * depth / (depth + max(p.y, 0.0)) - 0.06 * size * vec2f(sin(t * 0.9), cos(t * 0.7));
    let r = length(q) / m.x;
    let field = max(exp(-2.5 * r * r * r) - 0.03, 0.0);
    // three waves a third of a turn apart: their crests meet in a honeycomb of peaks
    let u = mat2x2f(cos(m.w), sin(m.w), -sin(m.w), cos(m.w)) * q * (3.6276 * count / m.x);
    let w = (cos(u.x) + cos(0.5 * u.x + 0.8660254 * u.y) + cos(0.5 * u.x - 0.8660254 * u.y) + 1.5) / 4.5;
    // a slow swell running outward, and rings the bass sends across the pool
    let tall = m.y * field * (0.85 + 0.15 * sin(r * 7.0 - t * 3.0));
    let ring = 0.004 * size * audio * g.bass * sin(r * 26.0 - g.bass_time * 9.0) / (1.0 + 2.0 * r * r);
    let up = pow(w, m.z);
    return vec3f(0.12 * size * exp(-r * r) + tall * up + ring, tall, up);
}

// the lights the fluid mirrors: behind the camera a white box and, under it, a tube standing
// upright (a line of light down each spike), another box overhead, and walls lit low down in two
// colors, one from each side: the pool shows them and the spikes' edges catch them
fn studio(d: vec3f) -> vec3f {
    let box = 0.6 * smoothstep(0.6, 0.2, abs(d.x)) * smoothstep(0.28, 0.06, abs(d.y - 0.44));
    let tube = 0.45 * smoothstep(0.3, 0.02, abs(d.x + 0.1)) * smoothstep(-0.55, -0.3, d.y) * smoothstep(0.2, 0.0, d.y);
    let front = (box + tube) * step(d.z, 0.0);
    let over = smoothstep(0.82, 0.95, d.y);
    let low = exp(-30.0 * (d.y - 0.1) * (d.y - 0.1));
    let wall = low * mix(0.2 + 1.2 * d.x * d.x, 1.0, smoothstep(-0.2, 0.3, d.z));
    return background.rgb + shine.rgb * (7.0 * front + 2.5 * over) + mix(rim.rgb, glow.rgb, smoothstep(-0.4, 0.4, d.x)) * wall * 3.5;
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let m = magnet();
    // a camera looking down on the pool from the front, y up
    let q = (uv - 0.5 - position * 0.5) * vec2f(g.aspect, -1.0);
    let ro = vec3f(0.0, 1.5, -2.2);
    let fwd = normalize(vec3f(0.0, 0.16, -0.16) - ro);
    let right = vec3f(1.0, 0.0, 0.0);
    let rd = normalize(q.x * right + q.y * cross(fwd, right) + 1.45 * fwd);
    if rd.y > -0.02 {
        return vec4f(background.rgb, 1.0);
    }
    // the pool's floor, and the stretch of the ray where spikes can be: under their tips, inside
    // the ball the field reaches
    let floor_t = ro.y / -rd.y;
    let top = 0.13 * size + m.y;
    let reach = 2.1 * m.x + top;
    let b = dot(ro, rd);
    let h = b * b - dot(ro, ro) + reach * reach;
    var t = floor_t;
    if h > 0.0 {
        t = max((ro.y - top) / -rd.y, -b - sqrt(h));
        let far = min(floor_t, -b + sqrt(h));
        // the steepest a spike of height 1 gets: the step shortens by it, so none is stepped through
        let steep = (1.6 + 0.7 * m.z) * count / (2.0 * m.x);
        var before = t;
        for (var i = 0; i < 72; i++) {
            if t > far {
                t = floor_t;
                break;
            }
            let p = ro + rd * t;
            let f = fluid(p, m);
            let d = p.y - f.x;
            if d < 0.0008 * t {
                // gone under: halve back to the surface
                if d < 0.0 {
                    var lo = before;
                    for (var j = 0; j < 5; j++) {
                        let mid = 0.5 * (lo + t);
                        let pm = ro + rd * mid;
                        if pm.y < fluid(pm, m).x {
                            t = mid;
                        } else {
                            lo = mid;
                        }
                    }
                }
                break;
            }
            before = t;
            t += 1.25 * d / sqrt(1.0 + steep * steep * f.y * f.y);
        }
        t = min(t, floor_t);
    }
    let p = ro + rd * t;
    // the slope over a pixel or so, so the far spikes don't sparkle
    let e = vec2f(max(0.0012 * t, 0.002), 0.0);
    let here = fluid(p, m);
    let n = normalize(vec3f(fluid(p - e.xyy, m).x - fluid(p + e.xyy, m).x, 2.0 * e.x, fluid(p - e.yyx, m).x - fluid(p + e.yyx, m).x));
    let mirror = reflect(rd, n);
    // black oil: it mirrors little head on and nearly all at a glancing angle; down among tall
    // spikes their neighbors hide the lights
    let fresnel = 0.07 + 0.93 * pow(1.0 - max(dot(-rd, n), 0.0), 5.0);
    let among = clamp(here.y * count / m.x * 0.6, 0.0, 1.0);
    let open = 1.0 - among * (1.0 - smoothstep(-0.05, 0.5, here.z)) * 0.7;
    let flash = 1.0 + 0.6 * audio * g.kick;
    var col = color.rgb * (0.4 + 0.6 * n.y) + studio(mirror) * fresnel * open * flash;
    // the far end of the pool fades into the dark
    col = mix(background.rgb, col, exp(-0.02 * t * t));
    return vec4f(1.0 - exp(-1.6 * col), 1.0);
}
