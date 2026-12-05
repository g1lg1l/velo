/*{
  "name": "Wireframe",
  "category": "generator",
  "description": "A luminous solid turns inside nested wire cages. Near edges burn brightest and the kick pushes the whole shape towards you.",
  "buffers": [{ "id": "rods", "scale": 0.5 }, { "id": "nearby", "scale": 0.125 }],
  "params": [
    { "id": "shape", "type": "int", "default": 2, "names": ["Cube", "Octahedron", "Icosahedron"] },
    { "id": "copies", "type": "int", "default": 2, "min": 1, "max": 3 },
    { "id": "speed", "type": "float", "default": 0.7, "min": 0.0, "max": 3.0 },
    { "id": "glow", "type": "float", "default": 0.85, "min": 0.0, "max": 2.0 },
    { "id": "tint", "type": "color", "default": [0.4, 1.0, 0.3, 1.0] },
    { "id": "audio", "type": "float", "default": 0.0, "min": 0.0, "max": 2.0 }
  ]
}*/

fn wireframe_edge(i: i32) -> vec2i {
    if (shape == 0) {
        let v = i % 4;
        if (i >= 8) { return vec2i(v, v + 4); }
        return i / 4 * 4 + vec2i(v, (v + 1) % 4);
    }
    if (shape == 1) {
        let v = i % 4;
        if (i < 4) { return vec2i(v, (v + 1) % 4); }
        return vec2i(v, 3 + i / 4);
    }
    // The triangular belt joins two pentagons offset by half a turn of one edge.
    let v = i % 5;
    let next = (v + 1) % 5;
    switch i / 5 {
        case 0: { return vec2i(v, next); }
        case 1: { return vec2i(v + 5, next + 5); }
        case 2: { return vec2i(v, v + 5); }
        case 3: { return vec2i(next, v + 5); }
        case 4: { return vec2i(v, 10); }
        default: { return vec2i(v + 5, 11); }
    }
}

fn wireframe_vertex(i: i32) -> vec3f {
    if (shape == 0) {
        let a = 1.57079633 * f32(i % 4) + 0.78539816;
        return vec3f(0.816497 * cos(a), select(-0.57735, 0.57735, i >= 4), 0.816497 * sin(a));
    }
    if (shape == 1) {
        if (i >= 4) { return vec3f(0.0, select(-1.0, 1.0, i == 5), 0.0); }
        let a = 1.57079633 * f32(i);
        return vec3f(cos(a), 0.0, sin(a));
    }
    if (i >= 10) { return vec3f(0.0, select(-1.0, 1.0, i == 11), 0.0); }
    let a = 1.25663706 * (f32(i % 5) + select(0.0, 0.5, i >= 5));
    return vec3f(0.894427 * cos(a), select(-0.447214, 0.447214, i >= 5), 0.894427 * sin(a));
}

fn wireframe_project(i: i32, layer: i32) -> vec3f {
    let v = wireframe_vertex(i);
    let t = g.time * speed;
    let a = 0.72 * t + f32(layer) * (0.45 - t * 0.21);
    let b = 0.43 + 0.42 * t + f32(layer) * 0.70;
    let xz = mat2x2f(cos(a), sin(a), -sin(a), cos(a)) * v.xz;
    let yz = mat2x2f(cos(b), sin(b), -sin(b), cos(b)) * vec2f(v.y, xz.y);
    let radius = 0.86 * pow(0.66, f32(layer)) * (1.0 + 0.19 * audio * g.kick);
    let p = vec3f(xz.x, yz) * radius;
    return vec3f(p.xy / (1.0 + p.z * 0.26), p.z);
}

fn wireframe_row_bits() -> u32 {
    return min(4u, firstLeadingBit(textureDimensions(rods).x));
}

