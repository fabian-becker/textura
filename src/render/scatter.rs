//! Stamps scattered over the tile: the stamp as a small image, a table of pieces, and bins
//! that list the pieces over each part of the tile, topmost first.
use super::patterns::{Unit, hash, mix};
use super::scene::{Mesh, Sides, Tile, along};
use crate::graph::Scatter;
use std::f32::consts::SQRT_2;

/// The stamp at falling resolutions. Each texel holds value times coverage and coverage, so
/// that both can be averaged and interpolated.
#[derive(Default)]
pub(super) struct Sprite {
    levels: Vec<(usize, Vec<[f32; 2]>)>,
    /// Left, right, top and bottom of what is covered, measured from the center.
    bounds: [f32; 4],
}
impl Sprite {
    /// Resolution at which to draw a stamp for a map with `unit` pixels on its shorter side: at
    /// least twice as fine as the largest piece, for smooth outlines. A power of two halves evenly.
    pub fn resolution(scatter: &Scatter, unit: usize) -> usize {
        let pixels = scatter.size.1 / scatter.n as f32 * unit as f32;
        let most = (unit.next_power_of_two() * 2).clamp(32, 4096);
        (pixels.ceil() as usize * 2)
            .next_power_of_two()
            .clamp(32, most)
    }
    /// From `size`² samples. A stamp is empty where its field is zero or negative.
    pub fn new(samples: &[f32], size: usize) -> Self {
        let mut bounds = [0.5, -0.5, 0.5, -0.5f32];
        let mut finer: Vec<[f32; 2]> = Vec::with_capacity(samples.len());
        for (i, &value) in samples.iter().enumerate() {
            if value <= 0.0 {
                finer.push([0.0; 2]);
                continue;
            }
            finer.push([value, 1.0]);
            // One texel of margin for interpolation at the outline.
            let place = |k: usize| (k as f32 + 0.5) / size as f32 - 0.5;
            let (x, y, margin) = (place(i % size), place(i / size), 2.5 / size as f32);
            bounds[0] = bounds[0].min(x - margin);
            bounds[1] = bounds[1].max(x + margin);
            bounds[2] = bounds[2].min(y - margin);
            bounds[3] = bounds[3].max(y + margin);
        }
        let mut levels = Vec::new();
        let mut side = size;
        while side > 1 {
            let half = side / 2;
            let average = |i: usize| {
                let (x, y) = (i % half * 2, i / half * 2);
                let texel = |dx, dy| finer[(y + dy) * side + x + dx];
                let four = [texel(0, 0), texel(1, 0), texel(0, 1), texel(1, 1)];
                [0, 1].map(|k| four.iter().map(|t| t[k]).sum::<f32>() * 0.25)
            };
            finer = (0..half * half).map(average).collect();
            levels.push((half, finer.clone()));
            side = half;
        }
        Self {
            levels,
            bounds: bounds.map(|b| b.clamp(-0.5, 0.5)),
        }
    }
    /// Value and coverage at a point of the stamp square.
    fn at(&self, level: usize, x: f32, y: f32) -> (f32, f32) {
        let (size, texels) = &self.levels[level];
        let place = |t: f32| {
            let t = ((t + 0.5) * *size as f32 - 0.5).clamp(0.0, (*size - 1) as f32);
            (t as usize, (t as usize + 1).min(size - 1), t.fract())
        };
        let ((x0, x1, s), (y0, y1, t)) = (place(x), place(y));
        let row = |y: usize, k| mix(texels[y * size + x0][k], texels[y * size + x1][k], s);
        let [sum, cover] = [0, 1].map(|k| mix(row(y0, k), row(y1, k), t));
        (if cover > 0.0 { sum / cover } else { 0.0 }, cover)
    }
}

struct Piece {
    /// Rotation divided by the size: turns an offset into stamp coordinates.
    cos: f32,
    sin: f32,
    value: f32,
    /// Height in the pile, 0..1.
    order: f32,
    id: f32,
    level: u32,
    /// Column and row.
    cell: [f32; 2],
}
/// A piece over a bin, with its center moved to the copy of the tile that reaches there.
struct Entry {
    piece: u32,
    x: f32,
    y: f32,
}
#[derive(Default)]
pub(super) struct Layout {
    sprite: Sprite,
    pieces: Vec<Piece>,
    sides: Sides,
    /// Bins in a row and in a column.
    bins: [usize; 2],
    /// Entries of bin `i` are `starts[i]..starts[i + 1]`.
    starts: Vec<u32>,
    entries: Vec<Entry>,
    stack: f32,
    /// Pieces lie on each other, rather than showing the highest one.
    pile: bool,
}

