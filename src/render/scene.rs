//! Fits a program to the shape of a map. All counts and lengths in a program refer to the
//! shorter side; the other one shows more of the same, so that nothing is stretched.
use crate::{
    export::MAX_SIZE,
    graph::{Op, Program},
};

/// Width and height in units of the shorter side of a map.
pub(super) type Sides = [f32; 2];

/// What the coordinates 0..1 of a node cover: a tile with these sides. Its content may be turned
/// as rotate(x, y) does it, by `[1, 0]` not at all.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Tile {
    pub sides: Sides,
    pub turn: [i64; 2],
}
const UPRIGHT: [i64; 2] = [1, 0];
const SQUARE: Tile = Tile {
    sides: [1.0; 2],
    turn: UPRIGHT,
};
impl Tile {
    /// How much smaller its content is than usual, and how far it is turned clockwise.
    pub fn scale(&self) -> (f32, f32) {
        let [x, y] = self.turn.map(|n| n as f32);
        (x.hypot(y), y.atan2(x))
    }
    /// Where a step within its content leads on the tile.
    pub fn step(&self, (dx, dy): (f32, f32)) -> (f32, f32) {
        let ([a, b], [x, y]) = (self.sides, self.turn.map(|n| n as f32));
        let square = x * x + y * y;
        (
            (x * dx - y * dy) / square / a,
            (y * dx + x * dy) / square / b,
        )
    }
}

/// How the cells of a pattern lie on a tile: the ways across it and down it, in cells. The
/// pattern repeats after either of them, so what leaves the tile at one edge comes back at the
/// opposite one.
#[derive(Clone, Copy)]
pub(super) struct Mesh {
    pub across: [i32; 2],
    pub down: [i32; 2],
    /// Width and height of a cell, in any unit.
    pub size: [f32; 2],
}
/// The tile is a single cell.
const PLAIN: Mesh = Mesh {
    across: [1, 0],
    down: [0, 1],
    size: [1.0; 2],
};
impl Mesh {
    /// The place of a point of the tile, in cells.
    pub fn point(&self, (u, v): (f32, f32)) -> (f32, f32) {
        let ([a, b], [c, d]) = (self.across, self.down);
        (u * a as f32 + v * c as f32, u * b as f32 + v * d as f32)
    }
    /// And back.
    pub fn place(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let ([a, b], [c, d]) = (self.across.map(f64::from), self.down.map(f64::from));
        let (x, y, area) = (x as f64, y as f64, a * d - b * c);
        (
            ((x * d - y * c) / area) as f32,
            ((y * a - x * b) / area) as f32,
        )
    }
    /// Whether its cells lie in rows and columns along the edges of the tile.
    pub fn upright(&self) -> bool {
        (self.across[1], self.down[0]) == (0, 0)
    }
    /// The cell of the tile itself that this one repeats.
    pub fn wrap(&self, i: i32, j: i32) -> (i32, i32) {
        let ([a, b], [c, d]) = (self.across, self.down);
        if self.upright() {
            // Hardly any cell needs the slow division.
            let wrap = |k: i32, count: i32| match k {
                0.. if k < count => k,
                _ => k.rem_euclid(count),
            };
            return (wrap(i, a), wrap(j, d));
        }
        let [a, b, c, d, i, j] = [a, b, c, d, i, j].map(i64::from);
        let area = a * d - b * c;
        let (s, t) = (
            (i * d - j * c).div_euclid(area),
            (j * a - i * b).div_euclid(area),
        );
        ((i - s * a - t * c) as i32, (j - s * b - t * d) as i32)
    }
    /// The same for cell (i, j) and those to the right of it.
    pub fn row(&self, i: i32, j: i32) -> impl Iterator<Item = (i32, i32)> + use<'_> {
        let mut next = self.wrap(i, j);
        (i + 1..).map(move |i| {
            let cell = next;
            next = if !self.upright() {
                self.wrap(i, j)
            } else if cell.0 + 1 < self.across[0] {
                (cell.0 + 1, cell.1)
            } else {
                (0, cell.1)
            };
            cell
        })
    }
    /// Numbers for the column and the row of a wrapped cell, from 0. Every cell of a column has the
    /// same one, also where the column leaves the tile and comes back. On a turned mesh it may come
    /// back as another column, and then both share a number.
    pub fn lines(&self, (i, j): (i32, i32)) -> (i32, i32) {
        if self.upright() {
            return (i, j);
        }
        let ([a, b], [c, d]) = (self.across.map(i64::from), self.down.map(i64::from));
        let line = |k: i32, count: i64| k.rem_euclid(count as i32);
        (line(i, gcd(a, c)), line(j, gcd(b, d)))
    }
    /// How many cells the tile has.
    pub fn count(&self) -> usize {
        let ([a, b], [c, d]) = (self.across.map(i64::from), self.down.map(i64::from));
        (a * d - b * c) as usize
    }
    /// One of each cell on the tile. If it is upright, these are its rows and columns.
    pub fn cells(&self) -> impl Iterator<Item = (i32, i32)> + use<> {
        let rows = gcd(self.across[1] as i64, self.down[1] as i64) as i32;
        let columns = (self.count() / rows as usize) as i32;
        (0..rows).flat_map(move |j| (0..columns).map(move |i| (i, j)))
    }
    /// With 2^`octave` times as many cells each way.
    pub fn finer(&self, octave: u32) -> Self {
        Self {
            across: self.across.map(|n| n << octave),
            down: self.down.map(|n| n << octave),
            ..*self
        }
    }
}

