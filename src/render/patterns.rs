//! Seamless UV-space kernels shared by the graph sampler and neighborhood filters.
use super::scene::Mesh;
use crate::graph::Shape;
use std::f32::consts::TAU;

/// What a pattern knows about the brick, tile, cell or piece at a point: a random id, the
/// position measured from the center, one more number, and its column and row. Indexed by
/// `graph::Part`.
pub(super) type Unit = [f32; 6];

pub(super) fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9e3779b1)
        ^ (y as u32).wrapping_mul(0x85ebca77)
        ^ seed.wrapping_add(0x243f6a88);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846ca68b);
    ((h ^ (h >> 16)) >> 8) as f32 / 16777216.0
}
pub(super) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
pub(super) fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
/// The cell that a coordinate lies in, and how far from its start.
pub(super) fn cell(x: f32) -> (i32, f32) {
    let i = x as i32;
    let i = i - (x < i as f32) as i32;
    (i, x - i as f32)
}
/// At a point given in cells.
pub(super) fn noise((x, y): (f32, f32), mesh: &Mesh, seed: u32) -> f32 {
    let ((i, s), (j, t)) = (cell(x), cell(y));
    let (s, t) = (smooth(s), smooth(t));
    let row = |j| {
        let mut corners = mesh.row(i, j).map(|(i, j)| hash(i, j, seed));
        mix(corners.next().unwrap(), corners.next().unwrap(), s)
    };
    mix(row(j), row(j + 1), t)
}
/// Noise with finer and fainter noise on top.
pub(super) fn fbm(uv: (f32, f32), mesh: &Mesh, octaves: u32, seed: u32) -> f32 {
    let (x, y) = mesh.point(uv);
    let (mut value, mut sum, mut weight) = (0.0, 0.0, 1.0);
    for octave in 0..octaves {
        let scale = (1 << octave) as f32;
        let seed = seed.wrapping_add(octave);
        value += weight * noise((x * scale, y * scale), &mesh.finer(octave), seed);
        sum += weight;
        weight *= 0.5;
    }
    value / sum
}
/// Relief of staggered bricks, on a mesh of half columns. Gap and bevel are fractions of the row
/// height.
pub(super) fn bricks(
    uv: (f32, f32),
    mesh: &Mesh,
    (gap, bevel): (f32, f32),
    seed: u32,
) -> (f32, Unit) {
    let (x, y) = mesh.point(uv);
    let (j, y) = cell(y);
    let (i, x) = cell(x * 0.5 + 0.5 * (j & 1) as f32);
    let [width, height] = mesh.size;
    let dx = (0.5 - (x - 0.5).abs()) * width / height;
    let dy = 0.5 - (y - 0.5).abs();
    // The half column that the brick has its middle in.
    let (i, j) = mesh.wrap(2 * i + 1 - (j & 1), j);
    let id = hash(i >> 1, j, seed);
    let (half, row) = mesh.lines((i, j));
    (
        smooth((dx.min(dy) - gap * 0.5) / bevel),
        [id, x - 0.5, y - 0.5, 0.0, (half >> 1) as f32, row as f32],
    )
}
/// Relief of unstaggered tiles. Gap and bevel are fractions of the shorter tile side.
pub(super) fn grid(
    uv: (f32, f32),
    mesh: &Mesh,
    (gap, bevel): (f32, f32),
    seed: u32,
) -> (f32, Unit) {
    let [width, height] = mesh.size;
    let short = width.min(height);
    let (x, y) = mesh.point(uv);
    let ((i, x), (j, y)) = (cell(x), cell(y));
    // Rounding can put a point just below 1 into the cell behind the last one.
    let (i, j) = mesh.wrap(i, j);
    let id = hash(i, j, seed ^ 0x6a09);
    let (column, row) = mesh.lines((i, j));
    let (x, y) = (x - 0.5, y - 0.5);
    let dx = (0.5 - x.abs()) * width / short;
    let dy = (0.5 - y.abs()) * height / short;
    (
        smooth((dx.min(dy) - gap * 0.5) / bevel),
        [id, x, y, 0.0, column as f32, row as f32],
    )
}

/// Relief of regular hexagons with a corner on top, on a mesh of half columns. Rows are
/// sqrt(3)/2 widths apart and every other one is shifted by half a width. Gap and bevel are
/// fractions of the width.
pub(super) fn hexagons(
    uv: (f32, f32),
    mesh: &Mesh,
    (gap, bevel): (f32, f32),
    seed: u32,
) -> (f32, Unit) {
    const ROW: f32 = 0.866_025_4;
    let (x, y) = mesh.point(uv);
    let x = x * 0.5;
    // The hexagon around a point is the one with the nearest center.
    let nearest = |row: i32| {
        let x = x - 0.5 * (row & 1) as f32;
        let column = x.round();
        let (dx, dy) = (x - column, (y - row as f32) * ROW);
        (dx.hypot(dy), dx, dy, column as i32, row)
    };
    let row = cell(y).0;
    let (above, below) = (nearest(row), nearest(row + 1));
    let (_, dx, dy, column, row) = if below.0 < above.0 { below } else { above };
    let edge = 0.5 - dx.abs().max(dx.abs() * 0.5 + dy.abs() * ROW);
    let (i, j) = mesh.wrap(2 * column + (row & 1), row);
    let id = hash(i >> 1, j, seed ^ 0xbb67);
    let (half, row) = mesh.lines((i, j));
    (
        smooth((edge - gap * 0.5) / bevel),
        [id, dx, dy, 0.0, (half >> 1) as f32, row as f32],
    )
}
/// Relief of planks laid crosswise, each `k` times as long as wide, on a mesh of plank widths.
/// Along every row, `k` cells of a horizontal plank alternate with cells of `k` vertical ones,
/// and the next row is shifted by one cell. Gap and bevel are fractions of the plank width.
pub(super) fn herringbone(
    uv: (f32, f32),
    mesh: &Mesh,
    k: i32,
    (gap, bevel): (f32, f32),
    seed: u32,
) -> (f32, Unit) {
    let (x, y) = mesh.point(uv);
    let ((i, x), (j, y)) = (cell(x), cell(y));
    let step = (i - j).rem_euclid(2 * k);
    // Position along the plank and across it, turned but not mirrored, and its first cell.
    let (along, across, start, salt) = if step < k {
        (step as f32 + x, y - 0.5, (i - step, j), 0x3c6e)
    } else {
        let step = 2 * k - 1 - step;
        (step as f32 + y, 0.5 - x, (i, j - step), 0xa54f)
    };
    let length = k as f32;
    let edge = along.min(length - along).min(0.5 - across.abs());
    let (i, j) = mesh.wrap(start.0, start.1);
    let id = hash(i, j, seed ^ salt);
    (
        smooth((edge - gap * 0.5) / bevel),
        [id, along / length - 0.5, across, 0.0, 0.0, 0.0],
    )
}

