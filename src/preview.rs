//! The contact sheet that shows a material: lit in a small studio, and each of its maps.
use crate::{
    graph::{Alpha, Rgb},
    image::encode_png,
    render::{Maps, Pixel, byte, normal_rgb, unit},
};

type Result<T> = std::result::Result<T, png::EncodingError>;

// A fast studio approximation for judging relief and gloss, not a reference BRDF:
// a warm key light, a cool fill, and a softbox studio that metals can reflect.
fn studio(r: Rgb, rough: f32) -> Rgb {
    const HORIZON: Rgb = [0.40, 0.41, 0.44];
    let lerp = |a: Rgb, b: Rgb, t: f32| [0, 1, 2].map(|c| a[c] + (b[c] - a[c]) * t);
    let sharp = if r[1] >= 0.0 {
        lerp(HORIZON, [1.10, 1.12, 1.18], r[1].sqrt())
    } else {
        lerp(HORIZON, [0.05, 0.05, 0.06], (-r[1]).powf(0.35))
    };
    // Rough surfaces see a blurred studio, which tends towards its average.
    lerp(sharp, [0.36, 0.37, 0.39], rough.sqrt())
}
/// Stands in for the bloom an engine camera adds: emission blurred on a coarse grid.
struct Glow {
    columns: usize,
    rows: usize,
    light: Vec<Rgb>,
}
impl Glow {
    fn new(m: &Maps, strength: f32) -> Self {
        let short = m.width.min(m.height);
        let cells = short.min(128);
        let [columns, rows] = [m.width, m.height].map(|side| side * cells / short);
        let mut sums = vec![[0.0f32; 4]; columns * rows];
        for (i, p) in m.pixels.iter().enumerate() {
            let (x, y) = (i % m.width, i / m.width);
            // The cell that holds the middle of the pixel.
            let cell = |k: usize, n: usize, size: usize| (2 * k + 1) * n / (2 * size);
            let sum = &mut sums[cell(y, rows, m.height) * columns + cell(x, columns, m.width)];
            (0..3).for_each(|c| sum[c] += linear(p.emission[c]) * strength);
            sum[3] += 1.0;
        }
        let mut light: Vec<Rgb> = sums
            .iter()
            .map(|s| [s[0], s[1], s[2]].map(|v| v / s[3]))
            .collect();
        let sigma = cells as f32 * 0.025;
        let reach = (sigma * 3.0).ceil() as usize;
        let weights: Vec<f32> = (0..=2 * reach)
            .map(|k| (-0.5 * ((k as f32 - reach as f32) / sigma).powi(2)).exp())
            .collect();
        let total: f32 = weights.iter().sum();
        // Wrapped and separable: along the rows, then along the columns.
        for (along, across, length, lines) in
            [(1, columns, columns, rows), (columns, 1, rows, columns)]
        {
            let source = light.clone();
            for line in 0..lines {
                for x in 0..length {
                    let mut sum = [0.0; 3];
                    for (k, weight) in weights.iter().enumerate() {
                        let from = (x + k + (reach / length + 1) * length - reach) % length;
                        let value = source[line * across + from * along];
                        (0..3).for_each(|c| sum[c] += value[c] * weight / total);
                    }
                    light[line * across + x * along] = sum;
                }
            }
        }
        Self {
            columns,
            rows,
            light,
        }
    }
    fn at(&self, i: usize, m: &Maps) -> Rgb {
        let place = |x: usize, size: usize, n: usize| {
            let x = (x as f32 + 0.5) * n as f32 / size as f32 + n as f32 - 0.5;
            (x as usize % n, (x as usize + 1) % n, x.fract())
        };
        let (x0, x1, s) = place(i % m.width, m.width, self.columns);
        let (y0, y1, t) = place(i / m.width, m.height, self.rows);
        let row = |y: usize, c| {
            let row = &self.light[y * self.columns..];
            row[x0][c] + (row[x1][c] - row[x0][c]) * s
        };
        [0, 1, 2].map(|c| row(y0, c) + (row(y1, c) - row(y0, c)) * t)
    }
}
/// The maps in the preview studio.
struct Lit<'a> {
    maps: &'a Maps,
    glow: Option<Glow>,
}
impl<'a> Lit<'a> {
    fn new(maps: &'a Maps) -> Self {
        let glow = maps.emission_strength.map(|s| Glow::new(maps, s));
        Self { maps, glow }
    }
    /// Light added by the pixel itself and by its bright surroundings.
    fn emitted(&self, i: usize) -> Option<Rgb> {
        let (strength, glow) = (self.maps.emission_strength?, self.glow.as_ref()?);
        let (own, around) = (self.maps.pixels[i].emission, glow.at(i, self.maps));
        let light = [0, 1, 2].map(|c| linear(own[c]) * strength + 0.5 * around[c]);
        // Limit the brightest channel and scale the others with it: clipping them one by
        // one would turn every strong orange into yellow.
        let peak = light.iter().fold(0.0f32, |a, &b| a.max(b));
        let limit = 1.6 - 0.8 * (0.8 - peak).exp();
        Some(light.map(|v| if peak > 0.8 { v * limit / peak } else { v }))
    }
    /// Shaded pixel over whatever shows through it.
    fn over(&self, i: usize, n: Rgb, behind: impl FnOnce() -> [u8; 3]) -> [u8; 3] {
        let front = shade(self, i, n);
        let opacity = self.maps.pixels[i].opacity as f32 / 255.0;
        let alpha = match self.maps.alpha {
            None => return front,
            Some(Alpha::Blend) => opacity,
            Some(Alpha::Cutout(cut)) => (opacity >= cut) as u8 as f32,
        };
        let back = behind();
        [0, 1, 2].map(|c| {
            let (front, back) = (front[c] as f32, back[c] as f32);
            (back + (front - back) * alpha).round() as u8
        })
    }
}
fn linear(encoded: u8) -> f32 {
    (encoded as f32 / 255.0).powf(2.2)
}
fn shade(lit: &Lit, i: usize, n: Rgb) -> [u8; 3] {
    let m = lit.maps;
    const KEY: Rgb = [1.12, 1.07, 1.00];
    const FILL: Rgb = [0.15, 0.18, 0.23];
    let dot = |[x, y, z]: Rgb| (n[0] * x + n[1] * y + n[2] * z).max(0.0);
    let key = unit([-0.48, 0.64, 0.60]);
    let p = m.pixels[i];
    // Engines multiply the material color in linear light; so does this, below.
    let tint = m.preview_tint.unwrap_or([1.0; 3]);
    let rough = p.roughness as f32 / 255.0;
    let metal = p.metallic as f32 / 255.0;
    let ambient = p.ao as f32 / 255.0;
    let facing = n[2].clamp(0.0, 1.0);
    let sky = studio(
        [
            2.0 * facing * n[0],
            2.0 * facing * n[1],
            2.0 * facing * n[2] - 1.0,
        ],
        rough,
    );
    let (light, fill) = (dot(key), dot(unit([0.75, -0.05, 0.65])));
    // Normalized Blinn-Phong at the usual alpha = roughness², so gloss tightens and
    // brightens together. The cap stands in for the size of the key light.
    let power = (2.0 / rough.powi(4) - 2.0).min(500.0);
    let gloss = light * dot(unit([key[0], key[1], key[2] + 1.0])).powf(power) * (power + 8.0) / 8.0;
    let fresnel = (1.0 - facing).powi(5) * (1.0 - rough).powi(2);
    let emitted = lit.emitted(i);
    // Linear below 0.8, then a soft shoulder instead of hard clipping.
    let tone = |x: f32| {
        if x < 0.8 {
            x
        } else {
            1.0 - 0.2 * (-(x - 0.8) / 0.2).exp()
        }
    };
    [0, 1, 2].map(|c| {
        let base = (p.albedo[c] as f32 / 255.0).powf(2.2) * tint[c].powf(2.2);
        let f0 = 0.04 * (1.0 - metal) + base * metal;
        let reflect = f0 + (1.0 - f0) * fresnel;
        // Occlusion blocks the large soft sources, not the direct key light.
        let soft = (fill * FILL[c] + 0.16) * ambient;
        let diffuse = base * (1.0 - metal) * (light * KEY[c] + soft);
        let reflected = diffuse + reflect * (gloss * KEY[c] + sky[c] * ambient);
        let light = emitted.map_or(reflected, |e| reflected + e[c]);
        byte(tone(light).powf(1.0 / 2.2))
    })
}
// Sphere radius and centre in panel units, raised to leave room for a floor shadow.
const SPHERE_RADIUS: f32 = 0.40;
const SPHERE_CENTER: f32 = 0.46;
/// Squares behind the lit panels of materials that let them show through.
fn checker(u: f32, v: f32) -> f32 {
    let odd = ((u * 20.0) as i32 + (v * 20.0) as i32) % 2;
    [1.1, 1.8][odd as usize]
}
fn backdrop(u: f32, v: f32, behind: f32) -> [u8; 3] {
    let (dx, dy) = (
        (u - 0.5) / 0.34,
        (v - SPHERE_CENTER - SPHERE_RADIUS - 0.025) / 0.045,
    );
    let shadow = 1.0 - 0.75 * (-(dx * dx + dy * dy) * 1.6).exp();
    [52.0, 57.0, 67.0].map(|top: f32| byte(top * (1.0 - 0.55 * v) * shadow * behind / 255.0))
}
/// Map pixel and bumped normal where the view ray at (x, y) meets a unit sphere, which shows
/// the shorter side of the map from pole to pole and as much of the other.
fn sphere_hit(m: &Maps, x: f32, y: f32) -> Option<(usize, Rgb)> {
    let d = 1.0 - x * x - y * y;
    if d <= 0.0 {
        return None;
    }
    let z = d.sqrt();
    let longitude = x.atan2(z);
    let latitude = y.asin();
    let short = m.width.min(m.height) as f32;
    let place = |angle: f32, size: usize| {
        let share = 0.5 + angle / std::f32::consts::PI * (short / size as f32);
        ((share.rem_euclid(1.0) * size as f32) as usize) % size
    };
    let i = place(-latitude, m.height) * m.width + place(longitude, m.width);
    let [a, b, c] = m.normal(i);
    let (s, t) = longitude.sin_cos();
    Some((
        i,
        [
            a * t - b * y * s + c * x,
            b * latitude.cos() + c * y,
            -a * s - b * y * t + c * z,
        ],
    ))
}
fn sphere(lit: &Lit, u: f32, v: f32) -> [u8; 3] {
    let (x, y) = (
        (u - 0.5) / SPHERE_RADIUS,
        (SPHERE_CENTER - v) / SPHERE_RADIUS,
    );
    let behind = || backdrop(u, v, lit.maps.alpha.map_or(1.0, |_| checker(u, v)));
    match sphere_hit(lit.maps, x, y) {
        Some((i, n)) => lit.over(i, n, behind),
        None => behind(),
    }
}

