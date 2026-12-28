mod filters;
mod patterns;

use crate::lang::{Alpha, Filter, Op, Program, Rgb, arithmetic};
use filters::Field;
use patterns::{Unit, bricks, cells, grid, mix, noise, rectangular_noise, scratches, smooth};
use std::{f32::consts::TAU, thread};

/// A node to evaluate for each pixel, or to look up in its raster.
#[derive(Clone, Copy)]
struct Step {
    node: usize,
    cached: bool,
}
/// Results of the nodes at one pixel. Pattern nodes also fill in their unit.
struct State {
    values: Vec<Rgb>,
    units: Vec<Unit>,
}
impl State {
    fn new(program: &Program) -> Self {
        Self {
            values: vec![[0.0; 3]; program.nodes.len()],
            units: vec![[0.0; 4]; program.nodes.len()],
        }
    }
}

impl Program {
    // Trace backwards from just the requested channels. A previously rasterized
    // input becomes a leaf; unrelated generators are skipped on filter passes.
    fn plan(&self, roots: &[usize], fields: &[Option<Field>]) -> Vec<Step> {
        let mut needed = vec![false; self.nodes.len()];
        // A raster holds values only: a node whose unit is asked for has to run again.
        let mut whole = needed.clone();
        let mut steps = Vec::new();
        for &root in roots {
            needed[root] = true
        }
        for (i, mut node) in self.nodes.iter().copied().enumerate().rev() {
            if !needed[i] {
                continue;
            }
            let cached = fields[i].is_some() && !whole[i];
            steps.push(Step { node: i, cached });
            if cached {
                continue;
            }
            if let Op::Unit(pattern, _) = node {
                whole[pattern] = true
            }
            let is_filter = matches!(node, Op::Filter(..));
            node.each_input(|&mut a| {
                // Filters read a rasterized input from its field, not from this pixel.
                if !is_filter || fields[a].is_none() {
                    needed[a] = true
                }
            });
            if let Some(uv) = self.uvs[i] {
                needed[uv] = true
            }
        }
        steps.reverse();
        steps
    }
    fn sample(
        &self,
        (u, v): (f32, f32),
        index: usize,
        steps: &[Step],
        fields: &[Option<Field>],
        State { values, units }: &mut State,
    ) -> Result<(), String> {
        let wrap = |x: f32| x.rem_euclid(1.0);
        let (u, v) = (wrap(u), wrap(v));
        for &Step { node: i, cached } in steps {
            if let Some(field) = fields[i].as_ref().filter(|_| cached) {
                values[i] = [field.data[index]; 3];
                continue;
            }
            let node = self.nodes[i];
            let (u, v) = self.uvs[i].map_or((u, v), |uv| (values[uv][0], values[uv][1]));
            let mut pattern = |(relief, unit): (f32, Unit)| {
                units[i] = unit;
                [relief; 3]
            };
            let val = match node {
                Op::Number(n) => [n; 3],
                Op::Color(c) => c,
                Op::Binary(op, a, b) => {
                    std::array::from_fn(|k| arithmetic(op, values[a][k], values[b][k]))
                }
                Op::Map(f, a) => values[a].map(f),
                Op::Zip(f, a, b) => std::array::from_fn(|k| f(values[a][k], values[b][k])),
                Op::Directional(x, y) => [rectangular_noise(u, v, x, y, self.seed); 3],
                Op::Scratches(n, w, a) => [scratches(u, v, n, w, a, self.seed); 3],
                Op::Filter(source, filter) => {
                    [fields[source]
                        .as_ref()
                        .unwrap()
                        .filter(index, filter, fields); 3]
                }
                Op::Fbm(scale, count) => {
                    let (mut value, mut sum, mut weight) = (0.0, 0.0, 1.0);
                    for octave in 0..count {
                        value +=
                            weight * noise(u, v, scale << octave, self.seed.wrapping_add(octave));
                        sum += weight;
                        weight *= 0.5;
                    }
                    [value / sum; 3]
                }
                Op::Bricks(r, c, gap, bevel) => {
                    pattern(bricks((u, v), (r, c), (gap, bevel), self.seed))
                }
                Op::Grid(c, r, gap, bevel) => {
                    pattern(grid((u, v), (c, r), (gap, bevel), self.seed))
                }
                Op::Unit(a, part) => [units[a][part as usize]; 3],
                Op::Wave(x, y, p) => {
                    [0.5 + 0.5 * (TAU * (u * x as f32 + v * y as f32 + values[p][0])).sin(); 3]
                }
                Op::Mix(a, b, t) => std::array::from_fn(|k| {
                    mix(values[a][k], values[b][k], values[t][0].clamp(0.0, 1.0))
                }),
                Op::Smooth(lo, hi, x) => [smooth((values[x][0] - lo) / (hi - lo)); 3],
                Op::Clamp(a) => values[a].map(|x| x.clamp(0.0, 1.0)),
                Op::Abs(a) => values[a].map(f32::abs),
                Op::Min(a, b) => std::array::from_fn(|k| values[a][k].min(values[b][k])),
                Op::Max(a, b) => std::array::from_fn(|k| values[a][k].max(values[b][k])),
                Op::Threshold(cut, x) => {
                    [if values[x][0] >= values[cut][0] {
                        1.0
                    } else {
                        0.0
                    }; 3]
                }
                Op::Checker(x, y) => [((u * x as f32).floor() + (v * y as f32).floor()) % 2.0; 3],
                Op::Dots(x, y, r, f) => {
                    let dx = (u * x as f32).fract() - 0.5;
                    let dy = (v * y as f32).fract() - 0.5;
                    [smooth((r - (dx * dx + dy * dy).sqrt()) / f); 3]
                }
                Op::Cells(n, warp) => {
                    let (dx, dy) = warp
                        .map(|(a, b)| (values[a][0], values[b][0]))
                        .unwrap_or_default();
                    pattern(cells(u + dx, v + dy, n, self.seed))
                }
                Op::Ramp(a, b, x, lo, hi) => {
                    let t = ((values[x][0] - lo) / (hi - lo)).clamp(0.0, 1.0);
                    std::array::from_fn(|k| mix(values[a][k], values[b][k], t))
                }
                Op::Warp(dx, dy) => [u + values[dx][0], v + values[dy][0], 0.0].map(wrap),
                Op::Rotate(x, y) => {
                    let (x, y) = (x as f32, y as f32);
                    [x * u + y * v, x * v - y * u, 0.0].map(wrap)
                }
                Op::At(x, y) => [values[x][0] + 0.5, values[y][0] + 0.5, 0.0].map(wrap),
            };
            if !val.iter().all(|n| n.is_finite()) {
                return Err(format!(
                    "line {}: the result is not a finite number at u={u}, v={v}; divide by max(x, 0.001) where x can be 0",
                    self.lines[i]
                ));
            }
            values[i] = val;
        }
        Ok(())
    }
    fn pixel(&self, values: &[Rgb]) -> Pixel {
        Pixel {
            albedo: values[self.albedo].map(byte),
            height: (values[self.height][0].clamp(0.0, 1.0) * 65535.0).round() as u16,
            roughness: byte(values[self.roughness][0]),
            metallic: byte(values[self.metallic][0]),
            ao: self.ao.map_or(255, |i| byte(values[i][0])),
            emission: self.emission.map_or([0; 3], |(i, _)| values[i].map(byte)),
            opacity: self.opacity.map_or(255, |(i, _)| byte(values[i][0])),
        }
    }
}

