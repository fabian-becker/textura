//! Pictures that a program reads: decoded, made seamless, and scaled down to where neighboring
//! pixels of the result read neighboring texels.
use std::{io::Cursor, sync::Arc};

/// Longest side, and most pixels of one image and of all images of a program.
const MAX_SIDE: u32 = 8192;
const MAX_PIXELS: usize = 4096 * 4096;
const MAX_TOTAL: usize = 4 * MAX_PIXELS;

pub struct Image {
    pub width: usize,
    pub height: usize,
    /// Red, green, blue and alpha, 0..65535. The colors are multiplied by alpha, so that hidden
    /// colors do not bleed into visible ones when texels are averaged.
    texels: Vec<[u16; 4]>,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Image {
    /// `loaded` are the images that the program has already.
    pub fn decode(bytes: &[u8], loaded: &[Arc<Image>]) -> Result<Self, String> {
        let error = |e: png::DecodingError| format!("is not a readable PNG: {e}");
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        // Palettes and less than 8 bits become plain colors.
        decoder.set_transformations(png::Transformations::EXPAND);
        let mut reader = decoder.read_info().map_err(error)?;
        let (width, height) = reader.info().size();
        let pixels = width as usize * height as usize;
        if width.max(height) > MAX_SIDE || pixels > MAX_PIXELS {
            return Err(format!(
                "has {width}x{height} pixels; scale it down to 4096x4096 or less"
            ));
        }
        let others = loaded.iter().map(|image| image.texels.len()).sum::<usize>();
        if pixels + others > MAX_TOTAL {
            return Err(format!(
                "has {width}x{height} pixels, too many with those of the other images; scale \
                 them down to 8192x8192 altogether"
            ));
        }
        let size = reader.output_buffer_size().ok_or("is too large")?;
        let mut data = vec![0; size];
        let frame = reader.next_frame(&mut data).map_err(error)?;
        if (frame.width, frame.height) != (width, height) {
            return Err("is an animation without a full first frame".into());
        }
        let count = frame.color_type.samples();
        let sample = |i: usize| match frame.bit_depth {
            png::BitDepth::Sixteen => u16::from_be_bytes([data[2 * i], data[2 * i + 1]]),
            _ => data[i] as u16 * 257,
        };
        let texels = (0..pixels)
            .map(|i| {
                let color = if count < 3 { [0; 3] } else { [0, 1, 2] };
                let color = color.map(|k| sample(i * count + k));
                if count % 2 == 1 {
                    let [r, g, b] = color;
                    return [r, g, b, u16::MAX];
                }
                let alpha = sample(i * count + count - 1);
                let half = u16::MAX as u32 / 2;
                let [r, g, b] =
                    color.map(|c| ((c as u32 * alpha as u32 + half) / u16::MAX as u32) as u16);
                [r, g, b, alpha]
            })
            .collect();
        Ok(Self {
            width: width as usize,
            height: height as usize,
            texels,
        })
    }

    /// The edges that do not continue each other when the image is repeated.
    pub fn seam(&self) -> Option<&'static str> {
        // Mean difference between line `i` and the one before it, which is the last for line 0.
        let step =
            |i: usize, lines: usize, length: usize, texel: &dyn Fn(usize, usize) -> usize| {
                let before = (i + lines - 1) % lines;
                let difference = |k: usize| {
                    let (a, b) = (self.texels[texel(i, k)], self.texels[texel(before, k)]);
                    (0..4).map(|c| a[c].abs_diff(b[c]) as f64).sum::<f64>()
                };
                (0..length).map(difference).sum::<f64>() / (length as f64 * 4.0 * 65535.0)
            };
        // An edge may be as rough as the roughest place within the image.
        let open = |lines: usize, length: usize, texel: &dyn Fn(usize, usize) -> usize| {
            let inside = (1..lines).map(|i| step(i, lines, length, texel));
            step(0, lines, length, texel) > 1.25 * inside.fold(0.0, f64::max) + 0.01
        };
        let (w, h) = (self.width, self.height);
        match (open(w, h, &|x, y| y * w + x), open(h, w, &|y, x| y * w + x)) {
            (true, true) => Some("opposite edges"),
            (true, false) => Some("left and right edges"),
            (false, true) => Some("top and bottom edges"),
            (false, false) => None,
        }
    }

