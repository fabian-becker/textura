//! Seamless UV-space kernels shared by the graph sampler and neighborhood filters.
use crate::lang::CellField;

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
pub(super) fn noise(u: f32, v: f32, period: i32, seed: u32) -> f32 {
    rectangular_noise(u, v, period, period, seed)
}
pub(super) fn rectangular_noise(u: f32, v: f32, columns: i32, rows: i32, seed: u32) -> f32 {
    let (x, y) = (u * columns as f32, v * rows as f32);
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let h = |a, b| hash((i + a) % columns, (j + b) % rows, seed);
    let (s, t) = (smooth(x.fract()), smooth(y.fract()));
    mix(mix(h(0, 0), h(1, 0), s), mix(h(0, 1), h(1, 1), s), t)
}
pub(super) fn brick_coords(u: f32, v: f32, r: i32, c: i32) -> (f32, f32) {
    let y = v * r as f32;
    (u * c as f32 + 0.5 * (y.floor() as i32 % 2) as f32, y)
}

// Distances use unwrapped neighbors, but the jitter and ID use wrapped
// coordinates so a site's copies match on opposite edges.
pub(super) fn cells(u: f32, v: f32, n: i32, seed: u32, field: CellField) -> f32 {
    let (x, y) = (u.rem_euclid(1.0) * n as f32, v.rem_euclid(1.0) * n as f32);
    let mut first = f32::INFINITY;
    let mut second = f32::INFINITY;
    let mut id = 0.0;
    for j in (y as i32 - 2)..=(y as i32 + 2) {
        for i in (x as i32 - 2)..=(x as i32 + 2) {
            let h = |k| hash(i.rem_euclid(n), j.rem_euclid(n), seed ^ k);
            let dx = i as f32 + 0.12 + 0.76 * h(0x9e37) - x;
            let dy = j as f32 + 0.12 + 0.76 * h(0x51f2) - y;
            let d = dx * dx + dy * dy;
            if d < first {
                second = first;
                first = d;
                id = h(0)
            } else if d < second {
                second = d
            }
        }
    }
    match field {
        CellField::Id => id,
        CellField::Distance => first.sqrt(),
        CellField::Edge => second.sqrt() - first.sqrt(),
    }
}

// A jittered, tapered line in each cell. Check neighbors so that lines can
// cross tile boundaries; hashing uses the same wrapped IDs on either side.
pub(super) fn scratches(u: f32, v: f32, n: i32, width: f32, angle: f32, seed: u32) -> f32 {
    let (x, y) = (u * n as f32, v * n as f32);
    let mut mask = 0.0f32;
    for j in (y as i32 - 1)..=(y as i32 + 1) {
        for i in (x as i32 - 1)..=(x as i32 + 1) {
            let h = |k| hash(i.rem_euclid(n), j.rem_euclid(n), seed ^ k);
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
