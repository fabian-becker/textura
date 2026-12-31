//! The graph that a program compiles to: flat, in topological order, and all that the renderer
//! needs to know about the language.
use crate::{
    image::Image,
    source::{Place, Source},
};
use std::sync::Arc;

/// Red, green and blue. Scalar fields have the same number in all three.
pub type Rgb = [f32; 3];
/// Index into `Program::nodes`.
pub type Id = usize;

/// Counts are for a square tile, columns first unless stated otherwise. The renderer fits them
/// to the shape of the map.
#[derive(Clone, Copy, Debug)]
pub enum Op {
    Number(f32),
    Color(Rgb),
    Binary(char, Id, Id),
    Fbm(i32, u32),
    Directional(i32, i32),
    Scratches(i32, f32, f32),
    Filter(Id, Filter),
    Transform(Id, Transform),
    /// Rows, columns, gap and bevel.
    Bricks(i32, i32, f32, f32),
    Grid(i32, i32, f32, f32),
    /// About how many across, then gap and bevel.
    Hexagons(i32, f32, f32),
    /// Repeats and the length of a plank in widths, then gap and bevel.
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
    /// What the language and the renderer have to know about an operation. There is no fallback:
    /// the compiler asks for the traits of every new one.
    pub fn traits(&self) -> Traits {
        const PLAIN: Traits = Traits {
            reads_uv: false,
            hue: Hue::Scalar,
            math: false,
            parts: &[],
        };
        const MATH: Traits = Traits {
            hue: Hue::Inputs,
            math: true,
            ..PLAIN
        };
        const PATTERN: Traits = Traits {
            reads_uv: true,
            ..PLAIN
        };
        const ID: (&str, Part) = ("id", Part::Id);
        const X: (&str, Part) = ("x", Part::X);
        const Y: (&str, Part) = ("y", Part::Y);
        const COLUMN: (&str, Part) = ("col", Part::Column);
        const ROW: (&str, Part) = ("row", Part::Row);
        let units = |parts| Traits { parts, ..PATTERN };
        match self {
            Op::Number(_) => Traits {
                math: true,
                ..PLAIN
            },
            Op::Color(_) => Traits {
                hue: Hue::Color,
                math: true,
                ..PLAIN
            },
            Op::Binary(..)
            | Op::Mix(..)
            | Op::Clamp(_)
            | Op::Abs(_)
            | Op::Min(..)
            | Op::Max(..)
            | Op::Map(..)
            | Op::Zip(..) => MATH,
            Op::Ramp(..) => Traits {
                hue: Hue::Inputs,
                ..PLAIN
            },
            // `at` takes its position from its inputs, and filters read whole fields.
            Op::Smooth(..)
            | Op::Threshold(..)
            | Op::Unit(..)
            | Op::Filter(..)
            | Op::Transform(..)
            | Op::At(..) => PLAIN,
            Op::Fbm(..)
            | Op::Directional(..)
            | Op::Scratches(..)
            | Op::Wave(..)
            | Op::Checker(..)
            | Op::Dots(..)
            | Op::Shape(..)
            | Op::Warp(..)
            | Op::Rotate(..) => PATTERN,
            Op::Bricks(..) | Op::Grid(..) | Op::Hexagons(..) => units(&[ID, X, Y, COLUMN, ROW]),
            Op::Herringbone(..) => units(&[ID, X, Y]),
            Op::Cells(..) => units(&[ID, X, Y, ("distance", Part::Extra)]),
            Op::Scatter(_) => units(&[ID, X, Y, COLUMN, ROW, ("mask", Part::Extra)]),
            Op::Image(_) => Traits {
                hue: Hue::Color,
                parts: &[("gray", Part::Id), ("alpha", Part::Extra)],
                ..PATTERN
            },
        }
    }
}

pub struct Traits {
    /// Reads the UV position itself, not just through inputs.
    pub reads_uv: bool,
    pub hue: Hue,
    /// With constants as inputs, a program can use it to define a constant.
    pub math: bool,
    /// What a program can ask of a unit, by the name after the dot.
    pub parts: &'static [(&'static str, Part)],
}
/// Whether the result is a color.
pub enum Hue {
    Scalar,
    Color,
    /// If any of the inputs is one.
    Inputs,
}

#[derive(Clone, Copy, Debug)]
pub enum Filter {
    Erode(f32),
    Curvature(f32),
    Occlusion(f32, f32),
    SlopeBlur(Id, f32),
}

/// Filters that are computed for the whole field at once.
#[derive(Clone, Copy, Debug)]
pub enum Transform {
    Blur(f32),
    /// To the nearest point where the field is at least 0.5.
    Distance,
}

/// Index into the numbers that patterns keep about a unit, and images about a point.
#[derive(Clone, Copy, Debug)]
pub enum Part {
    /// Random value of the unit. Image: brightness.
    Id,
    X,
    Y,
    /// Voronoi: distance to the site. Scatter: how much of this point is covered. Image: alpha.
    Extra,
    Column,
    Row,
}

#[derive(Clone, Copy, Debug)]
pub enum Shape {
    Disc(f32),
    Box(f32, f32),
    Polygon(i32, f32),
    Leaf(f32),
}

/// Copies of a stamp on jittered cells, `n` columns of them per layer. Neither field is an ordinary
/// input: the stamp is drawn in its own square and the chance is read at the center of each piece.
#[derive(Clone, Copy, Debug)]
pub struct Scatter {
    pub stamp: Id,
    pub n: i32,
    pub rows: i32,
    /// How far every other row is moved to the right, in cells.
    pub stagger: f32,
    /// 1 if each row lies on the one above it, -1 if on the one below, 0 for a random pile.
    pub order: i32,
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
        self.layers as f32 * self.size.1 * self.size.1 * (self.rows as f32 / self.n as f32)
    }
    /// After how many rows the pattern repeats. These share a cell of its mesh.
    pub fn period(&self) -> i32 {
        if self.stagger > 0.0 { 2 } else { 1 }
    }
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

/// How engines use the alpha channel that comes with an opacity map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Alpha {
    Blend,
    /// Hard edge: opaque from this opacity upwards, invisible below it.
    Cutout(f32),
}

/// A compiled program, ready to be drawn at any size.
pub struct Program {
    pub(crate) nodes: Vec<Op>,
    /// Coordinate node each node samples at. None is the pixel's own UV.
    pub(crate) uvs: Vec<Option<Id>>,
    /// Origin of each node, for errors that only show up while rendering.
    pub(crate) places: Vec<Place>,
    /// The program with everything it includes.
    pub(crate) source: Source,
    pub(crate) scatters: Vec<Scatter>,
    pub(crate) images: Vec<Arc<Image>>,
    pub(crate) seed: u32,
    pub(crate) albedo: Id,
    pub(crate) height: Id,
    pub(crate) roughness: Id,
    pub(crate) metallic: Id,
    pub(crate) strength: f32,
    pub(crate) ao: Option<Id>,
    /// Color and the brightness engines multiply it by.
    pub(crate) emission: Option<(Id, f32)>,
    pub(crate) opacity: Option<(Id, Alpha)>,
    /// Engine material color multiplied into the preview only, never into the maps.
    pub(crate) preview_tint: Option<Rgb>,
}

impl Program {
    pub fn seed(&self) -> u32 {
        self.seed
    }
    /// How many operations it takes, a measure of its complexity.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }
    /// An error message that names the line of a node.
    pub(crate) fn error(&self, node: Id, message: &str) -> String {
        format!("{}: {message}", self.source.describe(self.places[node]))
    }
}