fn buffer_rods(uv: vec2f, px: vec2f) -> vec4f {
    let dims = vec2i(textureDimensions(rods));
    let cell = vec2i(uv * vec2f(dims));
    let width = 1 << wireframe_row_bits();
    if (cell.x >= width) { return vec4f(0.0); }
    let slot = cell.y * width + cell.x;
    let edges = select(12, 30, shape == 2);
    let layer = slot / (2 * edges);
    if (layer >= copies) { return vec4f(0.0); }
    let pair = wireframe_edge(slot / 2 % edges);
    let a = wireframe_project(pair.x, layer);
    let b = wireframe_project(pair.y, layer);
    if (slot % 2 == 0) { return vec4f(a.xy, b.xy); }
    return vec4f(a.z, b.z, f32(layer), 1.0);
}

fn wireframe_load(slot: i32) -> vec4f {
    let bits = wireframe_row_bits();
    return textureLoad(rods, vec2i(slot & ((1 << bits) - 1), slot >> bits), 0);
}

fn wireframe_distance(p: vec2f, rod: vec4f) -> vec2f {
    let span = rod.zw - rod.xy;
    let u = clamp(dot(p - rod.xy, span) / max(dot(span, span), 0.000001), 0.0, 1.0);
    let delta = p - rod.xy - span * u;
    return vec2f(dot(delta, delta), u);
}

fn buffer_nearby(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv * 2.0 - 1.0) * vec2f(g.aspect, 1.0);
    let edges = select(12, 30, shape == 2);
    let capacity = (i32(textureDimensions(rods).y) << wireframe_row_bits()) / 2;
    let count = min(capacity, edges * clamp(capacity / edges, 1, copies));
    var ids = vec4f(-1.0);
    var ds = vec4f(100.0);
    // Keep the four closest rods per small patch, then draw their edges at canvas resolution.
    // No indexing by a variable: Windows' FXC can't unroll that inside a loop.
    for (var i = 0; i < 90; i++) {
        if (i >= count) { break; }
        let d = wireframe_distance(p, wireframe_load(i * 2)).x;
        if (d < ds.w) {
            ds.w = d;
            ids.w = f32(i);
            if (ds.w < ds.z) { ds = ds.xywz; ids = ids.xywz; }
            if (ds.z < ds.y) { ds = ds.xzyw; ids = ids.xzyw; }
            if (ds.y < ds.x) { ds = ds.yxzw; ids = ids.yxzw; }
        }
    }
    return ids;
}

fn wireframe_wire(p: vec2f, id: i32, pixel: f32) -> vec3f {
    if (id < 0) { return vec3f(0.0); }
    let hit = wireframe_distance(p, wireframe_load(id * 2));
    let z = wireframe_load(id * 2 + 1);
    let front = clamp(0.58 - 0.53 * mix(z.x, z.y, hit.y), 0.15, 1.0);
    let d = sqrt(hit.x);
    let core = 1.0 - smoothstep(0.0016 + 0.0017 * front, 0.003 + 0.0017 * front + pixel, d);
    let halo = 1.0 / (1.0 + hit.x * 4500.0);
    let hue = mix(tint.rgb, tint.gbr, z.z * 0.37);
    let light = mix(hue, vec3f(1.0), front * 0.55) * core + hue * glow * 0.64 * halo;
    return light * (0.15 + 1.14 * front * front);
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv * 2.0 - 1.0) * vec2f(g.aspect, 1.0);
    let tile = vec2i(uv * vec2f(textureDimensions(nearby)));
    let ids = vec4i(textureLoad(nearby, tile, 0));
    let pixel = 2.0 / g.resolution.y;
    let wires = max(max(wireframe_wire(p, ids.x, pixel), wireframe_wire(p, ids.y, pixel)),
                    max(wireframe_wire(p, ids.z, pixel), wireframe_wire(p, ids.w, pixel)));
    let air = vec3f(0.042, 0.041, 0.088) + tint.rgb * 0.13 * exp(-2.7 * dot(p, p));
    return vec4f(air + wires, 1.0);
}