pub(super) fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.abs() } else { gcd(b, a % b) }
}
/// How many fit along a side, if `n` fit along a unit.
pub(super) fn along(n: i32, side: f32) -> i32 {
    ((n as f32 * side).round() as i32).max(1)
}
/// The same for patterns that alternate, so that they need an even number to tile.
fn even(n: i32, side: f32) -> i32 {
    along(n, side * 0.5) * 2
}
/// How far regular or turned patterns may be stretched to fill a tile, as a share of their size.
const MAX_STRETCH: f32 = 0.04;
/// Most cells along a side of a turned tile.
const MAX_CELLS: i64 = 1 << 20;

/// The whole period of a pattern that comes closest to the end of a side, if there is one near.
/// `step` is the way along a unit of the side in cells, which the pattern repeats after.
/// `alike` tells which cells are the same: those with a multiple of it between column and row.
fn period([x, y]: [i64; 2], alike: i64, side: f32) -> Option<[i32; 2]> {
    // It may repeat several times on the way.
    let parts = gcd(gcd(x, y), (x - y) / alike);
    if parts == 0 {
        return Some([0; 2]);
    }
    let wanted = side as f64 * parts as f64;
    let times = wanted.round();
    let end = [x, y].map(|n| n / parts * times as i64);
    // Five cells on a map of 5:4 are off by just as much as they may be.
    let fits = (times - wanted).abs() < wanted * MAX_STRETCH as f64 + 1e-6;
    (fits && end.iter().all(|n| n.abs() <= MAX_CELLS)).then(|| end.map(|n| n as i32))
}
/// Columns and rows of hexagons for about `n` along a unit, if there are any. Rows are even, as
/// every other one is shifted, so few counts are close to regular. On a square: 5x6, 7x8, 9x10,
/// 10x12, 12x14 ...
fn hexagons(n: i32, [a, b]: Sides) -> Option<[i32; 2]> {
    let rows = |columns: i32| (columns as f32 * b / a / 3f32.sqrt()).round() * 2.0;
    let stretch = |columns: i32| rows(columns) * 0.75f32.sqrt() * a / b / columns as f32 - 1.0;
    let first = along(n, a);
    let columns = (0..)
        .flat_map(|step| [first - step, first + step])
        .find(|&columns| columns > 0 && stretch(columns).abs() < MAX_STRETCH)?;
    // Not so many that they are far smaller than asked for. No square has less than 5.
    let close = (columns as f32 / a) < 1.25 * n.max(5) as f32;
    close.then(|| [columns, rows(columns) as i32])
}

