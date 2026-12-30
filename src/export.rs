use crate::{
    graph::{Alpha, Rgb},
    render::{Maps, Pixel, byte, unit},
    source::Source,
};
use std::{error::Error, fs::File, io::Write, path::Path};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Pixels of a map side, as accepted from the CLI and the MCP tools.
pub const MIN_SIZE: usize = 16;
pub const MAX_SIZE: usize = 4096;
/// Longer side of a map as a multiple of the shorter one.
const MAX_ASPECT: usize = 16;
/// Resolution used when the caller does not pass one. The MCP schema descriptions in
/// `mcp.rs` name these numbers, so keep the two in step.
pub const DEFAULT_SIZE: usize = 256;
#[cfg(feature = "mcp")]
pub const DEFAULT_EXPORT_SIZE: usize = 2048;

/// Resolution of a map in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: usize,
    pub height: usize,
}
impl Size {
    /// Square, unless there is a height.
    pub fn new(width: usize, height: Option<usize>) -> std::result::Result<Self, String> {
        let height = height.unwrap_or(width);
        let allowed = MIN_SIZE..=MAX_SIZE;
        if !allowed.contains(&width) || !allowed.contains(&height) {
            return Err(format!("expected size {MIN_SIZE}..{MAX_SIZE}"));
        }
        if width.max(height) > MAX_ASPECT * width.min(height) {
            return Err(format!(
                "{width}x{height} is too narrow: one side can be {MAX_ASPECT} times the other"
            ));
        }
        Ok(Self { width, height })
    }
}
impl std::str::FromStr for Size {
    type Err = String;
    /// `512`, or `1024x512` with the width first.
    fn from_str(text: &str) -> std::result::Result<Self, String> {
        let number = |text: &str| {
            let number = text.parse().ok();
            number.ok_or_else(|| format!("expected --size {MIN_SIZE}..{MAX_SIZE} or 1024x512"))
        };
        match text.split_once('x') {
            Some((width, height)) => Self::new(number(width)?, Some(number(height)?)),
            None => Self::new(number(text)?, None),
        }
    }
}
impl std::fmt::Display for Size {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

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
    Unreal,
    Unity,
}

