//! Scalar neighborhood effects. All distances in scripts are fractions of a tile.
use super::patterns::mix;
use crate::lang::Filter;
use std::f32::consts::FRAC_1_SQRT_2 as D;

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

pub(super) struct Field {
    pub size: usize,
    pub data: Vec<f32>,
}
impl Field {
    fn at(&self, x: f32, y: f32) -> f32 {
        let n = self.size;
        let (ix, iy) = (x.floor(), y.floor());
        let (a, b) = (
            (ix as i32).rem_euclid(n as i32) as usize,
            (iy as i32).rem_euclid(n as i32) as usize,
        );
        let next = (a + 1) % n;
        let row = |j| mix(self.data[j * n + a], self.data[j * n + next], x - ix);
        mix(row(b), row((b + 1) % n), y - iy)
    }

    pub fn filter(&self, i: usize, op: Filter, fields: &[Option<Field>]) -> f32 {
        let n = self.size;
        let (x, y) = ((i % n) as f32, (i / n) as f32);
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
