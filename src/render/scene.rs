//! Fits a program to the shape of a map. All counts and lengths in a program refer to the
//! shorter side; the other one shows more of the same, so that nothing is stretched.
use crate::lang::{Op, Program};

/// Width and height of a tile in units of the shorter side of a map.
pub(super) type Sides = [f32; 2];
const SQUARE: Sides = [1.0; 2];

/// A scatter call, the tile of its pieces and the pixels per unit of length.
pub(super) type Key = (usize, [u32; 2], usize);

/// A program on a tile of `width` x `height` pixels.
pub(super) struct Scene<'a> {
    pub program: &'a Program,
    pub width: usize,
    pub height: usize,
    /// Pixels per unit of length.
    pub unit: usize,
    /// The nodes with counts for the tile that each of them draws on, and that tile. It is the
    /// map, unless a coordinate node leads to another one.
    pub nodes: Vec<Op>,
    pub sides: Vec<Sides>,
}

impl<'a> Scene<'a> {
    pub fn new(program: &'a Program, width: usize, height: usize) -> Self {
        let unit = width.min(height);
        let side = |pixels: usize| pixels as f32 / unit as f32;
        Self::on(program, [side(width), side(height)], unit)
    }
    /// The program on a part of a map or on more of it: another tile at the same scale.
    pub fn on(program: &'a Program, whole: Sides, unit: usize) -> Self {
        let mut nodes = program.nodes.clone();
        let mut sides = Vec::with_capacity(nodes.len());
        // Where the coordinate nodes lead.
        let mut inner = vec![whole; nodes.len()];
        for (i, node) in nodes.iter_mut().enumerate() {
            let tile = program.uvs[i].map_or(whole, |uv| inner[uv]);
            inner[i] = fit(node, tile, program);
            sides.push(tile);
        }
        let pixels = |side: f32| ((side * unit as f32).round() as usize).max(1);
        Self {
            program,
            width: pixels(whole[0]),
            height: pixels(whole[1]),
            unit,
            nodes,
            sides,
        }
    }
    /// Position of the middle of a pixel.
    pub fn place(&self, x: usize, y: usize) -> (f32, f32) {
        let place = |k: usize, pixels: usize| (k as f32 + 0.5) / pixels as f32;
        (place(x, self.width), place(y, self.height))
    }
    /// What tells the pieces of scatter call `k` in `node` from others. Copies share them.
    pub fn key(&self, node: usize, k: usize) -> Key {
        (k, self.sides[node].map(f32::to_bits), self.unit)
    }
    /// The tile of the map itself.
    pub fn whole(&self) -> Sides {
        [self.width, self.height].map(|pixels| pixels as f32 / self.unit as f32)
    }
}

/// How many fit along a side, if `n` fit along a unit.
pub(super) fn along(n: i32, side: f32) -> i32 {
    ((n as f32 * side).round() as i32).max(1)
}
/// The same for patterns that alternate, so that they need an even number to tile.
fn even(n: i32, side: f32) -> i32 {
    along(n, side * 0.5) * 2
}
/// How far regular shapes may be off to fill a tile, as a share of their size.
const MAX_STRETCH: f32 = 0.04;
/// Squares that fill a tile: `n` along a unit of the shorter side, or more if these would not
/// be square.
fn squares(n: i32, [a, b]: Sides) -> [i32; 2] {
    let short = a.min(b);
    (along(n, short)..)
        .map(|n| [a, b].map(|side| (n as f32 * side / short).round()))
        .find(|[columns, rows]| ((a * rows) / (b * columns) - 1.0).abs() < MAX_STRETCH)
        .unwrap()
        .map(|n| n as i32)
}
/// Columns and rows of hexagons for about `n` along a unit. Rows are even, as every other one is
/// shifted, so few counts are close to regular. On a square: 5x6, 7x8, 9x10, 10x12, 12x14 ...
fn hexagons(n: i32, [a, b]: Sides) -> [i32; 2] {
    let rows = |columns: i32| (columns as f32 * b / a / 3f32.sqrt()).round() * 2.0;
    let stretch = |columns: i32| rows(columns) * 0.75f32.sqrt() * a / b / columns as f32 - 1.0;
    let first = along(n, a);
    let columns = (0..)
        .flat_map(|step| [first - step, first + step])
        .find(|&columns| columns > 0 && stretch(columns).abs() < MAX_STRETCH)
        .unwrap();
    [columns, rows(columns) as i32]
}

/// Give a node the counts for its tile. Returns the tile that a coordinate node leads to.
fn fit(node: &mut Op, sides: Sides, program: &Program) -> Sides {
    let [a, b] = sides;
    match node {
        Op::Fbm([columns, rows], _)
        | Op::Directional(columns, rows)
        | Op::Scratches([columns, rows], ..)
        | Op::Cells([columns, rows], _)
        | Op::Grid(columns, rows, ..)
        | Op::Dots(columns, rows, ..) => {
            (*columns, *rows) = (along(*columns, a), along(*rows, b));
        }
        Op::Bricks(rows, columns, ..) => (*rows, *columns) = (even(*rows, b), along(*columns, a)),
        Op::Checker(columns, rows) => (*columns, *rows) = (even(*columns, a), even(*rows, b)),
        // These may be zero or negative.
        Op::Wave(x, y, _) => {
            (*x, *y) = (
                (*x as f32 * a).round() as i32,
                (*y as f32 * b).round() as i32,
            )
        }
        Op::Hexagons(counts, ..) => *counts = hexagons(counts[0], sides),
        Op::Herringbone(counts, ..) => *counts = squares(counts[0], sides),
        Op::Image(k, copies) => {
            // Once over a square, and otherwise as often as keeps the proportions: how many are
            // as long as the tile if each is as high, or the other way around.
            let image = &program.images[*k];
            let fit = a / b * image.height as f32 / image.width as f32;
            if a != b {
                *copies = [along(1, fit), along(1, 1.0 / fit)];
            }
        }
        // Quarter turns fit the same tile or a lying one, others need a square.
        Op::Rotate([_, 0, ..]) => {}
        Op::Rotate([0, ..]) => return [b, a],
        Op::Rotate(turn) => {
            let [x, y, ..] = *turn;
            let [columns, rows] = squares(1, sides);
            *turn = [x * columns, y * rows, x * rows, y * columns];
            let side = a.min(b) / columns.min(rows) as f32;
            return [side; 2];
        }
        Op::At(..) => return SQUARE,
        _ => {}
    }
    sides
}