impl std::str::FromStr for Target {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s {
            "maps" => Ok(Self::Maps),
            "orm" => Ok(Self::Orm),
            "godot" => Ok(Self::Godot),
            "unreal" => Ok(Self::Unreal),
            "unity" => Ok(Self::Unity),
            _ => Err("expected --target maps, orm, godot, unreal or unity".into()),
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
        // The GLB embeds the written normal map, and glTF only knows OpenGL normals.
        if self.target == Target::Unreal && self.mesh.is_some() {
            return Err("mesh does not work with target unreal: a GLB needs OpenGL normals".into());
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
fn godot_material(m: &Maps) -> String {
    let mut files = vec![
        ("albedo", "1_base"),
        ("normal", "2_normal"),
        ("orm", "3_orm"),
    ];
    let mut settings = String::new();
    if let Some(alpha) = m.alpha {
        // Holes also show the far side, so a cutout sheet is drawn from both sides.
        settings += &match alpha {
            Alpha::Blend => "transparency = 1\n".to_string(),
            Alpha::Cutout(cut) => {
                format!("transparency = 2\nalpha_scissor_threshold = {cut:?}\ncull_mode = 2\n")
            }
        };
    }
    settings += "albedo_texture = ExtResource(\"1_base\")
normal_enabled = true
normal_texture = ExtResource(\"2_normal\")
orm_texture = ExtResource(\"3_orm\")
";
    if let Some(strength) = m.emission_strength {
        files.push(("emission", "4_emission"));
        settings += &format!(
            "emission_enabled = true
emission_energy_multiplier = {strength:?}
emission_texture = ExtResource(\"4_emission\")
"
        );
    }
    let steps = files.len() + 1;
    let resources: String = files
        .iter()
        .map(|(name, id)| {
            format!("[ext_resource type=\"Texture2D\" path=\"{name}.png\" id=\"{id}\"]\n")
        })
        .collect();
    format!(
        "[gd_resource type=\"ORMMaterial3D\" load_steps={steps} format=3]\n\n{resources}\n[resource]\n{settings}"
    )
}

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
/// Write everything the target needs. Returns the files beyond the five base maps
/// (`albedo`, `normal`, `height`, `roughness`, `metallic`), the source and the preview,
/// so that callers can report what is really on disk.
pub fn save(
    m: &Maps,
    source: &Source,
    out: &Path,
    preview: &[u8],
    bundle: Bundle,
) -> Result<Vec<String>> {
    use png::{
        BitDepth::{Eight, Sixteen},
        ColorType::{Grayscale, Rgb, Rgba},
    };
    File::create_new(out.join("material.tex"))?.write_all(source.text.as_bytes())?;
    let mut extra = Vec::new();
    for asset in &source.assets {
        let file = out.join(&asset.name);
        std::fs::create_dir_all(file.parent().unwrap())?;
        File::create_new(file)?.write_all(&asset.bytes)?;
        extra.push(asset.name.clone());
    }
    let mut data = Vec::with_capacity(m.pixels.len() * 4);
    let write = |name: &str, color, depth, data: &[u8]| -> Result<()> {
        encode_png(
            File::create_new(out.join(name))?,
            m.width,
            m.height,
            color,
            depth,
            data,
        )
    };
    if m.alpha.is_some() {
        data.extend(m.pixels.iter().flat_map(|p| {
            let [r, g, b] = p.albedo;
            [r, g, b, p.opacity]
        }));
        write("albedo.png", Rgba, Eight, &data)?;
    } else {
        data.extend(m.pixels.iter().flat_map(|p| p.albedo));
        write("albedo.png", Rgb, Eight, &data)?;
    }
    data.clear();
    // Unreal reads DirectX normals, whose green points down.
    let up = if bundle.target == Target::Unreal {
        -1.0
    } else {
        1.0
    };
    data.extend((0..m.pixels.len()).flat_map(|i| {
        let [x, y, z] = m.normal(i);
        normal_rgb([x, y * up, z])
    }));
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
        extra.push("ao.png".into());
    }
    if m.emission_strength.is_some() {
        data.clear();
        data.extend(m.pixels.iter().flat_map(|p| p.emission));
        write("emission.png", Rgb, Eight, &data)?;
        extra.push("emission.png".into());
    }
    if m.alpha.is_some() {
        data.clear();
        data.extend(m.pixels.iter().map(|p| p.opacity));
        write("opacity.png", Grayscale, Eight, &data)?;
        extra.push("opacity.png".into());
    }
    if bundle.target == Target::Unity {
        // Mask map of HDRP. A white detail mask lets a detail map act everywhere, as
        // without a mask map.
        data.clear();
        data.extend(
            m.pixels
                .iter()
                .flat_map(|p| [p.metallic, p.ao, 255, 255 - p.roughness]),
        );
        write("mask.png", Rgba, Eight, &data)?;
        extra.push("mask.png".into());
    }
    if !matches!(bundle.target, Target::Maps | Target::Unity) || bundle.mesh.is_some() {
        data.clear();
        data.extend(
            m.pixels
                .iter()
                .flat_map(|p| [p.ao, p.roughness, p.metallic]),
        );
        write("orm.png", Rgb, Eight, &data)?;
        extra.push("orm.png".into());
    }
    drop(data);
    if bundle.target == Target::Godot {
        File::create_new(out.join("material.tres"))?.write_all(godot_material(m).as_bytes())?;
        extra.push("material.tres".into());
    }
    if let Some(model) = bundle.mesh {
        model.save(out, m)?;
        extra.push("textured.glb".into());
    }
    File::create_new(out.join("preview.png"))?.write_all(preview)?;
    Ok(extra)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn baked(src: &str) -> Maps {
        baked_on((16, 16), src)
    }
    fn baked_on((width, height): (usize, usize), src: &str) -> Maps {
        crate::render::bake(&crate::lang::compile(src, &()).unwrap(), width, height).unwrap()
    }
    fn lit(channels: &str, n: Rgb) -> [u8; 3] {
        let maps = baked(&format!("pbr(albedo=0.6, {channels})"));
        shade(&Lit::new(&maps), 0, unit(n))
    }

    #[test]
    fn tint_multiplies_the_preview_but_not_the_maps() {
        let plain = baked("pbr(albedo=\"#c0c0c0\")");
        let tinted = baked("pbr(albedo=\"#c0c0c0\", preview_tint=\"#ff8040\")");
        let product = baked("pbr(albedo=\"#c0c0c0\" * \"#ff8040\")");
        assert_eq!(plain.pixels, tinted.pixels);
        let up = [0.0, 0.0, 1.0];
        let [a, b] = [&tinted, &product].map(|m| shade(&Lit::new(m), 0, up));
        assert!((0..3).all(|c| a[c].abs_diff(b[c]) <= 1), "{a:?} {b:?}");
        assert_ne!(preview(&plain).unwrap(), preview(&tinted).unwrap());
    }
    /// Decoded contact sheet and its width.
    fn sheet(m: &Maps) -> (Vec<u8>, usize) {
        let png = preview(m).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        let width = reader.next_frame(&mut data).unwrap().width as usize;
        (data, width)
    }
    /// Its mean colour inside a rectangle.
    fn sheet_mean(m: &Maps, x: std::ops::Range<usize>, y: std::ops::Range<usize>) -> [f32; 3] {
        let (data, width) = sheet(m);
        let count = (x.len() * y.len()) as f32;
        let mut sum = [0.0; 3];
        for (x, y) in y.flat_map(|y| x.clone().map(move |x| (x, y))) {
            (0..3).for_each(|c| sum[c] += data[(y * width + x) * 3 + c] as f32 / count);
        }
        sum
    }
    #[test]
    fn preview_shows_emission_and_transparency() {
        let base = "m = checker(2, 2) pbr(albedo=0.1, roughness=1";
        let dark = baked(&format!("{base})"));
        let glowing = baked(&format!(
            "{base}, emission=m*\"#ff4000\", emission_strength=4)"
        ));
        // The middle of the sphere and a corner of the tile panel.
        for (x, y) in [(150..180, 160..190), (330..400, 40..110)] {
            let [r, _, b] = sheet_mean(&glowing, x.clone(), y.clone());
            let [plain, ..] = sheet_mean(&dark, x, y);
            assert!(r > plain + 25.0 && r > b + 25.0, "{r} {plain} {b}");
        }
        // Light spills over to dark pixels at an edge, but not to the middle of a cell.
        let lit = Lit::new(&glowing);
        let [edge, middle] = [3 * 16 + 7, 3 * 16 + 3].map(|i| {
            assert_eq!(glowing.pixels[i].emission, [0; 3]);
            lit.emitted(i).unwrap()[0]
        });
        assert!(edge > 0.05 && middle < 0.01, "{edge} {middle}");

        // Transparent areas show the squares behind them, on both lit panels.
        let clear = baked("pbr(albedo=\"#ff0000\", opacity=0)");
        for left in [14, 14 + 300 + 8] {
            let [a, b] = [9, 10].map(|column| {
                let (x, y) = (left + column * 15, 30 + 9 * 15);
                sheet_mean(&clear, x + 4..x + 11, y + 4..y + 11)
            });
            assert!((a[0] - b[0]).abs() > 12.0, "{a:?} {b:?}");
            assert!(a[2] > a[0], "no red shows: {a:?}");
        }
        // Blending mixes with them, a cutout is all or nothing.
        let up = [0.0, 0.0, 1.0];
        let show = |options: &str| {
            let maps = baked(&format!("pbr(albedo=1, opacity=0.4{options})"));
            Lit::new(&maps).over(0, up, || [0; 3])[0]
        };
        let solid = lit_white();
        assert!(show("").abs_diff((solid as f32 * 0.4) as u8) < 2);
        assert_eq!(show(", cutout=0.4"), solid);
        assert_eq!(show(", cutout=0.41"), 0);
    }
    #[test]
    fn preview_keeps_the_shape_of_a_map() {
        assert_eq!(tiling(&baked("pbr(albedo=1)")).0, [2.0, 2.0]);
        // The far half of the map is white, the near half black.
        for (shape, half, repeat) in [
            ((64, 32), "threshold(0, grid(0,0).x)", [1.0, 2.0]),
            ((32, 64), "threshold(0, grid(0,0).y)", [2.0, 1.0]),
            ((256, 16), "threshold(0, grid(0,0).x)", [1.0, 16.0]),
        ] {
            let m = baked_on(shape, &format!("pbr(albedo={half}, roughness=1)"));
            let wide = shape.0 > shape.1;
            let (data, width) = sheet(&m);
            let at = |x: usize, y: usize| {
                let i = (y * width + x) * 3;
                [data[i], data[i + 1], data[i + 2]]
            };
            // The tile panel is square and shows the longer side once, with its ends joined in
            // the middle.
            let lit = |k: usize| {
                if wide {
                    at(322 + k, 180)
                } else {
                    at(472, 30 + k)
                }
            };
            assert!((20..140).all(|k| lit(k)[0] > 180), "{shape:?}");
            assert!((160..280).all(|k| lit(k)[0] < 90), "{shape:?}");
            assert_eq!(tiling(&m).0, repeat);
            // The sphere shows the shorter side from pole to pole, and the other at that scale.
            let turn = 0.5f32.sqrt();
            for (x, y, right, down) in [(turn, 0.0, 0.25, 0.0), (0.0, -turn, 0.0, 0.25)] {
                let (i, _) = sphere_hit(&m, x, y).unwrap();
                let short = shape.0.min(shape.1) as f32;
                let place = |size: usize, way: f32| (size as f32 * 0.5 + way * short) as usize;
                let expected = (place(shape.0, right), place(shape.1, down));
                assert!((i % shape.0).abs_diff(expected.0) <= 1, "{shape:?}: {i}");
                assert!((i / shape.0).abs_diff(expected.1) <= 1, "{shape:?}: {i}");
            }
            // The first panel below is the albedo, in the proportions of the map.
            let at = |x: usize, y: usize| at(14 + x, 30 + 300 + 24 + y);
            let across = (0..).take_while(|&x| at(x, 6) != BACKGROUND).count();
            let down = (0..).take_while(|&y| at(50, y) != BACKGROUND).count();
            let shown = across as f32 / down as f32 * shape.1 as f32 / shape.0 as f32;
            assert!((shown - 1.0).abs() < 0.03, "{across}x{down} for {shape:?}");
            let far = if wide {
                at(across * 3 / 4, 6)
            } else {
                at(50, down * 3 / 4)
            };
            assert_eq!(
                (at(across / 4, down / 4), far),
                ([0; 3], [255; 3]),
                "{shape:?}"
            );
        }
    }
    #[test]
    fn glow_is_round_on_every_map() {
        for shape in [(64, 64), (128, 64), (64, 200), (600, 200)] {
            let m = baked_on(
                shape,
                "pbr(albedo=0, emission=disc(0.04, 0.01), emission_strength=4)",
            );
            let lit = Lit::new(&m);
            let short = shape.0.min(shape.1);
            let at =
                |x: usize, y: usize| lit.emitted(y % shape.1 * shape.0 + x % shape.0).unwrap()[0];
            let middle = (shape.0 / 2, shape.1 / 2);
            let near = short / 14;
            let right = at(middle.0 + near, middle.1);
            assert!(right > 0.02, "{shape:?}: {right}");
            for other in [
                at(middle.0 - 1 - near, middle.1),
                at(middle.0, middle.1 + near),
                at(middle.0, middle.1 - 1 - near),
            ] {
                assert!(
                    (other / right - 1.0).abs() < 0.15,
                    "{shape:?}: {right} {other}"
                );
            }
            assert!(at(middle.0, middle.1 + short / 3) < 0.001, "{shape:?}");
        }
    }
    fn lit_white() -> u8 {
        shade(&Lit::new(&baked("pbr(albedo=1)")), 0, [0.0, 0.0, 1.0])[0]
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

    fn compile(src: &str) -> crate::graph::Program {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
        let files = crate::files::Folder::new(examples);
        crate::lang::compile(src, &files).unwrap_or_else(|e| panic!("{e}\n{src}"))
    }

    /// Square studio sphere without captions, for the README gallery.
    fn sphere_card(m: &Maps, px: usize) -> Result<Vec<u8>> {
        let mut canvas = Canvas {
            w: px,
            data: BACKGROUND.repeat(px * px),
            scale: 1,
            radius: 0,
        };
        let lit = Lit::new(m);
        canvas.panel((0, 0, px, px), 3, |u, v| sphere(&lit, u, v));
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
        let lit = Lit::new(m);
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
                        shade(&lit, i, n)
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
        ("hexagons", "hexagons(7, 0.06, 0.1)"),
        ("herringbone", "herringbone(1, 4, 0.06, 0.1)"),
        ("zigzag", "rotate(herringbone(1, 6, 0, 0.1), 1, 1).id"),
        ("grid", "grid(4, 4, 0.06, 0.12)"),
        ("grid_x", "grid(4, 4).x + 0.5"),
        (
            "flower",
            "smoothstep(0, 0.03, 0.3 + 0.1 * cos(atan2(grid(3, 3).y, grid(3, 3).x) * 6)
             - sqrt(grid(3, 3).x * grid(3, 3).x + grid(3, 3).y * grid(3, 3).y))",
        ),
        (
            "at",
            "at(directional_noise(3, 40), bricks(6, 2, 0.05, 0.08).x + bricks(6, 2, 0.05, 0.08).id * 9,
             bricks(6, 2, 0.05, 0.08).y * 0.4) * bricks(6, 2, 0.05, 0.08)",
        ),
        (
            "bricks_row",
            "bricks(6, 3, 0.05, 0.08) * mix(\"#a5503a\", \"#40302c\",
             threshold(mod(bricks(6, 3, 0.05, 0.08).row, 3), 0))",
        ),
        ("disc", "disc(0.42, 0.2)"),
        ("box", "box(0.8, 0.4, 0.1)"),
        ("polygon", "polygon(5, 0.45, 0.15)"),
        ("leaf", "leaf(0.5, 0.12)"),
        (
            "scatter",
            "scatter(leaf(0.5, 0.12), 5, size=1..1.6, layers=3)",
        ),
        (
            "scatter_id",
            "scatter(leaf(0.5, 0.12), 5, size=1..1.6, layers=3).id",
        ),
        (
            "scatter_lumps",
            "scatter(disc(0.5, 0.5), 7, size=0.4..1.8, layers=3, stack=0)",
        ),
        (
            "scatter_chance",
            "scatter(polygon(3, 0.5, 0.2), 20, size=0.4..1.2, value=0.5..1,
             chance=smoothstep(0.45, 0.6, noise(4)))",
        ),
        (
            "scatter_rows",
            "scatter(disc(0.5, 0.2), 4, rows=16, stagger=0.5, order=1, jitter=0, turn=0)
             * (0.6 + 0.4 * scatter(disc(0.5, 0.2), 4, rows=16, stagger=0.5, order=1, jitter=0, turn=0).id)",
        ),
        ("checker", "checker(8, 8)"),
        ("dots", "dots(6, 6, 0.3, 0.12)"),
        ("wave", "wave(3, 2, 0)"),
        ("erode", "erode(fbm(6, 5), 0.03)"),
        ("slope_blur", "slope_blur(fbm(6, 5), fbm(3, 2), 0.04)"),
        ("curvature", "curvature(voronoi(6), 0.02)"),
        ("occlusion", "occlusion(voronoi(6), 0.04, 0.6)"),
        ("blur", "blur(voronoi(6), 0.05)"),
        (
            "distance",
            "distance(scatter(polygon(3, 0.5, 0.01), 3, chance=0.6).mask) * 5",
        ),
        (
            "warp",
            "warp(bricks(8, 4, 0.065, 0.085), (noise(9) - 0.5) * 0.03, (noise(8) - 0.5) * 0.03)",
        ),
        ("rotate", "rotate(bricks(4, 2, 0.065, 0.085), 1, 1)"),
        ("image", "image(\"images/fish.png\")"),
        (
            "image_tiles",
            "at(image(\"images/fish.png\"), grid(1, 1).x - grid(28, 28).x / 28,
             grid(1, 1).y - grid(28, 28).y / 28)",
        ),
        (
            "image_scatter",
            "mix(\"#3a3632\", at(image(\"images/fish.png\"), scatter(box(1, 1, 0.01), 3, layers=2).x,
             scatter(box(1, 1, 0.01), 3, layers=2).y), scatter(box(1, 1, 0.01), 3, layers=2).mask)",
        ),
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

