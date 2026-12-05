/*{
  "name": "Mandelbox",
  "category": "generator",
  "description": "A flight down an endless hall folded out of a Mandelbox's two folds: pillars of stacked beads with beaded ribs vaulting between them, lit hard by a lantern flying ahead that throws their shadows long, a colored dusk in the shadows, the far bays sinking into black; the bass opens the view and the kick flares the lantern",
  "buffers": [{ "id": "scout", "scale": 0.125 }, { "id": "hall", "scale": 0.5 }],
  "params": [
    { "id": "speed", "type": "float", "default": 0.5, "min": 0.0, "max": 4.0 },
    { "id": "detail", "type": "int", "default": 5, "min": 3, "max": 7 },
    { "id": "glow", "type": "float", "default": 1.0, "min": 0.0, "max": 2.0 },
    { "id": "fog", "type": "float", "default": 1.0, "min": 0.0, "max": 2.0 },
    { "id": "light", "type": "color", "default": [1.0, 0.7, 0.4, 1.0] },
    { "id": "tint", "type": "color", "default": [0.1, 0.25, 0.9, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

// half a bay of the hall: its pillars stand two of these apart
const BAY = vec3f(0.92, 0.9, 0.92);
const FOCAL = 0.9;
const FAR = 12.0;

// the distance to the hall: the Mandelbox's box fold and ball fold over and over, on a floor
// instead of a point, mirrored bay after bay so the flight never leaves it
fn hall_at(at: vec3f) -> f32 {
    let wide = 4.0 * BAY.xz;
    let m = BAY.xz - abs(fract((at.xz + BAY.xz) / wide) * wide - 2.0 * BAY.xz);
    var p = vec3f(m.x, at.y, m.y);
    var stretch = 1.0;
    for (var i = 0; i < detail; i++) {
        p = 2.0 * clamp(p, -BAY, BAY) - p;
        let turn = max(1.0 / dot(p, p), 1.0);
        p *= turn;
        stretch *= turn;
    }
    return 0.5 * abs(p.y) / stretch;
}

struct Ray {
    eye: vec3f,
    dir: vec3f,
}

// down the aisle between two rows of pillars, swaying, the bass opening the view
fn camera(uv: vec2f) -> Ray {
    let t = g.time * speed;
    let eye = vec3f(BAY.x + 0.2 * sin(0.37 * t), 0.62 + 0.12 * sin(0.23 * t), t);
    let look = normalize(vec3f(0.3 * sin(0.19 * t), 0.08 * sin(0.29 * t) - 0.03, 1.0));
    let right = normalize(vec3f(look.z, 0.0, -look.x));
    let q = (uv - 0.5) * vec2f(g.aspect, -1.0) * (1.0 + 0.15 * audio * g.bass);
    return Ray(eye, normalize(FOCAL * look + q.x * right + q.y * cross(look, right)));
}

// one ray for every 16 of the picture's: how far the hall stays out of the cone they fill
fn buffer_scout(uv: vec2f, px: vec2f) -> vec4f {
    let ray = camera(uv);
    let spread = 0.8 * (1.0 + 0.15 * audio * g.bass) / (FOCAL * f32(textureDimensions(scout).y));
    var travel = 0.02;
    var clear = travel;
    for (var i = 0; i < 56; i++) {
        let d = hall_at(ray.eye + ray.dir * travel);
        if d < spread * travel || travel > FAR {
            break;
        }
        clear = travel;
        travel += d;
    }
    return vec4f(select(clear, FAR, travel > FAR), 0.0, 0.0, 1.0);
}

fn buffer_hall(uv: vec2f, px: vec2f) -> vec4f {
    let ray = camera(uv);
    let t = g.time * speed;
    // the lantern, ahead in the aisle
    let lamp = vec3f(BAY.x - 0.25 * sin(0.37 * t + 1.0), 0.95 + 0.2 * sin(0.31 * t), t + 2.6 + 0.6 * sin(0.17 * t));
    let power = glow * (1.0 + 1.5 * audio * g.kick);
    var travel = textureLoad(scout, vec2i(uv * vec2f(textureDimensions(scout))), 0).x;
    var d = 0.0;
    for (var i = 0; i < 40; i++) {
        d = hall_at(ray.eye + ray.dir * travel);
        if d < 0.0015 * travel || travel > FAR {
            break;
        }
        travel += d;
    }
    var col = vec3f(0.0);
    if travel < FAR {
        let p = ray.eye + ray.dir * travel;
        let e = 0.002 * travel;
        let n = normalize(vec3f(hall_at(p + vec3f(e, 0.0, 0.0)), hall_at(p + vec3f(0.0, e, 0.0)), hall_at(p + vec3f(0.0, 0.0, e))) - d);
        // the lantern's light, and the shadow of whatever stands between: soft where its edge is far from what throws it
        let to = lamp - p;
        let span = length(to);
        let l = to / span;
        var lit = 1.0;
        var reach = 0.03;
        for (var i = 0; i < 8; i++) {
            if reach >= span {
                break;
            }
            let gap = hall_at(p + n * 0.004 + l * reach);
            lit = min(lit, 10.0 * gap / reach);
            reach += clamp(gap, 0.03, 0.5);
        }
        lit = clamp(lit, 0.0, 1.0) * max(dot(n, l), 0.0) * 6.0 * power / (1.0 + 0.8 * span * span);
        // dim in the creases, where the hall closes in round the point
        let crease = 0.2 + 0.8 * clamp(2.0 * hall_at(p + n * 0.08) / 0.08, 0.0, 1.0);
        col = vec3f(0.55) * (light.rgb * lit + tint.rgb * (0.22 + 0.12 * n.y) * crease);
        col *= exp(-0.3 * fog * travel) * smoothstep(FAR, 0.7 * FAR, travel);
    }
    // the lantern itself, where nothing stands before it, and its halo in the air
    let along = dot(lamp - ray.eye, ray.dir);
    let off = dot(lamp - ray.eye, lamp - ray.eye) - along * along;
    if along > 0.0 && travel > along {
        col += light.rgb * power * (0.003 / (off + 0.0015) + 0.02 / (off + 0.08));
    }
    return vec4f(col, 1.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    return vec4f(1.0 - exp(-1.6 * textureSampleLevel(hall, smp, uv, 0.0).rgb), 1.0);
}
