use crate::{
    lang::Rgb,
    render::{Maps, Pixel, byte, unit},
};
use std::{error::Error, fs::File, io::Write, path::Path};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Square map resolutions accepted from the CLI and the MCP tools.
pub const MIN_SIZE: usize = 16;
pub const MAX_SIZE: usize = 4096;
/// Resolution used when the caller does not pass one. The MCP schema descriptions in
/// `mcp.rs` name these numbers, so keep the two in step.
pub const DEFAULT_SIZE: usize = 256;
pub const DEFAULT_EXPORT_SIZE: usize = 2048;

#[derive(Default, Copy, Clone, PartialEq)]
#[cfg_attr(
    feature = "mcp",
    derive(serde::Deserialize, schemars::JsonSchema),
    serde(rename_all = "lowercase")
)]
pub enum Target {
    #[default]
    Maps,
    Orm,
    Godot,
}

impl std::str::FromStr for Target {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s {
            "maps" => Ok(Self::Maps),
            "orm" => Ok(Self::Orm),
            "godot" => Ok(Self::Godot),
            _ => Err("expected --target maps, orm or godot".into()),
        }
    }
}

#[derive(Default)]
pub struct Options {
    pub target: Target,
    pub mesh: Option<std::path::PathBuf>,
    pub slot: Option<String>,
}
pub struct Bundle {
    target: Target,
    mesh: Option<crate::glb::Model>,
}
impl Options {
    // Validate the handoff before rendering or creating a destination.
    pub fn prepare(self, writing: bool) -> std::result::Result<Bundle, String> {
        if self.mesh.is_none() && self.slot.is_some() {
            return Err("slot requires mesh".into());
        }
        if !writing && (self.target != Target::Maps || self.mesh.is_some()) {
            return Err("target or mesh export requires out".into());
        }
        let mesh = self
            .mesh
            .map(|path| crate::glb::Model::open(&path, self.slot.as_deref()))
            .transpose()?;
        Ok(Bundle {
            target: self.target,
            mesh,
        })
    }
}

// Relative paths let a bundle be copied anywhere inside a Godot 4 project.
const GODOT_MATERIAL: &str = r#"[gd_resource type="ORMMaterial3D" load_steps=4 format=3]

[ext_resource type="Texture2D" path="albedo.png" id="1_base"]
[ext_resource type="Texture2D" path="normal.png" id="2_normal"]
[ext_resource type="Texture2D" path="orm.png" id="3_orm"]

[resource]
albedo_texture = ExtResource("1_base")
normal_enabled = true
normal_texture = ExtResource("2_normal")
orm_texture = ExtResource("3_orm")
"#;

