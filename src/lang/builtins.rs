//! The functions that programs can call. `call` is the list of them.
use super::{Parser, Result, Value};
use crate::{
    graph::{Filter, Id, Op, Scatter, Shape, Transform},
    image::Image,
    source::Asset,
};
use std::{ops::Range, sync::Arc};

/// Scatter calls per program. Each draws its own stamp and table of pieces.
const MAX_SCATTERS: usize = 16;
/// Limit for the cover of one call.
const MAX_COVER: f32 = 64.0;

/// `root`, `power` and `modulo` define what would otherwise be NaN or infinite, so that a program
/// never has to guard them.
fn root(x: f32) -> f32 {
    x.max(0.0).sqrt()
}
fn power(x: f32, y: f32) -> f32 {
    if x > 0.0 {
        x.powf(y).min(f32::MAX)
    } else {
        (y == 0.0) as u8 as f32
    }
}
/// Floored like the shader function: the result has the sign of `y`.
fn modulo(x: f32, y: f32) -> f32 {
    if y == 0.0 {
        return 0.0;
    }
    let r = x % y;
    if r != 0.0 && (r < 0.0) != (y < 0.0) {
        r + y
    } else {
        r
    }
}

impl Parser<'_> {
    /// Gap between the units of a pattern and the width of the bevel beside it.
    fn joint(&self, gap: Id, bevel: Id) -> Result<(f32, f32)> {
        let (gap, bevel) = (self.constant(gap)?, self.constant(bevel)?);
        if gap < 0.0 || bevel <= 0.0 || gap + 2.0 * bevel > 1.0 {
            return Err("expected gap >= 0, bevel > 0 and gap + 2*bevel <= 1".into());
        }
        Ok((gap, bevel))
    }
    /// The optional gap and bevel at the end of a call. Without them the relief is a slope
    /// from each edge to the center.
    fn edges(&self, args: &[Id]) -> Result<(f32, f32)> {
        match args {
            &[gap, bevel] => self.joint(gap, bevel),
            _ => Ok((0.0, 0.5)),
        }
    }
    fn within(&self, name: &str, value: Id, most: f32) -> Result<f32> {
        let n = self.constant(value)?;
        if n > 0.0 && n <= most {
            Ok(n)
        } else {
            Err(format!("{name} must be above 0 and at most {most}"))
        }
    }
    fn shape(&self, shape: Shape, bevel: Id) -> Result<Op> {
        Ok(Op::Shape(shape, self.within("bevel", bevel, 1.0)?))
    }
    fn radius(&self, value: Id) -> Result<f32> {
        let r = self.constant(value)?;
        if r > 0.0 && r <= 0.25 {
            Ok(r)
        } else {
            Err("filter radius must be in (0, 0.25] tile widths".into())
        }
    }
    pub(super) fn builtin(&mut self, name: &str, args: &[Value]) -> Result<Id> {
        let mut fields = Vec::new();
        for arg in args {
            match arg {
                Value::Field(id) => fields.push(*id),
                Value::Surface(_) => {
                    return Err(format!(
                        "{name} takes fields, not surfaces; name one channel, such as s.height"
                    ));
                }
            }
        }
        self.call(name, &fields)
    }
    /// The rest of `image(`: a path, and how wide a strip to blend at each edge.
    pub(super) fn image(&mut self, depth: u8) -> Result<Id> {
        let name = self.take()?.trim_matches('"');
        // Linking has replaced the path of every image by the name of its asset.
        let found = self.assets.iter().position(|asset| asset.name == name);
        let index = found.ok_or("image takes a path in quotes, such as \"photo.png\"")?;
        let blend = if self.eat(",") {
            let share = self.expr(0, depth + 1)?;
            let share = self.constant(share)?;
            if !(0.0..=0.5).contains(&share) {
                return Err("the blended strip must be 0..0.5 of the image".into());
            }
            Some(share)
        } else {
            None
        };
        self.expect(")")?;
        let known = self.loaded.iter().position(|key| *key == (index, blend));
        let k = match known {
            Some(k) => k,
            None => {
                let Asset { path, bytes, .. } = &self.assets[index];
                let decoded = Image::decode(bytes, &self.images);
                let mut image = decoded.map_err(|e| format!("{path} {e}"))?;
                match blend {
                    None => {
                        if let Some(edges) = image.seam() {
                            return Err(format!(
                                "{path} does not tile: its {edges} differ. image(\"{path}\", 0.2) \
                                 blends them, 0 keeps them, for example for a stamp"
                            ));
                        }
                    }
                    Some(share) if share > 0.0 => image = image.blended(share),
                    Some(_) => {}
                }
                self.images.push(Arc::new(image));
                self.loaded.push((index, blend));
                self.images.len() - 1
            }
        };
        self.push(Op::Image(k))
    }
    /// The rest of `scatter(`: a stamp, a count and named options.
    pub(super) fn scatter(&mut self, depth: u8) -> Result<Id> {
        let stamp = self.expr(0, depth + 1)?;
        self.scalar(stamp)?;
        self.expect(",")?;
        let n = self.expr(0, depth + 1)?;
        let n = self.integer(n, 1, 256)?;
        let mut s = Scatter {
            stamp,
            n,
            rows: n,
            stagger: 0.0,
            order: 0,
            size: (1.0, 1.0),
            turn: (0.0, 360.0),
            value: (1.0, 1.0),
            jitter: 1.0,
            chance: self.push(Op::Number(1.0))?,
            layers: 1,
            stack: 0.5,
            seed: 0,
        };
        let mut seen = Vec::new();
        while self.another()? {
            let name = self.take()?;
            if seen.contains(&name) {
                return Err(format!("duplicate scatter option '{name}'"));
            }
            seen.push(name);
            if !self.eat("=") {
                return Err("scatter takes a stamp, a count and then name=value options".into());
            }
            let value = self.expr(0, depth + 1)?;
            let deeper = depth + 1;
            let mut range = |lo: f32, hi: f32| self.range(value, lo..hi, true, deeper);
            let set = match name {
                "size" => range(0.05, 4.0).map(|size| s.size = size),
                "turn" => range(-360.0, 360.0).map(|turn| s.turn = turn),
                "value" => range(0.0, 1.0).map(|value| s.value = value),
                "jitter" => (self.range(value, 0.0..1.0, false, deeper)).map(|r| s.jitter = r.0),
                "stack" => (self.range(value, 0.0..1.0, false, deeper)).map(|r| s.stack = r.0),
                "chance" => self.scalar(value).map(|chance| s.chance = chance),
                "layers" => self.integer(value, 1, 16).map(|n| s.layers = n),
                "seed" => self.integer(value, 0, 9999).map(|n| s.seed = n as u32),
                "rows" => self.integer(value, 1, 256).map(|n| s.rows = n),
                "stagger" => (self.range(value, 0.0..1.0, false, deeper)).map(|r| s.stagger = r.0),
                "order" => self.integer(value, -1, 1).map(|n| s.order = n),
                _ => {
                    return Err(format!(
                        "unknown scatter option '{name}': use size, turn, value, jitter, chance, \
                         layers, stack, seed, rows, stagger or order"
                    ));
                }
            };
            set.map_err(|e| format!("{name}: {e}"))?
        }
        if s.rows % s.period() != 0 {
            return Err("stagger needs an even number of rows to tile, such as rows=8".into());
        }
        if s.order != 0 {
            if seen.contains(&"stack") {
                return Err("order and stack both tell what lies on top; use one of them".into());
            }
            s.stack = 0.0;
        }
        if s.cover() > MAX_COVER {
            return Err(format!(
                "this scatter piles up {} pieces per point; keep layers * size * size * rows / n \
                 at most {MAX_COVER}",
                s.cover()
            ));
        }
        let key = format!("{s:?}");
        if let Some(k) = self.scatters.iter().position(|s| format!("{s:?}") == key) {
            return self.push(Op::Scatter(k));
        }
        if self.scatters.len() >= MAX_SCATTERS {
            return Err(format!("limit of {MAX_SCATTERS} scatter calls exceeded"));
        }
        self.scatters.push(s);
        self.push(Op::Scatter(self.scatters.len() - 1))
    }
    /// The option value `first`, or if allowed the range `first..second`, within `lo..hi`.
    fn range(
        &mut self,
        first: Id,
        Range { start: lo, end: hi }: Range<f32>,
        allowed: bool,
        depth: u8,
    ) -> Result<(f32, f32)> {
        let second = if self.eat("..") {
            Some(self.expr(0, depth)?)
        } else {
            None
        };
        let single = second.is_none();
        match (self.constant(first), self.constant(second.unwrap_or(first))) {
            (Ok(a), Ok(b)) if (single || allowed) && lo <= a && a <= b && b <= hi => Ok((a, b)),
            _ => {
                let range = if allowed { " or low..high" } else { "" };
                Err(format!("expected a constant{range} within {lo}..{hi}"))
            }
        }
    }
    // Piecewise linear through (position, value) stops, flat outside them.
    fn ramp(&mut self, x: Id, stops: &[Id]) -> Result<Id> {
        self.scalar(x)?;
        let (mut low, mut value) = (self.constant(stops[0])?, stops[1]);
        for &[position, stop] in stops[2..].as_chunks::<2>().0 {
            let high = self.constant(position)?;
            if low >= high {
                return Err("ramp positions must increase".into());
            }
            value = self.push(Op::Ramp(value, stop, x, low, high))?;
            low = high;
        }
        Ok(value)
    }
    fn call(&mut self, name: &str, args: &[Id]) -> Result<Id> {
        let op = match (name, args) {
            ("warp", &[src, dx, dy]) => {
                let uv = self.push(Op::Warp(self.scalar(dx)?, self.scalar(dy)?))?;
                return self.resample(src, uv);
            }
            // Whole-number vectors only: other angles do not line up at the tile edges.
            ("rotate", &[src, x, y]) => {
                let (x, y) = (self.integer(x, -16, 16)?, self.integer(y, -16, 16)?);
                if (x, y) == (0, 0) {
                    return Err("rotate needs a direction other than 0, 0".into());
                }
                let uv = self.push(Op::Rotate(x, y))?;
                return self.resample(src, uv);
            }
            ("at", &[src, x, y]) => {
                let uv = self.push(Op::At(self.scalar(x)?, self.scalar(y)?))?;
                return self.resample(src, uv);
            }
            ("pow", &[x, y]) => Op::Zip(power, x, y),
            ("mod", &[x, y]) => Op::Zip(modulo, x, y),
            ("atan2", &[y, x]) => Op::Zip(f32::atan2, self.scalar(y)?, self.scalar(x)?),
            ("sqrt", &[x]) => Op::Map(root, x),
            ("floor", &[x]) => Op::Map(f32::floor, x),
            ("fract", &[x]) => Op::Map(|x| x - x.floor(), x),
            ("sin", &[x]) => Op::Map(f32::sin, x),
            ("cos", &[x]) => Op::Map(f32::cos, x),
            ("ramp", &[x, ref stops @ ..]) if stops.len() >= 4 && stops.len() % 2 == 0 => {
                return self.ramp(x, stops);
            }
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
            ("blur", &[src, r]) => {
                Op::Transform(self.scalar(src)?, Transform::Blur(self.radius(r)?))
            }
            ("distance", &[mask]) => Op::Transform(self.scalar(mask)?, Transform::Distance),
            ("noise", &[s]) => Op::Fbm(self.integer(s, 1, 4096)?, 1),
            ("fbm", &[s, n]) => Op::Fbm(self.integer(s, 1, 4096)?, self.integer(n, 1, 10)? as u32),
            ("bricks", &[r, c, m, b]) => {
                let rows = self.integer(r, 2, 512)?;
                if rows % 2 != 0 {
                    return Err("staggered bricks require even rows to tile".into());
                }
                let (gap, bevel) = self.joint(m, b)?;
                Op::Bricks(rows, self.integer(c, 1, 512)?, gap, bevel)
            }
            ("grid", &[c, r, ref edges @ ..]) if matches!(edges.len(), 0 | 2) => {
                let (c, r) = (self.integer(c, 0, 512)?, self.integer(r, 0, 512)?);
                let (gap, bevel) = self.edges(edges)?;
                Op::Grid(c, r, gap, bevel)
            }
            ("hexagons", &[n, ref edges @ ..]) if matches!(edges.len(), 0 | 2) => {
                let n = self.integer(n, 1, 512)?;
                let (gap, bevel) = self.edges(edges)?;
                Op::Hexagons(n, gap, bevel)
            }
            ("herringbone", &[n, ratio, ref edges @ ..]) if matches!(edges.len(), 0 | 2) => {
                let (n, ratio) = (self.integer(n, 1, 64)?, self.integer(ratio, 2, 16)?);
                let (gap, bevel) = self.edges(edges)?;
                Op::Herringbone(n, ratio, gap, bevel)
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
            ("disc", &[r, b]) => self.shape(Shape::Disc(self.within("radius", r, 0.5)?), b)?,
            ("box", &[w, h, b]) => {
                let sides = (
                    self.within("width", w, 1.0)?,
                    self.within("height", h, 1.0)?,
                );
                self.shape(Shape::Box(sides.0, sides.1), b)?
            }
            ("polygon", &[n, r, b]) => {
                let radius = self.within("radius", r, 0.5)?;
                self.shape(Shape::Polygon(self.integer(n, 3, 32)?, radius), b)?
            }
            ("leaf", &[w, b]) => self.shape(Shape::Leaf(self.within("width", w, 1.0)?), b)?,
            ("voronoi", &[s]) => Op::Cells(self.integer(s, 1, 4096)?, None),
            ("voronoi", &[s, x, y]) => Op::Cells(
                self.integer(s, 1, 4096)?,
                Some((self.scalar(x)?, self.scalar(y)?)),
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
