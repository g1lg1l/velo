/*{
  "name": "Shatter",
  "category": "effect",
  "description": "The picture breaks into shards on the beat: each slides and turns in its own way with a dark crack round it, then they settle back whole, new shards every time; with music up every kick jolts them too.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "shards", "type": "float", "default": 6.0, "min": 2.0, "max": 16.0 },
    { "id": "spread", "type": "float", "default": 0.4, "min": 0.0, "max": 1.0 },
    { "id": "turn", "type": "float", "default": 0.3, "min": 0.0, "max": 1.0 },
    { "id": "every", "type": "float", "default": 2.0, "min": 0.25, "max": 8.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn shatter_hash2(p: vec2f) -> vec2f {
    let q = vec2f(dot(p, vec2f(127.1, 311.7)), dot(p, vec2f(269.5, 183.3)));
    return fract(sin(q) * 43758.5453);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let t = g.beats / max(every, 0.01);
    let k = floor(t);
    // broken on the beat, back together a beat later
    let hit = max(exp(-5.0 * fract(t) * every), music * g.kick);
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0) * shards;
    let cell = floor(p);
    // the nearest shard's seed, then how far the nearest edge between shards is
    var near = vec2f(0.0);
    var id = vec2f(0.0);
    var best = 8.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let c = cell + vec2f(f32(i), f32(j));
            let s = c + 0.15 + 0.7 * shatter_hash2(c + k * 17.0);
            let d = dot(s - p, s - p);
            if d < best {
                best = d;
                near = s;
                id = c;
            }
        }
    }
    // the shards round the nearest one are enough: no seed strays more than 0.85 of a cell
    var edge = 8.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let c = id + vec2f(f32(i), f32(j));
            let s = c + 0.15 + 0.7 * shatter_hash2(c + k * 17.0);
            if i != 0 || j != 0 {
                edge = min(edge, dot(0.5 * (near + s) - p, normalize(s - near)));
            }
        }
    }
    // this shard's own slide and turn, about its seed
    let r = shatter_hash2(id + k * 17.0 + 3.7);
    let slide = (r - 0.5) * 2.0 * spread * hit;
    let a = (r.x - 0.5) * 2.0 * turn * hit * 1.5;
    let o = p - near - slide;
    let q = near + vec2f(o.x * cos(a) + o.y * sin(a), -o.x * sin(a) + o.y * cos(a));
    var s = q / shards / vec2f(g.aspect, 1.0) + 0.5;
    // pieces carried past the edges show the picture mirrored
    s = 1.0 - abs(1.0 - fract(s * 0.5) * 2.0);
    var c = textureSampleLevel(src, smp, s, 0.0);
    // a facet's own sheen while it's loose, and the crack between shards
    c = vec4f(c.rgb * (1.0 + (r.y - 0.5) * 0.5 * hit), c.a);
    let pixel = shards / g.resolution.y;
    let crack = smoothstep(pixel * (0.5 + 3.0 * hit), pixel * (1.5 + 3.0 * hit), edge);
    return vec4f(c.rgb * mix(1.0, crack, min(hit * 3.0, 1.0)), c.a);
}
