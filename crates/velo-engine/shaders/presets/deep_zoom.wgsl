/*{
  "name": "Deep Zoom",
  "category": "generator",
  "description": "An endless zoom into the Mandelbrot set where three of its threads meet, each step down the same as the one before, in smooth bands of color with a glow along the threads; the music pushes the zoom, the bass the bands, the kick lights the threads",
  "params": [
    { "id": "speed", "type": "float", "default": 0.25, "min": 0.0, "max": 2.0 },
    { "id": "bands", "type": "float", "default": 0.12, "min": 0.01, "max": 0.5 },
    { "id": "flow", "type": "float", "default": 0.1, "min": -1.0, "max": 1.0 },
    { "id": "glow", "type": "float", "default": 1.0, "min": 0.0, "max": 3.0 },
    { "id": "detail", "type": "int", "default": 160, "min": 32, "max": 400 },
    { "id": "color_a", "type": "color", "default": [0.06, 0.02, 0.28, 1.0] },
    { "id": "color_b", "type": "color", "default": [1.0, 0.15, 0.45, 1.0] },
    { "id": "color_c", "type": "color", "default": [0.1, 0.75, 1.0, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

// The point the zoom heads for: c where 0's orbit lands on a fixed point after four steps, where
// three threads of the set meet. Round it the set looks the same again 2.34 times nearer and
// turned 1.3 degrees (the fixed point's multiplier, cubed), and it takes three more iterations to
// escape; three such steps down, at the edge of a float's reach, the view starts over.
const TARGET = vec2f(-0.101096363846, 0.956286510809);
const STEP_LOG = 0.851768;
const STEP_TURN = -0.023399;
const STEPS = 3.0;
const FAR = 0.006;

// the colors in a loop: a to b to c and back to a
fn deep_palette(t: f32) -> vec3f {
    let x = fract(t) * 3.0;
    let f = smoothstep(0.0, 1.0, fract(x));
    if x < 1.0 {
        return mix(color_a.rgb, color_b.rgb, f);
    }
    if x < 2.0 {
        return mix(color_b.rgb, color_c.rgb, f);
    }
    return mix(color_c.rgb, color_a.rgb, f);
}

// the picture this many steps down
fn deep_view(uv: vec2f, depth: f32) -> vec3f {
    let height = FAR * exp(-depth * STEP_LOG);
    let a = -depth * STEP_TURN;
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0) * height;
    let c = TARGET + vec2f(p.x * cos(a) - p.y * sin(a), p.x * sin(a) + p.y * cos(a));

    // the orbit and its derivative by c, for the distance to the set
    var z = vec2f(0.0);
    var dz = vec2f(0.0);
    var n = 0;
    for (; n < detail; n++) {
        dz = 2.0 * vec2f(z.x * dz.x - z.y * dz.y, z.x * dz.y + z.y * dz.x) + vec2f(1.0, 0.0);
        z = vec2f(z.x * z.x - z.y * z.y, 2.0 * z.x * z.y) + c;
        if dot(z, z) > 65536.0 {
            break;
        }
    }
    if n >= detail {
        return color_a.rgb * 0.3;
    }
    let r2 = dot(z, z);
    // the smooth escape count, less the three iterations each step down adds, so the bands
    // stay put as it zooms
    let mu = f32(n) + 1.0 - log2(0.5 * log2(r2)) - 3.0 * depth;
    // how far the set is, in pixels
    let dist = sqrt(r2) * 0.5 * log(r2) / max(length(dz), 1e-20) / height * g.resolution.y;

    let phase = mu * bands - g.time * flow - audio * 0.3 * g.bass_time;
    var col = deep_palette(phase);
    // where the bands come closer than a few pixels apart, their average, so they don't fizz
    col = mix(col, (color_a.rgb + color_b.rgb + color_c.rgb) / 3.0, smoothstep(0.1, 0.4, bands / max(dist, 0.001)));
    // the threads: a thin hot line and a wide glow round it, lit up on the kick
    let lit = glow * (1.0 + 1.5 * audio * g.kick);
    let thread = exp(-dist * 0.7) + 0.25 * exp(-dist * 0.06);
    return col * (0.55 + 0.45 * smoothstep(0.0, 6.0, dist)) + mix(color_c.rgb, vec3f(1.0), 0.5) * thread * lit;
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    // how many steps down this loop is; the music pushes it on
    let depth = fract((g.time * speed + audio * 0.2 * g.level_time) * 0.693147 / (STEP_LOG * STEPS)) * STEPS;
    var col = deep_view(uv, depth);
    // the set is only nearly the same a loop down, so over the last part of the loop the view
    // fades into the same view a loop up: the one it starts over from
    let fade = smoothstep(STEPS - 0.6, STEPS, depth);
    if fade > 0.0 {
        col = mix(col, deep_view(uv, depth - STEPS), fade);
    }
    col = col * (1.0 - 0.5 * dot(uv - 0.5, uv - 0.5));
    return vec4f(1.0 - exp(-col * 1.6), 1.0);
}
