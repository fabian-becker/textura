//! Compile to a flat, topologically ordered graph. No host code or I/O in the language.
use std::collections::HashMap;

pub type Rgb = [f32; 3];
type Id = usize;
type Result<T> = std::result::Result<T, String>;
const MAX_OPS: usize = 512;

#[derive(Clone, Copy)]
pub enum Op {
    Number(f32),
    Color(Rgb),
    Binary(char, Id, Id),
    Fbm(i32, u32),
    Directional(i32, i32),
    Scratches(i32, f32, f32),
    Filter(Id, Filter),
    Bricks(i32, i32, f32, f32),
    BrickId(i32, i32),
    Wave(i32, i32, Id),
    Mix(Id, Id, Id),
    Smooth(f32, f32, Id),
    Clamp(Id),
    Abs(Id),
    Min(Id, Id),
    Max(Id, Id),
    Threshold(Id, Id),
    Checker(i32, i32),
    Dots(i32, i32, f32, f32),
    Cells(i32, Option<(Id, Id)>, CellField),
}

#[derive(Clone, Copy)]
pub enum Filter {
    Erode(f32),
    Curvature(f32),
    Occlusion(f32, f32),
    SlopeBlur(Id, f32),
}

#[derive(Clone, Copy)]
pub enum CellField {
    Edge,
    Distance,
    Id,
}

// Surfaces lower to ordinary channel nodes; they don't allocate intermediate images.
#[derive(Clone, Copy)]
struct Surface {
    albedo: Id,
    height: Id,
    roughness: Id,
    metallic: Id,
}

pub struct Program {
    pub nodes: Vec<Op>,
    pub seed: u32,
    pub albedo: Id,
    pub height: Id,
    pub roughness: Id,
    pub metallic: Id,
    pub strength: f32,
    pub ao: Option<Id>,
}

struct Parser<'a> {
    tokens: Vec<(&'a str, usize)>,
    pos: usize,
    vars: HashMap<&'a str, Id>,
    surfaces: HashMap<&'a str, Surface>,
    nodes: Vec<Op>,
    colors: Vec<bool>,
}

