/*{
  "name": "Mapping",
  "category": "composite",
  "description": "Up to sixteen surfaces placed by hand as the projector sees them, each a quad of four corners or a triangle of three: the faces of a box, panels, a wall's windows. Input n fills surface n; a surface is there once it is added, or once something is wired into its input, and shows white with nothing wired. On the beat, Chase lights the surfaces one at a time, Flash turns them all white on the kick, and Trace runs a light round each one's edge. Outlines show the surfaces' edges and corners, to line them up on the real thing",
  "inputs": [{ "id": "i1", "type": "texture" }, { "id": "i2", "type": "texture" }, { "id": "i3", "type": "texture" }, { "id": "i4", "type": "texture" }, { "id": "i5", "type": "texture" }, { "id": "i6", "type": "texture" }, { "id": "i7", "type": "texture" }, { "id": "i8", "type": "texture" }, { "id": "i9", "type": "texture" }, { "id": "i10", "type": "texture" }, { "id": "i11", "type": "texture" }, { "id": "i12", "type": "texture" }, { "id": "i13", "type": "texture" }, { "id": "i14", "type": "texture" }, { "id": "i15", "type": "texture" }, { "id": "i16", "type": "texture" }],
  "params": [
    { "id": "background", "type": "color", "default": [0.0, 0.0, 0.0, 1.0] },
    { "id": "outlines", "type": "bool", "default": false },
    { "id": "chase", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "chase_order", "type": "int", "default": 0, "names": ["Forward", "Back", "Bounce", "Random"] },
    { "id": "chase_beats", "type": "float", "default": 1.0, "min": 0.25, "max": 16.0 },
    { "id": "flash", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "trace", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "trace_beats", "type": "float", "default": 4.0, "min": 0.25, "max": 16.0 },
    { "id": "_picked", "type": "float", "default": 0.0, "min": 0.0, "max": 64.0 },
    { "id": "top_1", "type": "vec4", "default": [0.02, 0.04, 0.23, 0.04] },
    { "id": "bottom_1", "type": "vec4", "default": [0.02, 0.46, 0.23, 0.46] },
    { "id": "top_2", "type": "vec4", "default": [0.27, 0.04, 0.48, 0.04] },
    { "id": "bottom_2", "type": "vec4", "default": [0.27, 0.46, 0.48, 0.46] },
    { "id": "top_3", "type": "vec4", "default": [0.52, 0.04, 0.73, 0.04] },
    { "id": "bottom_3", "type": "vec4", "default": [0.52, 0.46, 0.73, 0.46] },
    { "id": "top_4", "type": "vec4", "default": [0.77, 0.04, 0.98, 0.04] },
    { "id": "bottom_4", "type": "vec4", "default": [0.77, 0.46, 0.98, 0.46] },
    { "id": "top_5", "type": "vec4", "default": [0.02, 0.54, 0.23, 0.54] },
    { "id": "bottom_5", "type": "vec4", "default": [0.02, 0.96, 0.23, 0.96] },
    { "id": "top_6", "type": "vec4", "default": [0.27, 0.54, 0.48, 0.54] },
    { "id": "bottom_6", "type": "vec4", "default": [0.27, 0.96, 0.48, 0.96] },
    { "id": "top_7", "type": "vec4", "default": [0.52, 0.54, 0.73, 0.54] },
    { "id": "bottom_7", "type": "vec4", "default": [0.52, 0.96, 0.73, 0.96] },
    { "id": "top_8", "type": "vec4", "default": [0.77, 0.54, 0.98, 0.54] },
    { "id": "bottom_8", "type": "vec4", "default": [0.77, 0.96, 0.98, 0.96] },
    { "id": "top_9", "type": "vec4", "default": [0.25, 0.20, 0.55, 0.20] },
    { "id": "bottom_9", "type": "vec4", "default": [0.25, 0.60, 0.55, 0.60] },
    { "id": "top_10", "type": "vec4", "default": [0.28, 0.23, 0.58, 0.23] },
    { "id": "bottom_10", "type": "vec4", "default": [0.28, 0.63, 0.58, 0.63] },
    { "id": "top_11", "type": "vec4", "default": [0.31, 0.26, 0.61, 0.26] },
    { "id": "bottom_11", "type": "vec4", "default": [0.31, 0.66, 0.61, 0.66] },
    { "id": "top_12", "type": "vec4", "default": [0.34, 0.29, 0.64, 0.29] },
    { "id": "bottom_12", "type": "vec4", "default": [0.34, 0.69, 0.64, 0.69] },
    { "id": "top_13", "type": "vec4", "default": [0.37, 0.32, 0.67, 0.32] },
    { "id": "bottom_13", "type": "vec4", "default": [0.37, 0.72, 0.67, 0.72] },
    { "id": "top_14", "type": "vec4", "default": [0.40, 0.35, 0.70, 0.35] },
    { "id": "bottom_14", "type": "vec4", "default": [0.40, 0.75, 0.70, 0.75] },
    { "id": "top_15", "type": "vec4", "default": [0.43, 0.38, 0.73, 0.38] },
    { "id": "bottom_15", "type": "vec4", "default": [0.43, 0.78, 0.73, 0.78] },
    { "id": "top_16", "type": "vec4", "default": [0.46, 0.41, 0.76, 0.41] },
    { "id": "bottom_16", "type": "vec4", "default": [0.46, 0.81, 0.76, 0.81] },
    { "id": "shape_1", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_2", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_3", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_4", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_5", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_6", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_7", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_8", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_9", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_10", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_11", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_12", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_13", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_14", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_15", "type": "int", "default": 0, "min": 0, "max": 2 },
    { "id": "shape_16", "type": "int", "default": 0, "min": 0, "max": 2 }
  ]
}*/

