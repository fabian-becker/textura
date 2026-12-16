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

// A fast studio approximation for judging relief and gloss, not a reference BRDF.
fn shade(p: Pixel, n: Rgb) -> [u8; 3] {
    let dot = |[x, y, z]: Rgb| (n[0] * x + n[1] * y + n[2] * z).max(0.0);
    let light = dot([-0.48, 0.64, 0.60]);
    let rough = p.roughness as f32 / 255.0;
    let metal = p.metallic as f32 / 255.0;
    let gloss = dot(unit([-0.48, 0.64, 1.60])).powf(6.0 + 180.0 * (1.0 - rough).powi(3));
    let rim = (1.0 - n[2].clamp(0.0, 1.0)).powi(4);
    p.albedo.map(|c| {
        let base = (c as f32 / 255.0).powf(2.2);
        let ambient = p.ao as f32 / 255.0;
        let diffuse = base * (0.17 * ambient + light * 1.12) * (1.0 - 0.65 * metal);
        let reflection =
            (0.04 * (1.0 - metal) + base * metal) * (gloss * (4.0 - rough * 3.0) + 0.24 * ambient);
        byte((diffuse + reflection + rim * 0.16).powf(1.0 / 2.2))
    })
}
fn sphere(m: &Maps, u: f32, v: f32) -> [u8; 3] {
    let (x, y) = ((u - 0.5) * 2.22, (0.5 - v) * 2.22);
    let d = 1.0 - x * x - y * y;
    if d <= 0.0 {
        return [30, 33, 39];
    }
    let z = d.sqrt();
    let longitude = x.atan2(z);
    let latitude = y.asin();
    let uv = |x: f32| ((x.rem_euclid(1.0) * m.size as f32) as usize) % m.size;
    let i = uv(0.5 - latitude / std::f32::consts::PI) * m.size
        + uv(0.5 + longitude / std::f32::consts::PI);
    let [a, b, c] = m.normal(i);
    let (s, t) = longitude.sin_cos();
    shade(
        m.pixels[i],
        [
            a * t - b * y * s + c * x,
            b * latitude.cos() + c * y,
            -a * s - b * y * t + c * z,
        ],
    )
}
pub fn preview(m: &Maps) -> Result<Vec<u8>> {
    let tile = m.size.min(320);
    let gap = 3;
    let (w, h) = (tile * 3 + gap * 2, tile * 2 + gap);
    let mut data = vec![18; 3 * w * h];
    for k in 0..6 {
        for y in 0..tile {
            for x in 0..tile {
                let coord = |p: usize| (p as f32 + 0.5) / tile as f32;
                let (u, v) = (coord(x), coord(y));
                let repeat = if k == 1 { 2.0 } else { 1.0 };
                let at = |q: f32| (q * repeat * m.size as f32) as usize % m.size;
                let i = at(v) * m.size + at(u);
                let p = m.pixels[i];
                let rgb = match k {
                    0 => sphere(m, u, v),
                    1 => shade(p, m.normal(i)),
                    2 => p.albedo,
                    3 => normal_rgb(m.normal(i)),
                    4 => [p.roughness; 3],
                    _ => [(p.height >> 8) as u8; 3],
                };
                let offset = ((k / 3 * (tile + gap) + y) * w + k % 3 * (tile + gap) + x) * 3;
                data[offset..offset + 3].copy_from_slice(&rgb);
            }
        }
    }
    let mut bytes = Vec::new();
    encode_png(
        &mut bytes,
        w,
        h,
        png::ColorType::Rgb,
        png::BitDepth::Eight,
        &data,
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
