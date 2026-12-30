use super::*;

fn baked(src: &str) -> Maps {
    baked_on((16, 16), src)
}
fn baked_on((width, height): (usize, usize), src: &str) -> Maps {
    crate::render::bake(&crate::lang::compile(src, &()).unwrap(), width, height).unwrap()
}
fn lit(channels: &str, n: Rgb) -> [u8; 3] {
    let maps = baked(&format!("pbr(albedo=0.6, {channels})"));
    shade(&Lit::new(&maps), 0, unit(n))
}

#[test]
fn tint_multiplies_the_preview_but_not_the_maps() {
    let plain = baked("pbr(albedo=\"#c0c0c0\")");
    let tinted = baked("pbr(albedo=\"#c0c0c0\", preview_tint=\"#ff8040\")");
    let product = baked("pbr(albedo=\"#c0c0c0\" * \"#ff8040\")");
    assert_eq!(plain.pixels, tinted.pixels);
    let up = [0.0, 0.0, 1.0];
    let [a, b] = [&tinted, &product].map(|m| shade(&Lit::new(m), 0, up));
    assert!((0..3).all(|c| a[c].abs_diff(b[c]) <= 1), "{a:?} {b:?}");
    assert_ne!(preview(&plain).unwrap(), preview(&tinted).unwrap());
}
/// Decoded contact sheet and its width.
fn sheet(m: &Maps) -> (Vec<u8>, usize) {
    let png = preview(m).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let width = reader.next_frame(&mut data).unwrap().width as usize;
    (data, width)
}
/// Its mean colour inside a rectangle.
fn sheet_mean(m: &Maps, x: std::ops::Range<usize>, y: std::ops::Range<usize>) -> [f32; 3] {
    let (data, width) = sheet(m);
    let count = (x.len() * y.len()) as f32;
    let mut sum = [0.0; 3];
    for (x, y) in y.flat_map(|y| x.clone().map(move |x| (x, y))) {
        (0..3).for_each(|c| sum[c] += data[(y * width + x) * 3 + c] as f32 / count);
    }
    sum
}
#[test]
fn preview_shows_emission_and_transparency() {
    let base = "m = checker(2, 2) pbr(albedo=0.1, roughness=1";
    let dark = baked(&format!("{base})"));
    let glowing = baked(&format!(
        "{base}, emission=m*\"#ff4000\", emission_strength=4)"
    ));
    // The middle of the sphere and a corner of the tile panel.
    for (x, y) in [(150..180, 160..190), (330..400, 40..110)] {
        let [r, _, b] = sheet_mean(&glowing, x.clone(), y.clone());
        let [plain, ..] = sheet_mean(&dark, x, y);
        assert!(r > plain + 25.0 && r > b + 25.0, "{r} {plain} {b}");
    }
    // Light spills over to dark pixels at an edge, but not to the middle of a cell.
    let lit = Lit::new(&glowing);
    let [edge, middle] = [3 * 16 + 7, 3 * 16 + 3].map(|i| {
        assert_eq!(glowing.pixels[i].emission, [0; 3]);
        lit.emitted(i).unwrap()[0]
    });
    assert!(edge > 0.05 && middle < 0.01, "{edge} {middle}");

    // Transparent areas show the squares behind them, on both lit panels.
    let clear = baked("pbr(albedo=\"#ff0000\", opacity=0)");
    for left in [14, 14 + 300 + 8] {
        let [a, b] = [9, 10].map(|column| {
            let (x, y) = (left + column * 15, 30 + 9 * 15);
            sheet_mean(&clear, x + 4..x + 11, y + 4..y + 11)
        });
        assert!((a[0] - b[0]).abs() > 12.0, "{a:?} {b:?}");
        assert!(a[2] > a[0], "no red shows: {a:?}");
    }
    // Blending mixes with them, a cutout is all or nothing.
    let up = [0.0, 0.0, 1.0];
    let show = |options: &str| {
        let maps = baked(&format!("pbr(albedo=1, opacity=0.4{options})"));
        Lit::new(&maps).over(0, up, || [0; 3])[0]
    };
    let solid = lit_white();
    assert!(show("").abs_diff((solid as f32 * 0.4) as u8) < 2);
    assert_eq!(show(", cutout=0.4"), solid);
    assert_eq!(show(", cutout=0.41"), 0);
}
#[test]
fn preview_keeps_the_shape_of_a_map() {
    assert_eq!(tiling(&baked("pbr(albedo=1)")).0, [2.0, 2.0]);
    // The far half of the map is white, the near half black.
    for (shape, half, repeat) in [
        ((64, 32), "threshold(0, grid(0,0).x)", [1.0, 2.0]),
        ((32, 64), "threshold(0, grid(0,0).y)", [2.0, 1.0]),
        ((256, 16), "threshold(0, grid(0,0).x)", [1.0, 16.0]),
    ] {
        let m = baked_on(shape, &format!("pbr(albedo={half}, roughness=1)"));
        let wide = shape.0 > shape.1;
        let (data, width) = sheet(&m);
        let at = |x: usize, y: usize| {
            let i = (y * width + x) * 3;
            [data[i], data[i + 1], data[i + 2]]
        };
        // The tile panel is square and shows the longer side once, with its ends joined in
        // the middle.
        let lit = |k: usize| {
            if wide {
                at(322 + k, 180)
            } else {
                at(472, 30 + k)
            }
        };
        assert!((20..140).all(|k| lit(k)[0] > 180), "{shape:?}");
        assert!((160..280).all(|k| lit(k)[0] < 90), "{shape:?}");
        assert_eq!(tiling(&m).0, repeat);
        // The sphere shows the shorter side from pole to pole, and the other at that scale.
        let turn = 0.5f32.sqrt();
        for (x, y, right, down) in [(turn, 0.0, 0.25, 0.0), (0.0, -turn, 0.0, 0.25)] {
            let (i, _) = sphere_hit(&m, x, y).unwrap();
            let short = shape.0.min(shape.1) as f32;
            let place = |size: usize, way: f32| (size as f32 * 0.5 + way * short) as usize;
            let expected = (place(shape.0, right), place(shape.1, down));
            assert!((i % shape.0).abs_diff(expected.0) <= 1, "{shape:?}: {i}");
            assert!((i / shape.0).abs_diff(expected.1) <= 1, "{shape:?}: {i}");
        }
        // The first panel below is the albedo, in the proportions of the map.
        let at = |x: usize, y: usize| at(14 + x, 30 + 300 + 24 + y);
        let across = (0..).take_while(|&x| at(x, 6) != BACKGROUND).count();
        let down = (0..).take_while(|&y| at(50, y) != BACKGROUND).count();
        let shown = across as f32 / down as f32 * shape.1 as f32 / shape.0 as f32;
        assert!((shown - 1.0).abs() < 0.03, "{across}x{down} for {shape:?}");
        let far = if wide {
            at(across * 3 / 4, 6)
        } else {
            at(50, down * 3 / 4)
        };
        assert_eq!(
            (at(across / 4, down / 4), far),
            ([0; 3], [255; 3]),
            "{shape:?}"
        );
    }
}
#[test]
fn glow_is_round_on_every_map() {
    for shape in [(64, 64), (128, 64), (64, 200), (600, 200)] {
        let m = baked_on(
            shape,
            "pbr(albedo=0, emission=disc(0.04, 0.01), emission_strength=4)",
        );
        let lit = Lit::new(&m);
        let short = shape.0.min(shape.1);
        let at = |x: usize, y: usize| lit.emitted(y % shape.1 * shape.0 + x % shape.0).unwrap()[0];
        let middle = (shape.0 / 2, shape.1 / 2);
        let near = short / 14;
        let right = at(middle.0 + near, middle.1);
        assert!(right > 0.02, "{shape:?}: {right}");
        for other in [
            at(middle.0 - 1 - near, middle.1),
            at(middle.0, middle.1 + near),
            at(middle.0, middle.1 - 1 - near),
        ] {
            assert!(
                (other / right - 1.0).abs() < 0.15,
                "{shape:?}: {right} {other}"
            );
        }
        assert!(at(middle.0, middle.1 + short / 3) < 0.001, "{shape:?}");
    }
}
fn lit_white() -> u8 {
    shade(&Lit::new(&baked("pbr(albedo=1)")), 0, [0.0, 0.0, 1.0])[0]
}
#[test]
fn preview_shows_gloss_and_occlusion() {
    let half_way = [-0.48, 0.64, 1.60];
    let away = [0.7, -0.5, 0.5];
    // A smooth dielectric has a clear highlight, a rough one does not.
    assert!(lit("roughness=0.15", half_way)[0] > 240);
    assert!(lit("roughness=0.95", half_way)[0] < 200);
    // Occlusion removes the soft light, so it is strongest away from the key.
    let [open, shut] = ["ao=1", "ao=0"].map(|ao| lit(ao, away)[0]);
    assert!(open > 60 && shut < 5, "{open} {shut}");
    assert!(lit("ao=0", half_way)[0] > 100);
}