// Distance to the border between the two nearest sites. Distances use unwrapped neighbors,
// but the jitter and ID use wrapped coordinates so a site's copies match on opposite edges.
pub(super) fn cells((u, v): (f32, f32), mesh: &Mesh, seed: u32) -> (f32, Unit) {
    let (x, y) = mesh.point((u.rem_euclid(1.0), v.rem_euclid(1.0)));
    let (column, row) = (cell(x).0, cell(y).0);
    let mut first = f32::INFINITY;
    let mut second = f32::INFINITY;
    let mut nearest = [0.0; 6];
    for j in row - 2..=row + 2 {
        for (i, site) in (column - 2..=column + 2).zip(mesh.row(column - 2, j)) {
            let h = |k| hash(site.0, site.1, seed ^ k);
            let dx = i as f32 + 0.12 + 0.76 * h(0x9e37) - x;
            let dy = j as f32 + 0.12 + 0.76 * h(0x51f2) - y;
            let d = dx * dx + dy * dy;
            if d < first {
                second = first;
                first = d;
                nearest = [h(0), -dx, -dy, d.sqrt(), 0.0, 0.0]
            } else if d < second {
                second = d
            }
        }
    }
    (second.sqrt() - first.sqrt(), nearest)
}

// A jittered, tapered line in each cell. Check neighbors so that lines can
// cross tile boundaries; hashing uses the same wrapped IDs on either side.
pub(super) fn scratches(uv: (f32, f32), mesh: &Mesh, width: f32, angle: f32, seed: u32) -> f32 {
    let (x, y) = mesh.point(uv);
    let (column, row) = (cell(x).0, cell(y).0);
    let mut mask = 0.0f32;
    for j in row - 1..=row + 1 {
        for (i, line) in (column - 1..=column + 1).zip(mesh.row(column - 1, j)) {
            let h = |k| hash(line.0, line.1, seed ^ k);
            let dx = x - i as f32 - h(7);
            let dy = y - j as f32 - h(11);
            if dx * dx + dy * dy > 0.6 {
                continue;
            }
            let (s, c) = (angle + (h(13) - 0.5) * 0.45).sin_cos();
            let along = (dx * c + dy * s) / (0.20 + 0.52 * h(17));
            let across = (dy * c - dx * s) / width;
            mask = mask.max(smooth(1.0 - along * along - across * across));
        }
    }
    mask
}

/// A single shape in the middle of the tile: 0 outside, rising to 1 across the bevel.
pub(super) fn shape(x: f32, y: f32, shape: Shape, bevel: f32) -> f32 {
    // Distance from the outline inwards, negative outside.
    let inside = match shape {
        Shape::Disc(radius) => radius - x.hypot(y),
        Shape::Box(width, height) => (width * 0.5 - x.abs()).min(height * 0.5 - y.abs()),
        Shape::Polygon(sides, radius) => {
            let half = 0.5 * TAU / sides as f32;
            // Angle from the middle of the nearest side; one corner points up.
            let turn = x.atan2(-y).rem_euclid(2.0 * half) - half;
            radius * half.cos() - x.hypot(y) * turn.cos()
        }
        Shape::Leaf(width) => {
            // The blade runs from the tip at the top (t = 0) to its base (t = 1).
            const TIP: f32 = -0.47;
            const LENGTH: f32 = 0.80;
            // Largest value of the outline below, so that `width` is the full width.
            const WIDEST: f32 = 0.2538;
            let t = (y - TIP) / LENGTH;
            let blade = if t > 0.0 && t < 1.0 {
                let half = width * 0.5 / WIDEST * t.powf(1.25) * (1.0 - t).powf(0.8);
                let slope = half * (1.25 / t - 0.8 / (1.0 - t)) / LENGTH;
                (half - x.abs()) / slope.hypot(1.0)
            } else {
                -1.0
            };
            // The stem is round and lower than the blade, however wide the bevel is.
            const STEM: f32 = 0.013;
            let stem = (STEM - x.abs()).min(0.485 - y).min(y);
            return smooth(blade / bevel).max(0.4 * smooth(stem / STEM));
        }
    };
    smooth(inside / bevel)
}
