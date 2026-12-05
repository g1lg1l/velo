/*{
  "name": "Menger",
  "category": "generator",
  "description": "Amber light skims the nested square windows of a sponge as you fly down its shaft. The kick lights up the window frames.",
  "buffers": [{ "id": "sponge", "scale": 0.75 }],
  "params": [
    { "id": "speed", "type": "float", "default": 0.7, "min": 0.0, "max": 3.0 },
    { "id": "detail", "type": "int", "default": 4, "min": 2, "max": 5 },
    { "id": "roll", "type": "float", "default": 0.3, "min": 0.0, "max": 1.5 },
    { "id": "tint", "type": "color", "default": [1.0, 0.55, 0.22, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

fn buffer_sponge(uv: vec2f, px: vec2f) -> vec4f {
    let t = g.time * speed;
    let a = roll * sin(t * 0.37) + 0.08;
    let screen = (uv * 2.0 - 1.0) * vec2f(g.aspect, 1.0);
    let xy = mat2x2f(cos(a), sin(a), -sin(a), cos(a)) * screen;
    let ray = normalize(vec3f(xy, 1.35));
    let eye = vec3f(0.055 * sin(t), 0.06 * cos(t * 0.63), t);
    let inv = 1.0 / max(abs(ray), vec3f(0.00001));
    var travel = 0.0;
    var face = vec3f(0.0);
    var found = false;
    for (var hop = 0; hop < 32; hop++) {
        if (travel > 6.0) { break; }
        let p = eye + ray * travel;
        var cell = 2.4;
        var skip = 0.0;
        for (var j = 0; j < 5; j++) {
            if (j >= detail) { break; }
            let q = fract(p / cell + 0.5) - 0.5;
            let inside = abs(q) < vec3f(1.0 / 6.0);
            let wall = (1.0 / 6.0 - sign(ray) * q) * (cell * inv);
            let spans = select(vec3f(-1.0), wall, inside);
            // Any two middle thirds make a clear passage. Jump straight to its exit.
            skip = max(min(spans.x, spans.y), max(min(spans.y, spans.z), min(spans.z, spans.x)));
            if (skip >= 0.0) {
                face = vec3f(spans == vec3f(skip));
                break;
            }
            cell /= 3.0;
        }
        if (skip < 0.0) { found = true; break; }
        travel += skip + 0.00012;
    }
    if (!found) { return vec4f(0.0, 0.0, 0.0, 1.0); }
    let p = eye + travel * ray;
    let plane = select(select(p.xy, p.xz, face.y > 0.5), p.yz, face.x > 0.5);
    var cell = 2.4;
    var rim = 0.0;
    var recess = 1.0;
    for (var j = 0; j < 5; j++) {
        if (j >= detail) { break; }
        let q = abs(fract(plane / cell + 0.5) - 0.5);
        let edge = (max(q.x, q.y) - 1.0 / 6.0) * cell;
        let width = max(0.0015 * travel, 0.013 * cell);
        rim = max(rim, exp(-abs(edge) / width) / (1.0 + 0.2 * f32(j)));
        recess = min(recess, 0.55 + 0.45 * smoothstep(0.0, 0.09 * cell, abs(edge)));
        cell /= 3.0;
    }
    let n = -sign(ray) * face;
    let lamp = max(0.0, dot(n, normalize(-ray + vec3f(-0.45, -0.5, 0.0))));
    let cool = mix(tint.bgr, vec3f(0.13, 0.28, 0.48), 0.48);
    let stone = mix(cool, tint.rgb, 0.48 + 0.48 * dot(n, vec3f(0.55, 0.65, 0.35)));
    let light = stone * (0.33 + 0.94 * lamp) * recess + mix(tint.rgb, vec3f(1.0), 0.5) * rim * (0.6 + audio * g.kick);
    return vec4f(light * exp(-0.57 * travel), 1.0);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    return vec4f(textureSampleLevel(sponge, smp, uv, 0.0).rgb, 1.0);
}
