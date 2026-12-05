/*{
  "name": "Reeded Glass",
  "category": "effect",
  "description": "The picture behind fluted glass: parallel strips, each a little lens that shifts and magnifies what lies behind it, with a dark seam between and a soft streak of light down each; the kick bends it harder.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "strips", "type": "float", "default": 24.0, "min": 4.0, "max": 80.0 },
    { "id": "refraction", "type": "float", "default": 0.4, "min": 0.0, "max": 1.0 },
    { "id": "angle", "type": "float", "default": 0.0, "min": -3.14159, "max": 3.14159 },
    { "id": "shine", "type": "float", "default": 0.4, "min": 0.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    // across the strips (vertical strips at angle 0), and a strip's width in heights
    let dir = vec2f(cos(angle), sin(angle));
    let w = g.aspect / strips;
    let f = fract(dot(p, dir) / w) - 0.5;
    // a round lens: behind its middle the picture magnified, towards its edges pulled from
    // further away ever faster, and past about 0.4 seen flipped
    let k = 2.5 * (refraction + 0.5 * music * g.kick);
    let shift = -w * k * (f + 2.0 * f * f * f);
    // red and blue bent a little more and less than green
    let r = textureSampleLevel(src, smp, (p + dir * shift * 1.04) / vec2f(g.aspect, 1.0) + 0.5, 0.0);
    let c = textureSampleLevel(src, smp, (p + dir * shift) / vec2f(g.aspect, 1.0) + 0.5, 0.0);
    let b = textureSampleLevel(src, smp, (p + dir * shift * 0.96) / vec2f(g.aspect, 1.0) + 0.5, 0.0);
    // darker towards the strip's edges, and a seam at least a pixel and a half wide
    let edge = max(0.05, 1.5 / (w * g.resolution.y));
    let seam = smoothstep(0.5 - edge, 0.5, abs(f));
    let shade = (1.0 - 0.3 * pow(abs(f) * 2.0, 4.0)) * (1.0 - 0.55 * seam);
    // a narrow streak where the light catches the curve, and a broad faint one
    // (squared by hand: pow of a negative number is undefined in WGSL)
    let near = (f + 0.2) / 0.05;
    let broad = (f + 0.15) / 0.18;
    let streak = (exp(-near * near) * 0.6 + exp(-broad * broad) * 0.12) * shine;
    let a = max(c.a, max(r.a, b.a));
    return vec4f(vec3f(r.r, c.g, b.b) * shade + streak * a, a);
}
