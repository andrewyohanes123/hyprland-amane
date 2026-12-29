/*
 * hyprland-shell patch: liquid glass, ported from rust-glass's glass.wgsl,
 * common.wgsl and blur.wgsl (https://github.com/MasterKPG/rust-glass,
 * Copyright (c) 2026 Mohammad Amara, MIT, see LICENSE-rust-glass)
 *
 * the surface is flat in the middle and curves down near its outline; a ray
 * through the curve bends towards the middle, so pixels near the edge show
 * what is behind from further inside. One draw covers the shadow, the lens,
 * the face, the edge and the glow. Positions are canvas pixels, y down.
 *
 * rust-glass draws over an opaque scene. Here the backdrop is a copy of the
 * canvas and may be see-through (a popup over app windows shows only what the
 * compositor blurs behind it), so every change is laid over the color like a
 * veil instead of squeezing its range: over nothing, the glass is still there.
 */

struct Glass {
    // the drawn region, left, top, right, bottom
    region: vec4<f32>,

    // where the backdrop copy sits on the canvas, x, y, width, height
    copy: vec4<f32>,

    // canvas width and height, real pixels per logical one, the last blurred level
    canvas: vec4<f32>,

    // the shape's middle and half its size
    shape: vec4<f32>,

    // each corner's width, height and curve exponent, clockwise from the top left
    radius_x: vec4<f32>,
    radius_y: vec4<f32>,
    power: vec4<f32>,

    // inner bend and its depth, outer bend and its depth
    lens: vec4<f32>,

    // dispersion, blur radius, saturation, opacity
    optics: vec4<f32>,

    // the veil's gray and strength, darkness, 1 when there is a backdrop copy
    face: vec4<f32>,

    // rim, rim width, rim base, dark edge
    edge: vec4<f32>,

    // light spill, inner glow, inner shadow, brightness
    glow: vec4<f32>,

    // shadow strength, radius, drop, tint
    shadow: vec4<f32>,

    // the glass color, plain, its alpha the strength
    tint: vec4<f32>,

    // towards the light, how much a tint follows the brightness behind it
    light: vec4<f32>,
}

@group(0) @binding(0) var<uniform> g: Glass;
@group(0) @binding(1) var backdrop: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct Corner {
    @builtin(position) position: vec4<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> Corner {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );

    let p = mix(g.region.xy, g.region.zw, corners[index]);

    let x = p.x / g.canvas.x * 2.0 - 1.0;
    let y = 1.0 - p.y / g.canvas.y * 2.0;

    return Corner(vec4<f32>(x, y, 0.0, 1.0));
}

// distance and outward normal of a rounded rectangle with continuously curving corners (x, then yz)
fn sd_squircle(p: vec2<f32>, half: vec2<f32>, r_in: vec2<f32>, n: f32) -> vec3<f32> {
    let r = max(min(r_in, half), vec2<f32>(0.001));
    let s = select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    let q = abs(p) - (half - r);

    if q.x > 0.0 && q.y > 0.0 {
        let u = q / r;
        let l = pow(pow(u.x, n) + pow(u.y, n), 1.0 / n);
        let k = pow(l, 1.0 - n);
        let grad = vec2<f32>(pow(u.x, n - 1.0), pow(u.y, n - 1.0)) * k / r;
        let gl = max(length(grad), 1e-5);

        return vec3<f32>((l - 1.0) / gl, s * grad / gl);
    }

    let e = q - r;

    if e.x > e.y {
        return vec3<f32>(e.x, s.x, 0.0);
    }

    return vec3<f32>(e.y, 0.0, s.y);
}

// the shape at p, each quarter with its own corner
fn shape_at(p: vec2<f32>) -> vec3<f32> {
    let local = p - g.shape.xy;

    var i = 0u;

    if local.x >= 0.0 {
        i = select(1u, 2u, local.y >= 0.0);
    } else {
        i = select(0u, 3u, local.y >= 0.0);
    }

    let r = vec2<f32>(g.radius_x[i], g.radius_y[i]);

    return sd_squircle(local, g.shape.zw, r, g.power[i]);
}