/// How the cells of a pattern node lie on its tile, or nothing if they would have to be
/// stretched or made smaller to repeat there.
fn fit(op: &Op, tile: Tile, program: &Program) -> Option<Mesh> {
    let upright = tile.turn == UPRIGHT;
    // Turned patterns have as many cells as on a square. Others fill the tile.
    let [a, b] = if upright { tile.sides } else { SQUARE.sides };
    let (columns, rows, alike) = match *op {
        Op::Fbm(n, _) | Op::Cells(n, _) | Op::Scratches(n, ..) => (along(n, a), along(n, b), 1),
        Op::Directional(c, r) | Op::Grid(c, r, ..) | Op::Dots(c, r, ..) => {
            (along(c, a), along(r, b), 1)
        }
        Op::Checker(c, r) => (even(c, a), even(r, b), 2),
        // Every other row is shifted by half a column, so count these.
        Op::Bricks(r, c, ..) => (along(c, a) * 2, even(r, b), 2),
        Op::Hexagons(n, ..) => {
            let [c, r] = hexagons(n, [a, b])?;
            (c * 2, r, 2)
        }
        Op::Herringbone(n, ratio, ..) => (2 * ratio * n, 2 * ratio * n, 2 * ratio),
        Op::Image(k) if a != b => {
            // Once over a square, and otherwise as often as keeps the proportions: how many are
            // as long as the tile if each is as high, or the other way around.
            let image = &program.images[k];
            let fit = a / b * image.height as f32 / image.width as f32;
            (along(1, fit), along(1, 1.0 / fit), 1)
        }
        Op::Scatter(k) => {
            let scatter = &program.scatters[k];
            let rows = along(scatter.rows, b / scatter.period() as f32);
            (along(scatter.n, a), rows, 1)
        }
        // The numbers of its crests may be zero or negative.
        Op::Wave(x, y, _) if upright => {
            let crests = |n: i32, side: f32| (n as f32 * side).round() as i32;
            return Some(Mesh {
                across: [crests(x, a), 0],
                down: [crests(y, b), 0],
                ..PLAIN
            });
        }
        Op::Shape(..) | Op::Image(_) | Op::Wave(..) => (1, 1, 1),
        // Not patterns. Scene::on places what `rotate` and `at` lead to.
        Op::Number(_)
        | Op::Color(_)
        | Op::Binary(..)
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
        | Op::Filter(..)
        | Op::Transform(..)
        | Op::Warp(..)
        | Op::Rotate(..)
        | Op::At(..) => return Some(PLAIN),
    };
    let size = match op {
        // In the same steps as ever, for the same rounding.
        Op::Bricks(..) => [rows as f32 * a, (columns / 2) as f32 * b],
        _ => [a / columns as f32, b / rows as f32],
    };
    if upright && !matches!(op, Op::Herringbone(..)) {
        return Some(Mesh {
            across: [columns, 0],
            down: [0, rows],
            size,
        });
    }
    let [x, y] = tile.turn;
    let [columns, rows, alike] = [columns, rows, alike].map(i64::from);
    let (mut across, mut down) = ([x * columns, -y * rows], [y * columns, x * rows]);
    if let Op::Wave(p, q, _) = *op {
        let crests = |[x, y]: [i64; 2]| [p as i64 * x + q as i64 * y, 0];
        (across, down) = (crests(across), crests(down));
    }
    Some(Mesh {
        across: period(across, alike, tile.sides[0])?,
        down: period(down, alike, tile.sides[1])?,
        size,
    })
}
/// What rotate(x, y) does to the points of a tile, and what they cover then.
fn rotated(tile: Tile, x: i32, y: i32) -> (Mesh, Tile) {
    let [a, b] = tile.sides;
    if a == b || x == 0 || y == 0 {
        let sides = if x == 0 { [b, a] } else { [a, b] };
        let mesh = Mesh {
            across: [x, -y],
            down: [y, x],
            ..PLAIN
        };
        return (mesh, Tile { sides, ..tile });
    }
    // They would not fill a tile. Leave them where they are, and turn what is drawn there.
    let ([p, q], [x, y]) = (tile.turn, [x, y].map(i64::from));
    let turn = [p * x - q * y, p * y + q * x].map(|n| n.clamp(-MAX_CELLS, MAX_CELLS));
    (PLAIN, Tile { turn, ..tile })
}

