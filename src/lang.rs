//! Compile to a flat, topologically ordered graph. No host code or I/O in the language.
use crate::{
    image::Image,
    source::{Asset, Files, Place, Source, tokens},
};
use std::{collections::HashMap, ops::Range, sync::Arc};

pub type Rgb = [f32; 3];
type Id = usize;
type Result<T> = std::result::Result<T, String>;
const MAX_OPS: usize = 1024;
/// Parentheses, layers and function calls within each other.
const MAX_DEPTH: u8 = 100;
/// Tokens read again for all function calls together. Calls that add no nodes are cheap, but
/// functions that call others twice double their number with each level.
const MAX_REPLAY: usize = 200_000;

#[derive(Clone, Copy)]
pub enum Op {
    Number(f32),
    Color(Rgb),
    Binary(char, Id, Id),
    Fbm(i32, u32),
    Directional(i32, i32),
    Scratches(i32, f32, f32),
    Filter(Id, Filter),
    Transform(Id, Transform),
    Bricks(i32, i32, f32, f32),
    Grid(i32, i32, f32, f32),
    /// Columns and rows, then gap and bevel.
    Hexagons(i32, i32, f32, f32),
    /// Repeats across the tile and the length of a plank in widths, then gap and bevel.
    Herringbone(i32, i32, f32, f32),
    /// Property of the brick, tile or cell that a pattern node has at this point.
    Unit(Id, Part),
    Wave(i32, i32, Id),
    Mix(Id, Id, Id),
    Smooth(f32, f32, Id),
    Clamp(Id),
    Abs(Id),
    Min(Id, Id),
    Max(Id, Id),
    /// Component-wise functions that are defined for every finite input.
    Map(fn(f32) -> f32, Id),
    Zip(fn(f32, f32) -> f32, Id, Id),
    Threshold(Id, Id),
    Checker(i32, i32),
    Dots(i32, i32, f32, f32),
    /// One shape in the middle of the tile, and its bevel.
    Shape(Shape, f32),
    /// Index into `Program::scatters`.
    Scatter(usize),
    /// Index into `Program::images`.
    Image(usize),
    Cells(i32, Option<(Id, Id)>),
    /// One ramp segment: the segments before it, the next stop, x and both positions.
    Ramp(Id, Id, Id, f32, f32),
    // Coordinate nodes hold a wrapped (u, v) for the generators that name them in `uvs`.
    Warp(Id, Id),
    Rotate(i32, i32),
    At(Id, Id),
}

impl Op {
    pub fn each_input(&mut self, mut f: impl FnMut(&mut Id)) {
        match self {
            Op::Number(_)
            | Op::Color(_)
            | Op::Fbm(..)
            | Op::Directional(..)
            | Op::Scratches(..)
            | Op::Bricks(..)
            | Op::Grid(..)
            | Op::Hexagons(..)
            | Op::Herringbone(..)
            | Op::Checker(..)
            | Op::Dots(..)
            | Op::Shape(..)
            | Op::Scatter(_)
            | Op::Image(_)
            | Op::Cells(_, None)
            | Op::Rotate(..) => {}
            Op::Wave(_, _, a)
            | Op::Smooth(_, _, a)
            | Op::Clamp(a)
            | Op::Abs(a)
            | Op::Map(_, a)
            | Op::Transform(a, _)
            | Op::Unit(a, _) => f(a),
            Op::Filter(a, filter) => {
                f(a);
                if let Filter::SlopeBlur(guide, _) = filter {
                    f(guide)
                }
            }
            Op::Binary(_, a, b)
            | Op::Min(a, b)
            | Op::Max(a, b)
            | Op::Threshold(a, b)
            | Op::Zip(_, a, b)
            | Op::Cells(_, Some((a, b)))
            | Op::Warp(a, b)
            | Op::At(a, b) => {
                f(a);
                f(b)
            }
            Op::Mix(a, b, t) | Op::Ramp(a, b, t, _, _) => {
                f(a);
                f(b);
                f(t)
            }
        }
    }
    /// True for nodes that read the UV position themselves, not just through inputs.
    fn reads_uv(&self) -> bool {
        matches!(
            self,
            Op::Fbm(..)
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
                | Op::Scatter(_)
                | Op::Image(_)
                | Op::Cells(..)
                | Op::Warp(..)
                | Op::Rotate(..)
        )
    }
}