pub fn compile(src: &str) -> Result<Program> {
    if src.len() > 65536 {
        return Err("source exceeds 64 KiB".into());
    }
    let mut tokens = Vec::new();
    for (i, line) in src.lines().enumerate() {
        let mut s = line.split("//").next().unwrap().trim();
        while !s.is_empty() {
            let k = match s.as_bytes()[0] {
                b'0'..=b'9' => s
                    .bytes()
                    .take_while(|b| b.is_ascii_digit() || *b == b'.')
                    .count(),
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => s
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count(),
                b'"' => {
                    s[1..]
                        .find('"')
                        .ok_or_else(|| format!("line {}: unterminated color", i + 1))?
                        + 2
                }
                _ => s.chars().next().unwrap().len_utf8(),
            };
            tokens.push((&s[..k], i + 1));
            s = s[k..].trim_start();
        }
    }
    tokens.push(("", src.lines().count().max(1)));
    let mut p = Parser {
        tokens,
        pos: 0,
        vars: HashMap::new(),
        surfaces: HashMap::new(),
        nodes: vec![],
        colors: vec![],
    };
    p.program()
        .map_err(|msg| format!("line {}: {msg}", p.tokens[p.pos.saturating_sub(1)].1))
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &'a str {
        self.tokens[self.pos].0
    }
    fn take(&mut self) -> Result<&'a str> {
        let t = self.peek();
        if t.is_empty() {
            return Err("unexpected end of program".into());
        }
        self.pos += 1;
        Ok(t)
    }
    fn eat(&mut self, t: &str) -> bool {
        if self.peek() != t {
            return false;
        }
        self.pos += 1;
        true
    }
    fn expect(&mut self, t: &str) -> Result<()> {
        let got = self.take()?;
        if got == t {
            Ok(())
        } else {
            Err(format!("expected '{t}', got '{got}'"))
        }
    }
    fn push(&mut self, op: Op) -> Result<Id> {
        if self.nodes.len() >= MAX_OPS {
            return Err(format!("limit of {MAX_OPS} operations exceeded"));
        }
        let color = match op {
            Op::Color(_) => true,
            Op::Binary(_, a, b) | Op::Mix(a, b, _) | Op::Min(a, b) | Op::Max(a, b) => {
                self.colors[a] || self.colors[b]
            }
            Op::Clamp(a) | Op::Abs(a) => self.colors[a],
            _ => false,
        };
        self.nodes.push(op);
        self.colors.push(color);
        Ok(self.nodes.len() - 1)
    }
    fn scalar(&self, i: Id) -> Result<Id> {
        if self.colors[i] {
            Err("expected a scalar field, not a color".into())
        } else {
            Ok(i)
        }
    }
    fn constant(&self, i: Id) -> Result<f32> {
        match self.nodes[i] {
            Op::Number(n) => Ok(n),
            _ => Err("expected a numeric constant".into()),
        }
    }
    fn integer(&self, i: Id, lo: i32, hi: i32) -> Result<i32> {
        let n = self.constant(i)?;
        if n.fract() == 0.0 && (lo..=hi).contains(&(n as i32)) {
            Ok(n as i32)
        } else {
            Err(format!("expected integer in {lo}..{hi}"))
        }
    }
    fn radius(&self, value: Id) -> Result<f32> {
        let r = self.constant(value)?;
        if r > 0.0 && r <= 0.25 {
            Ok(r)
        } else {
            Err("filter radius must be in (0, 0.25] tile widths".into())
        }
    }
    fn program(&mut self) -> Result<Program> {
        let seed = if self.eat("seed") {
            self.expect("=")?;
            self.take()?
                .parse()
                .map_err(|_| "seed must be an unsigned 32-bit integer")?
        } else {
            0
        };
        while !self.eat("pbr") {
            if self.peek().is_empty() {
                return Err("missing final pbr(...)".into());
            }
            let name = self.take()?;
            if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                || matches!(name, "seed" | "surface" | "layer")
                || self.surfaces.contains_key(name)
                || self.vars.contains_key(name)
            {
                return Err(format!("invalid or duplicate variable '{name}'"));
            }
            self.expect("=")?;
            if self.surface_start() {
                let surface = self.surface(0)?;
                self.surfaces.insert(name, surface);
            } else {
                let value = self.expr(0, 0)?;
                self.vars.insert(name, value);
            }
        }
        self.expect("(")?;
        let (surface, strength, ao) =
            if self.surface_start() && self.tokens.get(self.pos + 1).map(|p| p.0) != Some("=") {
                let surface = self.surface(0)?;
                let mut strength = None;
                let mut ao = None;
                while self.eat(",") {
                    let name = self.take()?;
                    self.expect("=")?;
                    let i = self.expr(0, 0)?;
                    match name {
                        "strength" if strength.is_none() => strength = Some(self.constant(i)?),
                        "ao" if ao.is_none() => ao = Some(self.scalar(i)?),
                        _ => return Err(format!("invalid or duplicate pbr option '{name}'")),
                    }
                }
                self.expect(")")?;
                (surface, strength.unwrap_or(0.01), ao)
            } else {
                self.channels(true)?
            };
        if !self.peek().is_empty() {
            return Err("unexpected content after pbr(...)".into());
        }
        if !(0.0..=1.0).contains(&strength) {
            return Err("strength must be 0..1".into());
        }
        let Surface {
            albedo,
            height,
            roughness,
            metallic,
        } = surface;
        Ok(Program {
            nodes: std::mem::take(&mut self.nodes),
            seed,
            albedo,
            height,
            roughness,
            metallic,
            strength,
            ao,
        })
    }
    fn surface_start(&self) -> bool {
        matches!(self.peek(), "surface" | "layer")
            || (self.peek() == "preset" && self.tokens.get(self.pos + 1).map(|p| p.0) == Some("("))
            || (self.surfaces.contains_key(self.peek())
                && self.tokens.get(self.pos + 1).map(|t| t.0) != Some("."))
    }
    fn surface(&mut self, depth: u8) -> Result<Surface> {
        if depth > 32 {
            return Err("layer nesting too deep".into());
        }
        match self.take()? {
            "surface" => {
                self.expect("(")?;
                Ok(self.channels(false)?.0)
            }
            "preset" => {
                self.expect("(")?;
                let name = self.take()?;
                self.expect(")")?;
                self.preset(name)
            }
            "layer" => {
                self.expect("(")?;
                let a = self.surface(depth + 1)?;
                self.expect(",")?;
                let b = self.surface(depth + 1)?;
                self.expect(",")?;
                let t = self.expr(0, 0)?;
                self.scalar(t)?;
                self.expect(")")?;
                let mut blend = |x, y| self.push(Op::Mix(x, y, t));
                Ok(Surface {
                    albedo: blend(a.albedo, b.albedo)?,
                    height: blend(a.height, b.height)?,
                    roughness: blend(a.roughness, b.roughness)?,
                    metallic: blend(a.metallic, b.metallic)?,
                })
            }
            name => self
                .surfaces
                .get(name)
                .copied()
                .ok_or_else(|| format!("expected surface, got '{name}'")),
        }
    }
    // Each preset expands to the same field graph as a hand-written surface.
    fn preset(&mut self, name: &str) -> Result<Surface> {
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
        })
    }
    fn channels(&mut self, final_output: bool) -> Result<(Surface, f32, Option<Id>)> {
        let mut channels = HashMap::new();
        loop {
            let name = self.take()?;
            if !matches!(name, "albedo" | "height" | "roughness" | "metallic")
                && !(final_output && matches!(name, "strength" | "ao"))
            {
                return Err(format!(
                    "invalid channel '{name}' (strength and ao belong on pbr)"
                ));
            }
            self.expect("=")?;
            let value = self.expr(0, 0)?;
            if name != "albedo" {
                self.scalar(value)?;
            }
            if channels.insert(name, value).is_some() {
                return Err(format!("duplicate channel '{name}'"));
            }
            if self.eat(")") {
                break;
            }
            self.expect(",")?;
        }
        let strength = channels
            .get("strength")
            .map(|&i| self.constant(i))
            .transpose()?
            .unwrap_or(0.01);
        let albedo = *channels.get("albedo").ok_or("surface needs albedo")?;
        let zero = self.push(Op::Number(0.0))?;
        let half = self.push(Op::Number(0.5))?;
        Ok((
            Surface {
                albedo,
                height: *channels.get("height").unwrap_or(&zero),
                roughness: *channels.get("roughness").unwrap_or(&half),
                metallic: *channels.get("metallic").unwrap_or(&zero),
            },
            strength,
            channels.get("ao").copied(),
        ))
    }
    fn expr(&mut self, min: u8, depth: u8) -> Result<Id> {
        if depth > 48 {
            return Err("expression nesting too deep".into());
        }
        let t = self.take()?;
        let mut left = if t == "(" {
            let a = self.expr(0, depth + 1)?;
            self.expect(")")?;
            a
        } else if t == "-" {
            let a = self.expr(3, depth + 1)?;
            if let Op::Number(n) = self.nodes[a] {
                self.push(Op::Number(-n))?
            } else {
                let zero = self.push(Op::Number(0.0))?;
                self.push(Op::Binary('-', zero, a))?
            }
        } else if t.starts_with('"') {
            let hex = t
                .trim_matches('"')
                .strip_prefix('#')
                .filter(|v| v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or("expected color \"#RRGGBB\"")?;
            let rgb =
                [0, 2, 4].map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap() as f32 / 255.0);
            self.push(Op::Color(rgb))?
        } else if t.as_bytes()[0].is_ascii_digit() {
            let n = t
                .parse::<f32>()
                .ok()
                .filter(|x| x.is_finite())
                .ok_or("invalid number")?;
            self.push(Op::Number(n))?
        } else if self.eat("(") {
            let mut args = vec![];
            if !self.eat(")") {
                loop {
                    args.push(self.expr(0, depth + 1)?);
                    if self.eat(")") {
                        break;
                    }
                    self.expect(",")?;
                }
            }
            self.call(t, &args)?
        } else if let Some(&s) = self.surfaces.get(t) {
            self.expect(".")?;
            match self.take()? {
                "albedo" => s.albedo,
                "height" => s.height,
                "roughness" => s.roughness,
                "metallic" => s.metallic,
                field => return Err(format!("unknown surface channel '{field}'")),
            }
        } else {
            *self
                .vars
                .get(t)
                .ok_or_else(|| format!("unknown variable or token '{t}'"))?
        };
        if self.eat(".") {
            let field = self.take()?;
            left = match (self.nodes[left], field) {
                (Op::Bricks(r, c, _, _), "id") => self.push(Op::BrickId(r, c))?,
                (Op::Cells(n, warp, _), "id") => self.push(Op::Cells(n, warp, CellField::Id))?,
                (Op::Cells(n, warp, _), "distance") => {
                    self.push(Op::Cells(n, warp, CellField::Distance))?
                }
                _ => return Err(format!("unsupported field '.{field}'")),
            };
        }
        loop {
            let prec = match self.peek() {
                "+" | "-" => 1,
                "*" | "/" => 2,
                _ => break,
            };
            if prec < min {
                break;
            }
            let op = self.take()?.chars().next().unwrap();
            let right = self.expr(prec + 1, depth + 1)?;
            if op == '/' && matches!(self.nodes[right], Op::Number(0.0)) {
                return Err("division by zero".into());
            }
            left = self.push(Op::Binary(op, left, right))?;
        }
        Ok(left)
    }
    fn call(&mut self, name: &str, args: &[Id]) -> Result<Id> {
        let op = match (name, args) {
            ("directional_noise", &[x, y]) => {
                Op::Directional(self.integer(x, 1, 4096)?, self.integer(y, 1, 4096)?)
            }
            ("scratches", &[density, width, angle]) => {
                let width = self.constant(width)?;
                let angle = self.constant(angle)?;
                if !(0.001..=0.25).contains(&width) || angle.abs() > 360.0 {
                    return Err(
                        "scratches expects width 0.001..0.25 and angle -360..360 degrees".into(),
                    );
                }
                Op::Scratches(self.integer(density, 1, 512)?, width, angle.to_radians())
            }
            ("erode", &[src, r]) => Op::Filter(self.scalar(src)?, Filter::Erode(self.radius(r)?)),
            ("curvature", &[src, r]) => {
                Op::Filter(self.scalar(src)?, Filter::Curvature(self.radius(r)?))
            }
            ("occlusion", &[src, r, depth]) => {
                let depth = self.constant(depth)?;
                if !(0.0..=1.0).contains(&depth) {
                    return Err("occlusion expects depth 0..1".into());
                }
                Op::Filter(self.scalar(src)?, Filter::Occlusion(self.radius(r)?, depth))
            }
            ("slope_blur", &[src, guide, r]) => Op::Filter(
                self.scalar(src)?,
                Filter::SlopeBlur(self.scalar(guide)?, self.radius(r)?),
            ),
            ("noise", &[s]) => Op::Fbm(self.integer(s, 1, 4096)?, 1),
            ("fbm", &[s, n]) => Op::Fbm(self.integer(s, 1, 4096)?, self.integer(n, 1, 10)? as u32),
            ("bricks", &[r, c, m, b]) => {
                let rows = self.integer(r, 2, 512)?;
                if rows % 2 != 0 {
                    return Err("staggered bricks require even rows to tile".into());
                }
                let (gap, bevel) = (self.constant(m)?, self.constant(b)?);
                if gap < 0.0 || bevel <= 0.0 || gap + 2.0 * bevel > 1.0 {
                    return Err("expected gap >= 0, bevel > 0 and gap + 2*bevel <= 1".into());
                }
                Op::Bricks(rows, self.integer(c, 1, 512)?, gap, bevel)
            }
            ("wave", &[x, y, p]) => Op::Wave(
                self.integer(x, -4096, 4096)?,
                self.integer(y, -4096, 4096)?,
                self.scalar(p)?,
            ),
            ("mix", &[a, b, t]) => Op::Mix(a, b, self.scalar(t)?),
            ("smoothstep", &[lo, hi, x]) => {
                let (l, h) = (self.constant(lo)?, self.constant(hi)?);
                if l >= h {
                    return Err("smoothstep needs low < high".into());
                }
                Op::Smooth(l, h, self.scalar(x)?)
            }
            ("clamp", &[a]) => Op::Clamp(a),
            ("abs", &[a]) => Op::Abs(a),
            ("min", &[a, b]) => Op::Min(a, b),
            ("max", &[a, b]) => Op::Max(a, b),
            ("threshold", &[cut, x]) => Op::Threshold(self.scalar(cut)?, self.scalar(x)?),
            ("checker", &[x, y]) => {
                let (x, y) = (self.integer(x, 2, 4096)?, self.integer(y, 2, 4096)?);
                if x % 2 != 0 || y % 2 != 0 {
                    return Err("checker needs two even counts to tile".into());
                }
                Op::Checker(x, y)
            }
            ("dots", &[x, y, r, f]) => {
                let (r, f) = (self.constant(r)?, self.constant(f)?);
                if !(0.0..=0.5).contains(&r) || f <= 0.0 || f > r {
                    return Err("dots needs 0 < feather <= radius <= 0.5".into());
                }
                Op::Dots(self.integer(x, 1, 4096)?, self.integer(y, 1, 4096)?, r, f)
            }
            ("voronoi", &[s]) => Op::Cells(self.integer(s, 1, 4096)?, None, CellField::Edge),
            ("voronoi", &[s, x, y]) => Op::Cells(
                self.integer(s, 1, 4096)?,
                Some((self.scalar(x)?, self.scalar(y)?)),
                CellField::Edge,
            ),
            _ => {
                return Err(format!(
                    "unknown function or wrong argument count: {name}/{}",
                    args.len()
                ));
            }
        };
        self.push(op)
    }
}