    const EXAMPLES: &[&str] = &[
        "brick",
        "old_brick",
        "foundry",
        "marble",
        "paint",
        "pavers",
        "rust",
        "slate",
        "lava",
        "grate",
        "azulejo",
        "leaf_litter",
        "pebbles",
        "parquet",
        "tomettes",
        "hex_deck",
        "mossy_cobbles",
        "mosaic",
        "trim",
        "roof",
    ];
    /// Also shown as a whole contact sheet in the README.
    const SHEETS: &[&str] = &[
        "brick",
        "old_brick",
        "foundry",
        "slate",
        "leaf_litter",
        "trim",
    ];
    /// Made for maps twice as wide as high.
    const WIDE: &[&str] = &["trim"];

    #[test]
    fn every_example_renders_and_is_in_the_gallery() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files: Vec<String> = std::fs::read_dir(root.join("examples"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter_map(|file| file.strip_suffix(".tex").map(str::to_owned))
            .collect();
        files.sort_unstable();
        let mut listed = EXAMPLES.to_vec();
        listed.sort_unstable();
        assert_eq!(files, listed);
        let readme = include_str!("../README.md");
        for name in EXAMPLES {
            assert!(
                readme.contains(&format!("href=\"examples/{name}.tex\"")),
                "{name}"
            );
            assert!(
                readme.contains(&format!("docs/gallery/{name}.png")),
                "{name}"
            );
            // The published crate leaves the images out.
            let gallery = root.join("docs/gallery");
            assert!(
                !gallery.exists() || gallery.join(format!("{name}.png")).is_file(),
                "{name}"
            );
            let src = std::fs::read_to_string(root.join(format!("examples/{name}.tex"))).unwrap();
            crate::render::bake(&compile(&src), 32, 32).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    #[test]
    fn library_functions_age_any_surface() {
        let bake = |last: &str| {
            let src = format!(
                "include \"lib/aging.tex\" b = bricks(4, 2, 0.1, 0.1)
                 s = surface(albedo=b.id, height=b * 0.6, roughness=0.3) pbr({last})"
            );
            crate::render::bake(&compile(&src), 64, 64).unwrap().pixels
        };
        let plain = bake("s");
        for call in [
            "moss(s, X)",
            "worn(s, preset(\"steel\"), X)",
            "trodden(s, X)",
        ] {
            let [none, all] = ["0", "1"].map(|amount| bake(&call.replace('X', amount)));
            let changed = |other: &[crate::render::Pixel]| {
                let pairs = other.iter().zip(&plain);
                pairs.filter(|(a, b)| a.roughness != b.roughness).count()
            };
            assert!(changed(&none) < 400, "{call}: {}", changed(&none));
            assert!(changed(&all) > 1200, "{call}: {}", changed(&all));
        }
    }

    /// Regenerates the README images at 2x: `cargo test --release -- --ignored docs_images`.
    /// ONLY="lava noise" in the environment limits it to the images of these names.
    #[test]
    #[ignore]
    fn docs_images() {
        let only = std::env::var("ONLY").ok();
        let wanted = |name: &str| {
            only.as_ref()
                .is_none_or(|names| names.split_whitespace().any(|n| n == name))
        };
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let write = |path: String, png: Vec<u8>| std::fs::write(root.join(path), png).unwrap();
        let bake =
            |src: &str, width, height| crate::render::bake(&compile(src), width, height).unwrap();
        std::fs::create_dir_all(root.join("docs/gallery")).unwrap();
        std::fs::create_dir_all(root.join("docs/functions")).unwrap();
        std::thread::scope(|scope| {
            if wanted("icon") {
                let icon = icon_sphere(&bake(ICON_MATERIAL, 1024, 1024), 528).unwrap();
                write("target/icon-sphere.png".into(), icon);
            }
            for (name, field) in FUNCTIONS.iter().filter(|f| wanted(f.0)) {
                let maps = bake(&format!("seed = 7\npbr(albedo={field})"), 192, 192);
                let data: Vec<u8> = maps.pixels.iter().flat_map(|p| p.albedo).collect();
                let (color, depth) = (png::ColorType::Rgb, png::BitDepth::Eight);
                let mut image = Vec::new();
                encode_png(&mut image, 192, 192, color, depth, &data).unwrap();
                write(format!("docs/functions/{name}.png"), image);
            }
            for name in EXAMPLES.iter().filter(|name| wanted(name)) {
                scope.spawn(move || {
                    let src = root.join(format!("examples/{name}.tex"));
                    let width = if WIDE.contains(name) { 2048 } else { 1024 };
                    let maps = bake(&std::fs::read_to_string(src).unwrap(), width, 1024);
                    let card = sphere_card(&maps, 400).unwrap();
                    write(format!("docs/gallery/{name}.png"), card);
                    if SHEETS.contains(name) {
                        let sheet = contact_sheet(&maps, 2).unwrap();
                        write(format!("docs/{name}.png"), sheet);
                    }
                });
            }
        });
    }
}