impl Layout {
    /// For so many columns and rows of pieces along a unit.
    fn bins([columns, rows]: [f32; 2], [a, b]: Sides) -> [usize; 2] {
        let bins = |n: f32, side| along((n as i32 * 2).clamp(16, 256), side) as usize;
        [bins(columns, a), bins(rows, b)]
    }
    pub fn pieces(scatter: &Scatter, mesh: &Mesh) -> usize {
        mesh.count() * (scatter.period() * scatter.layers) as usize
    }
    /// The most memory that a scatter can take on a tile with `unit` pixels per unit of length.
    pub fn bytes(scatter: &Scatter, tile: Tile, mesh: &Mesh, unit: usize) -> usize {
        // All levels together have a third more texels than the first.
        let texels = (Sprite::resolution(scatter, unit) / 2).pow(2) * 4 / 3;
        let n = [scatter.n, scatter.rows].map(|n| n as f32 * tile.scale().0);
        let bins = Self::bins(n, tile.sides);
        // A turned square is up to sqrt(2) as wide and can begin and end in the middle of a bin.
        let width = SQRT_2 * scatter.size.1 / n[0];
        let under = |k: usize| (width / tile.sides[k] * bins[k] as f32) as usize + 2;
        let piece = size_of::<Piece>() + under(0) * under(1) * size_of::<Entry>();
        let pieces = Self::pieces(scatter, mesh);
        texels * size_of::<[f32; 2]>() + pieces * piece + bins[0] * bins[1] * size_of::<u32>()
    }
    /// `chance` gives the probability that a piece centered at a point is there.
    pub fn new(
        scatter: &Scatter,
        sprite: Sprite,
        (tile, mesh): (Tile, &Mesh),
        unit: usize,
        seed: u32,
        mut chance: impl FnMut(f32, f32) -> Result<f32, String>,
    ) -> Result<Self, String> {
        let sides @ [a, b] = tile.sides;
        // On a turned tile, all pieces are turned and smaller.
        let (scale, turned) = tile.scale();
        let n @ [columns, _] = [scatter.n, scatter.rows].map(|n| n as f32 * scale);
        let period = scatter.period();
        let seed = seed ^ scatter.seed.wrapping_mul(0x9e3779b9);
        let mut placed = Vec::new();
        for layer in 0..scatter.layers {
            // Shift every other layer by half a cell, so that together they close gaps.
            let shift = [(0.0, 0.0), (0.5, 0.5), (0.5, 0.0), (0.0, 0.5)][layer as usize % 4];
            let cells = mesh.cells();
            for ((i, group), k) in cells.flat_map(|cell| (0..period).map(move |k| (cell, k))) {
                let j = group * period + k;
                let random = |k: u32| hash(i, j, seed ^ (0x5ca7_7e00 + (layer as u32 * 16 + k)));
                let within = |(lo, hi): (f32, f32), k| mix(lo, hi, random(k));
                let center = |cell: i32, shift: f32, k| {
                    let jitter = scatter.jitter * (random(k) - 0.5);
                    cell as f32 + 0.5 + shift + jitter
                };
                let across = center(i, shift.0 + k as f32 * scatter.stagger, 0);
                let down = center(j, shift.1, 1) / period as f32;
                let place = mesh.place((across, down));
                let (x, y) = (place.0.rem_euclid(1.0), place.1.rem_euclid(1.0));
                if random(2) >= chance(x, y)? {
                    continue;
                }
                let size = within(scatter.size, 3);
                let width = size / columns;
                let turn = within(scatter.turn, 4).to_radians() + turned;
                let (sin, cos) = turn.sin_cos();
                let texels = sprite.levels[0].0 as f32 / (width * unit as f32);
                let level = texels.log2().max(0.0) as u32;
                let (column, row) = mesh.lines((i, group));
                let piece = Piece {
                    cos: cos / width,
                    sin: sin / width,
                    // A smaller piece is also flatter, so all have the same slopes.
                    value: within(scatter.value, 5) * size / scatter.size.1,
                    order: (layer as f32 + random(6)) / scatter.layers as f32,
                    id: random(7),
                    level: level.min(sprite.levels.len() as u32 - 1),
                    cell: [column as f32, (row * period + k) as f32],
                };
                // Where its cell lies once the center is moved onto the tile.
                let (di, dj) = mesh.point((place.0.floor(), place.1.floor()));
                let cell = (i as f32 - di, j as f32 - dj * period as f32);
                placed.push((piece, x, y, width, (layer, cell)));
            }
        }
        // The topmost piece first, here and therefore in every bin. The sort is stable, so
        // equal pieces stay in the order of their cells.
        placed.sort_by(|a, b| b.0.order.total_cmp(&a.0.order));

        let bins = Self::bins(n, sides);
        let [left, right, top, bottom] = sprite.bounds;
        // Bins under the bounding box of each turned piece, in unwrapped numbers.
        let boxes: Vec<_> = placed
            .iter()
            .map(|(p, x, y, width, _)| {
                let (cos, sin) = (p.cos * width * width, p.sin * width * width);
                let corners = [(left, top), (right, top), (left, bottom), (right, bottom)];
                let xs = corners.map(|(p, q)| x + (p * cos - q * sin) / a);
                let ys = corners.map(|(p, q)| y + (p * sin + q * cos) / b);
                let range = |v: [f32; 4], bins: usize| {
                    let low = v.iter().copied().fold(f32::INFINITY, f32::min);
                    let high = v.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                    let bin = |v: f32| (v * bins as f32).floor() as i32;
                    (bin(low), bin(high))
                };
                (range(xs, bins[0]), range(ys, bins[1]))
            })
            .collect();
        let [across, down] = bins.map(|bins| bins as i32);
        let each = |visit: &mut dyn FnMut(usize, usize, i32, i32)| {
            for (k, ((x0, x1), (y0, y1))) in boxes.iter().enumerate() {
                for by in *y0..=*y1 {
                    for bx in *x0..=*x1 {
                        let bin = by.rem_euclid(down) * across + bx.rem_euclid(across);
                        visit(k, bin as usize, bx.div_euclid(across), by.div_euclid(down));
                    }
                }
            }
        };
        let all = bins[0] * bins[1];
        let mut starts = vec![0u32; all + 1];
        each(&mut |_, bin, _, _| starts[bin + 1] += 1);
        for bin in 0..all {
            starts[bin + 1] += starts[bin];
        }
        let mut next = starts.clone();
        let mut entries: Vec<Entry> = (0..starts[all])
            .map(|_| Entry {
                piece: 0,
                x: 0.0,
                y: 0.0,
            })
            .collect();
        each(&mut |piece, bin, tx, ty| {
            entries[next[bin] as usize] = Entry {
                piece: piece as u32,
                x: placed[piece].1 - tx as f32,
                y: placed[piece].2 - ty as f32,
            };
            next[bin] += 1;
        });
        if scatter.order != 0 {
            // The first row lies on the last one of the tile before it, so no order of all pieces
            // would do. Within a bin, the rows count on from one copy of the tile to the next. In a
            // row, the right one is on top.
            let rank = |entry: &Entry| {
                let (_, x, y, _, (layer, (i, j))) = placed[entry.piece as usize];
                let (di, dj) = mesh.point(((x - entry.x).round(), (y - entry.y).round()));
                let row = j - dj * period as f32;
                [layer as f32, row * scatter.order as f32, i - di]
            };
            for bin in starts.windows(2) {
                let bin = &mut entries[bin[0] as usize..bin[1] as usize];
                bin.sort_by(|a, b| rank(b).partial_cmp(&rank(a)).unwrap());
            }
        }
        Ok(Self {
            sprite,
            pieces: placed.into_iter().map(|(piece, ..)| piece).collect(),
            sides,
            bins,
            starts,
            entries,
            stack: scatter.stack,
            pile: scatter.stack > 0.0 || scatter.order != 0,
        })
    }