    /// Make the image seamless. Strips at all edges, `share` of its size wide, fade into a copy
    /// that is shifted by half the image. The edges of the copy lie in the middle, where none of
    /// it shows.
    pub fn blended(mut self, share: f32) -> Self {
        let (w, h) = (self.width, self.height);
        let mean: [f32; 4] = std::array::from_fn(|c| {
            let sum: u64 = self.texels.iter().map(|t| t[c] as u64).sum();
            (sum as f64 / self.texels.len() as f64) as f32
        });
        for (lines, across) in [(w, true), (h, false)] {
            let from = self.texels.clone();
            for (i, out) in self.texels.iter_mut().enumerate() {
                let (x, y) = (i % w, i / w);
                let line = if across { x } else { y };
                let t = (line as f32 + 0.5) / lines as f32;
                let own = smooth(t.min(1.0 - t) / share);
                if own == 1.0 {
                    continue;
                }
                let other = from[if across {
                    y * w + (x + w / 2) % w
                } else {
                    (y + h / 2) % h * w + x
                }];
                // A plain average of two unrelated textures would lose contrast.
                let gain = 1.0 / own.hypot(1.0 - own);
                let blend: [f32; 4] = std::array::from_fn(|c| {
                    let (a, b) = (from[i][c] as f32 - mean[c], other[c] as f32 - mean[c]);
                    mean[c] + (a * own + b * (1.0 - own)) * gain
                });
                let alpha = blend[3].clamp(0.0, 65535.0);
                *out = blend.map(|c| c.clamp(0.0, alpha).round() as u16);
            }
        }
        self
    }

    /// Bytes in memory at another size.
    pub fn bytes(width: usize, height: usize) -> usize {
        width * height * size_of::<[u16; 4]>()
    }
    /// The image at a smaller size, each texel the average of the area it covers.
    pub fn shrunk(&self, width: usize, height: usize) -> Self {
        // The texels under a new one, and the share of it that each one has.
        let under = |i: usize, from: usize, to: usize| {
            let scale = from as f64 / to as f64;
            let (start, end) = (i as f64 * scale, (i + 1) as f64 * scale);
            let last = (end.ceil() as usize).min(from);
            (start as usize..last).map(move |k| {
                let (left, right) = (start.max(k as f64), end.min(k as f64 + 1.0));
                (k, (right - left).max(0.0) / scale)
            })
        };
        let columns: Vec<Vec<_>> = (0..width)
            .map(|x| under(x, self.width, width).collect())
            .collect();
        let mut texels = Vec::with_capacity(width * height);
        for y in 0..height {
            let mut row = vec![[0.0; 4]; width];
            for (line, down) in under(y, self.height, height) {
                let line = &self.texels[line * self.width..][..self.width];
                for (sum, column) in row.iter_mut().zip(&columns) {
                    for &(x, across) in column {
                        (0..4).for_each(|c| sum[c] += line[x][c] as f64 * across * down);
                    }
                }
            }
            texels.extend(row.iter().map(|sum| sum.map(|c| c.round() as u16)));
        }
        Self {
            width,
            height,
            texels,
        }
    }

