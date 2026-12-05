/*{
  "name": "Blinds",
  "category": "effect",
  "description": "The picture on the slats of a venetian blind that turn open to let what's under it through, shaded as they turn; with music up the kick snaps them shut.",
  "inputs": [{ "id": "src", "type": "texture" }],
  "params": [
    { "id": "count", "type": "float", "default": 12.0, "min": 2.0, "max": 64.0 },
    { "id": "angle", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 },
    { "id": "open", "type": "float", "default": 0.5, "min": 0.0, "max": 1.0 },
    { "id": "music", "type": "float", "default": 0.0, "min": 0.0, "max": 1.0 }
  ]
}*/

fn main_image(uv: vec2f, px: vec2f) -> vec4f {
    let a = angle * 6.2831853;
    let n = vec2f(-sin(a), cos(a));
    let p = (uv - 0.5) * vec2f(g.aspect, 1.0);
    // across the slats, counted in slats, and where in its slat this pixel is (-0.5 to 0.5)
    let s = dot(p, n) * count;
    let f = fract(s) - 0.5;
    // a slat turned by `tilt` shows its cosine of its height; edge-on it's still a thin line
    let tilt = open * (1.0 - music * g.kick) * 1.5707963;
    let thick = max(cos(tilt) * 0.5, 0.02);
    // the picture squeezed onto the slat toward its middle line
    let u = clamp(f / (thick * 2.0), -0.5, 0.5);
    let q = p + n * (floor(s) + 0.5 + u - s) / count;
    let c = textureSampleLevel(src, smp, q / vec2f(g.aspect, 1.0) + 0.5, 0.0);
    // lit from above: darker the further it turns, its top edge catching the light and its
    // bottom edge in shadow
    let shade = (0.45 + 0.55 * cos(tilt)) * (1.0 - 0.5 * sin(tilt) * u) * (1.0 - 0.35 * smoothstep(0.35, 0.5, abs(u)));
    // the slat's edges smoothed over a pixel; between the slats, see-through
    let cover = clamp((thick - abs(f)) * g.resolution.y / count + 0.5, 0.0, 1.0);
    return vec4f(c.rgb * shade, c.a) * cover;
}
