//! Surfaces: named channels, layers, presets and the settings of `pbr`.
use super::{Parser, Result, Value};
use crate::graph::{Id, Op, Rgb};
use std::collections::HashMap;

// Surfaces lower to ordinary channel nodes; they don't allocate intermediate images.
#[derive(Clone, Copy)]
pub(super) struct Surface {
    pub albedo: Id,
    pub height: Id,
    pub roughness: Id,
    pub metallic: Id,
    // Left out unless a program asks for them, and so are their maps.
    pub emission: Option<Id>,
    pub opacity: Option<Id>,
}
/// What an absent optional channel stands for when it is read or mixed with a present one.
pub(super) const NO_EMISSION: Op = Op::Color([0.0; 3]);
pub(super) const OPAQUE: Op = Op::Number(1.0);

/// The `pbr` settings that are not surface channels.
#[derive(Default)]
pub(super) struct Finish {
    pub strength: Option<f32>,
    pub ao: Option<Id>,
    pub preview_tint: Option<Rgb>,
    pub emission_strength: Option<f32>,
    pub cutout: Option<f32>,
}
const CHANNELS: [&str; 6] = [
    "albedo",
    "height",
    "roughness",
    "metallic",
    "emission",
    "opacity",
];
const FINISH: [&str; 5] = [
    "strength",
    "ao",
    "preview_tint",
    "emission_strength",
    "cutout",
];