pub fn byte(x: f32) -> u8 {
    (255.0 * x.clamp(0.0, 1.0)).round() as u8
}
pub fn unit([x, y, z]: Rgb) -> Rgb {
    let len = (x * x + y * y + z * z).sqrt();
    [x / len, y / len, z / len]
}
#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct Pixel {
    pub albedo: [u8; 3],
    pub height: u16,
    pub roughness: u8,
    pub metallic: u8,
    pub ao: u8,
    pub emission: [u8; 3],
    pub opacity: u8,
}
pub struct Maps {
    pub size: usize,
    pub pixels: Vec<Pixel>,
    pub has_ao: bool,
    /// Brightness of the emission map, when the material has one.
    pub emission_strength: Option<f32>,
    /// Use of the opacity map, when the material has one.
    pub alpha: Option<Alpha>,
    strength: f32,
    pub preview_tint: Option<Rgb>,
}
impl Maps {
    // UVs point up; image rows point down. Wrap both axes for seamless OpenGL normals.
    pub fn normal(&self, i: usize) -> Rgb {
        let n = self.size;
        let (x, y) = (i % n, i / n);
        let h = |x: usize, y: usize| self.pixels[(y % n) * n + x % n].height as f32;
        let scale = self.strength * n as f32 / (2.0 * 65535.0);
        unit([
            (h(x + n - 1, y) - h(x + 1, y)) * scale,
            (h(x, y + 1) - h(x, y + n - 1)) * scale,
            1.0,
        ])
    }
}
fn raster<T: Default + Clone + Send>(
    program: &Program,
    size: usize,
    fields: &[Option<Field>],
    roots: &[usize],
    collect: impl Fn(&[Rgb]) -> T + Sync,
) -> Result<Vec<T>, String> {
    let steps = program.plan(roots, fields);
    let steps = steps.as_slice();
    let collect = &collect;
    let mut pixels = vec![T::default(); size * size];
    let workers = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(size);
    let chunk = size.div_ceil(workers) * size;
    thread::scope(|scope| {
        let mut jobs = Vec::new();
        for (part, block) in pixels.chunks_mut(chunk).enumerate() {
            jobs.push(scope.spawn(move || -> Result<(), String> {
                let mut state = State::new(program);
                for (offset, pixel) in block.iter_mut().enumerate() {
                    let i = part * chunk + offset;
                    let uv = |x: usize| (x as f32 + 0.5) / size as f32;
                    program.sample((uv(i % size), uv(i / size)), i, steps, fields, &mut state)?;
                    *pixel = collect(&state.values);
                }
                Ok(())
            }));
        }
        for job in jobs {
            job.join().map_err(|_| "render worker failed")??;
        }
        Ok::<(), String>(())
    })?;
    Ok(pixels)
}

