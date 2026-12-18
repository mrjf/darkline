//! A wet film over white paper, lit from the upper left. All distances are relative to
//! the pen width so zooming or printing doesn't move the reflections.

/// Filter a reflected strip over a pixel. Spread its narrow axis without extending
/// the highlight along the stroke, and reduce its peak to keep the reflected energy.
fn strip(u: f32, v: f32, sx: f32, sy: f32, footprint: f32) -> f32 {
    let weight = |s: f32| (1.0 + (s * footprint).powi(2)).sqrt().recip();
    let (x, y) = (weight(sx), weight(sy));
    let d = (u * sx * x).powi(2) + (v * sy * y).powi(2);
    let core = (1.0 - 0.45 * d).max(0.0);
    x.min(y) * (core * core + 0.055 / (1.0 + d * d * 0.26))
}

/// Small pockets of air caught under the surface. Keep each one inside its own
/// cell so there is only one possible neighbour to evaluate per pixel.
fn bubble(px: f32, py: f32, depth: f32, density: f32) -> (f32, f32) {
    if depth < 0.50 {
        return (1.0, 0.0);
    }
    let (x, y) = (px * 1.3, py * 1.3);
    let seed = (x.floor() as i32 as u32).wrapping_mul(0x9e37_79b9)
        ^ (y.floor() as i32 as u32).wrapping_mul(0x85eb_ca6b);
    let [u, v, r, d] = (seed ^ seed.rotate_left(13))
        .wrapping_mul(0x7feb_352d)
        .to_le_bytes();
    if d as f32 > density {
        return (1.0, 0.0);
    }
    let radius = 0.046 + r as f32 * 0.00032;
    let dx = (x - x.floor() - 0.19 - u as f32 * 0.0024) / radius;
    let dy = (y - y.floor() - 0.19 - v as f32 * 0.0024) / radius;
    let rr = dx * dx + dy * dy;
    if rr > 1.5 {
        return (1.0, 0.0);
    }
    let fade = (depth * 6.0 - 3.0).min(1.0);
    let rim = (1.0 - 1.6 * (rr - 0.72).abs()).max(0.0);
    let glint = (1.0 - 2.6 * ((dx - 0.31).powi(2) + (dy - 0.47).powi(2))).max(0.0);
    (1.0 - 0.55 * fade * rim, 0.5 * fade * glint)
}

