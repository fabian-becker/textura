//! Scalar neighborhood effects. Distances in programs are fractions of the shorter tile side.
use super::patterns::mix;
use crate::lang::{Filter, Transform};
use std::{f32::consts::FRAC_1_SQRT_2 as D, thread};

const RAYS: [(f32, f32); 8] = [
    (1.0, 0.0),
    (D, D),
    (0.0, 1.0),
    (-D, D),
    (-1.0, 0.0),
    (-D, -D),
    (0.0, -1.0),
    (D, -D),
];

/// Fill the rows of an image, spread over the processor cores.
fn fill<T: Clone + Default + Send>(
    width: usize,
    height: usize,
    row: impl Fn(usize, &mut [T]) + Sync,
) -> Vec<T> {
    let mut image = vec![T::default(); width * height];
    let workers = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(height);
    let rows = height.div_ceil(workers);
    let row = &row;
    thread::scope(|scope| {
        for (part, block) in image.chunks_mut(rows * width).enumerate() {
            scope.spawn(move || {
                for (k, out) in block.chunks_mut(width).enumerate() {
                    row(part * rows + k, out);
                }
            });
        }
    });
    image
}
/// An image with rows of `width` values, with its rows and columns exchanged.
fn transposed(image: &[f32], width: usize) -> Vec<f32> {
    fill(image.len() / width, width, |x, column| {
        for (y, out) in column.iter_mut().enumerate() {
            *out = image[y * width + x];
        }
    })
}
/// Mean of a wrapped row over `reach` pixels to either side of each one. The pixels at the
/// ends of the window count in part, so that the reach need not be a whole number.
fn average(from: &[f32], to: &mut [f32], reach: f32) {
    let n = from.len() as isize;
    let whole = reach as isize;
    let part = (reach - whole as f32) as f64;
    let at = |i: isize| from[i.rem_euclid(n) as usize] as f64;
    let mut sum: f64 = (-whole..=whole).map(at).sum();
    for (i, out) in (0..).zip(to) {
        let ends = at(i - whole - 1) + at(i + whole + 1);
        *out = ((sum + part * ends) / (2.0 * reach as f64 + 1.0)) as f32;
        sum += at(i + whole + 1) - at(i - whole);
    }
}
/// Distance in pixels along a wrapped row to where its values reach 0.5, which is mostly
/// between two pixels. 0 where they are higher, infinite if they never are.
fn beside(row: &[f32]) -> Vec<f64> {
    let n = row.len();
    let mut nearest = vec![f64::INFINITY; n];
    for step in [1, n - 1] {
        let mut gap = f64::INFINITY;
        // Twice around in each direction, to come to the start of the row from its end.
        for k in 0..2 * n {
            let i = k * step % n;
            let (here, before) = (row[i] as f64, row[(i + n - step) % n] as f64);
            gap = if here >= 0.5 {
                0.0
            } else if before >= 0.5 {
                (0.5 - here) / (before - here)
            } else {
                gap + 1.0
            };
            nearest[i] = nearest[i].min(gap);
        }
    }
    nearest
}
/// Minimum of `heights[i] + (x - i)²` over all `i` for every `x` on a wrapped line, by the
/// lower envelope of these parabolas (Felzenszwalb and Huttenlocher).
fn lowest(heights: &[f64]) -> impl Iterator<Item = f64> {
    let n = heights.len() as i32;
    let height = |i: i32| heights[i.rem_euclid(n) as usize];
    // The place and height of each parabola of the envelope, and where it begins.
    let mut hull: Vec<(f64, f64, f64)> = Vec::new();
    // Nothing on a wrapped line is farther than half of it.
    for i in -n / 2..n + n / 2 {
        let (at, high) = (i as f64, height(i));
        if high == f64::INFINITY {
            continue;
        }
        let mut begin = f64::NEG_INFINITY;
        while let Some(&(last, low, start)) = hull.last() {
            begin = (high + at * at - low - last * last) / (2.0 * (at - last));
            if begin > start {
                break;
            }
            hull.pop();
            begin = f64::NEG_INFINITY;
        }
        hull.push((at, high, begin));
    }
    let mut k = 0;
    (0..n).map(move |x| {
        let x = x as f64;
        while hull.get(k + 1).is_some_and(|next| next.2 <= x) {
            k += 1;
        }
        hull.get(k)
            .map_or(f64::INFINITY, |(at, high, _)| high + (x - at).powi(2))
    })
}
/// Distance to the outline of the area where the values are at least 0.5, in pixels and with
/// rows and columns exchanged. Uses the points where the outline crosses the rows.
fn to_outline(image: &[f32], width: usize) -> Vec<f32> {
    let height = image.len() / width;
    let rows = fill(width, height, |y, out| {
        for (out, gap) in out.iter_mut().zip(beside(&image[y * width..][..width])) {
            *out = gap as f32
        }
    });
    fill(height, width, |x, column| {
        let square = |y| (rows[y * width + x] as f64).powi(2);
        let squares: Vec<f64> = (0..height).map(square).collect();
        for (out, square) in column.iter_mut().zip(lowest(&squares)) {
            *out = square.sqrt() as f32
        }
    })
}

