/*{
  "name": "Caustics",
  "category": "generator",
  "description": "Sunlight through rippling water, focused into bright moving webs on the tiles of a pool floor, their colors split at the edges; the bass swells the ripples",
  "params": [
    { "id": "scale", "type": "float", "default": 1.0, "min": 0.25, "max": 4.0 },
    { "id": "speed", "type": "float", "default": 0.5, "min": 0.0, "max": 2.0 },
    { "id": "focus", "type": "float", "default": 1.0, "min": 0.2, "max": 2.5 },
    { "id": "tiles", "type": "float", "default": 0.4, "min": 0.0, "max": 1.0 },
    { "id": "water", "type": "color", "default": [0.05, 0.4, 0.55, 1.0] },
    { "id": "light", "type": "color", "default": [0.85, 1.0, 0.95, 1.0] },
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
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0) * 1.6 * scale;
    let t = g.time * speed;
    // the water's surface: eight waves in turned directions, the long ones higher, all as curved;
    // its slope (where a ray of sun bends to) and its curvature (how the rays bunch), summed
    let swell = 1.0 + 0.6 * audio * g.bass;
    var slope = vec2f(0.0);
    var curve = vec3f(0.0);
    var dir = vec2f(cos(0.3), sin(0.3));
    var len = 1.0;
    for (var i = 0; i < 8; i++) {
        let k = 6.2831853 / len;
        // deep water: the long waves run faster, as the square root of their length
        let phase = k * dot(dir, p) - sqrt(k) * 2.0 * t + f32(i) * 1.7;
        let amp = 0.03 * len * len * swell;
        slope += amp * k * cos(phase) * dir;
        curve -= amp * k * k * sin(phase) * vec3f(dir.x * dir.x, dir.x * dir.y, dir.y * dir.y);
        // the next wave turned by the golden angle and a little shorter
        dir = vec2f(dir.x * -0.7373688 - dir.y * 0.6754903, dir.x * 0.6754903 + dir.y * -0.7373688);
        len *= 0.74;
    }
    // how much the light from a patch of surface is squeezed on the floor: one over the area
    // the patch lands on (the curvature's determinant); red bends a little less than blue
    let d = vec3f(0.94, 1.0, 1.06) * focus * 0.7;
    let tr = curve.x + curve.z;
    let det = curve.x * curve.z - curve.y * curve.y;
    let area = abs(1.0 + d * tr + d * d * det);
    let caustic = min(1.0 / area, vec3f(5.0));

    // the floor seen through the waves, a little bent: tiles with grout between and each a
    // slightly different shade
    let f = p * 6.0 + slope * 0.9;
    let cell = fract(f) - 0.5;
    let grout = smoothstep(0.44, 0.48, max(abs(cell.x), abs(cell.y)));
    let tile = mix(1.0, (0.85 + 0.15 * hash(f)) * (1.0 - 0.35 * grout), tiles);

    // the floor lit by the sky through the water and by the focused sun, which goes white
    // where it's brightest
    var col = water.rgb * tile * (0.45 + 0.4 * caustic * light.rgb) + light.rgb * max(caustic - 1.5, vec3f(0.0)) * 0.12;
    col = col * (1.0 - 0.4 * dot(uv - 0.5, uv - 0.5));
    return vec4f(1.0 - exp(-col * 1.6), 1.0);
}
