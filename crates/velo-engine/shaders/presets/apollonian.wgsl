/*{
  "name": "Apollonian",
  "category": "generator",
  "description": "A sheet of glass jewels on black, every gap between them packed with smaller ones down to dust, mirroring the lamps of a studio as the camera glides over; rings of them light up from inside and run outward on the beat, and the kick flashes them",
  "buffers": [{ "id": "jewels", "scale": 0.5 }],
  "params": [
    { "id": "speed", "type": "float", "default": 0.5, "min": 0.0, "max": 3.0 },
    { "id": "detail", "type": "int", "default": 9, "min": 3, "max": 12 },
    { "id": "glow", "type": "float", "default": 1.0, "min": 0.0, "max": 2.0 },
    { "id": "tint", "type": "color", "default": [1.0, 0.06, 0.3, 1.0] },
    { "id": "rim", "type": "color", "default": [0.1, 0.7, 1.0, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

// the nearest jewel (d: how far its skin is, c: where it hangs and its radius, level: how many
// sizes down it is)
struct Jewel {
    d: f32,
    c: vec3f,
    level: f32,
}

// Ford spheres: at every fraction p/q of whole complex numbers hangs a ball of radius 1/(2|q|²),
// each touching its neighbors and the sheet they all hang from, so from above none hides
// another. The fractions of one q are a square lattice: the nearest ball of a size is one
// rounding away
fn jewels_at(p: vec3f) -> Jewel {
    let sizes = array<vec2f, 12>(vec2f(1, 0), vec2f(1, 1), vec2f(2, 0), vec2f(2, 1), vec2f(2, -1), vec2f(2, 2), vec2f(3, 0), vec2f(3, 1), vec2f(3, -1), vec2f(3, 2), vec2f(3, -2), vec2f(4, 0));
    var best = Jewel(100.0, vec3f(0.0), 0.0);
    for (var i = 0; i < detail; i++) {
        let q = sizes[i];
        let norm = dot(q, q);
        let r = 0.5 / norm;
        // the sizes only shrink: none left can reach down here
        if -p.z - 2.0 * r >= best.d {
            break;
        }
        let k = round(vec2f(p.x * q.x - p.y * q.y, p.x * q.y + p.y * q.x));
        let c = vec2f(k.x * q.x + k.y * q.y, k.y * q.x - k.x * q.y) / norm;
        let d = length(vec3f(p.xy - c, p.z + r)) - r;
        if d < best.d {
            best = Jewel(d, vec3f(c, r), f32(i));
        }
    }
    return best;
}

// the lamps the jewels mirror: a softbox overhead, a round lamp and a long tube beside it, a glow low on the walls
fn studio(d: vec3f) -> vec3f {
    let over = normalize(vec3f(-0.35, 0.3, 0.9));
    let across = normalize(vec3f(over.y, -over.x, 0.0));
    let box = 5.0 * smoothstep(0.2, 0.17, abs(dot(d, across))) * smoothstep(0.11, 0.09, abs(dot(d, cross(over, across)))) * step(0.0, dot(d, over));
    let lamp = 18.0 * pow(max(dot(d, normalize(vec3f(0.55, -0.2, 0.8))), 0.0), 300.0);
    let tube = 3.0 * smoothstep(0.03, 0.0, abs(0.6 * d.x + 0.8 * d.y + 0.45)) * smoothstep(0.1, 0.5, d.z);
    let wall = exp(-9.0 * abs(d.z - 0.08));
    return vec3f(1.0, 0.97, 0.93) * (box + lamp + tube) + mix(rim.rgb, tint.rgb, smoothstep(-0.5, 0.5, d.x)) * wall * 0.5;
}

fn buffer_jewels(uv: vec2f, px: vec2f) -> vec4f {
    let t = g.time * speed;
    // gliding askew to the rows over the sheet, the look swinging slowly
    let eye = vec3f(vec2f(0.93, 0.37) * 0.6 * t, 1.3 + 0.25 * sin(0.31 * t));
    let yaw = 0.38 + 0.5 * sin(0.17 * t);
    let look = normalize(vec3f(1.7 * cos(yaw), 1.7 * sin(yaw), -eye.z));
    let right = normalize(vec3f(look.y, -look.x, 0.0));
    let s = (uv - 0.5) * vec2f(g.aspect, -1.0);
    let rd = normalize(0.9 * look + s.x * right + s.y * cross(right, look));
    // from where the ray goes through the sheet: too far off, and it's lost in the dark anyway
    let start = eye.z / max(-rd.z, 0.0001);
    if start > 20.0 {
        return vec4f(0.0, 0.0, 0.0, 1.0);
    }
    var travel = start;
    var jewel = Jewel(1.0, vec3f(0.0), 0.0);
    for (var i = 0; i < 40; i++) {
        jewel = jewels_at(eye + rd * travel);
        if jewel.d < 0.0012 * travel || travel > start + 6.0 {
            break;
        }
        travel += jewel.d;
    }
    if travel > start + 6.0 {
        return vec4f(0.0, 0.0, 0.0, 1.0);
    }
    let p = eye + rd * travel;
    let r = jewel.c.z;
    let n = normalize(p - vec3f(jewel.c.xy, -r));
    let facing = clamp(dot(n, -rd), 0.0, 1.0);
    // down in the gaps the neighbors hide the lamps
    let reach = 0.5 * r + 0.01;
    let open = clamp(jewels_at(p + n * reach).d / reach, 0.0, 1.0);
    // the big ones the first color, the dust between them the second
    let hue = mix(tint.rgb, rim.rgb, 1.0 - exp(-0.45 * jewel.level));
    // dark glass: its color pools at the edge, and the lamp's light gathers on the far side of it
    let away = normalize(vec3f(0.35, -0.3, 0.0) - rd);
    var col = hue * (0.012 + 0.3 * pow(1.0 - facing, 3.0) + 1.6 * pow(clamp(dot(n, away), 0.0, 1.0), 12.0));
    col += studio(reflect(rd, n)) * (0.08 + 0.92 * pow(1.0 - facing, 5.0));
    // rings of jewels lit from inside, running outward from under the camera: with the music a step a beat
    let clock = mix(0.6 * g.time, g.beats + smoothstep(0.0, 0.35, g.beat_phase), clamp(audio, 0.0, 1.0));
    let ring = pow(1.0 - abs(2.0 * fract(0.22 * length(jewel.c.xy - eye.xy) - 0.5 * clock) - 1.0), 6.0);
    col += rim.rgb * ring * (0.05 + pow(facing, 3.0)) * (0.5 * glow + 1.2 * audio * g.kick);
    // the deep sides of the big ones and the far ones sink into the dark
    col *= (0.15 + 0.85 * open) * exp(-0.9 * (travel - start) - 0.22 * start);
    return vec4f(col, 1.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    return vec4f(1.0 - exp(-1.4 * textureSampleLevel(jewels, smp, uv, 0.0).rgb), 1.0);
}
