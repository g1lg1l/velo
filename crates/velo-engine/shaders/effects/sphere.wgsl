/*{
  "name": "Sphere",
  "category": "effect",
  "description": "The picture wrapped round a spinning ball on nothing, softly lit and tilted towards you; the ball swells on the kick.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "size", "type": "float", "default": 0.8, "min": 0.1, "max": 1.5 },
    { "id": "spin", "type": "float", "default": 0.4, "min": -3.0, "max": 3.0 },
    { "id": "tilt", "type": "float", "default": 0.3, "min": -1.57, "max": 1.57 },
    { "id": "light", "type": "float", "default": 0.6, "min": 0.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    let radius = 0.5 * size * (1.0 + 0.15 * music * g.kick);
    let d = p / radius;
    let rr = dot(d, d);
    // a pixel's width of soft edge
    let cover = clamp((1.0 - sqrt(rr)) * g.resolution.y * radius + 0.5, 0.0, 1.0);
    // the ball's surface facing us: x right, y up, z towards the viewer
    let n = vec3f(d.x, -d.y, sqrt(max(1.0 - rr, 0.0)));
    // the ball's own frame, its axis tipped towards us by the tilt
    let m = vec3f(n.x, n.y * cos(tilt) - n.z * sin(tilt), n.y * sin(tilt) + n.z * cos(tilt));
    let lon = atan2(m.x, m.z) + spin * g.time;
    let lat = asin(clamp(m.y, -1.0, 1.0));
    // the picture across the front half and mirrored round the back, so no seam shows
    let s = lon / 3.14159265 + 0.5;
    let q = vec2f(1.0 - abs(1.0 - fract(s * 0.5) * 2.0), 0.5 - lat / 3.14159265);
    let c = textureSampleLevel(src, smp, q, 0.0);
    // a soft light from the upper left: flat at 0, strongly shaded at 1
    let l = normalize(vec3f(-0.5, 0.6, 0.65));
    let diffuse = max(dot(n, l), 0.0);
    let shine = pow(max(dot(reflect(-l, n), vec3f(0.0, 0.0, 1.0)), 0.0), 24.0);
    let shade = mix(1.0, 0.25 + 0.85 * diffuse, light);
    return vec4f(c.rgb * shade + shine * 0.35 * light * c.a, c.a) * cover;
}
