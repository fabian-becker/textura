mod filters;
mod patterns;
mod scatter;

use crate::image::Image;
use crate::lang::{Alpha, Filter, Op, Program, Rgb, arithmetic};
use filters::Field;
use patterns::{
    Unit, bricks, cells, grid, herringbone, hexagons, mix, noise, rectangular_noise, scratches,
    shape, smooth,
};
use scatter::{Layout, Sprite};
use std::{
    f32::consts::{SQRT_2, TAU},
    sync::Arc,
    thread,
};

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

/// What the pixels look up instead of computing it: rasterized filter inputs, transformed
/// fields and images by node, and the pieces of each scatter call. Filled in graph order.
struct Ready {
    fields: Vec<Option<Field>>,
    layouts: Vec<Option<Layout>>,
    images: Vec<Option<Arc<Image>>>,
}
impl Ready {
    fn new(program: &Program) -> Self {
        Self {
            fields: program.nodes.iter().map(|_| None).collect(),
            layouts: program.scatters.iter().map(|_| None).collect(),
            images: vec![None; program.nodes.len()],
        }
    }
}

impl Program {
    // Trace backwards from just the requested channels. A previously rasterized
    // input becomes a leaf; unrelated generators are skipped on filter passes.
    fn plan(&self, roots: &[usize], ready: &Ready) -> Vec<Step> {
        let fields = &ready.fields;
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
            match node {
                Op::Unit(pattern, _) => whole[pattern] = true,
                // Needed to place the pieces, not to draw them.
                Op::Scatter(k) if ready.layouts[k].is_none() => {
                    needed[self.scatters[k].chance] = true
                }
                _ => {}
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
        ready: &Ready,
        State { values, units }: &mut State,
    ) -> Result<(), String> {
        let fields = &ready.fields;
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
                Op::Transform(..) => unreachable!("prepared as a raster"),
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
                Op::Hexagons(c, r, gap, bevel) => {
                    pattern(hexagons((u, v), (c, r), (gap, bevel), self.seed))
                }
                Op::Herringbone(n, ratio, gap, bevel) => {
                    pattern(herringbone((u, v), n, ratio, (gap, bevel), self.seed))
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
                Op::Shape(kind, bevel) => [shape(u - 0.5, v - 0.5, kind, bevel); 3],
                Op::Scatter(k) => pattern(ready.layouts[k].as_ref().unwrap().at(u, v)),
                Op::Image(_) => {
                    let [r, g, b, alpha] = ready.images[i].as_ref().unwrap().at(u, v);
                    units[i] = [0.2126 * r + 0.7152 * g + 0.0722 * b, 0.0, 0.0, alpha];
                    [r, g, b]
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
                let message = format!(
                    "the result is not a finite number at u={u}, v={v}; divide by max(x, 0.001) where x can be 0"
                );
                return Err(self.error(i, &message));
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
    ready: &Ready,
    roots: &[usize],
    collect: impl Fn(&[Rgb]) -> T + Sync,
) -> Result<Vec<T>, String> {
    let steps = program.plan(roots, ready);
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
                    program.sample((uv(i % size), uv(i / size)), i, steps, ready, &mut state)?;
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

/// Fields kept for the filters of a program, and the memory that these, all scattered pieces and
/// scaled images may occupy at the requested resolution. Nothing is ever returned to the
/// budget, so it also bounds the work for stamps that contain other scatters.
const MAX_FILTER_INPUTS: usize = 16;
const MAX_RASTER_BYTES: usize = 512 * 1024 * 1024;

#[derive(Default)]
struct Budget {
    inputs: usize,
    bytes: usize,
}
impl Budget {
    fn spend(
        &mut self,
        program: &Program,
        node: usize,
        inputs: usize,
        bytes: usize,
    ) -> Result<(), String> {
        self.inputs += inputs;
        self.bytes += bytes;
        if self.inputs > MAX_FILTER_INPUTS || self.bytes > MAX_RASTER_BYTES {
            let message = format!(
                "filters, scattered pieces and images exceed {MAX_FILTER_INPUTS} fields or {} MiB; use fewer of them or lower the resolution",
                MAX_RASTER_BYTES / (1024 * 1024)
            );
            return Err(program.error(node, &message));
        }
        Ok(())
    }
}

/// Rasterize each unique filter input and lay out each scatter once, in graph order, so that
/// filters and scatters can be chained. Ordinary graphs need neither.
fn prepare(
    program: &Program,
    size: usize,
    roots: &[usize],
    budget: &mut Budget,
) -> Result<Ready, String> {
    let mut ready = Ready::new(program);
    let steps = program.plan(roots, &ready);
    // Refuse what is too large before spending time on the first raster.
    // Each field to keep, and the first filter that needs it.
    let mut kept = std::collections::BTreeMap::new();
    let mut calls = std::collections::BTreeSet::new();
    for &Step { node, .. } in &steps {
        match program.nodes[node] {
            Op::Filter(src, filter) => {
                kept.entry(src).or_insert(node);
                if let Filter::SlopeBlur(guide, _) = filter {
                    kept.entry(guide).or_insert(node);
                }
            }
            Op::Transform(..) => {
                kept.entry(node).or_insert(node);
            }
            Op::Scatter(k) if calls.insert(k) => {
                let bytes = Layout::bytes(&program.scatters[k], size);
                budget.spend(program, node, 0, bytes)?;
            }
            _ => {}
        }
    }
    for filter in kept.values() {
        budget.spend(program, *filter, 1, size * size * size_of::<f32>())?;
    }
    for Step { node, .. } in steps {
        if let Op::Scatter(k) = program.nodes[node]
            && ready.layouts[k].is_none()
        {
            ready.layouts[k] = Some(lay_out(program, k, size, &ready, budget)?);
        }
        if let Op::Image(k) = program.nodes[node] {
            let image = scaled(program, node, k, size, &ready, budget)?;
            ready.images[node] = Some(image);
        }
        // A raster may read those of lower nodes, so take them in order as well.
        if kept.contains_key(&node) {
            let field = |node: usize| {
                let data = raster(program, size, &ready, &[node], |values| values[node][0])?;
                Ok::<_, String>(Field { size, data })
            };
            ready.fields[node] = Some(match program.nodes[node] {
                Op::Transform(source, how) => field(source)?.transform(how),
                _ => field(node)?,
            });
        }
    }
    Ok(ready)
}

/// How far the coordinate node `uv` usually moves from one pixel to the next, across and down.
fn footprint(program: &Program, uv: usize, size: usize, ready: &Ready) -> Result<[f32; 2], String> {
    // A few lines of pixels tell enough, unless the image shows in few places.
    const FEW_LINES: usize = 3;
    const MOST_LINES: usize = 16;
    const ENOUGH_STEPS: usize = 100;
    let steps = program.plan(&[uv], ready);
    let mut state = State::new(program);
    let mut at = |x: usize, y: usize| {
        let place = |k: usize| (k as f32 + 0.5) / size as f32;
        program.sample(
            (place(x), place(y)),
            y * size + x,
            &steps,
            ready,
            &mut state,
        )?;
        Ok::<_, String>(state.values[uv])
    };
    // Follow both diagonals, since a coordinate may well be the same along rows or columns.
    let mut found = [[0.0f32; 2]; 2];
    for (rising, found) in found.iter_mut().enumerate() {
        let mut moves = [vec![], vec![]];
        for line in 0..MOST_LINES {
            if line >= FEW_LINES && moves.iter().any(|moves| moves.len() > ENOUGH_STEPS) {
                break;
            }
            let start = ((0.5 + line as f32 * 0.618_034).fract() * size as f32) as usize;
            let mut before = at(start, 0)?;
            for k in 1..=size {
                let y = if rising == 0 { k } else { size - k };
                let here = at((start + k) % size, y % size)?;
                for (axis, moves) in moves.iter_mut().enumerate() {
                    let step = (here[axis] - before[axis]).abs();
                    // Where all pixels of a tile read the same point, the way to the next tile
                    // tells how much of the image each of them stands for.
                    if step > 1e-5 {
                        moves.push(step);
                    }
                }
                before = here;
            }
        }
        *found = moves.map(|mut steps| {
            steps.sort_by(f32::total_cmp);
            steps.get(steps.len() / 2).copied().unwrap_or(0.0)
        });
    }
    let [falling, rising] = found;
    Ok([0, 1].map(|axis| falling[axis].hypot(rising[axis]) / SQRT_2))
}
/// Image `k` at the resolution at which `node` reads it.
fn scaled(
    program: &Program,
    node: usize,
    k: usize,
    size: usize,
    ready: &Ready,
    budget: &mut Budget,
) -> Result<Arc<Image>, String> {
    let image = &program.images[k];
    let [across, down] = match program.uvs[node] {
        None => [1.0 / size as f32; 2],
        Some(uv) => footprint(program, uv, size, ready)?,
    };
    let fit = |texels: usize, step: f32| {
        let wanted = (1.0 / step.max(1e-6)).round() as usize;
        texels.min(wanted.max(1))
    };
    let (width, height) = (fit(image.width, across), fit(image.height, down));
    if (width, height) == (image.width, image.height) {
        return Ok(image.clone());
    }
    let twin = ready
        .images
        .iter()
        .zip(&program.nodes)
        .find_map(|(image, op)| {
            let image = image.as_ref()?;
            let same = matches!(op, Op::Image(other) if *other == k);
            (same && (image.width, image.height) == (width, height)).then_some(image)
        });
    if let Some(twin) = twin {
        return Ok(twin.clone());
    }
    budget.spend(program, node, 0, Image::bytes(width, height))?;
    Ok(Arc::new(image.shrunk(width, height)))
}

/// Draw the stamp in its own square and place the pieces of scatter call `k`.
fn lay_out(
    program: &Program,
    k: usize,
    size: usize,
    ready: &Ready,
    budget: &mut Budget,
) -> Result<Layout, String> {
    let scatter = &program.scatters[k];
    let fine = Sprite::resolution(scatter, size);
    let stamp = prepare(program, fine, &[scatter.stamp], budget)?;
    let samples = raster(program, fine, &stamp, &[scatter.stamp], |values| {
        values[scatter.stamp][0]
    })?;
    let steps = program.plan(&[scatter.chance], ready);
    let mut state = State::new(program);
    let pixel = |t: f32| ((t * size as f32) as usize).min(size - 1);
    Layout::new(
        scatter,
        Sprite::new(&samples, fine),
        size,
        program.seed,
        |x, y| {
            let index = pixel(y) * size + pixel(x);
            program.sample((x, y), index, &steps, ready, &mut state)?;
            Ok(state.values[scatter.chance][0])
        },
    )
}

pub fn bake(program: &Program, size: usize) -> Result<Maps, String> {
    let mut roots = vec![
        program.albedo,
        program.height,
        program.metallic,
        program.roughness,
    ];
    roots.extend(program.ao);
    roots.extend(program.emission.map(|(color, _)| color));
    roots.extend(program.opacity.map(|(mask, _)| mask));
    let ready = prepare(program, size, &roots, &mut Budget::default())?;
    let pixels = raster(program, size, &ready, &roots, |values| {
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
