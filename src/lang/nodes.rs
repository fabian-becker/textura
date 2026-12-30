//! Adding nodes to the graph, and what the parser knows about them: colors, constants, limits.
use super::{Parser, Result};
use crate::graph::{Hue, Id, Op, arithmetic};

const MAX_OPS: usize = 1024;
/// Limit for the cover of all scatter nodes together: a pixel looks at every piece over it, once
/// for each node.
const MAX_TOTAL_COVER: f32 = 256.0;

impl Parser<'_> {
    pub(super) fn push(&mut self, op: Op) -> Result<Id> {
        self.push_at(op, None)
    }
    /// The node that does `op` at the coordinates of `uv`: a new one, unless there is one already.
    fn push_at(&mut self, op: Op, uv: Option<Id>) -> Result<Id> {
        // The debug form has all that an operation consists of, and tells 0 from -0.
        let key = format!("{op:?} {uv:?}");
        if let Some(&node) = self.known.get(&key) {
            return Ok(node);
        }
        if self.nodes.len() >= MAX_OPS {
            return Err(format!("limit of {MAX_OPS} operations exceeded"));
        }
        if let Op::Scatter(k) = op {
            self.cover += self.scatters[k].cover();
            if self.cover > MAX_TOTAL_COVER {
                return Err(format!(
                    "the scatters up to here pile up {} pieces per point; keep the sum of layers * \
                     size * size * rows / n at most {MAX_TOTAL_COVER}, counting every warp, rotate \
                     and at() of a scatter again",
                    self.cover
                ));
            }
        }
        let color = match op.traits().hue {
            Hue::Scalar => false,
            Hue::Color => true,
            Hue::Inputs => {
                let (mut any, mut inputs) = (false, op);
                inputs.each_input(|a| any |= self.colors[*a]);
                any
            }
        };
        self.nodes.push(op);
        self.uvs.push(uv);
        self.places.push(self.place());
        self.colors.push(color);
        self.constants.push(self.compute(op));
        let node = self.nodes.len() - 1;
        self.known.insert(key, node);
        Ok(node)
    }
    /// The value of `op` if it is math on constants. It may be infinite or not a number.
    fn compute(&self, op: Op) -> Option<f32> {
        let one = |a: Id| self.constants[a];
        let both = |a, b| one(a).zip(one(b));
        match op {
            Op::Number(n) => Some(n),
            Op::Binary(f, a, b) => both(a, b).map(|(a, b)| arithmetic(f, a, b)),
            Op::Zip(f, a, b) => both(a, b).map(|(a, b)| f(a, b)),
            Op::Min(a, b) => both(a, b).map(|(a, b)| a.min(b)),
            Op::Max(a, b) => both(a, b).map(|(a, b)| a.max(b)),
            Op::Map(f, a) => one(a).map(f),
            Op::Abs(a) => one(a).map(f32::abs),
            Op::Clamp(a) => one(a).map(|a| a.clamp(0.0, 1.0)),
            // Leaving one out only means that a program cannot use it for a setting.
            _ => None,
        }
    }
    /// `src` evaluated at the coordinates of node `uv`. Copies the nodes that depend on
    /// position and shares the rest, so MAX_OPS also bounds nested warps.
    pub(super) fn resample(&mut self, src: Id, uv: Id) -> Result<Id> {
        // Once more would add no nodes, so nothing else bounds the time that it takes.
        if let Some(&node) = self.moved.get(&(src, uv)) {
            return Ok(node);
        }
        let mut used = vec![false; src + 1];
        used[src] = true;
        for i in (0..=src).rev() {
            if used[i] {
                self.nodes[i].each_input(|a| used[*a] = true);
                if let Some(at) = self.uvs[i] {
                    used[at] = true
                }
            }
        }
        let mut moved: Vec<Id> = (0..=src).collect();
        for i in (0..=src).filter(|&i| used[i]) {
            let mut op = self.nodes[i];
            if let Op::Filter(..) | Op::Transform(..) = op {
                return Err("filter results cannot be moved; warp or rotate their input".into());
            }
            let mut changed = op.traits().reads_uv;
            let at = changed.then(|| self.uvs[i].map_or(uv, |at| moved[at]));
            op.each_input(|a| {
                changed |= moved[*a] != *a;
                *a = moved[*a]
            });
            if changed {
                moved[i] = self.push_at(op, at)?;
            }
        }
        self.moved.insert((src, uv), moved[src]);
        Ok(moved[src])
    }
    pub(super) fn scalar(&self, i: Id) -> Result<Id> {
        if self.colors[i] {
            Err("expected a scalar field, not a color".into())
        } else {
            Ok(i)
        }
    }
    pub(super) fn constant(&self, i: Id) -> Result<f32> {
        match self.constants[i] {
            Some(n) if n.is_finite() => Ok(n),
            Some(_) => Err("this constant math has no finite value".into()),
            None => Err("expected a numeric constant".into()),
        }
    }
    pub(super) fn integer(&self, i: Id, lo: i32, hi: i32) -> Result<i32> {
        let n = self.constant(i)?;
        if n.fract() == 0.0 && (lo..=hi).contains(&(n as i32)) {
            Ok(n as i32)
        } else {
            Err(format!("expected integer in {lo}..{hi}"))
        }
    }
}
