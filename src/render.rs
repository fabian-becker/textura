mod filters;
mod patterns;
mod scatter;
mod scene;

use crate::graph::{Alpha, Filter, Op, Program, Rgb, arithmetic};
use crate::image::Image;
use crate::size::MAX_SIZE;
use filters::Field;
use patterns::{
    Unit, bricks, cell, cells, fbm, grid, herringbone, hexagons, mix, noise, scratches, shape,
    smooth,
};
use scatter::{Layout, Sprite};
use scene::{Key, Scene, gcd, whole_squares};
use std::{
    collections::HashMap,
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
    fn new(scene: &Scene) -> Self {
        Self {
            values: vec![[0.0; 3]; scene.program.nodes.len()],
            units: vec![[0.0; 6]; scene.program.nodes.len()],
        }
    }
}

/// What the pixels look up instead of computing it: rasterized filter inputs, transformed
/// fields, scattered pieces and images, by node. Filled in graph order.
struct Ready {
    fields: Vec<Option<Field>>,
    layouts: Vec<Option<Arc<Layout>>>,
    images: Vec<Option<Arc<Image>>>,
}
impl Ready {
    fn new(scene: &Scene) -> Self {
        Self {
            fields: scene.program.nodes.iter().map(|_| None).collect(),
            layouts: vec![None; scene.program.nodes.len()],
            images: vec![None; scene.program.nodes.len()],
        }
    }
}