#[derive(Clone, Copy)]
pub enum Filter {
    Erode(f32),
    Curvature(f32),
    Occlusion(f32, f32),
    SlopeBlur(Id, f32),
}

/// Filters that are computed for the whole field at once.
#[derive(Clone, Copy)]
pub enum Transform {
    Blur(f32),
    /// To the nearest point where the field is at least 0.5.
    Distance,
}

/// Index into the four numbers that patterns keep about a unit, and images about a point.
#[derive(Clone, Copy)]
pub enum Part {
    /// Random value of the unit. Image: brightness.
    Id,
    X,
    Y,
    /// Voronoi: distance to the site. Scatter: how much of this point is covered. Image: alpha.
    Extra,
}

#[derive(Clone, Copy)]
pub enum Shape {
    Disc(f32),
    Box(f32, f32),
    Polygon(i32, f32),
    Leaf(f32),
}

/// Copies of a stamp on n×n jittered cells per layer. Neither field is an ordinary input:
/// the stamp is drawn in its own square and the chance is read at the center of each piece.
#[derive(Clone, Copy)]
pub struct Scatter {
    pub stamp: Id,
    pub n: i32,
    /// Ranges a random value is drawn from: width in cells, degrees and relief.
    pub size: (f32, f32),
    pub turn: (f32, f32),
    pub value: (f32, f32),
    pub jitter: f32,
    pub chance: Id,
    pub layers: i32,
    /// Share of the relief that is the order in the pile; at 0 the highest point wins.
    pub stack: f32,
    pub seed: u32,
}
impl Scatter {
    /// How many pieces lie over a point on average, counting empty parts of the stamps.
    pub fn cover(&self) -> f32 {
        self.layers as f32 * self.size.1 * self.size.1
    }
}
/// Scatter calls per program. Each draws its own stamp and table of pieces.
const MAX_SCATTERS: usize = 16;
/// Limits for the cover of one call and of all scatter nodes together: a pixel looks at every
/// piece over it, once for each node.
const MAX_COVER: f32 = 64.0;
const MAX_TOTAL_COVER: f32 = 256.0;

/// The functions below define what would otherwise be NaN or infinite, so that a program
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
/// Columns and rows of hexagons for about `n` across the tile. Rows are even, as every other
/// one is shifted, so few counts are close to regular: 5x6, 7x8, 9x10, 10x12, 12x14 and on.
fn hexagon_counts(n: i32) -> (i32, i32) {
    const MAX_STRETCH: f32 = 0.04;
    let rows = |columns: i32| (columns as f32 / 3f32.sqrt()).round() * 2.0;
    let stretch = |columns: i32| rows(columns) * 0.75f32.sqrt() / columns as f32 - 1.0;
    let columns = (0..)
        .flat_map(|step| [n - step, n + step])
        .find(|&columns| columns > 0 && stretch(columns).abs() < MAX_STRETCH)
        .unwrap();
    (columns, rows(columns) as i32)
}
pub fn arithmetic(op: char, l: f32, r: f32) -> f32 {
    match op {
        '+' => l + r,
        '-' => l - r,
        '*' => l * r,
        '/' => l / r,
        _ => unreachable!(),
    }
}

// Surfaces lower to ordinary channel nodes; they don't allocate intermediate images.
#[derive(Clone, Copy)]
struct Surface {
    albedo: Id,
    height: Id,
    roughness: Id,
    metallic: Id,
    // Left out unless a program asks for them, and so are their maps.
    emission: Option<Id>,
    opacity: Option<Id>,
}
/// What an absent optional channel stands for when it is read or mixed with a present one.
const NO_EMISSION: Op = Op::Color([0.0; 3]);
const OPAQUE: Op = Op::Number(1.0);

/// How engines use the alpha channel that comes with an opacity map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Alpha {
    Blend,
    /// Hard edge: opaque from this opacity upwards, invisible below it.
    Cutout(f32),
}