pub(super) struct Field {
    pub width: usize,
    pub height: usize,
    /// Pixels per unit of length.
    pub unit: usize,
    pub data: Vec<f32>,
}
impl Field {
    fn at(&self, x: f32, y: f32) -> f32 {
        let (w, h) = (self.width, self.height);
        let (ix, iy) = (x.floor(), y.floor());
        let (a, b) = (
            (ix as i32).rem_euclid(w as i32) as usize,
            (iy as i32).rem_euclid(h as i32) as usize,
        );
        let next = (a + 1) % w;
        let row = |j| mix(self.data[j * w + a], self.data[j * w + next], x - ix);
        mix(row(b), row((b + 1) % h), y - iy)
    }

    pub fn transform(mut self, how: Transform) -> Self {
        self.data = match how {
            Transform::Blur(radius) => self.blur(radius * self.unit as f32),
            Transform::Distance => self.distance(),
        };
        self
    }
    /// Three box averages per axis come close to a Gaussian that ends at the radius.
    fn blur(&self, radius: f32) -> Vec<f32> {
        let smooth_rows = |image: &[f32], width: usize| {
            fill(width, image.len() / width, |y, row| {
                let mut other = image[y * width..][..width].to_vec();
                average(&other, row, radius / 3.0);
                average(row, &mut other, radius / 3.0);
                average(&other, row, radius / 3.0);
            })
        };
        let (w, h) = (self.width, self.height);
        let columns = transposed(&smooth_rows(&self.data, w), w);
        transposed(&smooth_rows(&columns, h), h)
    }
    /// In units of length. If the field stays below 0.5, it is the longer side everywhere.
    fn distance(&self) -> Vec<f32> {
        let (w, h) = (self.width, self.height);
        // A flat stretch of the outline crosses few rows but many columns, and vice versa.
        let across = to_outline(&transposed(&self.data, w), h);
        let down = transposed(&to_outline(&self.data, w), h);
        let nearer = across.iter().zip(&down).map(|(a, b)| a.min(*b));
        nearer
            .map(|d| d.min(w.max(h) as f32) / self.unit as f32)
            .collect()
    }

    pub fn filter(&self, i: usize, op: Filter, fields: &[Option<Field>]) -> f32 {
        let n = self.unit;
        let (x, y) = ((i % self.width) as f32, (i / self.width) as f32);
        let center = self.data[i];
        let sample = |dx: f32, dy: f32, r: f32| self.at(x + dx * r, y + dy * r);
        match op {
            Filter::Curvature(r) => {
                let mut sum = 0.0;
                for (dx, dy) in RAYS {
                    sum += center - sample(dx, dy, r * n as f32);
                }
                (0.5 + sum / 8.0).clamp(0.0, 1.0)
            }
            Filter::Erode(r) => {
                // Sample two rings, not an unbounded square window at high resolutions.
                let mut low = center;
                for (dx, dy) in RAYS {
                    for step in [0.5, 1.0] {
                        low = low.min(sample(dx, dy, step * r * n as f32));
                    }
                }
                low
            }
            Filter::SlopeBlur(guide, r) => {
                let guide = fields[guide].as_ref().unwrap();
                let step = (r * n as f32 * 0.25).max(1.0);
                let gx = guide.at(x + step, y) - guide.at(x - step, y);
                let gy = guide.at(x, y + step) - guide.at(x, y - step);
                // A flat guide is an exact identity. Cap displacement at r.
                let length = gx.hypot(gy);
                if length == 0.0 {
                    return center;
                }
                let scale = r * n as f32 / length.max(0.25);
                let mut sum = 0.0;
                for k in 1..=4 {
                    sum += sample(gx, gy, scale * k as f32 * 0.25) - center;
                }
                center + sum / 5.0
            }
            Filter::Occlusion(r, depth) => {
                // Approximate the horizon in eight directions, sampling near and far relief.
                let mut blocked = 0.0;
                for (dx, dy) in RAYS {
                    let mut slope = 0.0f32;
                    for step in [0.125, 0.25, 0.5, 1.0] {
                        let dist = (r * step).max(1.0 / n as f32);
                        let rise = sample(dx, dy, dist * n as f32) - center;
                        slope = slope.max(rise * depth / dist);
                    }
                    blocked += slope / slope.hypot(1.0);
                }
                1.0 - blocked / 8.0
            }
        }
    }
}