/// Distinct neighborhood fields a single filter pass may read, and the memory they may
/// occupy at the requested resolution.
const MAX_FILTER_INPUTS: usize = 16;
const MAX_FILTER_BYTES: usize = 512 * 1024 * 1024;

pub fn bake(program: &Program, size: usize) -> Result<Maps, String> {
    // Rasterize each unique neighborhood input once, in graph order, so filters
    // can be chained. Ordinary graphs still need just the final pixel pass.
    let mut roots = vec![
        program.albedo,
        program.height,
        program.metallic,
        program.roughness,
    ];
    roots.extend(program.ao);
    roots.extend(program.emission.map(|(color, _)| color));
    roots.extend(program.opacity.map(|(mask, _)| mask));
    let mut fields: Vec<Option<Field>> = (0..program.nodes.len()).map(|_| None).collect();
    let mut inputs = std::collections::BTreeSet::new();
    for step in program.plan(&roots, &fields) {
        if let Op::Filter(src, f) = program.nodes[step.node] {
            inputs.insert(src);
            if let Filter::SlopeBlur(guide, _) = f {
                inputs.insert(guide);
            }
        }
    }
    if inputs.len() > MAX_FILTER_INPUTS || inputs.len() * size * size * 4 > MAX_FILTER_BYTES {
        return Err(format!(
            "filter inputs exceed {MAX_FILTER_INPUTS} fields or {} MiB; simplify the graph or lower the resolution",
            MAX_FILTER_BYTES / (1024 * 1024)
        ));
    }
    for src in inputs {
        let data = raster(program, size, &fields, &[src], |values| values[src][0])?;
        fields[src] = Some(Field { size, data });
    }
    let pixels = raster(program, size, &fields, &roots, |values| {
        program.pixel(values)
    })?;
    Ok(Maps {
        size,
        pixels,
        has_ao: program.ao.is_some(),
        emission_strength: program.emission.map(|(_, strength)| strength),
        alpha: program.opacity.map(|(_, alpha)| alpha),
        strength: program.strength,
        preview_tint: program.preview_tint,
    })
}

#[cfg(test)]
mod tests;
