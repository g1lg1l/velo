/*{
  "name": "Truchet Tunnel",
  "category": "generator",
  "description": "Flying down a tunnel of dark panels inlaid with Truchet arcs, joined into glowing paths winding round the walls and fading into a haze far ahead; on every beat a ring of light runs up it at you, row by row with a fading tail, brighter on the kick, and the bass swells the tunnel",
  "params": [
    { "id": "speed", "type": "float", "default": 0.5, "min": -2.0, "max": 2.0 },
    { "id": "tiles", "type": "int", "default": 24, "min": 4, "max": 32 },
    { "id": "width", "type": "float", "default": 0.16, "min": 0.03, "max": 0.4 },
    { "id": "twist", "type": "float", "default": 0.15, "min": -1.0, "max": 1.0 },
    { "id": "fog", "type": "float", "default": 0.5, "min": 0.0, "max": 1.0 },
    { "id": "color_a", "type": "color", "default": [0.01, 0.025, 0.07, 1.0] },
    { "id": "color_b", "type": "color", "default": [0.1, 0.7, 1.0, 1.0] },
    { "id": "color_c", "type": "color", "default": [1.0, 0.5, 0.1, 1.0] },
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

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let t = g.time;
    // the far end wanders a little, as if the tunnel bent
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0) - 0.05 * vec2f(sin(t * 0.31), cos(t * 0.23));
    let r = max(length(p), 1e-4);
    // a tunnel of radius 1 seen from its axis: how deep this pixel looks, and round it in tiles
    // as deep as they are wide; the bass swells it
    let focal = 0.7 * (1.0 + 0.12 * audio * g.bass);
    let z = focal / r;
    let n = f32(tiles);
    let size = 6.2831853 / n;
    let scroll = t * speed * 2.0;
    let u = atan2(p.y, p.x) / size + twist * z;
    let v = z / size + scroll;
    // a tile's two arcs, a quarter circle round each of two opposite corners, the pair turned by chance
    let cell = vec2f(floor(u) - n * floor(floor(u) / n), floor(v));
    var q = fract(vec2f(u, v)) - 0.5;
    if hash(cell) < 0.5 {
        q.x = -q.x;
    }
    let d = min(abs(length(q - 0.5) - 0.5), abs(length(q + 0.5) - 0.5));
    // a pixel in tiles, the longer way (along the tunnel, far off): the arcs soften by it, and
    // past a third of a tile they melt into their average instead of flickering
    let pixel = max(1.0 / r, focal / (r * r)) / (size * g.resolution.y);
    let half = width * 0.5;
    let line = smoothstep(half + pixel, half - pixel, d);
    let core = smoothstep(half, 0.0, d);
    let halo = exp(-max(d - half, 0.0) * 9.0 / (1.0 + 12.0 * pixel));
    let melt = smoothstep(0.12, 0.34, pixel);
    let wire = mix(line * (0.55 + 0.45 * core), width * 1.5, melt);

    // through each beat a ring of light runs from far down the tunnel to past the eye, a row at
    // a time, the two rows it left still fading behind it
    let head = floor((0.4 + 5.0 * (1.0 - g.beat_phase)) / size + scroll);
    let back = floor(v) - head;
    let ring = select(0.0, exp(-back * 1.1), back >= 0.0 && back < 2.5) * (0.55 + 1.2 * audio * g.kick);
    // the panel: a little of its own shade, a thin dark seam where it meets the next
    let edge = max(abs(q.x), abs(q.y));
    let panel = mix((0.6 + 0.4 * hash(cell + 17.0)) * (1.0 - 0.8 * smoothstep(0.5 - 0.03 - pixel, 0.5 - pixel, edge)), 0.7, melt);
    var col = color_a.rgb * panel + color_c.rgb * panel * ring * 0.04;
    col += mix(color_b.rgb, color_c.rgb, step(0.001, ring)) * (wire * mix(1.0, 0.3 + 4.0 * ring, step(0.001, ring)) + 0.3 * halo * (1.0 - melt));
    // the haze: the walls sink into it with the distance, and the far end glows faintly through
    let clear = exp(-z * (0.04 + 0.6 * fog));
    let haze = (color_a.rgb + color_b.rgb * 0.1) * (0.5 + 1.5 * exp(-r * 9.0));
    col = mix(haze, col, clear);
    return vec4f(1.0 - exp(-1.6 * col), 1.0);
}