/// A scatter call, the tile of its pieces and the pixels per unit of length.
pub(super) type Key = (usize, [u32; 2], [i64; 2], usize);

/// A program on a tile of `width` x `height` pixels.
pub(super) struct Scene<'a> {
    pub program: &'a Program,
    pub width: usize,
    pub height: usize,
    /// Pixels per unit of length.
    pub unit: usize,
    pub tile: Tile,
    /// The tile that each node draws on, which is that of the map unless a coordinate node leads
    /// to another one, and how it does so.
    pub tiles: Vec<Tile>,
    pub meshes: Vec<Mesh>,
    /// Whether a node cannot be drawn on its tile.
    pub misfits: Vec<bool>,
}

impl<'a> Scene<'a> {
    pub fn new(program: &'a Program, width: usize, height: usize) -> Self {
        let unit = width.min(height);
        let sides = [width, height].map(|pixels| pixels as f32 / unit as f32);
        Self::on(program, Tile { sides, ..SQUARE }, unit)
    }
    /// The program on another tile at the same scale.
    pub fn on(program: &'a Program, tile: Tile, unit: usize) -> Self {
        let count = program.nodes.len();
        let (mut tiles, mut meshes) = (Vec::with_capacity(count), Vec::with_capacity(count));
        let mut misfits = vec![false; count];
        // Where the coordinate nodes lead.
        let mut inner = vec![tile; count];
        for (i, op) in program.nodes.iter().enumerate() {
            let tile = program.uvs[i].map_or(tile, |uv| inner[uv]);
            let (mesh, leads) = match *op {
                Op::At(..) => (Some(PLAIN), SQUARE),
                Op::Rotate(x, y) => {
                    let (mesh, leads) = rotated(tile, x, y);
                    (Some(mesh), leads)
                }
                _ => (fit(op, tile, program), tile),
            };
            inner[i] = leads;
            misfits[i] = mesh.is_none();
            tiles.push(tile);
            meshes.push(mesh.unwrap_or(PLAIN));
        }
        let [width, height] = tile
            .sides
            .map(|side| ((side * unit as f32).round() as usize).max(1));
        Self {
            program,
            width,
            height,
            unit,
            tile,
            tiles,
            meshes,
            misfits,
        }
    }
    /// Position of the middle of a pixel.
    pub fn place(&self, x: usize, y: usize) -> (f32, f32) {
        let place = |k: usize, pixels: usize| (k as f32 + 0.5) / pixels as f32;
        (place(x, self.width), place(y, self.height))
    }
    /// What tells the pieces of scatter call `k` in `node` from others. Copies share them.
    pub fn key(&self, node: usize, k: usize) -> Key {
        let Tile { sides, turn } = self.tiles[node];
        (k, sides.map(f32::to_bits), turn, self.unit)
    }
}
/// Sizes close to that of a map on which all patterns can repeat: a row of whole squares, and one
/// of them, if the row has too many cells.
pub(super) fn whole_squares([width, height]: [usize; 2]) -> [[usize; 2]; 2] {
    let (short, long) = (width.min(height), width.max(height));
    let nearest = (long as f32 / short as f32).round() as usize;
    [nearest, 1].map(|squares| {
        let short = short.min(MAX_SIZE / squares);
        let long = short * squares;
        if width > height {
            [long, short]
        } else {
            [short, long]
        }
    })
}
