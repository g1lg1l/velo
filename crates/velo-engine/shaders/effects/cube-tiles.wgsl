/*{
  "name": "Cube Tiles",
  "category": "effect",
  "description": "The picture cut into square tiles, each turned into a small lit cube tumbling in place with its tile on every face, nothing between; the kick jolts them round.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "rows", "type": "int", "default": 6, "min": 1, "max": 16 },
    { "id": "size", "type": "float", "default": 0.5, "min": 0.2, "max": 0.57 },
    { "id": "speed", "type": "float", "default": 0.4, "min": -2.0, "max": 2.0 },
    { "id": "stagger", "type": "float", "default": 0.5, "min": 0.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn cube_tiles_rx(v: vec3f, a: f32) -> vec3f {
    return vec3f(v.x, v.y * cos(a) - v.z * sin(a), v.y * sin(a) + v.z * cos(a));
}

fn cube_tiles_ry(v: vec3f, a: f32) -> vec3f {
    return vec3f(v.x * cos(a) + v.z * sin(a), v.y, -v.x * sin(a) + v.z * cos(a));
}

// one ray straight into the screen at p (in tiles, from the centre): the cube it meets in its
// own tile, premultiplied, or nothing
fn cube_tiles_ray(p: vec2f) -> vec4f {
    let n = f32(rows);
    let grid = p + n * 0.5;
    let cell = floor(grid);
    // -1..1 across the tile, y up
    let local = (fract(grid) - 0.5) * vec2f(2.0, -2.0);
    // each tile its own way round: a wave across the grid by the stagger
    let t = g.time * speed + stagger * (cell.x * 0.9 + cell.y * 0.6) + 0.5 * music * g.kick;
    let ang = vec2f(2.0 * t, 1.3 * t + 0.6);
    // the ray in the cube's frame (the cube is turned about x, then about y)
    let o = cube_tiles_rx(cube_tiles_ry(vec3f(local, 4.0), -ang.y), -ang.x);
    var dir = cube_tiles_rx(cube_tiles_ry(vec3f(0.0, 0.0, -1.0), -ang.y), -ang.x);
    dir = select(dir, vec3f(1e-6), abs(dir) < vec3f(1e-6));
    // the slab test against a box `size` of the tile across (at most 1/√3, so turned any way it
    // stays inside its own tile, the only one tested)
    let a = size;
    let t0 = (-a - o) / dir;
    let t1 = (a - o) / dir;
    let near = min(t0, t1);
    let far = max(t0, t1);
    let tn = max(max(near.x, near.y), near.z);
    let tf = min(min(far.x, far.y), far.z);
    if tf <= tn {
        return vec4f(0.0);
    }
    // which face: the axis the hit lies furthest out on; f is where on it, -1..1
    let h = o + dir * tn;
    let q = abs(h);
    var f = h.xy;
    var normal = vec3f(0.0, 0.0, sign(h.z));
    if q.x >= q.y && q.x >= q.z {
        f = vec2f(-h.z * sign(h.x), h.y);
        normal = vec3f(sign(h.x), 0.0, 0.0);
    } else if q.y >= q.z {
        f = vec2f(h.x, -h.z * sign(h.y));
        normal = vec3f(0.0, sign(h.y), 0.0);
    } else {
        f = vec2f(h.x * sign(h.z), h.y);
    }
    f = f / a;
    // the tile's own picture on every face
    let center = (cell + 0.5 - n * 0.5) / n;
    let at = (center + vec2f(f.x, -f.y) * 0.5 / n) / vec2f(g.aspect, 1.0) + 0.5;
    let c = textureSampleLevel(src, smp, at, 0.0);
    // lit from the upper left, towards the viewer
    let facing = cube_tiles_ry(cube_tiles_rx(normal, ang.x), ang.y);
    let shade = 0.3 + 0.8 * max(dot(facing, normalize(vec3f(-0.45, 0.6, 0.65))), 0.0);
    return vec4f(c.rgb * shade, c.a);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let n = f32(rows);
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0) * n;
    // four rays a pixel, on a turned grid, so the cubes' edges are smooth
    let pix = n / g.resolution.y;
    var sum = vec4f(0.0);
    sum += cube_tiles_ray(p + vec2f(0.125, 0.375) * pix);
    sum += cube_tiles_ray(p + vec2f(-0.375, 0.125) * pix);
    sum += cube_tiles_ray(p + vec2f(0.375, -0.125) * pix);
    sum += cube_tiles_ray(p + vec2f(-0.125, -0.375) * pix);
    return sum * 0.25;
}