    /// Color and alpha at a point of the repeated image, 0..1. Exact in the middle of a texel, and
    /// with smooth slopes in between, so that an enlarged height map shows no facets.
    pub fn at(&self, u: f32, v: f32) -> [f32; 4] {
        // Four texels around the point, and their weights on a Catmull-Rom curve.
        let around = |t: f32, n: usize| {
            let t = t * n as f32 - 0.5;
            let first = t.floor() as i32 - 1;
            let t = t - t.floor();
            let weights = [
                ((1.0 - 0.5 * t) * t - 0.5) * t,
                (1.5 * t - 2.5) * t * t + 1.0,
                ((2.0 - 1.5 * t) * t + 0.5) * t,
                (0.5 * t - 0.5) * t * t,
            ];
            let place = |k: i32| (first + k).rem_euclid(n as i32) as usize;
            [0, 1, 2, 3].map(|k| (place(k), weights[k as usize]))
        };
        let (columns, rows) = (around(u, self.width), around(v, self.height));
        let mut sum = [0.0; 4];
        for (y, down) in rows {
            for (x, across) in columns {
                let texel = self.texels[y * self.width + x];
                (0..4).for_each(|c| sum[c] += texel[c] as f32 * across * down);
            }
        }
        let [r, g, b, a] = sum.map(|c| c / 65535.0);
        let color = |c: f32| {
            if a > 0.0 {
                (c / a).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        [color(r), color(g), color(b), a.clamp(0.0, 1.0)]
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use png::{BitDepth, ColorType};

    fn encode(
        (width, height): (u32, u32),
        color: ColorType,
        depth: BitDepth,
        palette: Option<(Vec<u8>, Vec<u8>)>,
        data: &[u8],
    ) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(color);
        encoder.set_depth(depth);
        if let Some((colors, alpha)) = palette {
            encoder.set_palette(colors);
            encoder.set_trns(alpha);
        }
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(data).unwrap();
        writer.finish().unwrap();
        bytes
    }
    /// A PNG with the given texels.
    pub fn draw_on(
        (width, height): (usize, usize),
        texel: impl Fn(usize, usize) -> [u8; 4],
    ) -> Vec<u8> {
        let texels = (0..width * height).flat_map(|i| texel(i % width, i / width));
        let data: Vec<u8> = texels.collect();
        let size = (width as u32, height as u32);
        encode(size, ColorType::Rgba, BitDepth::Eight, None, &data)
    }
    /// A square one.
    pub fn draw(n: usize, texel: impl Fn(usize, usize) -> [u8; 4]) -> Vec<u8> {
        draw_on((n, n), texel)
    }
    fn decode(bytes: &[u8]) -> Result<Image, String> {
        Image::decode(bytes, &[])
    }
    fn texel(image: &Image, x: usize, y: usize) -> [f32; 4] {
        let place = |k: usize, n: usize| (k as f32 + 0.5) / n as f32;
        image.at(place(x, image.width), place(y, image.height))
    }

    #[test]
    fn every_kind_of_png_is_read_exactly() {
        use ColorType::*;
        let byte = |v: u8| v as f32 / 255.0;
        let palette = (vec![255, 0, 0, 10, 20, 30], vec![255, 51]);
        for (color, depth, palette, data, expected) in [
            (
                Rgb,
                BitDepth::Eight,
                None,
                vec![1, 2, 3, 250, 128, 0],
                [
                    [byte(1), byte(2), byte(3), 1.0],
                    [byte(250), byte(128), 0.0, 1.0],
                ],
            ),
            (
                Rgba,
                BitDepth::Eight,
                None,
                vec![255, 0, 255, 51, 9, 9, 9, 0],
                [[1.0, 0.0, 1.0, 0.2], [0.0; 4]],
            ),
            (
                Grayscale,
                BitDepth::One,
                None,
                vec![0b0100_0000],
                [[0.0, 0.0, 0.0, 1.0], [1.0; 4]],
            ),
            (
                Grayscale,
                BitDepth::Sixteen,
                None,
                vec![0x12, 0x34, 0xff, 0xfe],
                [[0x1234 as f32 / 65535.0; 3], [0xfffe as f32 / 65535.0; 3]]
                    .map(|[r, g, b]| [r, g, b, 1.0]),
            ),
            (
                GrayscaleAlpha,
                BitDepth::Eight,
                None,
                vec![51, 255, 255, 51],
                [[0.2, 0.2, 0.2, 1.0], [1.0, 1.0, 1.0, 0.2]],
            ),
            (
                Indexed,
                BitDepth::Two,
                Some(palette),
                vec![0b0001_0000],
                [[1.0, 0.0, 0.0, 1.0], [byte(10), byte(20), byte(30), 0.2]],
            ),
        ] {
            let image = decode(&encode((2, 1), color, depth, palette, &data)).unwrap();
            for (x, expected) in expected.iter().enumerate() {
                let found = texel(&image, x, 0);
                // Colors under a low alpha have fewer steps.
                let near = |(a, b): (&f32, &f32)| (a - b).abs() < 0.00004;
                assert!(
                    found.iter().zip(expected).all(near),
                    "{color:?} {x}: {found:?}"
                );
            }
        }
    }
    #[test]
    fn damaged_and_huge_files_are_refused() {
        let good = draw(16, |x, y| [x as u8 * 16, y as u8 * 16, 0, 255]);
        let refused = |bytes: &[u8], loaded: &[Arc<Image>], message: &str| {
            let error = Image::decode(bytes, loaded).err().unwrap();
            assert!(error.contains(message), "{error}");
        };
        for end in [0, 7, 20, good.len() / 2] {
            refused(&good[..end], &[], "not a readable PNG");
        }
        refused(b"not an image at all", &[], "not a readable PNG");
        // The header alone decides, before any memory is taken.
        let claim = |width: u32, height: u32| {
            let mut bytes = Vec::new();
            let encoder = png::Encoder::new(&mut bytes, width, height);
            let mut writer = encoder.write_header().unwrap();
            writer.write_chunk(png::chunk::IDAT, &[]).unwrap();
            drop(writer);
            bytes
        };
        refused(&claim(8193, 1), &[], "8193x1 pixels; scale it down");
        refused(&claim(8192, 2049), &[], "scale it down to 4096x4096");
        let full = Arc::new(Image {
            width: 4096,
            height: 4096,
            texels: vec![[0; 4]; 4096 * 4096],
        });
        let loaded = [0; 4].map(|_| full.clone());
        assert!(Image::decode(&good, &loaded[..3]).is_ok());
        refused(
            &claim(4096, 4096),
            &loaded,
            "with those of the other images",
        );
    }
    #[test]
    fn open_edges_are_found_and_blended() {
        let wave = |k: usize| 0.5 + 0.4 * (k as f32 / 32.0 * std::f32::consts::TAU).sin();
        let gray = |v: f32| [(v * 255.0) as u8, 90, 40, 255];
        let seam = |bytes: &[u8]| decode(bytes).unwrap().seam();
        let ramp = |k: usize| k as f32 / 31.0;
        assert_eq!(seam(&draw(32, |x, y| gray(wave(x) * wave(y)))), None);
        // Hard edges at the border are fine where the image has them inside as well.
        assert_eq!(
            seam(&draw(32, |x, y| gray(((x / 8 + y / 8) % 2) as f32))),
            None
        );
        assert_eq!(seam(&draw(1, |_, _| [9; 4])), None);
        let (across, down, both) = (
            draw(32, |x, y| gray(ramp(x) * wave(y))),
            draw(32, |x, y| gray(ramp(y) * wave(x))),
            draw(32, |x, y| gray((ramp(y) + ramp(x)) / 2.0)),
        );
        assert_eq!(seam(&across), Some("left and right edges"));
        assert_eq!(seam(&down), Some("top and bottom edges"));
        assert_eq!(seam(&both), Some("opposite edges"));
        for bytes in [across, down, both] {
            let before = decode(&bytes).unwrap();
            for share in [0.1, 0.25, 0.5] {
                let after = decode(&bytes).unwrap().blended(share);
                assert_eq!(after.seam(), None, "{share}");
                assert!(after.texels.iter().all(|t| t[3] == u16::MAX));
                let inner = (32.0 * share).ceil() as usize..(32.0 * (1.0 - share)) as usize;
                for i in inner.clone() {
                    for k in inner.clone() {
                        assert_eq!(after.texels[i * 32 + k], before.texels[i * 32 + k]);
                    }
                }
            }
        }
        // Two unrelated halves of noise keep the contrast that each one had.
        let speck = |x: usize, y: usize| ((x * 7919 + y * 104_729 + x * y * 31) % 251) as u8;
        let noise = decode(&draw(64, |x, y| [speck(x, y), 0, 0, 255])).unwrap();
        let spread = |image: &Image| {
            let red = image.texels.iter().map(|t| t[0] as f64);
            let mean = red.clone().sum::<f64>() / 4096.0;
            (red.map(|r| (r - mean).powi(2)).sum::<f64>() / 4096.0).sqrt()
        };
        let before = spread(&noise);
        assert!((spread(&noise.blended(0.5)) / before - 1.0).abs() < 0.06);
        for n in [1, 2, 3, 5] {
            decode(&draw(n, |x, y| [x as u8 * 50, y as u8 * 50, 0, 255]))
                .unwrap()
                .blended(0.5);
        }
    }
    #[test]
    fn shrinking_averages_areas() {
        let image = decode(&draw(30, |x, y| [(x * 8) as u8, (y * 8) as u8, 255, 255])).unwrap();
        for n in [1, 7, 15, 29, 30] {
            let small = image.shrunk(n, n);
            for c in 0..4 {
                let mean = |image: &Image| {
                    let sum = image.texels.iter().map(|t| t[c] as f64).sum::<f64>();
                    sum / image.texels.len() as f64
                };
                assert!((mean(&small) - mean(&image)).abs() < 0.5, "{n} {c}");
            }
        }
        // What is transparent has no color to give.
        let color = |x: usize, _| match x % 2 {
            0 => [0, 255, 0, 255],
            _ => [255, 0, 0, 0],
        };
        let small = decode(&draw(8, color)).unwrap().shrunk(1, 1);
        let [r, g, b, a] = small.at(0.3, 0.7);
        assert!(r == 0.0 && b == 0.0 && g > 0.9999 && (a - 0.5).abs() < 0.0001);
    }
    #[test]
    fn enlarging_is_smooth_and_wraps() {
        let image = decode(&draw(8, |x, _| {
            let t = (x as f32 / 8.0 * std::f32::consts::TAU).sin();
            [(127.5 + 100.0 * t) as u8, 0, 0, 255]
        }))
        .unwrap();
        let at = |i: i32| image.at(i as f32 / 800.0, 0.4)[0];
        for i in 0..800 {
            assert!((at(i) - at(i + 800)).abs() < 0.0001);
            // The slope changes slowly everywhere, also where one texel ends.
            let bend = at(i - 1) - 2.0 * at(i) + at(i + 1);
            assert!(bend.abs() < 0.0002, "{i}: {bend}");
        }
    }
}