impl Parser<'_> {
    fn finish(&self, finish: &mut Finish, name: &str, i: Id) -> Result<()> {
        match name {
            "strength" if finish.strength.is_none() => finish.strength = Some(self.constant(i)?),
            "ao" if finish.ao.is_none() => finish.ao = Some(self.scalar(i)?),
            "preview_tint" if finish.preview_tint.is_none() => {
                let Op::Color(tint) = self.nodes[i] else {
                    return Err("preview_tint must be a \"#RRGGBB\" color".into());
                };
                finish.preview_tint = Some(tint)
            }
            "emission_strength" if finish.emission_strength.is_none() => {
                let strength = self.constant(i)?;
                if !(0.0..=100.0).contains(&strength) {
                    return Err("emission_strength must be 0..100".into());
                }
                finish.emission_strength = Some(strength)
            }
            "cutout" if finish.cutout.is_none() => {
                let cut = self.constant(i)?;
                if cut <= 0.0 || cut > 1.0 {
                    return Err("cutout must be above 0 and at most 1; try 0.5".into());
                }
                finish.cutout = Some(cut)
            }
            _ => return Err(format!("invalid or duplicate pbr option '{name}'")),
        }
        Ok(())
    }
    fn surface(&mut self, depth: u8) -> Result<Surface> {
        match self.value(0, depth)? {
            Value::Surface(surface) => Ok(surface),
            Value::Field(_) => {
                Err("expected a surface such as surface(albedo=...), not a field".into())
            }
        }
    }
    /// The rest of `layer(`.
    pub(super) fn layer(&mut self, depth: u8) -> Result<Surface> {
        let a = self.surface(depth + 1)?;
        self.expect(",")?;
        let b = self.surface(depth + 1)?;
        self.expect(",")?;
        let t = self.expr(0, depth + 1)?;
        self.scalar(t)?;
        self.expect(")")?;
        let mut blend = |x, y| self.push(Op::Mix(x, y, t));
        Ok(Surface {
            albedo: blend(a.albedo, b.albedo)?,
            height: blend(a.height, b.height)?,
            roughness: blend(a.roughness, b.roughness)?,
            metallic: blend(a.metallic, b.metallic)?,
            emission: self.blend_optional(a.emission, b.emission, NO_EMISSION, t)?,
            opacity: self.blend_optional(a.opacity, b.opacity, OPAQUE, t)?,
        })
    }
    fn blend_optional(
        &mut self,
        a: Option<Id>,
        b: Option<Id>,
        absent: Op,
        mask: Id,
    ) -> Result<Option<Id>> {
        if a.is_none() && b.is_none() {
            return Ok(None);
        }
        let (a, b) = (self.or_absent(a, absent)?, self.or_absent(b, absent)?);
        self.push(Op::Mix(a, b, mask)).map(Some)
    }
    pub(super) fn or_absent(&mut self, channel: Option<Id>, absent: Op) -> Result<Id> {
        channel.map_or_else(|| self.push(absent), Ok)
    }
    // Each preset expands to the same field graph as a hand-written surface.
    pub(super) fn preset(&mut self, name: &str) -> Result<Surface> {
        struct Preset {
            texture: Op,
            lo: [u8; 3],
            hi: [u8; 3],
            base: f32,
            relief: f32,
            rough: f32,
            variation: f32,
            metal: f32,
        }
        let p = match name {
            "\"steel\"" => Preset {
                texture: Op::Directional(5, 128),
                lo: [86, 99, 111],
                hi: [171, 180, 185],
                base: 0.44,
                relief: 0.035,
                rough: 0.22,
                variation: 0.18,
                metal: 1.0,
            },
            "\"rust\"" => Preset {
                texture: Op::Fbm(32, 4),
                lo: [75, 31, 16],
                hi: [213, 108, 38],
                base: 0.42,
                relief: 0.27,
                rough: 0.71,
                variation: 0.26,
                metal: 0.0,
            },
            "\"concrete\"" => Preset {
                texture: Op::Fbm(18, 5),
                lo: [88, 84, 78],
                hi: [201, 193, 179],
                base: 0.30,
                relief: 0.20,
                rough: 0.62,
                variation: 0.28,
                metal: 0.0,
            },
            _ => {
                return Err(
                    "expected preset(\"steel\"), preset(\"rust\") or preset(\"concrete\")".into(),
                );
            }
        };
        let t = self.push(p.texture)?;
        let a = self.push(Op::Color(p.lo.map(|x| x as f32 / 255.0)))?;
        let b = self.push(Op::Color(p.hi.map(|x| x as f32 / 255.0)))?;
        let albedo = self.push(Op::Mix(a, b, t))?;
        let mut range = |start, span| -> Result<Id> {
            let a = self.push(Op::Number(start))?;
            let b = self.push(Op::Number(start + span))?;
            self.push(Op::Mix(a, b, t))
        };
        Ok(Surface {
            albedo,
            height: range(p.base, p.relief)?,
            roughness: range(p.rough, p.variation)?,
            metallic: self.push(Op::Number(p.metal))?,
            emission: None,
            opacity: None,
        })
    }
    /// The rest of `surface(` or `pbr(`: named channels, or a surface and the channels to
    /// replace in it. Only `pbr` also takes the finishing options.
    pub(super) fn channels(&mut self, final_output: bool, depth: u8) -> Result<(Surface, Finish)> {
        let mut channels = HashMap::new();
        let mut finish = Finish::default();
        let base = if self.next() == "=" || self.peek() == ")" {
            None
        } else {
            Some(self.surface(depth + 1)?)
        };
        let mut more = base.is_none() || self.another()?;
        while more {
            let name = self.take()?;
            let option = final_output && FINISH.contains(&name);
            if !option && !CHANNELS.contains(&name) {
                return Err(format!(
                    "invalid channel '{name}': use {}; only pbr takes {}",
                    CHANNELS.join(", "),
                    FINISH.join(", ")
                ));
            }
            self.expect("=")?;
            let value = self.expr(0, depth + 1)?;
            if option {
                self.finish(&mut finish, name, value)?;
            } else {
                if !matches!(name, "albedo" | "emission") {
                    self.scalar(value)?;
                }
                if channels.insert(name, value).is_some() {
                    return Err(format!("duplicate channel '{name}'"));
                }
            }
            more = self.another()?;
        }
        let base = match base {
            Some(surface) => surface,
            None => {
                let albedo = *channels.get("albedo").ok_or("surface needs albedo")?;
                let zero = self.push(Op::Number(0.0))?;
                let half = self.push(Op::Number(0.5))?;
                Surface {
                    albedo,
                    height: zero,
                    roughness: half,
                    metallic: zero,
                    emission: None,
                    opacity: None,
                }
            }
        };
        let channel = |name: &str| channels.get(name).copied();
        let surface = Surface {
            albedo: channel("albedo").unwrap_or(base.albedo),
            height: channel("height").unwrap_or(base.height),
            roughness: channel("roughness").unwrap_or(base.roughness),
            metallic: channel("metallic").unwrap_or(base.metallic),
            emission: channel("emission").or(base.emission),
            opacity: channel("opacity").or(base.opacity),
        };
        Ok((surface, finish))
    }
}
