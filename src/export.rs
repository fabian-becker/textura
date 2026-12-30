//! Writes a material to a folder: its maps, its source and what the target engine needs.
use crate::{
    graph::Alpha,
    image::encode_png,
    render::{Maps, normal_rgb},
    source::Source,
};
use std::{error::Error, fs::File, io::Write, path::Path};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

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
        Ok(encode_png(
            File::create_new(out.join(name))?,
            m.width,
            m.height,
            color,
            depth,
            data,
        )?)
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