pub struct Program {
    pub nodes: Vec<Op>,
    /// Coordinate node each node samples at. None is the pixel's own UV.
    pub uvs: Vec<Option<Id>>,
    /// Origin of each node, for errors that only show up while rendering.
    places: Vec<Place>,
    /// The program with everything it includes.
    pub source: Source,
    pub scatters: Vec<Scatter>,
    pub images: Vec<Arc<Image>>,
    pub seed: u32,
    pub albedo: Id,
    pub height: Id,
    pub roughness: Id,
    pub metallic: Id,
    pub strength: f32,
    pub ao: Option<Id>,
    /// Color and the brightness engines multiply it by.
    pub emission: Option<(Id, f32)>,
    pub opacity: Option<(Id, Alpha)>,
    /// Engine material color multiplied into the preview only, never into the maps.
    pub preview_tint: Option<Rgb>,
}

impl Program {
    /// An error message that names the line of a node.
    pub fn error(&self, node: Id, message: &str) -> String {
        format!("{}: {message}", self.source.describe(self.places[node]))
    }
}

/// The `pbr` settings that are not surface channels.
#[derive(Default)]
struct Finish {
    strength: Option<f32>,
    ao: Option<Id>,
    preview_tint: Option<Rgb>,
    emission_strength: Option<f32>,
    cutout: Option<f32>,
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

#[derive(Clone, Copy)]
enum Value {
    Field(Id),
    Surface(Surface),
}
/// A function is kept as tokens and read again with other arguments on each call.
struct Function<'a> {
    params: Vec<&'a str>,
    body: Range<usize>,
    /// How many names were defined before. The body sees these and no later ones, so
    /// functions cannot call themselves.
    seen: usize,
}
/// A function call that is being expanded.
struct Call<'a> {
    names: HashMap<&'a str, Value>,
    seen: usize,
    line: usize,
}
struct Parser<'a> {
    tokens: Vec<(&'a str, usize)>,
    pos: usize,
    /// Each global with the number of names defined before it.
    names: HashMap<&'a str, (usize, Value)>,
    functions: HashMap<&'a str, Function<'a>>,
    defined: usize,
    calls: Vec<Call<'a>>,
    replayed: usize,
    nodes: Vec<Op>,
    uvs: Vec<Option<Id>>,
    places: Vec<Place>,
    colors: Vec<bool>,
    /// Result of the nodes that are math on constants, so that it can be a count or a setting.
    /// The graph keeps the math itself, so only a map that needs it asks for a finite result.
    constants: Vec<Option<f32>>,
    scatters: Vec<Scatter>,
    /// Cover of all scatter nodes so far.
    cover: f32,
    assets: &'a [Asset],
    images: Vec<Arc<Image>>,
    /// Asset and blending of each image.
    loaded: Vec<(usize, Option<f32>)>,
}