// 5x7 caption glyphs, one row per byte from the top; bit 4 is the left column.
fn glyph(c: char) -> [u8; 7] {
    match c {
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 2, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 17, 25, 21, 19, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 17, 10, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [31, 2, 4, 2, 1, 17, 14],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 30, 1, 1, 17, 14],
        '6' => [6, 8, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 2, 12],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '×' => [0, 17, 10, 4, 10, 17, 0],
        '·' => [0, 0, 0, 4, 0, 0, 0],
        _ => [0; 7],
    }
}

const BACKGROUND: [u8; 3] = [17, 19, 23];
const CAPTION: [u8; 3] = [140, 147, 160];
const NOTE: [u8; 3] = [92, 98, 110];

struct Canvas {
    w: usize,
    data: Vec<u8>,
    scale: usize,
    radius: usize,
}
impl Canvas {
    fn put(&mut self, x: usize, y: usize, rgb: [u8; 3]) {
        let o = (y * self.w + x) * 3;
        self.data[o..o + 3].copy_from_slice(&rgb);
    }
    fn text_width(&self, text: &str) -> usize {
        (text.chars().count() * 6).saturating_sub(1) * self.scale
    }
    fn text(&mut self, x: usize, y: usize, text: &str, rgb: [u8; 3]) {
        let s = self.scale;
        for (k, ch) in text.chars().enumerate() {
            for (row, bits) in glyph(ch).into_iter().enumerate() {
                for col in 0..5 {
                    if bits >> (4 - col) & 1 == 1 {
                        for (dy, dx) in (0..s * s).map(|i| (i / s, i % s)) {
                            self.put(x + (k * 6 + col) * s + dx, y + row * s + dy, rgb);
                        }
                    }
                }
            }
        }
    }
    /// Fills a rounded panel, averaging `samples`² sub-pixel evaluations of `f(u, v)`.
    fn panel(
        &mut self,
        (x0, y0, pw, ph): (usize, usize, usize, usize),
        samples: usize,
        f: impl Fn(f32, f32) -> [u8; 3],
    ) {
        let radius = self.radius as f32;
        for y in 0..ph {
            for x in 0..pw {
                let corner = |p: usize, len: usize| {
                    let p = p as f32 + 0.5;
                    (radius - p).max(p - (len as f32 - radius)).max(0.0)
                };
                let (cx, cy) = (corner(x, pw), corner(y, ph));
                if cx * cx + cy * cy > radius * radius {
                    continue;
                }
                let mut sum = [0u32; 3];
                for (j, i) in (0..samples * samples).map(|k| (k / samples, k % samples)) {
                    let sub = |p: usize, q: usize, len: usize| {
                        (p as f32 + (q as f32 + 0.5) / samples as f32) / len as f32
                    };
                    let rgb = f(sub(x, i, pw), sub(y, j, ph));
                    (0..3).for_each(|c| sum[c] += rgb[c] as u32);
                }
                let n = (samples * samples) as u32;
                self.put(x0 + x, y0 + y, sum.map(|v| ((v + n / 2) / n) as u8));
            }
        }
    }
}

