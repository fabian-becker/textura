//! Writes a material to a folder: its maps, its source and what the target engine needs.
mod target;

use crate::{
    image::encode_png,
    render::{Maps, normal_rgb},
    source::Source,
};
use std::{error::Error, fs::File, io::Write, path::Path};
pub use target::Target;
use target::{ORM, Texel};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// What to write besides the maps.
#[derive(Default)]
pub struct Options {
    pub target: Target,
    /// A GLB to write a copy of with this material on it.
    pub mesh: Option<std::path::PathBuf>,
    /// Replace only the material of this name in it.
    pub slot: Option<String>,
}
pub struct Bundle {
    target: Target,
    mesh: Option<crate::glb::Model>,
}
impl Options {
    // Validate the handoff before rendering or creating a destination.
    pub(crate) fn prepare(self, writing: bool) -> std::result::Result<Bundle, String> {
        if self.mesh.is_none() && self.slot.is_some() {
            return Err("slot requires mesh".into());
        }
        if !writing && (self.target != Target::Maps || self.mesh.is_some()) {
            return Err("target or mesh export requires out".into());
        }
        // The GLB embeds the written normal map, and glTF only knows OpenGL normals.
        if self.target.spec().green_down && self.mesh.is_some() {
            return Err(format!(
                "mesh does not work with target {}: a GLB needs OpenGL normals",
                self.target.name()
            ));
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
    let spec = bundle.target.spec();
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
    let up = if spec.green_down { -1.0 } else { 1.0 };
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
    let mut packed = spec.packed.to_vec();
    if bundle.mesh.is_some() && packed.iter().all(|image| image.file != ORM.file) {
        packed.push(ORM);
    }
    for image in packed {
        data.clear();
        let color = match image.texel {
            Texel::Rgb(texel) => {
                data.extend(m.pixels.iter().flat_map(texel));
                Rgb
            }
            Texel::Rgba(texel) => {
                data.extend(m.pixels.iter().flat_map(texel));
                Rgba
            }
        };
        write(image.file, color, Eight, &data)?;
        extra.push(image.file.into());
    }
    drop(data);
    if let Some(material) = spec.material {
        File::create_new(out.join(material.file))?.write_all((material.text)(m).as_bytes())?;
        extra.push(material.file.into());
    }
    if let Some(model) = bundle.mesh {
        model.save(out, m)?;
        extra.push("textured.glb".into());
    }
    File::create_new(out.join("preview.png"))?.write_all(preview)?;
    Ok(extra)
}