const SURFACES: i32 = 16;
// the surfaces' corners, in the parameter buffer after the nine parameters above, in 0..1 of the
// picture: top-left and top-right (top_n), then bottom-left and bottom-right (bottom_n). A
// triangle's are its top (top_n's first), then bottom-left and bottom-right
const FIRST_SURFACE: i32 = 9;
// then each surface's shape_n as the engine sends it: x 0 when it isn't there, 1 a quad, 2 a
// triangle; y 1 once something is wired into its input (a quad is there with a wire alone, as
// every surface was before they were added by hand: velo-core's engine_param says so)
const FIRST_SHAPE: i32 = 41;

// one of the inputs (sampled at one level: surfaces aren't uniform control flow)
fn pick(input: i32, q: vec2f) -> vec4f {
    var c = vec4f(0.0);
    if input == 1 {
        c = textureSampleLevel(i1, smp, q, 0.0);
    } else if input == 2 {
        c = textureSampleLevel(i2, smp, q, 0.0);
    } else if input == 3 {
        c = textureSampleLevel(i3, smp, q, 0.0);
    } else if input == 4 {
        c = textureSampleLevel(i4, smp, q, 0.0);
    } else if input == 5 {
        c = textureSampleLevel(i5, smp, q, 0.0);
    } else if input == 6 {
        c = textureSampleLevel(i6, smp, q, 0.0);
    } else if input == 7 {
        c = textureSampleLevel(i7, smp, q, 0.0);
    } else if input == 8 {
        c = textureSampleLevel(i8, smp, q, 0.0);
    } else if input == 9 {
        c = textureSampleLevel(i9, smp, q, 0.0);
    } else if input == 10 {
        c = textureSampleLevel(i10, smp, q, 0.0);
    } else if input == 11 {
        c = textureSampleLevel(i11, smp, q, 0.0);
    } else if input == 12 {
        c = textureSampleLevel(i12, smp, q, 0.0);
    } else if input == 13 {
        c = textureSampleLevel(i13, smp, q, 0.0);
    } else if input == 14 {
        c = textureSampleLevel(i14, smp, q, 0.0);
    } else if input == 15 {
        c = textureSampleLevel(i15, smp, q, 0.0);
    } else if input == 16 {
        c = textureSampleLevel(i16, smp, q, 0.0);
    }
    return c;
}