/// How often the square tile panel repeats a map, and how far it starts within the map. One
/// that is not square shows its longer side once, with its ends joined in the middle.
fn tiling(m: &Maps) -> ([f32; 2], [f32; 2]) {
    if m.width == m.height {
        return ([2.0; 2], [0.0; 2]);
    }
    let long = m.width.max(m.height) as f32;
    let repeat = [m.width, m.height].map(|side| long / side as f32);
    (repeat, repeat.map(|n| if n == 1.0 { 0.5 } else { 0.0 }))
}

/// Captioned panels: a lit sphere and a lit repeat on top, then every exported channel.
/// Constant channels name their value instead of a ramp.
pub fn preview(m: &Maps) -> Result<Vec<u8>> {
    contact_sheet(m, 1)
}
fn contact_sheet(m: &Maps, scale: usize) -> Result<Vec<u8>> {
    let (hero, gap, margin, band) = (300 * scale, 8 * scale, 14 * scale, 16 * scale);
    let constant = |f: fn(&Pixel) -> u8| {
        let first = f(&m.pixels[0]);
        m.pixels
            .iter()
            .all(|p| f(p) == first)
            .then(|| format!("{:.2}", first as f32 / 255.0))
    };
    let flat_height = m.pixels.iter().all(|p| p.height == m.pixels[0].height);
    let flat_normal = (0..m.pixels.len()).all(|i| m.normal(i)[2] > 0.9999);
    let caption = |name: &str, value: Option<String>| match value {
        Some(v) => (name.to_string(), format!(" {v}")),
        None => (name.to_string(), String::new()),
    };
    type Channel<'a> = (String, String, Box<dyn Fn(usize) -> [u8; 3] + 'a>);
    let mut channels: Vec<Channel> = vec![
        (
            "ALBEDO".into(),
            String::new(),
            Box::new(|i| m.pixels[i].albedo),
        ),
        (
            "NORMAL".into(),
            if flat_normal {
                " FLAT".into()
            } else {
                String::new()
            },
            Box::new(|i| normal_rgb(m.normal(i))),
        ),
    ];
    let height = if flat_height {
        Some(format!("{:.2}", m.pixels[0].height as f32 / 65535.0))
    } else {
        None
    };
    let (name, note) = caption("HEIGHT", height);
    channels.push((
        name,
        note,
        Box::new(|i| [(m.pixels[i].height >> 8) as u8; 3]),
    ));
    let (name, note) = caption("ROUGHNESS", constant(|p| p.roughness));
    channels.push((name, note, Box::new(|i| [m.pixels[i].roughness; 3])));
    let (name, note) = caption("METALLIC", constant(|p| p.metallic));
    channels.push((name, note, Box::new(|i| [m.pixels[i].metallic; 3])));
    if m.has_ao {
        let (name, note) = caption("AO", constant(|p| p.ao));
        channels.push((name, note, Box::new(|i| [m.pixels[i].ao; 3])));
    }
    if let Some(strength) = m.emission_strength {
        let note = if strength == 1.0 {
            String::new()
        } else {
            format!(" ×{strength}")
        };
        let color = Box::new(|i: usize| m.pixels[i].emission);
        channels.push(("EMISSION".into(), note, color));
    }
    if let Some(alpha) = m.alpha {
        let (name, mut note) = caption("OPACITY", constant(|p| p.opacity));
        if let Alpha::Cutout(cut) = alpha {
            note += &format!(" CUT {cut:.2}");
        }
        channels.push((name, note, Box::new(|i| [m.pixels[i].opacity; 3])));
    }

    let inner = hero * 2 + gap;
    // More than six panels in one row would be too small for their captions, and so would
    // narrow ones.
    let columns = match channels.len() {
        n if m.width * 2 > m.height * 3 => n.min(3),
        n if n > 6 => 4,
        n => n,
    };
    let cell = (inner - gap * (columns - 1)) / columns;
    let rows = channels.len().div_ceil(columns);
    // Panels have the shape of the map, but tall ones are limited.
    let tall = (cell * m.height / m.width).clamp(1, cell.max(200 * scale));
    let wide = (tall * m.width / m.height).clamp(1, cell);
    let (w, h) = (
        inner + margin * 2,
        margin * 2 + band + hero + (gap + tall + band) * rows,
    );
    let mut canvas = Canvas {
        w,
        data: BACKGROUND.repeat(w * h),
        scale,
        radius: 5 * scale,
    };
    let text_y = |panel_y: usize| panel_y - band + (band - 7 * scale) / 2 - scale;
    let samples = |pixels: f32, len: usize| ((pixels / len as f32).ceil() as usize).clamp(1, 4);
    let sample = |u: f32, v: f32, [across, down]: [f32; 2]| {
        let at = |q: f32, repeat: f32, size: usize| (q * repeat * size as f32) as usize % size;
        at(v, down, m.height) * m.width + at(u, across, m.width)
    };

    let top = margin + band;
    canvas.text(margin, text_y(top), "SPHERE", CAPTION);
    if let Some(tint) = m.preview_tint {
        let [r, g, b] = tint.map(byte);
        let note = format!("TINT {r:02X}{g:02X}{b:02X}");
        let note_x = margin + hero - canvas.text_width(&note);
        canvas.text(note_x, text_y(top), &note, NOTE);
    }
    let lit = Lit::new(m);
    canvas.panel((margin, top, hero, hero), 3, |u, v| sphere(&lit, u, v));
    let right = margin + hero + gap;
    let (repeat, start) = tiling(m);
    let [across, down] = repeat.map(|n| (n * 100.0).round() / 100.0);
    let title = format!("TILE {across}×{down}");
    canvas.text(right, text_y(top), &title, CAPTION);
    let size = format!("{}×{} PX", m.width, m.height);
    let size_x = w - margin - canvas.text_width(&size);
    canvas.text(size_x, text_y(top), &size, NOTE);
    let fine = samples(m.width as f32 * repeat[0], hero);
    canvas.panel((right, top, hero, hero), fine, |u, v| {
        let i = sample(u + start[0], v + start[1], repeat);
        lit.over(i, m.normal(i), || {
            [52.0, 57.0, 67.0].map(|c: f32| byte(c * checker(u, v) / 255.0))
        })
    });

    for (k, (name, note, color)) in channels.iter().enumerate() {
        let x = margin + (k % columns) * (inner - cell) / (columns - 1);
        let row = top + hero + (gap + band) + (k / columns) * (tall + gap + band);
        canvas.text(x, text_y(row), name, CAPTION);
        let note_x = x + canvas.text_width(name) + scale;
        canvas.text(note_x, text_y(row), note, NOTE);
        let fine = samples(m.width as f32, wide);
        canvas.panel((x, row, wide, tall), fine, |u, v| {
            color(sample(u, v, [1.0; 2]))
        });
    }

    let mut bytes = Vec::new();
    encode_png(
        &mut bytes,
        w,
        h,
        png::ColorType::Rgb,
        png::BitDepth::Eight,
        &canvas.data,
    )?;
    Ok(bytes)
}

#[cfg(test)]
mod docs;
#[cfg(test)]
mod tests;
