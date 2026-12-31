//! The engines that a material can be written for. `Target::spec` describes each of them, and
//! nothing else in the export asks which one it is.
use crate::{
    graph::Alpha,
    render::{Maps, Pixel},
};

/// What the files of a material are made for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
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

/// What a target gets beyond the plain maps, and what is different in them.
pub(super) struct Spec {
    pub name: &'static str,
    /// Green of the normal map points down (DirectX) instead of up (OpenGL).
    pub green_down: bool,
    pub packed: &'static [Packed],
    pub material: Option<Material>,
}
/// Several maps in the channels of one image.
#[derive(Clone, Copy)]
pub(super) struct Packed {
    pub file: &'static str,
    pub texel: Texel,
}
#[derive(Clone, Copy)]
pub(super) enum Texel {
    Rgb(fn(&Pixel) -> [u8; 3]),
    Rgba(fn(&Pixel) -> [u8; 4]),
}
/// A material file in the engine's own format.
pub(super) struct Material {
    pub file: &'static str,
    pub text: fn(&Maps) -> String,
}

/// The layout of glTF, which every GLB needs too.
pub(super) const ORM: Packed = Packed {
    file: "orm.png",
    texel: Texel::Rgb(|p| [p.ao, p.roughness, p.metallic]),
};
/// Mask map of HDRP. A white detail mask lets a detail map act everywhere, as without a mask map.
const MASK: Packed = Packed {
    file: "mask.png",
    texel: Texel::Rgba(|p| [p.metallic, p.ao, 255, 255 - p.roughness]),
};

impl Target {
    /// In the order in which messages list them.
    pub const ALL: [Self; 5] = [
        Self::Maps,
        Self::Orm,
        Self::Godot,
        Self::Unreal,
        Self::Unity,
    ];

    /// What the command line and the MCP server call it.
    pub fn name(self) -> &'static str {
        self.spec().name
    }
    /// A new target also goes into `ALL`, the descriptions in `mcp.rs`, `README.md` and
    /// `docs/language.md`; a test names those that were forgotten.
    pub(super) fn spec(self) -> Spec {
        const PLAIN: Spec = Spec {
            name: "maps",
            green_down: false,
            packed: &[],
            material: None,
        };
        match self {
            Self::Maps => PLAIN,
            Self::Orm => Spec {
                name: "orm",
                packed: &[ORM],
                ..PLAIN
            },
            Self::Godot => Spec {
                name: "godot",
                packed: &[ORM],
                material: Some(Material {
                    file: "material.tres",
                    text: godot_material,
                }),
                ..PLAIN
            },
            Self::Unreal => Spec {
                name: "unreal",
                green_down: true,
                packed: &[ORM],
                ..PLAIN
            },
            Self::Unity => Spec {
                name: "unity",
                packed: &[MASK],
                ..PLAIN
            },
        }
    }
}

impl std::str::FromStr for Target {
    type Err = String;
    fn from_str(name: &str) -> Result<Self, String> {
        let found = Self::ALL.into_iter().find(|target| target.name() == name);
        found.ok_or_else(|| {
            let names = Self::ALL.map(Self::name);
            let (last, others) = names.split_last().unwrap();
            format!("expected --target {} or {last}", others.join(", "))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_target_is_documented() {
        let readme = include_str!("../../README.md");
        let language = include_str!("../../docs/language.md");
        for target in Target::ALL {
            let name = target.name();
            assert_eq!(name.parse(), Ok(target));
            assert!(readme.contains(&format!("| `--target {name}`")), "{name}");
            // Plain maps are what one gets without a target.
            let plain = target == Target::default();
            assert!(
                plain || language.contains(&format!("\"{name}\"")),
                "{name} in docs/language.md"
            );
        }
        assert_eq!(
            "unknown".parse::<Target>().unwrap_err(),
            "expected --target maps, orm, godot, unreal or unity"
        );
    }

    /// The schema comes from the enum itself, so it also has a target that `ALL` lacks.
    #[test]
    #[cfg(feature = "mcp")]
    fn mcp_knows_the_same_targets() {
        let schema = serde_json::to_value(schemars::schema_for!(Target)).unwrap();
        assert_eq!(
            schema["enum"],
            serde_json::json!(Target::ALL.map(Target::name))
        );
        let mcp = include_str!("../mcp.rs");
        for target in Target::ALL {
            // Once for eval and once for export.
            let described = mcp.matches(&format!("{} (", target.name())).count();
            assert!(described >= 2, "{} in mcp.rs", target.name());
        }
    }
}