fn encode_png(
    output: impl Write,
    w: usize,
    h: usize,
    color: png::ColorType,
    depth: png::BitDepth,
    data: &[u8],
) -> Result<()> {
    let mut enc = png::Encoder::new(output, w as u32, h as u32);
    enc.set_color(color);
    enc.set_depth(depth);
    let mut writer = enc.write_header()?;
    writer.write_image_data(data)?;
    writer.finish()?;
    Ok(())
}
fn normal_rgb(n: Rgb) -> [u8; 3] {
    n.map(|v| byte(v * 0.5 + 0.5))
}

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
fn shade(m: &Maps, i: usize, n: Rgb) -> [u8; 3] {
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
        byte(tone(diffuse + reflect * (gloss * KEY[c] + sky[c] * ambient)).powf(1.0 / 2.2))
    })
}
// Sphere radius and centre in panel units, raised to leave room for a floor shadow.
const SPHERE_RADIUS: f32 = 0.40;
const SPHERE_CENTER: f32 = 0.46;
fn backdrop(u: f32, v: f32) -> [u8; 3] {
    let (dx, dy) = (
        (u - 0.5) / 0.34,
        (v - SPHERE_CENTER - SPHERE_RADIUS - 0.025) / 0.045,
    );
    let shadow = 1.0 - 0.75 * (-(dx * dx + dy * dy) * 1.6).exp();
    [52.0, 57.0, 67.0].map(|top: f32| byte(top * (1.0 - 0.55 * v) * shadow / 255.0))
}
/// Map pixel and bumped normal where the view ray at (x, y) meets a unit sphere.
fn sphere_hit(m: &Maps, x: f32, y: f32) -> Option<(usize, Rgb)> {
    let d = 1.0 - x * x - y * y;
    if d <= 0.0 {
        return None;
    }
    let z = d.sqrt();
    let longitude = x.atan2(z);
    let latitude = y.asin();
    let uv = |x: f32| ((x.rem_euclid(1.0) * m.size as f32) as usize) % m.size;
    let i = uv(0.5 - latitude / std::f32::consts::PI) * m.size
        + uv(0.5 + longitude / std::f32::consts::PI);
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
fn sphere(m: &Maps, u: f32, v: f32) -> [u8; 3] {
    let (x, y) = (
        (u - 0.5) / SPHERE_RADIUS,
        (SPHERE_CENTER - v) / SPHERE_RADIUS,
    );
    match sphere_hit(m, x, y) {
        Some((i, n)) => shade(m, i, n),
        None => backdrop(u, v),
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

/// Six to seven captioned panels: a lit sphere and a lit 2×2 repeat on top, then
/// every exported channel. Constant channels name their value instead of a ramp.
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

    let inner = hero * 2 + gap;
    let count = channels.len();
    let cell = (inner - gap * (count - 1)) / count;
    let (w, h) = (
        inner + margin * 2,
        margin * 2 + band * 2 + hero + gap + cell,
    );
    let mut canvas = Canvas {
        w,
        data: BACKGROUND.repeat(w * h),
        scale,
        radius: 5 * scale,
    };
    let text_y = |panel_y: usize| panel_y - band + (band - 7 * scale) / 2 - scale;
    let samples = |repeat: f32, len: usize| {
        ((m.size as f32 * repeat / len as f32).ceil() as usize).clamp(1, 4)
    };
    let sample = |u: f32, v: f32, repeat: f32| {
        let at = |q: f32| (q * repeat * m.size as f32) as usize % m.size;
        at(v) * m.size + at(u)
    };

    let top = margin + band;
    canvas.text(margin, text_y(top), "SPHERE", CAPTION);
    if let Some(tint) = m.preview_tint {
        let [r, g, b] = tint.map(byte);
        let note = format!("TINT {r:02X}{g:02X}{b:02X}");
        let note_x = margin + hero - canvas.text_width(&note);
        canvas.text(note_x, text_y(top), &note, NOTE);
    }
    canvas.panel((margin, top, hero, hero), 3, |u, v| sphere(m, u, v));
    let right = margin + hero + gap;
    canvas.text(right, text_y(top), "TILE 2×2", CAPTION);
    let size = format!("{0}×{0} PX", m.size);
    let size_x = w - margin - canvas.text_width(&size);
    canvas.text(size_x, text_y(top), &size, NOTE);
    canvas.panel((right, top, hero, hero), samples(2.0, hero), |u, v| {
        let i = sample(u, v, 2.0);
        shade(m, i, m.normal(i))
    });

    let row = top + hero + gap + band;
    for (k, (name, note, color)) in channels.iter().enumerate() {
        let x = margin + k * (inner - cell) / (count - 1);
        canvas.text(x, text_y(row), name, CAPTION);
        let note_x = x + canvas.text_width(name) + scale;
        canvas.text(note_x, text_y(row), note, NOTE);
        canvas.panel((x, row, cell, cell), samples(1.0, cell), |u, v| {
            color(sample(u, v, 1.0))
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
/// Files written beyond the five base maps (`albedo`, `normal`, `height`, `roughness`,
/// `metallic`) and `preview.png`, in write order. `save` and the MCP summary both read
/// this, so the reported file list cannot drift from what is on disk.
pub fn extra_outputs(target: Target, has_mesh: bool) -> Vec<&'static str> {
    let mut extra = Vec::new();
    if target != Target::Maps || has_mesh {
        extra.push("orm.png");
    }
    if target == Target::Godot {
        extra.push("material.tres");
    }
    if has_mesh {
        extra.push("textured.glb");
    }
    extra
}

pub fn save(m: &Maps, src: &str, out: &Path, preview: &[u8], bundle: Bundle) -> Result<()> {
    use png::{
        BitDepth::{Eight, Sixteen},
        ColorType::{Grayscale, Rgb},
    };
    File::create_new(out.join("material.tex"))?.write_all(src.as_bytes())?;
    let mut data = Vec::with_capacity(m.pixels.len() * 3);
    let write = |name: &str, color, depth, data: &[u8]| -> Result<()> {
        encode_png(
            File::create_new(out.join(name))?,
            m.size,
            m.size,
            color,
            depth,
            data,
        )
    };
    data.extend(m.pixels.iter().flat_map(|p| p.albedo));
    write("albedo.png", Rgb, Eight, &data)?;
    data.clear();
    data.extend((0..m.pixels.len()).flat_map(|i| normal_rgb(m.normal(i))));
    write("normal.png", Rgb, Eight, &data)?;
    data.clear();
    data.extend(m.pixels.iter().flat_map(|p| p.height.to_be_bytes()));
    write("height.png", Grayscale, Sixteen, &data)?;
    data.clear();
    data.extend(m.pixels.iter().map(|p| p.roughness));
    write("roughness.png", Grayscale, Eight, &data)?;
    data.clear();
    data.extend(m.pixels.iter().map(|p| p.metallic));
    write("metallic.png", Grayscale, Eight, &data)?;
    if m.has_ao {
        data.clear();
        data.extend(m.pixels.iter().map(|p| p.ao));
        write("ao.png", Grayscale, Eight, &data)?;
    }
    let extra = extra_outputs(bundle.target, bundle.mesh.is_some());
    if extra.contains(&"orm.png") {
        data.clear();
        data.extend(
            m.pixels
                .iter()
                .flat_map(|p| [p.ao, p.roughness, p.metallic]),
        );
        write("orm.png", Rgb, Eight, &data)?;
    }
    drop(data);
    if extra.contains(&"material.tres") {
        File::create_new(out.join("material.tres"))?.write_all(GODOT_MATERIAL.as_bytes())?;
    }
    if let Some(model) = bundle.mesh {
        model.save(out)?;
    }
    File::create_new(out.join("preview.png"))?.write_all(preview)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn baked(src: &str) -> Maps {
        crate::render::bake(&crate::lang::compile(src).unwrap(), 16).unwrap()
    }
    fn lit(channels: &str, n: Rgb) -> [u8; 3] {
        shade(&baked(&format!("pbr(albedo=0.6, {channels})")), 0, unit(n))
    }

    #[test]
    fn tint_multiplies_the_preview_but_not_the_maps() {
        let plain = baked("pbr(albedo=\"#c0c0c0\")");
        let tinted = baked("pbr(albedo=\"#c0c0c0\", preview_tint=\"#ff8040\")");
        let product = baked("pbr(albedo=\"#c0c0c0\" * \"#ff8040\")");
        assert_eq!(plain.pixels, tinted.pixels);
        let up = [0.0, 0.0, 1.0];
        let (a, b) = (shade(&tinted, 0, up), shade(&product, 0, up));
        assert!((0..3).all(|c| a[c].abs_diff(b[c]) <= 1), "{a:?} {b:?}");
        assert_ne!(preview(&plain).unwrap(), preview(&tinted).unwrap());
    }
    #[test]
    fn preview_shows_gloss_and_occlusion() {
        let half_way = [-0.48, 0.64, 1.60];
        let away = [0.7, -0.5, 0.5];
        // A smooth dielectric has a clear highlight, a rough one does not.
        assert!(lit("roughness=0.15", half_way)[0] > 240);
        assert!(lit("roughness=0.95", half_way)[0] < 200);
        // Occlusion removes the soft light, so it is strongest away from the key.
        let [open, shut] = ["ao=1", "ao=0"].map(|ao| lit(ao, away)[0]);
        assert!(open > 60 && shut < 5, "{open} {shut}");
        assert!(lit("ao=0", half_way)[0] > 100);
    }
}

#[cfg(test)]
mod docs {
    use super::*;

    /// Square studio sphere without captions, for the README gallery.
    fn sphere_card(m: &Maps, px: usize) -> Result<Vec<u8>> {
        let mut canvas = Canvas {
            w: px,
            data: BACKGROUND.repeat(px * px),
            scale: 1,
            radius: 0,
        };
        canvas.panel((0, 0, px, px), 3, |u, v| sphere(m, u, v));
        let mut bytes = Vec::new();
        encode_png(
            &mut bytes,
            px,
            px,
            png::ColorType::Rgb,
            png::BitDepth::Eight,
            &canvas.data,
        )?;
        Ok(bytes)
    }

    /// Transparent sphere with a normal-map cutaway at the lower right: the icon source.
    fn icon_sphere(m: &Maps, px: usize) -> Result<Vec<u8>> {
        const SS: usize = 4;
        let mut data = Vec::with_capacity(px * px * 4);
        for y in 0..px {
            for x in 0..px {
                let (mut sum, mut hits) = ([0u32; 3], 0u32);
                for k in 0..SS * SS {
                    let sub =
                        |p: usize, q: usize| (p as f32 + (q as f32 + 0.5) / SS as f32) / px as f32;
                    let (sx, sy) = (sub(x, k % SS) * 2.0 - 1.0, 1.0 - sub(y, k / SS) * 2.0);
                    let cut = sx - sy - 0.62;
                    if cut.abs() < 0.04 {
                        continue;
                    }
                    let Some((i, n)) = sphere_hit(m, sx, sy) else {
                        continue;
                    };
                    let rgb = if cut > 0.0 {
                        let z = (1.0 - sx * sx - sy * sy).max(0.0).sqrt();
                        let form = 0.78 + 0.27 * (-0.48 * sx + 0.64 * sy + 0.60 * z).max(0.0);
                        normal_rgb(m.normal(i)).map(|c| (c as f32 * form) as u8)
                    } else {
                        shade(m, i, n)
                    };
                    (0..3).for_each(|c| sum[c] += rgb[c] as u32);
                    hits += 1;
                }
                let rgb = sum.map(|v| v.checked_div(hits).unwrap_or(0) as u8);
                data.extend(rgb);
                data.push((hits * 255 / (SS * SS) as u32) as u8);
            }
        }
        let mut bytes = Vec::new();
        encode_png(
            &mut bytes,
            px,
            px,
            png::ColorType::Rgba,
            png::BitDepth::Eight,
            &data,
        )?;
        Ok(bytes)
    }

    /// Large clay bricks that stay readable at favicon size.
    const ICON_MATERIAL: &str = "seed = 5
brick = bricks(4, 2, 0.07, 0.11)
grain = fbm(24, 3)
clay = mix(\"#a8462a\", \"#e8854f\", brick.id) * (0.82 + 0.3 * grain)
mortar = mix(\"#6e655a\", \"#a39886\", grain)
mask = smoothstep(0.02, 0.3, brick)
pbr(albedo=mix(mortar, clay, mask), height=brick * 0.8 + grain * 0.1,
    roughness=0.36 + grain * 0.2, strength=0.02)";

    /// One thumbnail per building block for docs/functions.md, rendered as albedo.
    const FUNCTIONS: &[(&str, &str)] = &[
        ("noise", "noise(8)"),
        ("fbm", "fbm(6, 5)"),
        ("directional_noise", "directional_noise(5, 128)"),
        ("scratches", "scratches(9, 0.04, 30)"),
        ("bricks", "bricks(8, 4, 0.065, 0.085)"),
        ("bricks_id", "bricks(8, 4, 0.065, 0.085).id"),
        ("voronoi", "voronoi(8)"),
        ("voronoi_id", "voronoi(8).id"),
        ("voronoi_distance", "voronoi(8).distance"),
        ("checker", "checker(8, 8)"),
        ("dots", "dots(6, 6, 0.3, 0.12)"),
        ("wave", "wave(3, 2, 0)"),
        ("erode", "erode(fbm(6, 5), 0.03)"),
        ("slope_blur", "slope_blur(fbm(6, 5), fbm(3, 2), 0.04)"),
        ("curvature", "curvature(voronoi(6), 0.02)"),
        ("occlusion", "occlusion(voronoi(6), 0.04, 0.6)"),
        (
            "warp",
            "warp(bricks(8, 4, 0.065, 0.085), (noise(9) - 0.5) * 0.03, (noise(8) - 0.5) * 0.03)",
        ),
        ("rotate", "rotate(bricks(4, 2, 0.065, 0.085), 1, 1)"),
        (
            "brick_offset",
            "warp(fbm(12, 5), bricks(8, 4, 0.065, 0.085).id * 9, 0)",
        ),
        (
            "ramp",
            "ramp(fbm(6, 5), 0.3, \"#402a28\", 0.5, \"#9c4a33\", 0.7, \"#c98d62\")",
        ),
        ("smoothstep", "smoothstep(0.45, 0.55, fbm(6, 5))"),
        ("threshold", "threshold(0.5, fbm(6, 5))"),
    ];

    /// Regenerates the README images at 2x: `cargo test --release -- --ignored docs_images`.
    #[test]
    #[ignore]
    fn docs_images() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let program = crate::lang::compile(ICON_MATERIAL).unwrap();
        let maps = crate::render::bake(&program, 1024).unwrap();
        std::fs::write(
            root.join("target/icon-sphere.png"),
            icon_sphere(&maps, 528).unwrap(),
        )
        .unwrap();
        std::fs::create_dir_all(root.join("docs/gallery")).unwrap();
        std::fs::create_dir_all(root.join("docs/functions")).unwrap();
        for (name, field) in FUNCTIONS {
            let src = format!("seed = 7\npbr(albedo={field})");
            let maps = crate::render::bake(&crate::lang::compile(&src).unwrap(), 192).unwrap();
            let data: Vec<u8> = maps.pixels.iter().flat_map(|p| p.albedo).collect();
            let file = File::create(root.join(format!("docs/functions/{name}.png"))).unwrap();
            encode_png(
                file,
                192,
                192,
                png::ColorType::Rgb,
                png::BitDepth::Eight,
                &data,
            )
            .unwrap();
        }
        for name in [
            "brick",
            "old_brick",
            "foundry",
            "marble",
            "paint",
            "pavers",
            "rust",
            "slate",
        ] {
            let src = std::fs::read_to_string(root.join(format!("examples/{name}.tex"))).unwrap();
            let program = crate::lang::compile(&src).unwrap();
            let maps = crate::render::bake(&program, 1024).unwrap();
            let card = sphere_card(&maps, 400).unwrap();
            std::fs::write(root.join(format!("docs/gallery/{name}.png")), card).unwrap();
            if ["brick", "old_brick", "foundry", "slate"].contains(&name) {
                let sheet = contact_sheet(&maps, 2).unwrap();
                std::fs::write(root.join(format!("docs/{name}.png")), sheet).unwrap();
            }
        }
    }
}