// the homography taking the unit square's corners (0,0), (1,0), (1,1), (0,1) to a, b, c, d
// (Heckbert's square-to-quad, as the output's corner pin has it)
fn square_to_quad(a: vec2f, b: vec2f, c: vec2f, d: vec2f) -> mat3x3f {
    let s = a - b + c - d;
    let d1 = b - c;
    let d2 = d - c;
    let det = d1.x * d2.y - d2.x * d1.y;
    var gh = vec2f(0.0);
    if abs(det) > 1e-9 {
        gh = vec2f(s.x * d2.y - d2.x * s.y, d1.x * s.y - s.x * d1.y) / det;
    }
    return mat3x3f(vec3f(b - a + gh.x * b, gh.x), vec3f(d - a + gh.y * d, gh.y), vec3f(a, 1.0));
}

// how far p is inside the edge from a to b, in pixels (negative outside, the corners going round
// clockwise on screen)
fn inside(a: vec2f, b: vec2f, p: vec2f) -> f32 {
    let e = b - a;
    return (e.x * (p.y - a.y) - e.y * (p.x - a.x)) / max(length(e), 1e-6);
}

// how far p is from the segment a b, and how far along it the nearest point is, in pixels
fn reach(a: vec2f, b: vec2f, p: vec2f) -> vec2f {
    let e = b - a;
    let t = clamp(dot(p - a, e) / max(dot(e, e), 1e-6), 0.0, 1.0);
    return vec2f(length(p - a - e * t), t * length(e));
}