impl Scene<'_> {
    // Trace backwards from just the requested channels. A previously rasterized
    // input becomes a leaf; unrelated generators are skipped on filter passes.
    fn plan(&self, roots: &[usize], ready: &Ready) -> Vec<Step> {
        let fields = &ready.fields;
        let mut needed = vec![false; self.program.nodes.len()];
        // A raster holds values only: a node whose unit is asked for has to run again.
        let mut whole = needed.clone();
        let mut steps = Vec::new();
        for &root in roots {
            needed[root] = true
        }
        for (i, mut node) in self.program.nodes.iter().copied().enumerate().rev() {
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
                Op::Scatter(k) if ready.layouts[i].is_none() => {
                    needed[self.program.scatters[k].chance] = true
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
            if let Some(uv) = self.program.uvs[i] {
                needed[uv] = true
            }
        }
        steps.reverse();
        steps
    }
    /// Rough time that these steps take at one pixel. The unit is the slowest filter, about half
    /// a microsecond.
    fn effort(&self, steps: &[Step]) -> f64 {
        let effort = |step: &Step| {
            // Cells that lie askew on their tile take longer to find.
            let askew = !self.meshes[step.node].upright();
            let find = if askew { 2.0 } else { 1.0 };
            match self.program.nodes[step.node] {
                _ if step.cached => 0.0,
                Op::Number(_) | Op::Color(_) => 0.0,
                Op::Filter(..) => 1.0,
                Op::Cells(..) => 0.5 * find,
                Op::Fbm(_, octaves) => 0.05 * octaves as f64 * find,
                Op::Scatter(k) => {
                    let scatter = &self.program.scatters[k];
                    0.1 + 0.02 * scatter.layers as f64 + 0.2 * scatter.cover() as f64
                }
                Op::Binary(..)
                | Op::Map(..)
                | Op::Zip(..)
                | Op::Mix(..)
                | Op::Smooth(..)
                | Op::Clamp(_)
                | Op::Abs(_)
                | Op::Min(..)
                | Op::Max(..)
                | Op::Threshold(..)
                | Op::Ramp(..)
                | Op::Unit(..)
                | Op::Transform(..)
                | Op::Directional(..)
                | Op::Scratches(..)
                | Op::Bricks(..)
                | Op::Grid(..)
                | Op::Hexagons(..)
                | Op::Herringbone(..)
                | Op::Wave(..)
                | Op::Checker(..)
                | Op::Dots(..)
                | Op::Shape(..)
                | Op::Image(_)
                | Op::Warp(..)
                | Op::Rotate(..)
                | Op::At(..) => 0.1 * find,
            }
        };
        0.1 + steps.iter().map(effort).sum::<f64>()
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
        let seed = self.program.seed;
        let wrap = |x: f32| x.rem_euclid(1.0);
        let (u, v) = (wrap(u), wrap(v));
        for &Step { node: i, cached } in steps {
            if let Some(field) = fields[i].as_ref().filter(|_| cached) {
                values[i] = [field.data[index]; 3];
                continue;
            }
            let (node, mesh) = (self.program.nodes[i], &self.meshes[i]);
            let moved = self.program.uvs[i];
            let (u, v) = moved.map_or((u, v), |uv| (values[uv][0], values[uv][1]));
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
                Op::Directional(..) => [noise(mesh.point((u, v)), mesh, seed); 3],
                Op::Scratches(_, width, angle) => [scratches((u, v), mesh, width, angle, seed); 3],
                Op::Filter(source, filter) => {
                    [fields[source]
                        .as_ref()
                        .unwrap()
                        .filter(index, filter, fields); 3]
                }
                Op::Transform(..) => unreachable!("prepared as a raster"),
                Op::Fbm(_, octaves) => [fbm((u, v), mesh, octaves, seed); 3],
                Op::Bricks(_, _, gap, bevel) => pattern(bricks((u, v), mesh, (gap, bevel), seed)),
                Op::Grid(_, _, gap, bevel) => pattern(grid((u, v), mesh, (gap, bevel), seed)),
                Op::Hexagons(_, gap, bevel) => pattern(hexagons((u, v), mesh, (gap, bevel), seed)),
                Op::Herringbone(_, ratio, gap, bevel) => {
                    pattern(herringbone((u, v), mesh, ratio, (gap, bevel), seed))
                }
                Op::Unit(a, part) => [units[a][part as usize]; 3],
                Op::Wave(_, _, p) => {
                    [0.5 + 0.5 * (TAU * (mesh.point((u, v)).0 + values[p][0])).sin(); 3]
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
                Op::Checker(..) => {
                    let (x, y) = mesh.point((u, v));
                    [((cell(x).0 + cell(y).0) & 1) as f32; 3]
                }
                Op::Dots(_, _, r, f) => {
                    let (x, y) = mesh.point((u, v));
                    let (dx, dy) = (cell(x).1 - 0.5, cell(y).1 - 0.5);
                    [smooth((r - (dx * dx + dy * dy).sqrt()) / f); 3]
                }
                Op::Shape(kind, bevel) => {
                    let (x, y) = mesh.point((u, v));
                    let [a, b] = mesh.size;
                    let (x, y) = ((cell(x).1 - 0.5) * a, (cell(y).1 - 0.5) * b);
                    [shape(x, y, kind, bevel); 3]
                }
                Op::Scatter(_) => pattern(ready.layouts[i].as_ref().unwrap().at(u, v)),
                Op::Image(_) => {
                    let (u, v) = mesh.point((u, v));
                    let [r, g, b, alpha] = ready.images[i].as_ref().unwrap().at(u, v);
                    let gray = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    units[i] = [gray, 0.0, 0.0, alpha, 0.0, 0.0];
                    [r, g, b]
                }
                Op::Cells(_, warp) => {
                    let step = warp.map(|(dx, dy)| (values[dx][0], values[dy][0]));
                    let (du, dv) = self.tiles[i].step(step.unwrap_or_default());
                    pattern(cells((u + du, v + dv), mesh, seed))
                }
                Op::Ramp(a, b, x, lo, hi) => {
                    let t = ((values[x][0] - lo) / (hi - lo)).clamp(0.0, 1.0);
                    std::array::from_fn(|k| mix(values[a][k], values[b][k], t))
                }
                Op::Warp(dx, dy) => {
                    let (du, dv) = self.tiles[i].step((values[dx][0], values[dy][0]));
                    [u + du, v + dv, 0.0].map(wrap)
                }
                Op::Rotate(..) => {
                    let (x, y) = mesh.point((u, v));
                    [x, y, 0.0].map(wrap)
                }
                Op::At(x, y) => [values[x][0] + 0.5, values[y][0] + 0.5, 0.0].map(wrap),
            };
            if !val.iter().all(|n| n.is_finite()) {
                let message = format!(
                    "the result is not a finite number at u={u}, v={v}; divide by max(x, 0.001) where x can be 0"
                );
                return Err(self.program.error(i, &message));
            }
            values[i] = val;
        }
        Ok(())
    }
}
impl Program {
    /// The nodes that the maps show.
    fn roots(&self) -> Vec<usize> {
        let mut roots = vec![self.albedo, self.height, self.metallic, self.roughness];
        roots.extend(self.ao);
        roots.extend(self.emission.map(|(color, _)| color));
        roots.extend(self.opacity.map(|(mask, _)| mask));
        roots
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
/// How a normal map stores this normal.
pub fn normal_rgb(n: Rgb) -> [u8; 3] {
    n.map(|v| byte(v * 0.5 + 0.5))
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
    pub width: usize,
    pub height: usize,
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
        let (width, height) = (self.width, self.height);
        let (x, y) = (i % width, i / width);
        let h = |x: usize, y: usize| self.pixels[(y % height) * width + x % width].height as f32;
        // Pixels are square, so both directions share one scale.
        let scale = self.strength * width.min(height) as f32 / (2.0 * 65535.0);
        unit([
            (h(x + width - 1, y) - h(x + 1, y)) * scale,
            (h(x, y + 1) - h(x, y + height - 1)) * scale,
            1.0,
        ])
    }
}
/// Evaluate `roots` at every pixel. The rehearsal only adds up what that takes, for `node`.
fn raster<T: Default + Clone + Send>(
    scene: &Scene,
    ready: &Ready,
    roots: &[usize],
    (budget, node): (&mut Budget, usize),
    collect: impl Fn(&[Rgb]) -> T + Sync,
) -> Result<Vec<T>, String> {
    let (width, height) = (scene.width, scene.height);
    let steps = scene.plan(roots, ready);
    budget.work(scene, node, width * height, scene.effort(&steps))?;
    if budget.rehearsal {
        return Ok(vec![]);
    }
    let steps = steps.as_slice();
    let collect = &collect;
    let mut pixels = vec![T::default(); width * height];
    let workers = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(height);
    let chunk = height.div_ceil(workers) * width;
    thread::scope(|scope| {
        let mut jobs = Vec::new();
        for (part, block) in pixels.chunks_mut(chunk).enumerate() {
            jobs.push(scope.spawn(move || -> Result<(), String> {
                let mut state = State::new(scene);
                for (offset, pixel) in block.iter_mut().enumerate() {
                    let i = part * chunk + offset;
                    let place = scene.place(i % width, i / width);
                    scene.sample(place, i, steps, ready, &mut state)?;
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
/// budget.
const MAX_FILTER_INPUTS: usize = 16;
const MAX_RASTER_BYTES: usize = 512 * 1024 * 1024;
/// Time for each pixel of the map, in units of the slowest filter: enough for 512 of them in
/// every filter input and in the maps. That was all that 1.2.0 accepted. The graphs of large
/// stamps and of the chances of many pieces could take far longer.
const MAX_EFFORT: usize = 512 * (MAX_FILTER_INPUTS + 1);
/// Smaller maps may take as long as one with this many pixels.
const FEWEST_PIXELS: usize = 64 * 64;

/// What a program has used so far, for the map and for all stamps in it.
#[derive(Default)]
struct Budget {
    inputs: usize,
    bytes: usize,
    effort: f64,
    /// Width and height of the map. Its pixels measure the effort.
    map: [usize; 2],
    /// Nothing is drawn, only added up.
    rehearsal: bool,
    /// The program was refused because a pattern does not fit the shape of the map.
    misfit: bool,
    /// All pieces so far. Without sharing them, every copy of a scatter would have its own, and
    /// scatters inside stamps would be laid out exponentially often.
    layouts: HashMap<Key, Arc<Layout>>,
}
impl Budget {
    fn keep(
        &mut self,
        scene: &Scene,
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
            return Err(scene.program.error(node, &message));
        }
        Ok(())
    }
    /// `effort` at each of `points`.
    fn work(
        &mut self,
        scene: &Scene,
        node: usize,
        points: usize,
        effort: f64,
    ) -> Result<(), String> {
        self.effort += points as f64 * effort;
        let [width, height] = self.map;
        if self.effort > (MAX_EFFORT * (width * height).max(FEWEST_PIXELS)) as f64 {
            let message = "this takes too long to draw. Every stamp, chance, filter input and moved image evaluates all that it is made of once more: make them of fewer nodes, or use fewer or smaller pieces";
            return Err(scene.program.error(node, message));
        }
        Ok(())
    }
}

/// Rasterize each unique filter input and lay out each scatter once, in graph order, so that
/// filters and scatters can be chained. Ordinary graphs need neither.
fn prepare(scene: &Scene, roots: &[usize], budget: &mut Budget) -> Result<Ready, String> {
    let mut ready = Ready::new(scene);
    for (node, op) in scene.program.nodes.iter().enumerate() {
        if let Op::Scatter(k) = *op {
            ready.layouts[node] = budget.layouts.get(&scene.key(node, k)).cloned();
        }
    }
    let steps = scene.plan(roots, &ready);
    if let Some(step) = steps.iter().find(|step| scene.misfits[step.node]) {
        budget.misfit = true;
        let [width, height] = budget.map;
        let message = format!(
            "this pattern cannot tile a map of {width}x{height} without being stretched; try other counts or directions"
        );
        return Err(scene.program.error(step.node, &message));
    }
    // Each field to keep, and the first filter that needs it.
    let mut kept = std::collections::BTreeMap::new();
    for &Step { node, .. } in &steps {
        match scene.program.nodes[node] {
            Op::Filter(src, filter) => {
                kept.entry(src).or_insert(node);
                if let Filter::SlopeBlur(guide, _) = filter {
                    kept.entry(guide).or_insert(node);
                }
            }
            Op::Transform(..) => {
                kept.entry(node).or_insert(node);
            }
            _ => {}
        }
    }
    for Step { node, .. } in steps {
        match scene.program.nodes[node] {
            Op::Scatter(k) if ready.layouts[node].is_none() => {
                ready.layouts[node] = Some(lay_out(scene, node, k, &ready, budget)?);
            }
            Op::Image(k) => {
                let image = scaled(scene, node, k, &ready, budget)?;
                ready.images[node] = Some(image);
            }
            _ => {}
        }
        // A raster may read those of lower nodes, so take them in order as well.
        if let Some(&filter) = kept.get(&node) {
            let (width, height) = (scene.width, scene.height);
            budget.keep(scene, filter, 1, width * height * size_of::<f32>())?;
            let (source, transform) = match scene.program.nodes[node] {
                Op::Transform(source, how) => (source, Some(how)),
                _ => (node, None),
            };
            let collect = |values: &[Rgb]| values[source][0];
            let data = raster(scene, &ready, &[source], (budget, filter), collect)?;
            let field = Field {
                width,
                height,
                unit: scene.unit as f32 / scene.tile.scale().0,
                data,
            };
            if transform.is_some() {
                budget.work(scene, filter, width * height, 0.25)?;
            }
            ready.fields[node] = Some(match transform {
                Some(how) if !budget.rehearsal => field.transform(how),
                _ => field,
            });
        }
    }
    Ok(ready)
}

/// How far image `node` usually moves from one pixel to the next where coordinate node `uv` puts
/// it, across and down the picture. The rehearsal only adds up what that takes.
fn footprint(
    scene: &Scene,
    uv: usize,
    ready: &Ready,
    (budget, node): (&mut Budget, usize),
) -> Result<[f32; 2], String> {
    // A few lines of pixels tell enough, unless the image shows in few places.
    const FEW_LINES: usize = 3;
    const MOST_LINES: usize = 16;
    const ENOUGH_STEPS: usize = 100;
    let (width, height) = (scene.width, scene.height);
    let steps = scene.plan(&[uv], ready);
    // Two directions, followed by one thread.
    let points = 2 * MOST_LINES * width.max(height);
    budget.work(scene, node, points, scene.effort(&steps) * 4.0)?;
    if budget.rehearsal {
        return Ok([0.0; 2]);
    }
    let mut state = State::new(scene);
    let mut at = |x: usize, y: usize| {
        let (x, y) = (x % width, y % height);
        scene.sample(scene.place(x, y), y * width + x, &steps, ready, &mut state)?;
        let [u, v, _] = state.values[uv];
        let (x, y) = scene.meshes[node].point((u, v));
        Ok::<_, String>([x, y])
    };
    // Follow both diagonals, since a coordinate may well be the same along rows or columns.
    let mut found = [[0.0f32; 2]; 2];
    for (rising, found) in found.iter_mut().enumerate() {
        let mut moves = [vec![], vec![]];
        for line in 0..MOST_LINES {
            if line >= FEW_LINES && moves.iter().any(|moves| moves.len() > ENOUGH_STEPS) {
                break;
            }
            let start = ((0.5 + line as f32 * 0.618_034).fract() * width as f32) as usize;
            let mut before = at(start, 0)?;
            for k in 1..=width.max(height) {
                let y = if rising == 0 { k } else { height - k % height };
                let here = at(start + k, y)?;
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
    scene: &Scene,
    node: usize,
    k: usize,
    ready: &Ready,
    budget: &mut Budget,
) -> Result<Arc<Image>, String> {
    let image = &scene.program.images[k];
    let [across, down] = match scene.program.uvs[node] {
        None => {
            let (width, height) = (1.0 / scene.width as f32, 1.0 / scene.height as f32);
            let right = scene.meshes[node].point((width, 0.0));
            let below = scene.meshes[node].point((0.0, height));
            [right.0.hypot(below.0), right.1.hypot(below.1)]
        }
        Some(uv) => footprint(scene, uv, ready, (budget, node))?,
    };
    if budget.rehearsal {
        return Ok(image.clone());
    }
    let fit = |texels: usize, step: f32| {
        let wanted = (1.0 / step.max(1e-6)).round() as usize;
        texels.min(wanted.max(1))
    };
    let (width, height) = (fit(image.width, across), fit(image.height, down));
    if (width, height) == (image.width, image.height) {
        return Ok(image.clone());
    }
    let twin = ready.images.iter().zip(&scene.program.nodes);
    let twin = twin.filter_map(|(image, op)| {
        let same = matches!(op, Op::Image(other) if *other == k);
        image.as_ref().filter(|_| same)
    });
    let mut twin = twin.filter(|image| (image.width, image.height) == (width, height));
    if let Some(twin) = twin.next() {
        return Ok(twin.clone());
    }
    budget.keep(scene, node, 0, Image::bytes(width, height))?;
    Ok(Arc::new(image.shrunk(width, height)))
}

/// Draw the stamp in its own square and place the pieces of scatter call `k` on the tile of
/// `node`.
fn lay_out(
    scene: &Scene,
    node: usize,
    k: usize,
    ready: &Ready,
    budget: &mut Budget,
) -> Result<Arc<Layout>, String> {
    let key = scene.key(node, k);
    // A copy or a stamp may have needed it in the meantime.
    if let Some(layout) = budget.layouts.get(&key) {
        return Ok(layout.clone());
    }
    let (program, unit) = (scene.program, scene.unit);
    let (tile, mesh) = (scene.tiles[node], scene.meshes[node]);
    let scatter = &program.scatters[k];
    budget.keep(scene, node, 0, Layout::bytes(scatter, tile, &mesh, unit))?;
    let fine = Sprite::resolution(scatter, unit);
    let square = Scene::new(program, fine, fine);
    let stamp = prepare(&square, &[scatter.stamp], budget)?;
    let collect = |values: &[Rgb]| values[scatter.stamp][0];
    let samples = raster(&square, &stamp, &[scatter.stamp], (budget, node), collect)?;

    // The chance lies on the same tile as the pieces, which need not be the whole map.
    let other = Scene::on(program, tile, unit);
    let other_ready;
    let (scene, ready) = if tile == scene.tile {
        (scene, ready)
    } else {
        other_ready = prepare(&other, &[scatter.chance], budget)?;
        (&other, &other_ready)
    };
    let steps = scene.plan(&[scatter.chance], ready);
    // One thread places the pieces, which takes about as long as a filter for each.
    let pieces = Layout::pieces(scatter, &mesh);
    budget.work(scene, node, pieces, (1.0 + scene.effort(&steps)) * 4.0)?;
    let layout = if budget.rehearsal {
        Layout::default()
    } else {
        let mut state = State::new(scene);
        let pixel = |t: f32, pixels: usize| ((t * pixels as f32) as usize).min(pixels - 1);
        let chance = |x, y| {
            let index = pixel(y, scene.height) * scene.width + pixel(x, scene.width);
            scene.sample((x, y), index, &steps, ready, &mut state)?;
            Ok(state.values[scatter.chance][0])
        };
        let sprite = Sprite::new(&samples, fine);
        Layout::new(scatter, sprite, (tile, &mesh), unit, program.seed, chance)?
    };
    let layout = Arc::new(layout);
    budget.layouts.insert(key, layout.clone());
    Ok(layout)
}

/// Add up what `roots` take on a map, so that a greedy program is refused before anything is
/// drawn. Where a pattern does not fit the map, name a size that works: one that was tried.
fn rehearse(program: &Program, roots: &[usize], map: [usize; 2]) -> Result<(), String> {
    let attempt = |map: [usize; 2]| {
        let scene = Scene::new(program, map[0], map[1]);
        let mut budget = Budget {
            map,
            rehearsal: true,
            ..Budget::default()
        };
        let sum = prepare(&scene, roots, &mut budget)
            .and_then(|ready| raster(&scene, &ready, roots, (&mut budget, roots[0]), |_| ()));
        sum.map_err(|error| (error, budget.misfit))
    };
    let Err((error, misfit)) = attempt(map) else {
        return Ok(());
    };
    let mut sizes = whole_squares(map).into_iter().filter(|_| misfit);
    Err(match sizes.find(|&size| attempt(size).is_ok()) {
        Some([width, height]) => format!("{error}, or use {width}x{height}"),
        None => error,
    })
}

/// For a program that fits a map of this size: a warning if it is refused on larger ones, which
/// names the largest that works. Only sizes of exactly the same shape are tried, and nothing is
/// drawn.
pub fn limit(program: &Program, width: usize, height: usize) -> Option<String> {
    let roots = program.roots();
    let unit = gcd(width as i64, height as i64) as usize;
    let shape = [width / unit, height / unit];
    let map = |unit: usize| shape.map(|side| side * unit);
    let refused = |unit: usize| rehearse(program, &roots, map(unit)).err();
    let (mut fits, mut fails) = (unit, MAX_SIZE / shape[0].max(shape[1]));
    let mut error = refused(fails)?;
    while fails - fits > 1 {
        let middle = (fits + fails) / 2;
        match refused(middle) {
            Some(reason) => (fails, error) = (middle, reason),
            None => fits = middle,
        }
    }
    let [width, height] = map(fits);
    Some(format!(
        "the largest size that works is {width}x{height}. Above it, {error}"
    ))
}

pub fn bake(program: &Program, width: usize, height: usize) -> Result<Maps, String> {
    let roots = program.roots();
    let map = [width, height];
    rehearse(program, &roots, map)?;
    let scene = Scene::new(program, width, height);
    let mut budget = Budget {
        map,
        ..Budget::default()
    };
    let ready = prepare(&scene, &roots, &mut budget)?;
    let collect = |values: &[Rgb]| program.pixel(values);
    let pixels = raster(
        &scene,
        &ready,
        &roots,
        (&mut budget, program.albedo),
        collect,
    )?;
    Ok(Maps {
        width,
        height,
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
