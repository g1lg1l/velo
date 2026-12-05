/*{
  "name": "Fractal World",
  "category": "generator",
  "description": "A flight without end through a world of nested domes and beads at dusk: a low sun gilds their near sides and throws long shadows, the far ones pale into a blue haze that glows towards the sun; the bass reshapes the folds and the kick lights the beads in their seams",
  "buffers": [{ "id": "scout", "scale": 0.125 }, { "id": "land", "scale": 0.42 }],
  "params": [
    { "id": "speed", "type": "float", "default": 0.5, "min": 0.0, "max": 3.0 },
    { "id": "shape", "type": "float", "default": 1.2, "min": 1.0, "max": 1.5 },
    { "id": "detail", "type": "int", "default": 7, "min": 3, "max": 9 },
    { "id": "fog", "type": "float", "default": 1.0, "min": 0.0, "max": 2.0 },
    { "id": "light", "type": "color", "default": [1.0, 0.6, 0.28, 1.0] },
    { "id": "sky", "type": "color", "default": [0.1, 0.35, 0.85, 1.0] },
    { "id": "glow", "type": "color", "default": [1.0, 0.2, 0.5, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

const FOCAL = 0.9;
const FAR = 12.0;

// the world: space folded into itself over and over (an Apollonian packing). x: the distance
// to it, y: how near the folds came to their middles, where the beads sit
fn world(start: vec3f, folds: i32) -> vec2f {
    // the bass breathes the folds wider
    let s = shape + 0.04 * sin(0.15 * g.time) + 0.06 * audio * g.bass;
    var p = start;
    var scale = 1.0;
    var bead = 100.0;
    for (var i = 0; i < folds; i++) {
        p = 2.0 * fract(0.5 * p + 0.5) - 1.0;
        let r2 = dot(p, p);
        bead = min(bead, r2);
        let k = s / r2;
        p *= k;
        scale *= k;
    }
    return vec2f(0.33 * abs(p.y) / scale, bead);
}

struct Ray {
    eye: vec3f,
    dir: vec3f,
}

// low over the ground between two decks, weaving ahead, the look swinging towards the sun and off it
fn camera(uv: vec2f) -> Ray {
    let t = g.time * speed;
    let eye = vec3f(1.0 + 0.6 * sin(0.17 * t), 0.5 + 0.22 * sin(0.29 * t), 0.5 * t);
    let yaw = 0.5 * sin(0.11 * t) + 0.3;
    let look = normalize(vec3f(sin(yaw), 0.1 * sin(0.19 * t), cos(yaw)));
    let right = normalize(vec3f(look.z, 0.0, -look.x));
    let q = (uv - 0.5) * vec2f(g.aspect, -1.0);
    return Ray(eye, normalize(FOCAL * look + q.x * right + q.y * cross(look, right)));
}

// one ray for every dozen of the picture's: how far the world stays out of the cone they fill
fn buffer_scout(uv: vec2f, px: vec2f) -> vec4f {
    let ray = camera(uv);
    let spread = 0.8 / (FOCAL * f32(textureDimensions(scout).y));
    var travel = 0.02;
    var clear = travel;
    for (var i = 0; i < 48; i++) {
        let d = world(ray.eye + ray.dir * travel, detail).x;
        if d < spread * travel || travel > FAR {
            break;
        }
        clear = travel;
        travel += d;
    }
    return vec4f(select(clear, FAR, travel > FAR), 0.0, 0.0, 1.0);
}

fn buffer_land(uv: vec2f, px: vec2f) -> vec4f {
    let ray = camera(uv);
    let sun = normalize(vec3f(-0.7, 0.3, 0.3));
    var travel = textureLoad(scout, vec2i(uv * vec2f(textureDimensions(scout))), 0).x;
    var hit = vec2f(0.0);
    for (var i = 0; i < 28; i++) {
        hit = world(ray.eye + ray.dir * travel, detail);
        if hit.x < 0.0013 * travel || travel > FAR {
            break;
        }
        travel += hit.x;
    }
    // the haze: blue, glowing with the sun's color towards it
    let toward = max(dot(ray.dir, sun), 0.0);
    let haze = sky.rgb * 0.42 + light.rgb * (0.3 * pow(toward, 4.0) + 1.0 * pow(toward, 40.0));
    var col = haze;
    if travel < FAR {
        let p = ray.eye + ray.dir * travel;
        let e = 0.0015 * travel;
        let n = normalize(vec3f(world(p + vec3f(e, 0.0, 0.0), detail).x, world(p + vec3f(0.0, e, 0.0), detail).x, world(p + vec3f(0.0, 0.0, e), detail).x) - hit.x);
        // the sun's shadow, soft where its edge is far from what throws it; the finest folds throw none
        var lit = 1.0;
        var reach = 0.03;
        for (var i = 0; i < 5; i++) {
            let d = world(p + n * 0.006 + sun * reach, detail - 2).x;
            lit = min(lit, 10.0 * d / reach);
            reach += clamp(d, 0.03, 0.35);
        }
        lit = clamp(lit, 0.0, 1.0) * max(dot(n, sun), 0.0);
        // dim in the creases, where the world closes in round the point
        let crease = 0.25 + 0.75 * clamp(3.0 * world(p + n * 0.08, detail - 2).x / 0.08, 0.0, 1.0);
        let facing = clamp(dot(n, -ray.dir), 0.0, 1.0);
        col = vec3f(0.6) * (light.rgb * 3.0 * lit + sky.rgb * (0.18 + 0.17 * n.y) * crease);
        col += light.rgb * 0.4 * pow(1.0 - facing, 4.0) * toward * crease;
        // the beads in the seams glow
        col += glow.rgb * pow(clamp(1.0 - 2.5 * hit.y, 0.0, 1.0), 6.0) * (0.35 + 2.5 * audio * g.kick);
        col = mix(haze, col, exp(-0.16 * fog * travel) * smoothstep(FAR, 0.7 * FAR, travel));
    }
    return vec4f(col, 1.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    return vec4f(1.0 - exp(-1.6 * textureSampleLevel(land, smp, uv, 0.0).rgb), 1.0);
}