// which of `count` surfaces the chase lights now: the next one every chase_beats
fn chased(count: i32) -> i32 {
    let step = max(i32(floor(g.beats / max(chase_beats, 0.01))), 0);
    if chase_order == 1 {
        return count - 1 - step % count;
    }
    if chase_order == 2 {
        // there and back, each end once
        let period = max(2 * count - 2, 1);
        let m = step % period;
        return select(period - m, m, m < count);
    }
    if chase_order == 3 {
        return i32(fract(sin(f32(step) * 12.9898) * 43758.5453) * f32(count)) % count;
    }
    return step % count;
}

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    var out = vec4f(background.rgb * background.a, background.a);
    let size = g.resolution;
    // outlines as thick at any size as at 1080
    let k = size.y / 1080.0;
    var halo = 0.0;
    var line = 0.0;
    var glow = 0.0;
    // the chase's surface, among those there: counted only while it runs
    var lit = 0;
    if chase > 0.0 {
        var count = 0;
        for (var n = 0; n < SURFACES; n++) {
            count += i32(velo_params.v[FIRST_SHAPE + n].x > 0.5);
        }
        lit = chased(max(count, 1));
    }
    // the edges are measured only for what draws them
    let edges = outlines || trace > 0.0;
    let picked = i32(round(_picked));
    var nth = 0;
    for (var n = 0; n < SURFACES; n++) {
        let shape = velo_params.v[FIRST_SHAPE + n];
        if shape.x < 0.5 {
            continue;
        }
        let order = nth;
        nth++;
        let top = velo_params.v[FIRST_SURFACE + 2 * n];
        let bottom = velo_params.v[FIRST_SURFACE + 2 * n + 1];
        let triangle = shape.x > 1.5;
        // round the edge, in pixels: top-left, top-right, bottom-right, bottom-left; a triangle's
        // top, bottom-right, bottom-left (and its top again: its fourth edge isn't one)
        var p0 = top.xy * size;
        var p1 = top.zw * size;
        var p2 = bottom.zw * size;
        var p3 = bottom.xy * size;
        if triangle {
            p1 = p2;
            p2 = p3;
            p3 = p0;
        }
        // which way round the corners go, so the inside is inside whichever it is
        let e = p2 - p0;
        let turn = sign((p1.x - p0.x) * e.y - (p1.y - p0.y) * e.x + e.x * (p3.y - p0.y) - e.y * (p3.x - p0.x));
        // how far inside the nearest edge: the edge antialiased
        var d = min(min(turn * inside(p0, p1, px), turn * inside(p1, p2, px)), turn * inside(p2, p3, px));
        if !triangle {
            d = min(d, turn * inside(p3, p0, px));
        }
        let cover = clamp(d + 0.5, 0.0, 1.0);
        if cover > 0.0 && turn != 0.0 {
            // where this pixel is on the picture: back through the homography (its adjugate,
            // the inverse up to a scale the divide takes out). A triangle shows the picture's
            // own triangle, its top's middle down to its bottom corners: the parallelogram that
            // lays the whole picture so
            var h = square_to_quad(top.xy, top.zw, bottom.zw, bottom.xy);
            if triangle {
                let half = (bottom.zw - bottom.xy) * 0.5;
                h = square_to_quad(top.xy - half, top.xy + half, bottom.zw, bottom.xy);
            }
            let back = transpose(mat3x3f(cross(h[1], h[2]), cross(h[2], h[0]), cross(h[0], h[1])));
            let q = back * vec3f(uv, 1.0);
            // nothing wired: white, a surface of plain light
            var c = vec4f(1.0);
            if shape.y > 0.5 {
                c = pick(n + 1, clamp(q.xy / q.z, vec2f(0.0), vec2f(1.0)));
            }
            // the chase: all but the one it lights go dark
            if chase > 0.0 && order != lit {
                c = vec4f(c.rgb * (1.0 - min(chase, 1.0)), c.a);
            }
            // the flash: every surface white on the kick
            c = mix(c, vec4f(1.0), clamp(flash * g.kick, 0.0, 1.0)) * cover;
            out = c + out * (1.0 - c.a);
        }
        if edges {
            // the nearest edge and how far round the surface that point of it is, edge by edge
            let l01 = distance(p0, p1);
            let l12 = distance(p1, p2);
            let l23 = distance(p2, p3);
            var edge = reach(p0, p1, px);
            var r = reach(p1, p2, px);
            if r.x < edge.x {
                edge = r + vec2f(0.0, l01);
            }
            r = reach(p2, p3, px);
            if r.x < edge.x {
                edge = r + vec2f(0.0, l01 + l12);
            }
            r = reach(p3, p0, px);
            if !triangle && r.x < edge.x {
                edge = r + vec2f(0.0, l01 + l12 + l23);
            }
            // the trace: a light going round the edge once every trace_beats, its tail behind it
            if trace > 0.0 {
                let behind = fract(g.beats / max(trace_beats, 0.01) - edge.y / max(l01 + l12 + l23 + distance(p3, p0), 1e-6));
                glow = max(glow, min(trace, 1.0) * clamp(2.0 * k + 0.5 - edge.x, 0.0, 1.0) * pow(1.0 - behind, 4.0));
            }
            if outlines {
                // the corner picked while they are placed on the output: a larger dot
                let big = vec4f(vec4i(1, 2, 3, 4) + 4 * n == vec4i(picked)) * 4.0 * k;
                let corner = min(min(distance(px, p0) - big.x, distance(px, p1) - big.y), min(distance(px, p2) - big.z, distance(px, p3) - big.w));
                // white lines and corner dots, on a dark rim so they show on any picture
                line = max(line, max(clamp(1.0 * k + 0.5 - edge.x, 0.0, 1.0), clamp(5.0 * k + 0.5 - corner, 0.0, 1.0)));
                halo = max(halo, max(clamp(2.5 * k + 0.5 - edge.x, 0.0, 1.0), clamp(6.5 * k + 0.5 - corner, 0.0, 1.0)));
            }
        }
    }
    out = mix(out, vec4f(1.0), glow);
    out = mix(out, vec4f(0.0, 0.0, 0.0, 1.0), halo * 0.6);
    return mix(out, vec4f(1.0), line);
}
