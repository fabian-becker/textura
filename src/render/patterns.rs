//! Seamless UV-space kernels shared by the graph sampler and neighborhood filters.
use super::scene::Sides;
use crate::lang::Shape;
use std::f32::consts::TAU;

/// What a pattern knows about the brick, tile, cell or piece at a point: a random id, the
/// position measured from the center, and one more number. Indexed by `lang::Part`.
pub(super) type Unit = [f32; 4];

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
pub(super) fn noise((u, v): (f32, f32), [columns, rows]: [i32; 2], seed: u32) -> f32 {
    let (x, y) = (u * columns as f32, v * rows as f32);
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let h = |a, b| hash((i + a) % columns, (j + b) % rows, seed);
    let (s, t) = (smooth(x.fract()), smooth(y.fract()));
    mix(mix(h(0, 0), h(1, 0), s), mix(h(0, 1), h(1, 1), s), t)
}
/// Relief of staggered bricks on a tile with sides `a` and `b`. Gap and bevel are fractions of
/// the row height.
pub(super) fn bricks(
    (u, v): (f32, f32),
    (r, c): (i32, i32),
    [a, b]: Sides,
    (gap, bevel): (f32, f32),
    seed: u32,
) -> (f32, Unit) {
    let y = v * r as f32;
    let x = u * c as f32 + 0.5 * (y.floor() as i32 % 2) as f32;
    let dx = (0.5 - (x.fract() - 0.5).abs()) * r as f32 / c as f32 * (a / b);
    let dy = 0.5 - (y.fract() - 0.5).abs();
    let id = hash(x as i32 % c, y as i32 % r, seed);
    (
        smooth((dx.min(dy) - gap * 0.5) / bevel),
        [id, x.fract() - 0.5, y.fract() - 0.5, 0.0],
    )
}
/// Relief of unstaggered tiles. Gap and bevel are fractions of the shorter tile side.
pub(super) fn grid(
    (u, v): (f32, f32),
    (c, r): (i32, i32),
    [a, b]: Sides,
    (gap, bevel): (f32, f32),
    seed: u32,
) -> (f32, Unit) {
    let (width, height) = (a / c as f32, b / r as f32);
    let short = width.min(height);
    let (x, y) = (u * c as f32, v * r as f32);
    // Rounding can put a point just below 1 into cell c, which is cell 0 again.
    let id = hash(x as i32 % c, y as i32 % r, seed ^ 0x6a09);
    let (x, y) = (x.fract() - 0.5, y.fract() - 0.5);
    let dx = (0.5 - x.abs()) * width / short;
    let dy = (0.5 - y.abs()) * height / short;
    (smooth((dx.min(dy) - gap * 0.5) / bevel), [id, x, y, 0.0])
}

/// Relief of regular hexagons with a corner on top. Rows are sqrt(3)/2 widths apart and
/// every other one is shifted by half a width. Gap and bevel are fractions of the width.
pub(super) fn hexagons(
    (u, v): (f32, f32),
    [c, r]: [i32; 2],
    (gap, bevel): (f32, f32),
    seed: u32,
) -> (f32, Unit) {
    const ROW: f32 = 0.866_025_4;
    let (x, y) = (u * c as f32, v * r as f32);
    // The hexagon around a point is the one with the nearest center.
    let nearest = |row: i32| {
        let x = x - 0.5 * row.rem_euclid(2) as f32;
        let column = x.round();
        let (dx, dy) = (x - column, (y - row as f32) * ROW);
        (dx.hypot(dy), dx, dy, column as i32, row)
    };
    let row = y.floor() as i32;
    let (above, below) = (nearest(row), nearest(row + 1));
    let (_, dx, dy, column, row) = if below.0 < above.0 { below } else { above };
    let edge = 0.5 - dx.abs().max(dx.abs() * 0.5 + dy.abs() * ROW);
    let id = hash(column.rem_euclid(c), row.rem_euclid(r), seed ^ 0xbb67);
    (smooth((edge - gap * 0.5) / bevel), [id, dx, dy, 0.0])
}
/// Relief of planks laid crosswise, each `k` times as long as wide. Along every row, `k`
/// cells of a horizontal plank alternate with cells of `k` vertical ones, and the next row
/// is shifted by one cell. Gap and bevel are fractions of the plank width.
pub(super) fn herringbone(
    (u, v): (f32, f32),
    repeats: [i32; 2],
    k: i32,
    (gap, bevel): (f32, f32),
    seed: u32,
) -> (f32, Unit) {
    let [columns, rows] = repeats.map(|n| 2 * k * n);
    let (x, y) = (u * columns as f32, v * rows as f32);
    let (i, j) = (x as i32, y as i32);
    let step = (i - j).rem_euclid(2 * k);
    // Position along the plank and across it, turned but not mirrored, and its first cell.
    let (along, across, start, salt) = if step < k {
        let along = step as f32 + x.fract();
        (along, y.fract() - 0.5, (i - step, j), 0x3c6e)
    } else {
        let step = 2 * k - 1 - step;
        let along = step as f32 + y.fract();
        (along, 0.5 - x.fract(), (i, j - step), 0xa54f)
    };
    let length = k as f32;
    let edge = along.min(length - along).min(0.5 - across.abs());
    let id = hash(
        start.0.rem_euclid(columns),
        start.1.rem_euclid(rows),
        seed ^ salt,
    );
    (
        smooth((edge - gap * 0.5) / bevel),
        [id, along / length - 0.5, across, 0.0],
    )
}

// Distance to the border between the two nearest sites. Distances use unwrapped neighbors,
// but the jitter and ID use wrapped coordinates so a site's copies match on opposite edges.
pub(super) fn cells(u: f32, v: f32, [columns, rows]: [i32; 2], seed: u32) -> (f32, Unit) {
    let x = u.rem_euclid(1.0) * columns as f32;
    let y = v.rem_euclid(1.0) * rows as f32;
    let mut first = f32::INFINITY;
    let mut second = f32::INFINITY;
    let mut nearest = [0.0; 4];
    for j in (y as i32 - 2)..=(y as i32 + 2) {
        for i in (x as i32 - 2)..=(x as i32 + 2) {
            let h = |k| hash(i.rem_euclid(columns), j.rem_euclid(rows), seed ^ k);
            let dx = i as f32 + 0.12 + 0.76 * h(0x9e37) - x;
            let dy = j as f32 + 0.12 + 0.76 * h(0x51f2) - y;
            let d = dx * dx + dy * dy;
            if d < first {
                second = first;
                first = d;
                nearest = [h(0), -dx, -dy, d.sqrt()]
            } else if d < second {
                second = d
            }
        }
    }
    (second.sqrt() - first.sqrt(), nearest)
}

// A jittered, tapered line in each cell. Check neighbors so that lines can
// cross tile boundaries; hashing uses the same wrapped IDs on either side.
pub(super) fn scratches(
    (u, v): (f32, f32),
    [columns, rows]: [i32; 2],
    width: f32,
    angle: f32,
    seed: u32,
) -> f32 {
    let (x, y) = (u * columns as f32, v * rows as f32);
    let mut mask = 0.0f32;
    for j in (y as i32 - 1)..=(y as i32 + 1) {
        for i in (x as i32 - 1)..=(x as i32 + 1) {
            let h = |k| hash(i.rem_euclid(columns), j.rem_euclid(rows), seed ^ k);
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