pub fn compile(src: &str, files: &dyn Files) -> Result<Program> {
    let source = Source::link(src, files)?;
    let mut words = Vec::new();
    for (i, line) in source.text.lines().enumerate() {
        for token in tokens(line) {
            let place = Place {
                line: i + 1,
                call: None,
            };
            let (_, word) = token.map_err(|e| format!("{}: {e}", source.describe(place)))?;
            words.push((word, i + 1));
        }
    }
    words.push(("", source.text.lines().count().max(1)));
    let mut p = Parser {
        tokens: words,
        pos: 0,
        names: HashMap::new(),
        functions: HashMap::new(),
        defined: 0,
        calls: vec![],
        replayed: 0,
        nodes: vec![],
        uvs: vec![],
        places: vec![],
        colors: vec![],
        constants: vec![],
        scatters: vec![],
        cover: 0.0,
        assets: &source.assets,
        images: vec![],
        loaded: vec![],
    };
    let result = p.program();
    let place = p.place();
    match result {
        Ok(program) => Ok(Program { source, ..program }),
        Err(message) => Err(format!("{}: {message}", source.describe(place))),
    }
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &'a str {
        self.tokens[self.pos].0
    }
    fn next(&self) -> &'a str {
        self.tokens.get(self.pos + 1).map_or("", |t| t.0)
    }
    /// Line of the token read last.
    fn line(&self) -> usize {
        self.tokens[self.pos.saturating_sub(1)].1
    }
    fn place(&self) -> Place {
        Place {
            line: self.line(),
            call: self.calls.first().map(|call| call.line),
        }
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
    /// After an argument: true at a comma, false at the closing parenthesis.
    fn another(&mut self) -> Result<bool> {
        if self.eat(")") {
            return Ok(false);
        }
        self.expect(",").map(|()| true)
    }
    fn push(&mut self, op: Op) -> Result<Id> {
        self.push_at(op, None)
    }
    fn push_at(&mut self, op: Op, uv: Option<Id>) -> Result<Id> {
        if self.nodes.len() >= MAX_OPS {
            return Err(format!("limit of {MAX_OPS} operations exceeded"));
        }
        if let Op::Scatter(k) = op {
            self.cover += self.scatters[k].cover();
            if self.cover > MAX_TOTAL_COVER {
                return Err(format!(
                    "the scatters up to here pile up {} pieces per point; keep the sum of layers * \
                     size * size at most {MAX_TOTAL_COVER}, counting every warp, rotate and at() \
                     of a scatter again",
                    self.cover
                ));
            }
        }
        let color = match op {
            Op::Color(_) | Op::Image(_) => true,
            Op::Binary(_, a, b)
            | Op::Mix(a, b, _)
            | Op::Ramp(a, b, ..)
            | Op::Min(a, b)
            | Op::Max(a, b)
            | Op::Zip(_, a, b) => self.colors[a] || self.colors[b],
            Op::Clamp(a) | Op::Abs(a) | Op::Map(_, a) => self.colors[a],
            _ => false,
        };
        self.nodes.push(op);
        self.uvs.push(uv);
        self.places.push(self.place());
        self.colors.push(color);
        self.constants.push(self.compute(op));
        Ok(self.nodes.len() - 1)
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
            _ => None,
        }
    }
    /// `src` evaluated at the coordinates of node `uv`. Copies the nodes that depend on
    /// position and shares the rest, so MAX_OPS also bounds nested warps.
    fn resample(&mut self, src: Id, uv: Id) -> Result<Id> {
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
            let mut changed = op.reads_uv();
            let at = changed.then(|| self.uvs[i].map_or(uv, |at| moved[at]));
            op.each_input(|a| {
                changed |= moved[*a] != *a;
                *a = moved[*a]
            });
            if changed {
                moved[i] = self.push_at(op, at)?;
            }
        }
        Ok(moved[src])
    }
    fn scalar(&self, i: Id) -> Result<Id> {
        if self.colors[i] {
            Err("expected a scalar field, not a color".into())
        } else {
            Ok(i)
        }
    }
    fn constant(&self, i: Id) -> Result<f32> {
        match self.constants[i] {
            Some(n) if n.is_finite() => Ok(n),
            Some(_) => Err("this constant math has no finite value".into()),
            None => Err("expected a numeric constant".into()),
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
    fn program(&mut self) -> Result<Program> {
        let mut seed = None;
        while !self.eat("pbr") {
            match (self.peek(), self.next()) {
                ("", _) => return Err("missing final pbr(...)".into()),
                ("seed", "=") if seed.is_none() => {
                    self.pos += 2;
                    let n = self.take()?.parse();
                    seed = Some(n.map_err(|_| "seed must be an unsigned 32-bit integer")?);
                }
                ("fn", next) if next != "=" => self.function()?,
                _ => self.assignment(0)?,
            }
        }
        self.expect("(")?;
        let (surface, finish) = self.channels(true, 0)?;
        if !self.peek().is_empty() {
            return Err("unexpected content after pbr(...)".into());
        }
        let strength = finish.strength.unwrap_or(0.01);
        if !(0.0..=1.0).contains(&strength) {
            return Err("strength must be 0..1".into());
        }
        let Surface {
            albedo,
            height,
            roughness,
            metallic,
            emission,
            opacity,
        } = surface;
        if finish.emission_strength.is_some() && emission.is_none() {
            return Err("emission_strength needs an emission=... channel".into());
        }
        if finish.cutout.is_some() && opacity.is_none() {
            return Err("cutout needs an opacity=... channel".into());
        }
        Ok(Program {
            nodes: std::mem::take(&mut self.nodes),
            uvs: std::mem::take(&mut self.uvs),
            places: std::mem::take(&mut self.places),
            source: Source::default(),
            scatters: std::mem::take(&mut self.scatters),
            images: std::mem::take(&mut self.images),
            seed: seed.unwrap_or(0),
            albedo,
            height,
            roughness,
            metallic,
            strength,
            ao: finish.ao,
            emission: emission.map(|color| (color, finish.emission_strength.unwrap_or(1.0))),
            opacity: opacity.map(|mask| (mask, finish.cutout.map_or(Alpha::Blend, Alpha::Cutout))),
            preview_tint: finish.preview_tint,
        })
    }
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
    /// A name that can be given to a variable, function or parameter.
    fn name(&mut self) -> Result<&'a str> {
        let name = self.take()?;
        if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            || matches!(name, "seed" | "surface" | "layer")
        {
            return Err(format!("'{name}' cannot be a name"));
        }
        Ok(name)
    }
    /// `name = value`, in the function call being read or else in the program.
    fn assignment(&mut self, depth: u8) -> Result<()> {
        let name = self.name()?;
        let taken = match self.calls.last() {
            Some(call) => call.names.contains_key(name),
            None => self.names.contains_key(name),
        };
        if taken {
            return Err(format!(
                "'{name}' is already defined; every name is set once"
            ));
        }
        self.expect("=")?;
        let value = self.value(0, depth)?;
        if let Some(call) = self.calls.last_mut() {
            call.names.insert(name, value);
        } else {
            self.names.insert(name, (self.defined, value));
            self.defined += 1;
        }
        Ok(())
    }
    /// `fn name(a, b) { c = ... return ... }`. The body is only checked for its end here.
    fn function(&mut self) -> Result<()> {
        self.expect("fn")?;
        let name = self.name()?;
        if matches!(name, "scatter" | "image" | "preset" | "pbr" | "return") {
            return Err(format!("'{name}' cannot be a function"));
        }
        self.expect("(")?;
        let mut params = Vec::new();
        let mut more = !self.eat(")");
        while more {
            let param = self.name()?;
            if params.contains(&param) {
                return Err(format!("duplicate parameter '{param}'"));
            }
            params.push(param);
            more = self.another()?;
        }
        self.expect("{")?;
        let start = self.pos;
        let mut returns = false;
        while !self.eat("}") {
            match self.take() {
                Ok("return") => returns = true,
                Ok("{") | Err(_) => {
                    self.pos = start;
                    return Err(format!("fn {name} has no closing '}}'"));
                }
                Ok(_) => {}
            }
        }
        if !returns {
            return Err(format!("fn {name} needs a final 'return value'"));
        }
        let function = Function {
            params,
            body: start..self.pos,
            seen: self.defined,
        };
        if self.functions.insert(name, function).is_some() {
            return Err(format!("duplicate function '{name}'"));
        }
        self.defined += 1;
        Ok(())
    }
    /// Read the body of a function with its parameters standing for `args`.
    fn expand(&mut self, name: &str, args: &[Value], line: usize, depth: u8) -> Result<Value> {
        let Function { params, body, seen } = &self.functions[name];
        if params.len() != args.len() {
            return Err(format!(
                "{name}({}) takes {} arguments, not {}",
                params.join(", "),
                params.len(),
                args.len()
            ));
        }
        self.replayed += body.len();
        if self.replayed > MAX_REPLAY {
            return Err("these function calls expand to too much code".into());
        }
        let call = Call {
            names: params.iter().copied().zip(args.iter().copied()).collect(),
            seen: *seen,
            line,
        };
        let back = std::mem::replace(&mut self.pos, body.start);
        // An error leaves the call in place, so that its message can name the caller.
        self.calls.push(call);
        while !self.eat("return") {
            self.assignment(depth + 1)?;
        }
        let value = self.value(0, depth + 1)?;
        self.expect("}")?;
        self.calls.pop();
        self.pos = back;
        Ok(value)
    }
    /// Whether the code being read may use a global that has `before` names before it.
    fn sees(&self, before: usize) -> bool {
        self.calls.last().is_none_or(|call| before < call.seen)
    }
    fn lookup(&self, name: &str) -> Option<Value> {
        let local = self.calls.last().and_then(|call| call.names.get(name));
        let global = || {
            let (before, value) = self.names.get(name)?;
            self.sees(*before).then_some(value)
        };
        local.or_else(global).copied()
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
    fn layer(&mut self, depth: u8) -> Result<Surface> {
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
    fn or_absent(&mut self, channel: Option<Id>, absent: Op) -> Result<Id> {
        channel.map_or_else(|| self.push(absent), Ok)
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
            emission: None,
            opacity: None,
        })
    }
    /// The rest of `surface(` or `pbr(`: named channels, or a surface and the channels to
    /// replace in it. Only `pbr` also takes the finishing options.
    fn channels(&mut self, final_output: bool, depth: u8) -> Result<(Surface, Finish)> {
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
    fn expr(&mut self, min: u8, depth: u8) -> Result<Id> {
        match self.value(min, depth)? {
            Value::Field(id) => Ok(id),
            Value::Surface(_) => {
                Err("expected a field, not a surface; name one channel, such as s.height".into())
            }
        }
    }
    /// A field or a surface. Operators bind to a field if they are at least as strong as `min`.
    fn value(&mut self, min: u8, depth: u8) -> Result<Value> {
        if depth > MAX_DEPTH {
            return Err("nested too deep; use more variables".into());
        }
        let mut value = self.primary(depth)?;
        // A channel of a surface can be a pattern, whose units have properties again.
        while self.eat(".") {
            value = Value::Field(self.part(value)?);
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
            let Value::Field(left) = value else {
                return Err("no math with surfaces; use layer(), or one channel".into());
            };
            let op = self.take()?.chars().next().unwrap();
            let right = self.expr(prec + 1, depth + 1)?;
            if op == '/' && matches!(self.nodes[right], Op::Number(0.0)) {
                return Err("division by zero".into());
            }
            value = Value::Field(self.push(Op::Binary(op, left, right))?);
        }
        Ok(value)
    }
    fn primary(&mut self, depth: u8) -> Result<Value> {
        let t = self.take()?;
        let line = self.line();
        let field = match t {
            "(" => {
                let value = self.value(0, depth + 1)?;
                self.expect(")")?;
                return Ok(value);
            }
            "-" => {
                let a = self.expr(3, depth + 1)?;
                if let Op::Number(n) = self.nodes[a] {
                    self.push(Op::Number(-n))?
                } else {
                    let zero = self.push(Op::Number(0.0))?;
                    self.push(Op::Binary('-', zero, a))?
                }
            }
            "surface" => {
                self.expect("(")?;
                return Ok(Value::Surface(self.channels(false, depth)?.0));
            }
            "layer" => {
                self.expect("(")?;
                return Ok(Value::Surface(self.layer(depth)?));
            }
            "preset" if self.eat("(") => {
                let name = self.take()?;
                self.expect(")")?;
                return Ok(Value::Surface(self.preset(name)?));
            }
            "scatter" if self.eat("(") => self.scatter(depth)?,
            "image" if self.eat("(") => self.image(depth)?,
            _ if t.starts_with('"') => {
                let hex = t
                    .trim_matches('"')
                    .strip_prefix('#')
                    .filter(|v| v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()))
                    .ok_or("expected color \"#RRGGBB\"")?;
                let part = |i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap() as f32 / 255.0;
                self.push(Op::Color([0, 2, 4].map(part)))?
            }
            _ if t.as_bytes()[0].is_ascii_digit() => {
                let n = t.parse::<f32>().ok().filter(|x| x.is_finite());
                self.push(Op::Number(n.ok_or("invalid number")?))?
            }
            _ if self.eat("(") => {
                let mut args = vec![];
                let mut more = !self.eat(")");
                while more {
                    args.push(self.value(0, depth + 1)?);
                    more = self.another()?;
                }
                return match self.functions.get(t) {
                    Some(function) if self.sees(function.seen) => {
                        self.expand(t, &args, line, depth)
                    }
                    Some(_) => Err(format!(
                        "{t} cannot be called here: a function can use only what is defined before it"
                    )),
                    None => self.builtin(t, &args).map(Value::Field),
                };
            }
            _ => match self.lookup(t) {
                Some(value) => return Ok(value),
                None if t == "pi" => self.push(Op::Number(std::f32::consts::PI))?,
                None => return Err(format!("unknown variable or token '{t}'")),
            },
        };
        Ok(Value::Field(field))
    }
    /// What follows a dot: a channel of a surface, or a property of the unit of a pattern.
    fn part(&mut self, value: Value) -> Result<Id> {
        let name = self.take()?;
        let field = match value {
            // One property of a unit leads to the others.
            Value::Field(field) => match self.nodes[field] {
                Op::Unit(pattern, _) => pattern,
                _ => field,
            },
            Value::Surface(s) => {
                return match name {
                    "albedo" => Ok(s.albedo),
                    "height" => Ok(s.height),
                    "roughness" => Ok(s.roughness),
                    "metallic" => Ok(s.metallic),
                    "emission" => self.or_absent(s.emission, NO_EMISSION),
                    "opacity" => self.or_absent(s.opacity, OPAQUE),
                    _ => Err(format!("unknown surface channel '{name}'")),
                };
            }
        };
        let units = matches!(
            self.nodes[field],
            Op::Bricks(..)
                | Op::Grid(..)
                | Op::Hexagons(..)
                | Op::Herringbone(..)
                | Op::Cells(..)
                | Op::Scatter(_)
        );
        let part = match (self.nodes[field], name) {
            (_, "id") if units => Part::Id,
            (_, "x") if units => Part::X,
            (_, "y") if units => Part::Y,
            (Op::Image(_), "gray") => Part::Id,
            (Op::Cells(..), "distance") | (Op::Scatter(_), "mask") | (Op::Image(_), "alpha") => {
                Part::Extra
            }
            _ => {
                return Err(format!(
                    "no '.{name}' here: bricks, grid, hexagons, herringbone, voronoi and scatter \
                     have .id, .x and .y; voronoi also has .distance, scatter .mask; an image has \
                     .gray and .alpha"
                ));
            }
        };
        self.push(Op::Unit(field, part))
    }
    fn builtin(&mut self, name: &str, args: &[Value]) -> Result<Id> {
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
    fn image(&mut self, depth: u8) -> Result<Id> {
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
    fn scatter(&mut self, depth: u8) -> Result<Id> {
        let stamp = self.expr(0, depth + 1)?;
        self.scalar(stamp)?;
        self.expect(",")?;
        let n = self.expr(0, depth + 1)?;
        let mut s = Scatter {
            stamp,
            n: self.integer(n, 1, 256)?,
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
                _ => {
                    return Err(format!(
                        "unknown scatter option '{name}': use size, turn, value, jitter, chance, \
                         layers, stack or seed"
                    ));
                }
            };
            set.map_err(|e| format!("{name}: {e}"))?
        }
        if s.cover() > MAX_COVER {
            return Err(format!(
                "this scatter piles up {} pieces per point; keep layers * size * size \
                 at most {MAX_COVER}",
                s.cover()
            ));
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
                let (c, r) = (self.integer(c, 1, 512)?, self.integer(r, 1, 512)?);
                let (gap, bevel) = self.edges(edges)?;
                Op::Grid(c, r, gap, bevel)
            }
            ("hexagons", &[n, ref edges @ ..]) if matches!(edges.len(), 0 | 2) => {
                let (c, r) = hexagon_counts(self.integer(n, 1, 512)?);
                let (gap, bevel) = self.edges(edges)?;
                Op::Hexagons(c, r, gap, bevel)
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