pub(super) fn shade(
    color: [f32; 3],
    normal: [f32; 3],
    depth: f32,
    position: [f32; 2],
    scale: f32,
) -> [u8; 3] {
    let [x, y, z] = normal;
    let [r, g, b] = color;
    // Fade in the specialised pigments only for saturated reds and greens. In
    // particular, attenuating the green channel of a gold ink turns it orange.
    let blood = (4.0 * (r - g.max(b)) - 1.0).clamp(0.0, 1.0);
    let neon = (4.0 * (g - r.max(b)) - 1.0).clamp(0.0, 1.0);

    // Schlick reflectance, n ≈ 1.36 for whole blood (Saiko et al., 2025,
    // doi:10.3389/fphot.2025.1636398). The reflected light retains its own colour.
    let fresnel = 0.0233 + 0.9767 * (1.0 - z).powi(5);
    let [px, py] = position;
    // Small, smooth variations in the surface break up long reflected streaks.
    let dx = (px * 1.7 + py).sin();
    let dy = (py * 2.3 - px).sin();
    let ripple = (3.48 * px - 1.05 * py + dy).sin();
    let rx = 2.0 * x + 0.1 * dx + 0.04 * ripple;
    let ry = 2.0 * y + 0.1 * dy + 0.04 * ripple;

    // Window reflected across the meniscus. Two panes, a strip of skylight
    // and a smaller source reflected just behind the brightest part of the glass.
    let u = 0.8 * rx - 0.6 * ry;
    let v = 0.6 * rx + 0.8 * ry;
    // Reflections move faster across the steep meniscus than the flat centre.
    let pixel = (0.22 + 1.36 * (1.0 - z)).min(0.68) / scale;
    let light = |u, v, sx, sy| strip(u, v, sx, sy, pixel);
    let glass = v + 0.58 - 0.27 * u * u;
    let window = light(u + 0.27, glass, 3.9, 5.0) + 0.8 * light(u - 0.36, glass, 4.1, 6.6);
    let soft = light(u, glass, 1.12, 3.7);
    let fill = light(u - 0.81 + 0.22 * v * v, v - 0.20, 9.0, 2.0);
    let pin = light(u - 0.03, v + 0.8, 8.0, 11.0) + light(u + 0.73, v + 0.56, 10.0, 13.0);
    let sky = (0.39 + 0.52 * dx + 0.48 * dy + 0.44 * ripple).clamp(0.0, 1.0);
    let gloss = sky.powi(2) * (99.0 * window + 3.0 * soft)
        + 0.42 * soft
        + (12.0 + 11.0 * dy) * fill
        + (62.0 + 42.0 * ripple) * pin;
    let pane = (1.0 - u.powi(4) - ((v + 0.72 - 0.24 * u * u) * 4.0).powi(4)).max(0.0);
    // A broad, soft pane on the darker pools, with the hot spots farther out
    // on the sloping edges where a drop bends back towards the paper.
    let wet = 1.15 * soft
        + (1.0 + 3.6 * sky) * pane * pane
        + 8.5 * light(u, v + 1.20 - 0.23 * u * u, 1.0, 9.0) * (0.62 - 0.60 * dy)
        + 62.0 * light(u - 0.45, v + 1.17, 6.2, 10.0)
        + 75.0 * light(u + 0.94, v + 0.36, 7.0, 12.0)
        + 74.0 * light(u - 0.59, v - 1.15, 8.0, 10.0);
    let reflections = gloss + (wet - gloss) * (0.78 * blood);
    let reflection = fresnel * (0.018 + z * z * reflections);

    // Approximate the return from the paper with Beer–Lambert attenuation, plus a
    // diffuse return from the pigment. Red ink follows the strong green/blue absorption
    // of haemoglobin (omlc.org/spectra/hemoglobin/summary.html). These are effective
    // RGB optical depths, since the pad has no physical thickness or illumination units.
    let light = 0.6 * x + 0.8 * y;
    let rim = 1.0 - (1.0 - 1.23 * depth).max(0.0).powi(2);
    let caustic = (1.0 - 15.0 * (light - 0.56 - 0.08 * ripple).powi(2))
        .max(0.0)
        .powi(2);
    let paper = (1.0 + 0.98 * light + 0.61 * caustic) * (0.04 + 0.96 * z * z) * rim;
    let red_light = (1.0 + 0.45 * light + 0.19 * dx + 0.08 * dy) * (0.48 + 0.52 * z);
    let paper = paper + (red_light - paper) * (0.85 * blood);
    let scatter = (0.38 - 0.314 * blood + 0.28 * neon) * (0.9 - 0.15 * light) * rim;
    // Reverse the height curve in Field::light for absorbing ink. The top of a
    // pool flattens out while its optical density continues rising. Slow variation
    // in concentration breaks up the uniform centre of a long stroke.
    let pool = (depth - 0.76).max(0.0);
    let path = depth * (1.0 + 0.35 * (1.0 - z) + 0.07 * (dx + dy)) + 1.3 * pool * neon;
    let density = depth * depth / (1.0 - depth * depth).max(0.08);
    let path = path
        + ((0.58 + 0.07 * (dx + dy) + 0.16 * (0.53 * px + 0.61 * py).sin()) * density - path)
            * blood;
    let absorption = [
        0.23 * blood - 0.45 * neon,
        18.0 * blood - 0.39 * neon,
        15.0 * blood,
    ];
    let focus = [
        0.14 * neon * caustic,
        (0.0005 + 0.0012 * caustic) * blood,
        0.0038 * blood,
    ];
    let (attenuation, glint) = bubble(px, py, depth, 25.0 + 80.0 * neon);
    std::array::from_fn(|i| {
        let c = color[i];
        let transmission = (-(1.0 + (1.0 - c) + absorption[i]) * path).exp();
        let body = scatter + (paper * (1.65 - 0.36 * blood - 0.53 * neon) - scatter) * transmission;
        // Approximate gamma 2 for the transfer into linear light and back.
        let radiance =
            (c * c * body + focus[i] * rim) * (1.0 - fresnel) * attenuation + reflection + glint;
        (255.0 * radiance.sqrt() + 0.5) as u8
    })
}