// coverage at a signed distance, a bit wider than a pixel to hide steps on nearly straight edges
fn edge_aa(d: f32) -> f32 {
    return smoothstep(0.72, -0.72, d);
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

fn vibrance(c: vec3<f32>, s: f32) -> vec3<f32> {
    return max(mix(vec3<f32>(luma(c)), c, s), vec3<f32>(0.0));
}

fn gauss(x: f32) -> f32 {
    return exp(-x * x);
}

fn plain(c: vec4<f32>) -> vec3<f32> {
    return select(vec3<f32>(0.0), c.rgb / max(c.a, 0.0001), c.a > 0.0001);
}

// a color laid over a premultiplied one with the given strength
fn over(c: vec4<f32>, color: vec3<f32>, a: f32) -> vec4<f32> {
    let k = clamp(a, 0.0, 1.0);

    return vec4<f32>(color * k + c.rgb * (1.0 - k), k + c.a * (1.0 - k));
}

fn uv_of(p: vec2<f32>) -> vec2<f32> {
    let q = clamp(p - g.copy.xy, vec2<f32>(0.5), g.copy.zw - 0.5);

    return q / g.copy.zw;
}

fn level_of(r: f32) -> f32 {
    return clamp(log2(1.0 + r * 0.75), 0.0, g.canvas.w);
}

/*
 * the backdrop at p blurred by about r pixels, premultiplied; a blur reaches
 * past the glass into see-through pixels, so it keeps its color but takes the
 * alpha of the sharp backdrop, and an outline never darkens from the inside
 */
fn sample_bg(p: vec2<f32>, r: f32) -> vec4<f32> {
    let uv = uv_of(p);
    let sharp = textureSampleLevel(backdrop, samp, uv, 0.0);

    if r < 0.35 || g.canvas.w < 0.5 {
        return sharp;
    }

    let soft = textureSampleLevel(backdrop, samp, uv, level_of(r));

    return vec4<f32>(plain(soft) * sharp.a, sharp.a);
}

// a soft plain color from around p, and how much backdrop was there
fn sample_wide(p: vec2<f32>, r: f32) -> vec4<f32> {
    let c = textureSampleLevel(backdrop, samp, uv_of(p), level_of(r));

    return vec4<f32>(plain(c), c.a);
}

// the backdrop may end at the outline, so samples stay inside it
fn inside(k: f32, d: f32) -> f32 {
    return min(k, -d - 0.6);
}

// a quarter circle bevel: 1 at the rim, falling steeply to 0 where the curve ends
fn bevel(t: f32) -> f32 {
    let u = 1.0 - clamp(t, 0.0, 1.0);

    return 1.0 - sqrt(max(1.0 - u * u, 0.0));
}

// how far along the outward normal the backdrop is read, depth pixels inside the outline
fn lens(depth: f32, w: f32) -> f32 {
    let wide = clamp(1.0 + 1.5 * w, 0.4, 3.0);

    return g.lens.z * bevel(depth / max(g.lens.w, 0.5))
        - g.lens.x * bevel(depth / max(g.lens.y * wide, 0.5));
}

@fragment
fn fragment(corner: Corner) -> @location(0) vec4<f32> {
    let p = corner.position.xy;
    let ppp = g.canvas.z;

    let f = shape_at(p);
    let d = f.x;
    let n = f.yz / max(length(f.yz), 1e-4);

    let half = min(g.shape.z, g.shape.w);
    let origin = g.shape.xy;
    let cov = edge_aa(d);
    let op = g.optics.w;
    let dark = g.face.z;

    // the shadow, only outside the outline, tinted by the light through the body
    var under = vec4<f32>(0.0);

    if cov < 1.0 && g.shadow.x > 0.001 {
        let ds = shape_at(p - vec2<f32>(0.0, g.shadow.z)).x;
        let soft = 1.0 / (1.0 + exp(ds / max(g.shadow.y * 0.38, 0.5)));
        let contact = exp(-max(d, 0.0) / (1.2 * ppp)) * min(g.edge.w, 0.3) * 0.30;
        let a = clamp(g.shadow.x * soft + contact * op, 0.0, 1.0);

        var rgb = vec3<f32>(0.0);

        if g.shadow.w > 0.0 && a > 0.004 {
            let q = p - n * (max(d, 0.0) + half * 0.95);
            let spread = max(half * 1.6, 10.0 * ppp);
            let bg = sample_wide(mix(q, origin, 0.55), spread);
            let lit = vibrance(bg.rgb, 2.4);

            rgb = min(lit * lit * 1.05, vec3<f32>(1.0)) * g.shadow.w * bg.a;
        }

        under = vec4<f32>(rgb * a, a);
    }

    // what this pixel held, under the shadow
    var out = under;

    if g.face.w > 0.5 {
        let texel = clamp(vec2<i32>(floor(p - g.copy.xy)), vec2<i32>(0), vec2<i32>(g.copy.zw) - 1);
        let held = textureLoad(backdrop, texel, 0);

        out = under + held * (1.0 - under.a);
    }

    if cov <= 0.0 {
        return out;
    }

    let depth = max(-d, 0.0);

    let facing = dot(n, g.light.xy);
    let near = max(facing, 0.0);
    let far = max(-facing, 0.0);

    // the lens; dispersion flips on the far side, where light leaves the body
    let even = mix(1.0, -0.55, smoothstep(0.0, 0.5, far));
    let dispersion = g.optics.x * even;
    let shift = lens(depth, 0.0);

    // how many backdrop pixels one pixel covers along the normal, near the rim it grows quickly
    let foot = abs(1.0 - lens(depth + 0.5, 0.0) + lens(max(depth - 0.5, 0.0), 0.0));

    // the rim of real glass stays clearer than its body
    var blur = g.optics.y * mix(0.45, 1.0, smoothstep(0.0, max(g.lens.y, 1.0), depth));

    var c: vec4<f32>;

    let spread = abs(shift * dispersion);

    if blur < 3.0 && (spread > 0.35 || foot > 1.3) {
        // supersampled, with each color bent its own way
        var sum = vec3<f32>(0.0);
        var weights = vec3<f32>(0.0);
        var alpha = 0.0;

        let r = max(select(blur, 0.0, blur < 1.2), min(foot * 0.09, 2.0));

        for (var i = 0; i < 8; i++) {
            let t = (f32(i) + 0.5) / 8.0;
            let sub = (f32((i * 5 + 2) % 8) + 0.5) / 8.0 - 0.5;
            let w = max(vec3<f32>(1.0) - abs(vec3<f32>(t) - vec3<f32>(0.0, 0.5, 1.0)) * 1.9, vec3<f32>(0.0));
            let hue = 1.0 - 2.0 * t;
            let k = inside(lens(max(depth + sub, 0.0), 0.0) * (1.0 + dispersion * hue) - sub, d);
            let s = sample_bg(p + n * k, r);

            sum += s.rgb * w;
            weights += w;
            alpha += s.a;
        }

        c = vec4<f32>(sum / weights, alpha / 8.0);
    } else {
        blur = max(blur, min((foot - 1.0) * 0.4, 6.0));

        if spread > 0.35 {
            let red = sample_bg(p + n * inside(shift * (1.0 + dispersion), d), blur);
            let green = sample_bg(p + n * inside(shift, d), blur);
            let blue = sample_bg(p + n * inside(shift * (1.0 - dispersion), d), blur);

            c = vec4<f32>(red.r, green.g, blue.b, green.a);
        } else {
            c = sample_bg(p + n * inside(shift, d), blur);
        }
    }

    // light from around the glass spills onto its edge
    if g.glow.x > 0.0 {
        let e = g.glow.x * (1.0 - 0.5 * dark) * exp(-depth / max(g.lens.y * 0.8, 1.0));

        if e > 0.008 {
            let q = p + n * (g.lens.y * 0.8 + 6.0 * ppp);
            let around = sample_wide(q, 14.0 * ppp);
            let k = e * around.a;

            c = vec4<f32>(mix(c.rgb, vibrance(around.rgb, 1.5) * c.a, k), c.a);
        }
    }

    // the face: livelier colors under a veil, then the glass's own color
    c = vec4<f32>(vibrance(c.rgb, mix(1.0, g.optics.z, op)), c.a);

    let lum = mix(g.face.x, luma(plain(c)), c.a);

    c = over(c, vec3<f32>(g.face.x), g.face.y * op);

    let ta = g.tint.a * op;

    if ta > 0.0 {
        // colored glass keeps its hue but follows the brightness behind it
        let toned = g.tint.rgb * (0.86 + 0.26 * lum) + vec3<f32>(0.05 * lum);

        c = over(c, mix(g.tint.rgb, toned, g.light.z), ta);
    }

    // a soft shade on the side facing the light, focused light on the far side
    let body = max(min(half * 0.95, 34.0 * ppp), 1.0);
    let e = 1.0 - smoothstep(0.0, body, depth);

    c = over(c, vec3<f32>(0.0), g.glow.z * e * e * near * op);
    c = over(c, vec3<f32>(1.0), g.glow.y * e * e * far * op);

    // a dark line just inside the outline, in the color of the body behind it
    let sd = -d;
    let edge = gauss(max(sd - 0.18 * ppp, 0.0) / max(0.40 * ppp, 0.7));

    if edge > 0.01 && g.edge.w > 0.0 {
        let q = mix(p - n * half, origin, 0.8);
        let behind = sample_wide(q, max(half * 0.85, 6.0 * ppp));
        let body_c = min(vibrance(mix(vec3<f32>(g.face.x), behind.rgb, behind.a), 10.0), vec3<f32>(1.0));
        let k = g.edge.w * edge * op * (1.0 - 0.92 * smoothstep(0.1, 0.8, far));

        c = over(c, body_c * 0.5, k);
    }

    // where the surface curves away: a shade darker on light glass, lighter on dark glass
    let band_w = max(min(g.lens.y * 0.55, half * 0.5), 2.0 * ppp);
    let band = 1.0 - smoothstep(0.0, band_w, depth);

    c = over(c, vec3<f32>(dark), band * band * mix(0.05, 0.0, dark) * op);

    // the specular rim, a fine line fading softly into the body
    let rw = max(g.edge.y, 0.9);
    let line = gauss((sd - rw * 0.55) / (rw * 0.68));
    let soft = exp(-max(sd, 0.0) / (rw * 3.2));
    let profile = 0.55 * line + 0.45 * soft * (1.0 - 0.5 * dark);
    let halo = exp(-depth / max(2.0 * ppp, 0.8)) * min(g.glow.y * 2.4, 0.6) * smoothstep(0.0, 0.5, far);
    let dir = (1.0 - 0.9 * g.edge.w) * pow(near, 1.6) + pow(far, 1.2);
    let key = g.edge.z + (1.0 - g.edge.z) * min(dir, 1.0);
    let rim_rgb = mix(vec3<f32>(1.0), min(vibrance(plain(c), 1.4) * 1.5 + 0.15, vec3<f32>(1.0)), 0.25);
    let rim_a = clamp(g.edge.x * (key * profile + dir * halo), 0.0, 1.0) * op;

    c = over(c, rim_rgb, rim_a);

    c = over(c, vec3<f32>(1.0), g.glow.w * op);

    let fade = smoothstep(0.0, 0.25, op);
    let a = cov * fade;

    let alpha = clamp(c.a, 0.0, 1.0);

    c = vec4<f32>(clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(alpha)), alpha);

    return c * a + out * (1.0 - a);
}

struct Whole {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

// one triangle over the whole target, for the blurred levels
@vertex
fn whole(@builtin(vertex_index) index: u32) -> Whole {
    let c = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));

    return Whole(vec4<f32>(c * 2.0 - 1.0, 0.0, 1.0), vec2<f32>(c.x, 1.0 - c.y));
}

// the next blurred level, half the size, with a tent filter
@fragment
fn downsample(at: Whole) -> @location(0) vec4<f32> {
    let px = 1.0 / vec2<f32>(textureDimensions(backdrop));

    var c = textureSampleLevel(backdrop, samp, at.uv, 0.0) * 4.0;

    c += textureSampleLevel(backdrop, samp, at.uv + px * vec2<f32>(-1.0, -1.0), 0.0);
    c += textureSampleLevel(backdrop, samp, at.uv + px * vec2<f32>(1.0, -1.0), 0.0);
    c += textureSampleLevel(backdrop, samp, at.uv + px * vec2<f32>(-1.0, 1.0), 0.0);
    c += textureSampleLevel(backdrop, samp, at.uv + px * vec2<f32>(1.0, 1.0), 0.0);

    return c / 8.0;
}