    /// Relief at a point of the tile, and the topmost piece there with its coverage.
    pub fn at(&self, u: f32, v: f32) -> (f32, Unit) {
        let [a, b] = self.sides;
        let bin = |t: f32, bins: usize| ((t * bins as f32) as usize).min(bins - 1);
        let bin = bin(v, self.bins[1]) * self.bins[0] + bin(u, self.bins[0]);
        let range = self.starts[bin] as usize..self.starts[bin + 1] as usize;
        let (mut relief, mut open) = (0.0f32, 1.0);
        // The piece that shows here, and how strong its claim is.
        let (mut top, mut best) = ([0.0; 5], 0.0);
        for entry in &self.entries[range] {
            let piece = &self.pieces[entry.piece as usize];
            let (dx, dy) = ((u - entry.x) * a, (v - entry.y) * b);
            let x = dx * piece.cos + dy * piece.sin;
            let y = dy * piece.cos - dx * piece.sin;
            let inside = -0.5..0.5;
            if !inside.contains(&x) || !inside.contains(&y) {
                continue;
            }
            let (value, cover) = self.sprite.at(piece.level as usize, x, y);
            if cover <= 0.0 {
                continue;
            }
            let value = value * piece.value;
            let claim = if self.pile {
                // Flat pieces on a pile: what is above hides what is below.
                let height = mix(value, piece.order, self.stack);
                let claim = open * cover;
                relief += claim * height;
                claim
            } else {
                // Solid lumps: the highest point wins.
                relief = relief.max(cover * value);
                cover * (value + 1e-6)
            };
            if claim > best {
                best = claim;
                top = [piece.id, x, y, piece.cell[0], piece.cell[1]];
            }
            open *= 1.0 - cover;
            if self.pile && open < 0.004 {
                break;
            }
        }
        let [id, x, y, column, row] = top;
        (relief, [id, x, y, 1.0 - open, column, row])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_memory_is_known_in_advance() {
        for (n, rows, stagger, size, layers) in [
            (1, 1, 0.0, 4.0, 4),
            (3, 3, 0.0, 2.5, 3),
            (7, 7, 0.0, 1.0, 16),
            (40, 40, 0.0, 0.1, 1),
            (150, 150, 0.0, 1.5, 1),
            (6, 24, 0.5, 1.0, 1),
            (5, 60, 0.3, 2.0, 1),
            (60, 4, 0.5, 4.0, 1),
        ] {
            let scatter = Scatter {
                stamp: 0,
                n,
                rows,
                stagger,
                order: 0,
                size: (size, size),
                turn: (0.0, 360.0),
                value: (1.0, 1.0),
                jitter: 1.0,
                chance: 0,
                layers,
                stack: 0.5,
                seed: 0,
            };
            for (sides, turn) in [
                ([1.0, 1.0], [1, 0]),
                ([2.0, 1.0], [1, 0]),
                ([1.0, 3.7], [1, 0]),
                ([16.0, 1.0], [1, 0]),
                ([1.0, 2.0], [1, 1]),
                ([3.0, 1.0], [-3, 2]),
            ] {
                if n > 50 && sides[0] > 2.0 {
                    continue;
                }
                let tile = Tile {
                    sides,
                    turn: turn.map(i64::from),
                };
                let ([a, b], [x, y]) = (sides.map(|side| along(n, side)), turn);
                let mesh = Mesh {
                    across: [a * x, -a * y],
                    down: [b * y, b * x],
                    size: [1.0; 2],
                };
                let unit = 64;
                let fine = Sprite::resolution(&scatter, unit);
                let sprite = Sprite::new(&vec![1.0; fine * fine], fine);
                let made = Layout::new(&scatter, sprite, (tile, &mesh), unit, 1, |_, _| Ok(1.0));
                let made = made.unwrap();
                let texels: usize = made.sprite.levels.iter().map(|level| level.1.len()).sum();
                let used = texels * size_of::<[f32; 2]>()
                    + made.pieces.len() * size_of::<Piece>()
                    + made.entries.len() * size_of::<Entry>()
                    + made.starts.len() * size_of::<u32>();
                let most = Layout::bytes(&scatter, tile, &mesh, unit);
                assert!(
                    used <= most && most < used * 4,
                    "{n} {size} {sides:?} {turn:?}: {used} {most}"
                );
            }
        }
    }
}
