use super::*;
use crate::graph::{Alpha, Part, Transform};
use crate::image::tests::{draw, draw_on};
use crate::lang;
use crate::source::{Files, Loaded};
/// Compile a program that needs no files.
fn compile(src: &str) -> Result<Program, String> {
    lang::compile(src, &())
}
/// Square maps.
fn bake(program: &Program, size: usize) -> Result<Maps, String> {
    super::bake(program, size, size)
}
#[test]
fn recipe_periodicity() {
    for src in [
        include_str!("../../examples/brick.tex"),
        include_str!("../../examples/marble.tex"),
        include_str!("../../examples/rust.tex"),
        include_str!("../../examples/slate.tex"),
        include_str!("../../examples/paint.tex"),
    ] {
        let program = compile(src).unwrap();
        let scene = Scene::new(&program, 64, 64);
        let mut state = State::new(&scene);
        let ready = Ready::new(&scene);
        let steps: Vec<_> = (0..program.nodes.len())
            .map(|node| Step {
                node,
                cached: false,
            })
            .collect();
        for i in 0..64 {
            let u = (i as f32 + 0.5) / 64.0;
            let mut sample = |x, y| {
                scene.sample((x, y), 0, &steps, &ready, &mut state).unwrap();
                program.pixel(&state.values)
            };
            assert_eq!(sample(u, 0.375), sample(u - 1.0, 1.375));
        }
    }
}
#[test]
fn flat_filters_are_neutral() {
    let p = compile(
        "h=0.25 e=erode(h,0.1) b=slope_blur(e,h,0.05)
     pbr(albedo=curvature(b,0.05),height=b,ao=occlusion(b,0.1,0.02))",
    )
    .unwrap();
    let m = bake(&p, 32).unwrap();
    assert!(m.has_ao);
    assert!(
        m.pixels
            .iter()
            .all(|p| p.ao == 255 && p.height == 16384 && p.albedo == [128; 3])
    );
}
/// A field with rows of `width` values, and as many pixels per unit as its shorter side has.
fn field(width: usize, data: Vec<f32>) -> Field {
    let height = data.len() / width;
    Field {
        width,
        height,
        unit: width.min(height) as f32,
        data,
    }
}
#[test]
fn relief_wraps_and_shades_valleys_not_peaks() {
    // The radius is one pixel, also on longer maps.
    let r = 1.0 / 16.0;
    for (width, height) in [(16, 16), (40, 16), (16, 24)] {
        let mut f = field(width, vec![1.0; width * height]);
        f.data[0] = 0.0;
        let value = |i, filter| f.filter(i, filter, &[]);
        for i in [1, width - 1, width, width * (height - 1)] {
            assert_eq!(value(i, Filter::Erode(r)), 0.0);
            assert!(value(i, Filter::Curvature(r)) > 0.5);
            assert_eq!(value(i, Filter::Occlusion(r, 0.1)), 1.0);
        }
        for i in [2, width * 2, width - 2, width * (height - 2)] {
            assert_eq!(value(i, Filter::Erode(r)), 1.0);
        }
        assert!(value(0, Filter::Curvature(r)) < 0.5);
        assert!(value(0, Filter::Occlusion(r, 0.1)) < 0.5);
        assert_eq!(value(0, Filter::Occlusion(r, 0.0)), 1.0);
    }
}
/// A field that is 1 at the given pixels and 0 elsewhere.
fn dots((width, height): (usize, usize), set: &[(usize, usize)]) -> Field {
    let mut data = vec![0.0; width * height];
    set.iter().for_each(|(x, y)| data[y * width + x] = 1.0);
    field(width, data)
}
#[test]
fn blur_spreads_evenly_and_wraps() {
    for (width, height) in [(32, 32), (45, 45), (50, 32), (32, 81)] {
        // A light in the corner reaches the same way over all edges.
        let light = dots((width, height), &[(0, 0)]);
        let blurred = light.transform(Transform::Blur(0.25)).data;
        let at = |x: usize, y: usize| blurred[y % height * width + x % width];
        assert!((blurred.iter().sum::<f32>() - 1.0).abs() < 0.0001);
        let size = width.min(height);
        let radius = size as f32 * 0.25;
        for k in 1..size / 2 {
            let value = at(k, 0);
            for other in [at(width - k, 0), at(0, k), at(0, height - k)] {
                assert!((value - other).abs() < 1e-6, "{k}");
            }
            // It fades out and ends at the radius.
            assert!(value <= at(k - 1, 0) && (value > 0.0 || k as f32 > radius - 1.0));
            assert!(value == 0.0 || (k as f32) < radius + 2.0, "{k}: {value}");
        }
    }
    // What is below one pixel changes little, a flat field nothing.
    let small = dots((32, 32), &[(5, 5)]);
    let small = small.transform(Transform::Blur(0.001)).data;
    assert!(small[5 * 32 + 5] > 0.85);
    let flat = field(32, vec![0.3; 32 * 32]);
    let flat = flat.transform(Transform::Blur(0.2)).data;
    assert!(flat.iter().all(|&x| x == 0.3));
}
#[test]
fn distance_is_exact_and_wraps() {
    // Single pixels far apart, compared with a search through all of them.
    let set = [(1, 1), (30, 4), (15, 20), (4, 29), (22, 13)];
    for (width, height) in [(32, 32), (45, 45), (70, 32), (31, 99)] {
        let found = dots((width, height), &set).transform(Transform::Distance);
        let short = width.min(height) as f32;
        for (i, &found) in found.data.iter().enumerate() {
            let (x, y) = (i % width, i / width);
            let axis = |a: usize, b: usize, side: usize| {
                let way = a.abs_diff(b);
                way.min(side - way) as f32
            };
            // The outline crosses rows and columns half a pixel beside a single set one.
            let less = |d: f32| (d - 0.5).max(0.0);
            let expected = set
                .iter()
                .map(|p| (axis(x, p.0, width), axis(y, p.1, height)))
                .map(|(a, b)| less(a).hypot(b).min(a.hypot(less(b))))
                .fold(f32::INFINITY, f32::min);
            assert!((found * short - expected).abs() < 0.0001, "{x} {y}");
        }
    }
    // Where there is nothing, it is the longer side.
    for (shape, far) in [((16, 16), 1.0), ((48, 16), 3.0), ((16, 24), 1.5)] {
        let empty = dots(shape, &[]).transform(Transform::Distance).data;
        assert!(empty.iter().all(|&d| d == far));
    }
    // Smooth fields place the outline between the pixels.
    let field = |src: &str| {
        let p = compile(&format!("pbr(albedo=0,height={src})")).unwrap();
        let mut budget = Budget::default();
        let scene = Scene::new(&p, 128, 128);
        let ready = prepare(&scene, &[p.height], &mut budget).unwrap();
        let collect = |values: &[Rgb]| values[p.height][0];
        raster(&scene, &ready, &[p.height], (&mut budget, 1), collect).unwrap()
    };
    let around = field("distance(disc(0.21,0.02))");
    let within = field("distance(1-disc(0.21,0.02))");
    for i in 0..128 * 128 {
        let place = |k: usize| (k as f32 + 0.5) / 128.0 - 0.5;
        let r = place(i % 128).hypot(place(i / 128));
        assert!((around[i] - (r - 0.2).max(0.0)).abs() < 0.3 / 128.0, "{i}");
        assert!((within[i] - (0.2 - r).max(0.0)).abs() < 0.3 / 128.0, "{i}");
    }
}
#[test]
fn transforms_work_with_other_nodes() {
    let bake = |src: &str| {
        let p = compile(src).unwrap_or_else(|e| panic!("{e}: {src}"));
        bake(&p, 32).unwrap().pixels
    };
    // The pattern keeps its fields, and results can be filtered and transformed again.
    let plain = bake("h=hexagons(5) pbr(albedo=h.id,height=h)");
    for height in [
        "blur(h,0.1)",
        "erode(blur(h,0.1),0.05)",
        "blur(erode(h,0.05),0.1)+h*0.1",
        "distance(blur(1-h,0.1))+distance(h)",
    ] {
        let other = bake(&format!("h=hexagons(5) pbr(albedo=h.id,height={height})"));
        assert!(other.iter().zip(&plain).all(|(a, b)| a.albedo == b.albedo));
        assert!(other.iter().zip(&plain).any(|(a, b)| a.height != b.height));
    }
    let glowing = "s=scatter(1-smoothstep(0,0.2,distance(disc(0.2,0.1))),2,stack=0) pbr(albedo=s)";
    let soft = bake(glowing);
    assert!(soft.iter().any(|p| p.albedo[0] == 255) && soft.iter().any(|p| p.albedo[0] == 0));
}
#[test]
fn guide_controls_slope_blur() {
    let mut input = field(16, vec![0.0; 256]);
    input.data[15] = 1.0;
    let flat = field(16, vec![0.0; 256]);
    let blur = Filter::SlopeBlur(0, 1.0 / 16.0);
    assert_eq!(input.filter(0, blur, &[Some(flat)]), 0.0);
    let mut guide = field(16, vec![0.0; 256]);
    guide.data[15] = 1.0;
    assert!((input.filter(0, blur, &[Some(guide)]) - 0.5).abs() < 0.0001);
}
#[test]
fn seeded_wear_and_presets() {
    for src in [
        include_str!("../../examples/pavers.tex"),
        include_str!("../../examples/foundry.tex"),
        include_str!("../../examples/old_brick.tex"),
    ] {
        let p = compile(src).unwrap();
        let a = bake(&p, 64).unwrap();
        let b = bake(&p, 64).unwrap();
        assert_eq!(a.pixels, b.pixels);
        assert!(a.has_ao && a.pixels.iter().any(|p| p.ao < 250));
    }
    let p = compile("pbr(albedo=scratches(5,0.15,32),height=directional_noise(2,32))").unwrap();
    let scene = Scene::new(&p, 64, 64);
    let mut state = State::new(&scene);
    let ready = Ready::new(&scene);
    let steps = scene.plan(&[p.albedo, p.height], &ready);
    for i in 0..64 {
        let t = i as f32 / 64.0;
        let mut sample = |uv| {
            scene.sample(uv, 0, &steps, &ready, &mut state).unwrap();
            p.pixel(&state.values)
        };
        assert_eq!(sample((t, 0.25)), sample((t - 1.0, 1.25)));
    }
}
#[test]
fn filter_errors_and_resource_limits() {
    for src in [
        "pbr(albedo=erode(1,0))",
        "pbr(albedo=curvature(1,0.3))",
        "pbr(albedo=blur(1,0))",
        "pbr(albedo=blur(1,noise(3)))",
        "pbr(albedo=distance(\"#ffffff\"))",
        "pbr(albedo=distance(1,0.1))",
        "pbr(albedo=at(blur(noise(3),0.1),0,0))",
        "pbr(albedo=1,ao=occlusion(0,0.1,2))",
        "pbr(albedo=1,ao=\"#ffffff\")",
        "pbr(albedo=1,ao=0,ao=1)",
        "pbr(preset(\"plastic\"))",
        "pbr(albedo=slope_blur(0,\"#ffffff\",0.1))",
        "pbr(albedo=scratches(2,0,0))",
        "pbr(albedo=directional_noise(0,1))",
    ] {
        assert!(compile(src).is_err(), "{src}");
    }
    for (call, last) in [
        ("erode(", ",0.01)"),
        ("blur(", ",0.01)"),
        ("distance(", ")"),
    ] {
        let chain = |count| {
            let nested = (0..count).fold("1".to_string(), |h, _| format!("{call}{h}{last}"));
            compile(&format!("a=1\npbr(albedo={nested})")).unwrap()
        };
        assert!(bake(&chain(16), 16).is_ok());
        let error = bake(&chain(17), 16).err().unwrap();
        assert!(
            error.starts_with("line 2: ") && error.contains("16 fields"),
            "{error}"
        );
    }
    let deep = (0..17).fold("1".to_string(), |h, _| format!("erode({h},0.01)"));
    let p = compile(&format!("unused={deep} pbr(albedo=1)")).unwrap();
    assert!(bake(&p, 16).is_ok());
}
#[test]
fn a_small_map_tells_what_larger_ones_refuse() {
    let blurs = |count: usize| {
        let blurs = (0..count).map(|i| format!("\n+blur(noise({}),0.01)", i + 1));
        compile(&format!("pbr(albedo=0{})", blurs.collect::<String>())).unwrap()
    };
    let show = |p: &Program, (width, height)| {
        let warning = limit(p, width, height)?;
        let (size, reason) = warning
            .strip_prefix("the largest size that works is ")
            .and_then(|rest| rest.split_once(". Above it, line "))
            .unwrap_or_else(|| panic!("{warning}"));
        assert!(reason.contains("512 MiB"), "{warning}");
        let (width, height) = size.split_once('x').unwrap();
        Some([width, height].map(|side| side.parse::<usize>().unwrap()))
    };
    // 8 fields fit at every size.
    assert_eq!(show(&blurs(8), (64, 64)), None);
    for (count, shape, unit, largest) in [
        (9, (64, 64), [1, 1], [3861, 3861]),
        (14, (64, 64), [1, 1], [3096, 3096]),
        (14, (3096, 3096), [1, 1], [3096, 3096]),
        (14, (100, 80), [5, 4], [3460, 2768]),
        (14, (80, 100), [4, 5], [2768, 3460]),
    ] {
        let p = blurs(count);
        assert_eq!(show(&p, shape), Some(largest), "{count} on {shape:?}");
        // It works, and the next size of this shape does not.
        let next = [largest[0] + unit[0], largest[1] + unit[1]];
        assert!(rehearse(&p, &p.roots(), largest).is_ok());
        assert!(rehearse(&p, &p.roots(), next).is_err());
    }
    // Half as high takes half the memory. No other size has the last shape.
    assert_eq!(show(&blurs(14), (64, 32)), None);
    assert_eq!(show(&blurs(14), (2049, 2048)), None);
    // Stamps take memory as well, and their resolution doubles just above 1024.
    let s = |seed: usize| format!("+scatter(disc(0.5,0.1),1,size=4,seed={seed}).mask");
    let s = (0..13).map(s).collect::<String>();
    let pieces = compile(&format!("pbr(albedo=0{s})")).unwrap();
    assert_eq!(show(&pieces, (64, 64)), Some([1024, 1024]));
}
#[test]
fn layers_mix_all_channels_and_clamp_mask() {
    let template = r##"
        a = surface(albedo="#ff0000", height=0.1, roughness=0, metallic=1)
        b = surface(albedo="#0000ff", height=a.height + 0.4, roughness=1)
        pbr(layer(a, b, MASK), strength=0.04)
    "##;
    for (mask, albedo, roughness, metallic, height) in [
        ("-1", [255, 0, 0], 0, 255, 0.1f32),
        ("0.25", [191, 0, 64], 64, 191, 0.2),
        ("2", [0, 0, 255], 255, 0, 0.5),
    ] {
        let graph = compile(&template.replace("MASK", mask)).unwrap();
        let pix = bake(&graph, 16).unwrap().pixels[0];
        assert_eq!(
            pix,
            Pixel {
                albedo,
                roughness,
                metallic,
                ao: 255,
                height: (height * 65535.0).round() as u16,
                emission: [0; 3],
                opacity: 255,
            }
        );
        assert_eq!(graph.strength, 0.04);
    }
}

#[test]
fn layers_mix_emission_and_opacity() {
    let bake = |src: &str| bake(&compile(src).unwrap(), 16).unwrap();
    let ends = "a = surface(albedo=0, emission=\"#ff8000\") b = surface(albedo=1, opacity=0.2)";
    // A channel that only one side has mixes with black, or with fully opaque.
    let m = bake(&format!("{ends} pbr(layer(a, b, 0.25), cutout=0.4)"));
    assert_eq!(m.pixels[0].emission, [191, 96, 0]);
    assert_eq!(m.pixels[0].opacity, byte(1.0 - 0.25 * 0.8));
    assert_eq!(m.emission_strength, Some(1.0));
    assert_eq!(m.alpha, Some(Alpha::Cutout(0.4)));
    let m = bake(&format!("{ends} pbr(albedo=b.emission, height=a.opacity)"));
    assert_eq!((m.pixels[0].albedo, m.pixels[0].height), ([0; 3], 65535));
    assert_eq!((m.emission_strength, m.alpha), (None, None));
}
#[test]
fn surfaces_can_replace_single_channels() {
    let src = "a = surface(albedo=0.2, height=0.4, roughness=0.6, metallic=0.8, emission=1)
        b = surface(a, roughness=a.roughness / 2, opacity=0.4)
        pbr(b, height=1, emission_strength=3)";
    let m = bake(&compile(src).unwrap(), 16).unwrap();
    let expected = Pixel {
        albedo: [51; 3],
        height: 65535,
        roughness: byte(0.3),
        metallic: 204,
        ao: 255,
        emission: [255; 3],
        opacity: 102,
    };
    assert_eq!(m.pixels[0], expected);
    assert_eq!(m.emission_strength, Some(3.0));
}
#[test]
fn emission_and_opacity_errors() {
    for (channels, message) in [
        ("opacity=\"#ffffff\"", "scalar"),
        ("cutout=0.5", "opacity"),
        ("opacity=1, cutout=0", "above 0"),
        ("opacity=1, cutout=noise(4)", "constant"),
        ("emission_strength=2", "emission"),
        ("emission=1, emission_strength=101", "0..100"),
        ("emission=1, emission=0", "duplicate"),
        (
            "glow=1",
            "use albedo, height, roughness, metallic, emission",
        ),
    ] {
        let error = compile(&format!("pbr(\nalbedo=1, {channels})"))
            .err()
            .unwrap();
        assert!(error.contains(message), "{channels}: {error}");
        assert!(error.starts_with("line 2: "), "{error}");
    }
    let nested = "a = surface(albedo=1) b = surface(a, cutout=0.5) pbr(b)";
    assert!(compile(nested).err().unwrap().contains("only pbr takes"));
}

#[test]
fn cells_are_continuous_across_both_seams() {
    let p = compile("pbr(albedo=voronoi(9))").unwrap();
    let mesh = Scene::new(&p, 64, 64).meshes[p.albedo];
    for part in [None, Some(Part::X), Some(Part::Y), Some(Part::Extra)] {
        for i in 0..64 {
            let v = i as f32 / 64.0;
            let sample = |x, y| {
                let (edge, unit) = cells((x, y), &mesh, 47);
                part.map_or(edge, |part| unit[part as usize])
            };
            assert!((sample(0.0, v) - sample(0.999999, v)).abs() < 0.00005);
            assert!((sample(v, 0.0) - sample(v, 0.999999)).abs() < 0.00005);
        }
    }
}

#[test]
fn masks_and_component_math() {
    let src = "g = checker(2, 2) pbr(albedo=max(abs(-0.2),min(g,0.75)), height=threshold(0.5,g))";
    let m = bake(&compile(src).unwrap(), 16).unwrap();
    assert_eq!((m.pixels[0].albedo, m.pixels[0].height), ([51; 3], 0));
    assert_eq!((m.pixels[8].albedo, m.pixels[8].height), ([191; 3], 65535));
}

#[test]
fn wraps_normal_neighbors() {
    let p = compile("pbr(albedo=1, strength=0.5)").unwrap();
    for (width, height) in [(4, 4), (8, 4), (4, 12)] {
        let mut m = super::bake(&p, width, height).unwrap();
        assert_eq!(m.normal(0), [0.0, 0.0, 1.0]);
        // The same rise over one pixel is as steep to the side as it is up and down.
        m.pixels[width - 1].height = 65535;
        m.pixels[width * (height - 1)].height = 65535;
        assert_eq!(m.normal(0), unit([1.0, -1.0, 1.0]));
    }
}
#[test]
fn arithmetic_and_types() {
    let p = compile("c = 0.1 + 0.2 * 2 pbr(albedo=c, roughness=(0.1 + 0.2) * 2)").unwrap();
    let m = bake(&p, 16).unwrap();
    assert_eq!(m.pixels[0].albedo, [128; 3]);
    assert_eq!(m.pixels[0].roughness, 153);
    for bad in [
        "",
        "pbr(albedo=unknown)",
        "pbr(albedo=bricks(7,3,0,0.1))",
        "pbr(albedo=1, metallic=\"#123456\")",
        "pbr(albedo=fbm(0,4))",
        "pbr(albedo=1/0)",
        "pbr(albedo=1, albedo=0)",
        "pbr(albedo=1) x=1",
        "pbr(albedo=checker(3, 4))",
        "pbr(albedo=dots(5,5,0.1,0.2))",
        "a=surface(albedo=1) pbr(layer(a,a,a))",
        "a=surface(albedo=1) pbr(layer(a,a,\"#ffffff\"))",
        "a=surface(albedo=1) pbr(albedo=a.normal)",
        "pbr(surface(albedo=1, strength=0.01))",
        "pbr(layer(1,2,0.3))",
    ] {
        assert!(compile(bad).is_err(), "{bad}")
    }
}

/// `field` as height, ready to be read at any UV without baking.
fn probe(field: &str) -> impl Fn((f32, f32)) -> f32 + use<> {
    probe_on((128, 128), field)
}
/// The same on a map of another shape.
fn probe_on(shape: (usize, usize), field: &str) -> impl Fn((f32, f32)) -> f32 + use<> {
    try_probe_on(shape, field).unwrap_or_else(|e| panic!("{field} on {shape:?}: {e}"))
}
fn try_probe_on(
    (width, height): (usize, usize),
    field: &str,
) -> Result<impl Fn((f32, f32)) -> f32 + use<>, String> {
    let p = compile(&format!("seed=3 pbr(albedo=0, height={field})"))?;
    // The scene keeps a reference to it.
    let p: &'static Program = Box::leak(Box::new(p));
    rehearse(p, &[p.height], [width, height])?;
    let scene = Scene::new(p, width, height);
    let mut budget = Budget {
        map: [width, height],
        ..Budget::default()
    };
    let ready = prepare(&scene, &[p.height], &mut budget)?;
    let steps = scene.plan(&[p.height], &ready);
    Ok(move |uv| {
        let mut state = State::new(&scene);
        scene.sample(uv, 0, &steps, &ready, &mut state).unwrap();
        state.values[p.height][0]
    })
}
/// The size that an error about a map names, on a smaller map of the same shape.
fn better_shape(error: &str) -> (usize, usize) {
    let (_, size) = error
        .rsplit_once(", or use ")
        .unwrap_or_else(|| panic!("{error}"));
    let (width, height) = size.split_once('x').unwrap();
    let [width, height] = [width, height].map(|side| side.parse::<usize>().unwrap());
    let short = width.min(height);
    (width * 64 / short, height * 64 / short)
}
fn at(field: &str, uv: (f32, f32)) -> f32 {
    probe(field)(uv)
}
const GENERATORS: [&str; 24] = [
    "noise(5)",
    "fbm(4,3)",
    "directional_noise(3,9)",
    "scratches(5,0.15,32)",
    "bricks(6,3,0.05,0.1)",
    "grid(3,5)",
    "grid(4,3,0.1,0.2)",
    "hexagons(5,0.1,0.2)",
    "hexagons(7)",
    "herringbone(1,3,0.1,0.2)",
    "bricks(6,3,0.05,0.1).x*bricks(6,3,0.05,0.1)",
    "cos(atan2(grid(2,2).y,grid(2,2).x)*3)*(0.5-max(abs(grid(2,2).x),abs(grid(2,2).y)))",
    "voronoi(5)",
    "voronoi(5,0.01,0.02).distance",
    "dots(4,3,0.4,0.2)",
    "wave(2,3,noise(2))",
    "disc(0.5,0.3)",
    "box(1,0.8,0.2)",
    "polygon(5,0.5,0.2)",
    "leaf(0.7,0.2)",
    "scatter(polygon(3,0.5,0.4),3,size=0.4..2.5,layers=3)",
    "scatter(leaf(0.6,0.3),2,size=1..3,stack=0,chance=noise(2)+0.4).mask",
    "scatter(disc(0.5,0.3),3,rows=8,stagger=0.5,order=1,jitter=0.2,size=1.4)",
    "scatter(polygon(3,0.5,0.4),4,rows=6,stagger=0.3,order=-1,turn=20,size=1.2..1.6,layers=2)",
];
#[test]
fn moved_fields_stay_seamless() {
    for f in GENERATORS {
        for moved in [
            format!("warp({f}, noise(3)*0.1, 0.3-fbm(2,2)*0.2)"),
            format!("rotate({f}, 2, -1)"),
            format!("rotate(warp({f}, noise(3)*0.1, 0), 1, 1)"),
        ] {
            let value = probe(&moved);
            for (a, b) in edges(32) {
                let gap = (value(a) - value(b)).abs();
                assert!(gap < 0.002, "{moved} at {a:?}: {gap}");
            }
        }
    }
}
#[test]
fn longer_maps_are_seamless() {
    let mut refused = 0;
    // Also shapes for which most counts have to be rounded.
    for shape in [(256, 128), (128, 192), (213, 128), (128, 511), (228, 128)] {
        for f in GENERATORS {
            for moved in [
                f.to_string(),
                format!("warp({f}, noise(3)*0.1, 0.3-fbm(2,2)*0.2)"),
                format!("rotate({f}, 0, -1)"),
                format!("rotate({f}, 2, -1)"),
                format!("rotate({f}, 1, 1)"),
                format!("rotate(warp(rotate({f}, 1, 3), noise(8)*0.1, 0.2), -3, 1)"),
                format!("at({f}, noise(2), sin(grid(0,0).y*2*pi))"),
            ] {
                // Where a pattern would have to be stretched, there is a map that fits.
                let (shape, value) = match try_probe_on(shape, &moved) {
                    Ok(value) => (shape, value),
                    Err(error) => {
                        let turned = moved.starts_with("rotate") && !moved.ends_with("0, -1)");
                        assert!(turned || f.contains("herringbone") || f.contains("hexagons"));
                        refused += 1;
                        let shape = better_shape(&error);
                        let value = try_probe_on(shape, &moved);
                        (shape, value.unwrap_or_else(|e| panic!("{moved}: {e}")))
                    }
                };
                for (a, b) in edges(16) {
                    let gap = (value(a) - value(b)).abs();
                    assert!(gap < 0.003, "{moved} on {shape:?} at {a:?}: {gap}");
                }
            }
        }
    }
    // Most of them do fit.
    assert!(refused < 140, "{refused}");
}
#[test]
fn longer_maps_show_more_of_the_same() {
    // Pieces in one half of each square.
    let scatter = "scatter(box(1,1,0.01),4,jitter=0,turn=0,chance=threshold(0,grid(1,1).x))";
    let turned = "scatter(disc(0.5,0.4),4,jitter=0,turn=30,stack=0)";
    for field in [
        "bricks(6,3,0.05,0.1)",
        "bricks(2,3,0.1,0.1).y+0.5",
        "grid(3,5,0.1,0.2)",
        "hexagons(5,0.1,0.2)",
        "hexagons(7).x+0.5",
        "herringbone(1,3,0.1,0.2)",
        "herringbone(2,2).x+0.5",
        "dots(4,3,0.4,0.2)",
        "checker(4,2)",
        "wave(2,-3,0.1)",
        "warp(dots(2,2,0.4,0.2),dots(1,1,0.4,0.3)*0.1,0.2)",
        "rotate(grid(4,3,0.1,0.2),0,1)",
        "rotate(bricks(4,3,0.1,0.2),1,2)",
        "rotate(rotate(hexagons(5,0.1,0.2),1,1),0,-1)",
        "at(disc(0.4,0.2),grid(3,3).x,grid(3,3).y)",
        "at(rotate(grid(2,2),1,1),grid(3,3).x,grid(3,3).y)",
        "scatter(polygon(3,0.5,0.4),3,jitter=0,turn=20,size=1.3,stack=0)",
        "scatter(disc(0.5,0.4),2,rows=6,stagger=0.5,order=1,jitter=0,turn=0,size=1.3)",
        "scatter(disc(0.5,0.4),4,rows=2,stagger=0.2,order=-1,jitter=0,turn=0,size=1.9)",
        "s.mask",
        "rotate(s.mask,0,1)",
        // The same call on two tiles of different shape.
        "s.mask*0.5+rotate(s.mask,0,1)*0.5",
        "scatter(disc(0.5,0.1),4,jitter=0,turn=0,stack=0,chance=threshold(0.2,blur(checker(2,2),0.1)))",
        "erode(dots(4,3,0.4,0.2),0.05)",
        "slope_blur(checker(2,2),dots(2,2,0.4,0.3),0.1)",
        "curvature(dots(4,3,0.4,0.2),0.05)",
        "occlusion(grid(3,2),0.06,0.5)",
        "blur(grid(3,2,0.2,0.1),0.1)",
        "distance(dots(3,2,0.3,0.1))",
        "rotate(box(0.6,0.3,0.2),1,2)",
        "rotate(wave(2,-3,0.1),-2,1)",
        "rotate(rotate(wave(2,-3,0.1),2,1),1,2)",
        "rotate(warp(dots(2,2,0.4,0.2),dots(1,1,0.4,0.3)*0.1,0.2),1,1)",
        "rotate(s.mask,3,2)",
        // Fades out where another piece begins.
        "rotate(t*t.x+0.5,1,1)",
        "rotate(t*t.y+0.5,-1,2)",
        "rotate(t,1,1)*0.5+t*0.5",
        "rotate(scatter(disc(0.5,0.3),6,jitter=0,stack=0,chance=threshold(0.2,blur(checker(2,2),0.1))),1,1)",
        "rotate(scatter(disc(0.5,0.3),6,jitter=0,stack=0,chance=threshold(0.2,distance(dots(1,1,0.1,0.01)))),1,1)",
    ] {
        let p = compile(&format!(
            "s={scatter} t={turned} pbr(albedo=0,height=0.1+0.8*({field}))"
        ));
        let p = p.unwrap_or_else(|e| panic!("{field}: {e}"));
        // Turned pieces are smaller, so their stamps are drawn at another resolution.
        let (size, most) = if field.starts_with("rotate(t") || field.starts_with("rotate(scatter") {
            (256, 700)
        } else {
            (64, 60)
        };
        let square = bake(&p, size).unwrap().pixels;
        for (width, height) in [(2 * size, size), (size, 3 * size)] {
            let maps = super::bake(&p, width, height).unwrap();
            for (i, pixel) in maps.pixels.iter().enumerate() {
                let (x, y) = (i % width % size, i / width % size);
                let gap = pixel.height.abs_diff(square[y * size + x].height);
                assert!(gap < most, "{field} on {width}x{height} at {x} {y}: {gap}");
            }
        }
    }
}
#[test]
fn nothing_is_stretched() {
    for shape in [(192, 128), (128, 171), (640, 128), (128, 2048), (150, 128)] {
        let short = shape.0.min(shape.1) as f32;
        let sides = (shape.0 as f32 / short, shape.1 as f32 / short);
        // How far from the middle a field falls below 0.5, in units of the shorter side.
        let reach = |field: &str, degrees: f32| {
            let value = probe_on(shape, field);
            let (sin, cos) = degrees.to_radians().sin_cos();
            let far = |k: i32| k as f32 * 0.0005;
            let place = |r: f32| (0.5 + r * cos / sides.0, 0.5 + r * sin / sides.1);
            far((0..).find(|&k| value(place(far(k))) < 0.5).unwrap())
        };
        let [a, b] = [sides.0, sides.1];
        for round in [
            "disc(0.3,0.01)".to_string(),
            // The same drawn with the coordinates of the map.
            format!("at(disc(0.3,0.01),grid(0,0).x*{a},grid(0,0).y*{b})"),
        ] {
            for degrees in [0.0, 30.0, 45.0, 90.0, 180.0, 290.0] {
                let r = reach(&round, degrees);
                assert!((r - 0.295).abs() < 0.001, "{round} on {shape:?}: {r}");
            }
        }
        // Offsets are in units of the shorter side as well.
        let offset = "at(X,grid(0,0).x*A+0.2,grid(0,0).y*B-0.3)";
        let offset = offset
            .replace('A', &a.to_string())
            .replace('B', &b.to_string());
        for (moved, still) in [
            (
                "warp(X,0.2,-0.3)".replace('X', "disc(0.3,0.1)"),
                offset.replace('X', "disc(0.3,0.1)"),
            ),
            (
                "voronoi(4,0.2,-0.3)".into(),
                "warp(voronoi(4),0.2,-0.3)".into(),
            ),
        ] {
            let [moved_at, still_at] = [&moved, &still].map(|field| probe_on(shape, field));
            for (x, y) in points(40) {
                // Not past the edge of the longer map, where the disc is not repeated.
                let uv = (0.5 + (x - 0.7) * 0.5 / a, 0.5 + (y - 0.2) * 0.5 / b);
                let gap = (moved_at(uv) - still_at(uv)).abs();
                assert!(gap < 0.001, "{moved} on {shape:?} at {uv:?}: {gap}");
            }
        }
        // A turned pattern keeps its scale. Diagonal moves count double along (1, 1).
        let x = probe_on(shape, "rotate(grid(60,60),1,1).x");
        let moves = points(60).map(|(u, v)| x((u + 0.001 / a, v + 0.001 / b)) - x((u, v)));
        // Where no edge lies between the two points.
        let moves: Vec<_> = moves.filter(|way| *way > 0.0).collect();
        assert!(moves.len() > 40, "{shape:?}");
        assert!(
            moves.iter().all(|way| (way - 0.12).abs() < 0.006),
            "{shape:?}: {moves:?}"
        );
        // Pieces know their coordinates, in cells of the shorter side.
        let piece = |part: &str| {
            let options = "jitter=0,turn=0,size=0.9";
            probe_on(shape, &format!("scatter(box(1,1,0.01),5,{options}).{part}"))
        };
        let (x, y, middle) = (piece("x"), piece("y"), (0.5, 0.5));
        let (dx, dy) = (0.01 / sides.0, 0.01 / sides.1);
        if piece("mask")(middle) == 1.0 && piece("mask")((0.5 + dx, 0.5 + dy)) == 1.0 {
            let right = x((0.5 + dx, 0.5)) - x(middle);
            let down = y((0.5, 0.5 + dy)) - y(middle);
            assert!((right * 0.9 - 0.05).abs() < 0.0001, "{shape:?}: {right}");
            assert!((down * 0.9 - 0.05).abs() < 0.0001, "{shape:?}: {down}");
        }
        // Gaps and bevels are as wide on upright edges as on lying ones, also where the counts
        // had to be rounded.
        for pattern in ["grid(3,3,0.2,0.1)", "bricks(4,2,0.2,0.1)"] {
            let p = compile(&format!("pbr(albedo=0,height={pattern})")).unwrap();
            let scene = Scene::new(&p, shape.0, shape.1);
            let mesh = scene.meshes[p.height];
            // Bricks count half columns.
            let halves = if pattern.starts_with("bricks") { 2 } else { 1 };
            let (columns, rows) = (mesh.across[0] / halves, mesh.down[1]);
            let value = probe_on(shape, pattern);
            let first = |place: &dyn Fn(f32) -> (f32, f32)| {
                let k = (0..).find(|&k| value(place(k as f32 * 0.0002)) >= 0.5);
                k.unwrap() as f32 * 0.0002
            };
            let half = (0.5 / columns as f32, 0.5 / rows as f32);
            let upright = first(&|d| (d / sides.0, half.1));
            let lying = first(&|d| (half.0, d / sides.1));
            assert!(
                (upright - lying).abs() < 0.0005,
                "{pattern}: {upright} {lying}"
            );
        }
        // Patterns that alternate need an even number to tile.
        for n in (2..60).step_by(2) {
            let src = format!("pbr(albedo=checker({n},{n}),height=bricks({n},3,0,0.1))");
            let p = compile(&src).unwrap();
            let scene = Scene::new(&p, shape.0, shape.1);
            let (checker, bricks) = (scene.meshes[p.albedo], scene.meshes[p.height]);
            let counts = [checker.across[0], checker.down[1], bricks.down[1]];
            assert!(counts.iter().all(|k| k % 2 == 0), "{shape:?}: {counts:?}");
        }
        // Regular shapes stay regular, and tile.
        for n in 1..60 {
            for pattern in [format!("hexagons({n})"), format!("herringbone({n},3)")] {
                let p = compile(&format!("pbr(albedo=0,height={pattern})")).unwrap();
                let scene = Scene::new(&p, shape.0, shape.1);
                let mesh = scene.meshes[p.height];
                // Both in units of the shorter side, for as many as are asked for.
                let (width, height) = match p.nodes[p.height] {
                    Op::Hexagons(..) => (
                        n as f32 * a * 2.0 / mesh.across[0] as f32,
                        n as f32 * b / mesh.down[1] as f32 / 0.75f32.sqrt(),
                    ),
                    _ => (
                        n as f32 * a * 6.0 / mesh.across[0] as f32,
                        n as f32 * b * 6.0 / mesh.down[1] as f32,
                    ),
                };
                if scene.misfits[p.height] {
                    continue;
                }
                assert!(
                    (0.96..1.042).contains(&(width / height)),
                    "{pattern} on {shape:?}"
                );
                // About as large as asked for, once there are enough of them.
                assert!(
                    n < 5 || (0.79..1.21).contains(&width),
                    "{pattern} on {shape:?}: {width}"
                );
            }
        }
    }
}
/// How far one unit of length on a map leads within the unit of `pattern` that a point lies in,
/// in the numbers of its x. The same everywhere, unless the pattern is stretched.
fn density(shape: (usize, usize), pattern: &str) -> std::ops::Range<f32> {
    let [id, x] = ["id", "x"].map(|part| probe_on(shape, &format!("{pattern}.{part}")));
    let short = shape.0.min(shape.1) as f32;
    let step = (
        0.0005 * short / shape.0 as f32,
        0.0005 * short / shape.1 as f32,
    );
    let slopes = points(150).filter_map(|(u, v)| {
        let [here, right, down] = [(u, v), (u + step.0, v), (u, v + step.1)];
        let same = id(here) == id(right) && id(here) == id(down);
        same.then(|| (x(right) - x(here)).hypot(x(down) - x(here)) / 0.0005)
    });
    let (mut low, mut high) = (f32::INFINITY, 0.0f32);
    slopes.for_each(|slope| (low, high) = (low.min(slope), high.max(slope)));
    low..high
}
#[test]
fn turned_patterns_keep_their_size() {
    for (shape, patterns) in [
        (
            (384, 256),
            &[
                "rotate(grid(4,4),1,1)",
                "rotate(bricks(4,2,0,0.1),1,1)",
                "rotate(herringbone(1,6),1,1)",
                "rotate(voronoi(4),1,1)",
                "rotate(rotate(voronoi(2),1,2),3,1)",
                "herringbone(2,6)",
            ][..],
        ),
        (
            (480, 270),
            &[
                "rotate(grid(5,5),1,1)",
                "rotate(voronoi(9),3,-1)",
                "herringbone(5,2)",
            ],
        ),
        (
            (256, 341),
            &["rotate(grid(3,6),2,1)", "rotate(herringbone(1,3),1,1)"],
        ),
        ((320, 256), &["rotate(grid(5,5),1,1)", "herringbone(5,2)"]),
    ] {
        for pattern in patterns {
            let square = density((256, 256), pattern);
            let found = density(shape, pattern);
            assert!(
                found.start > square.start * 0.95 && found.end < square.end * 1.05,
                "{pattern} on {shape:?}: {found:?} instead of {square:?}"
            );
        }
    }
    // Few cells do not become a flat field.
    let p = compile("pbr(albedo=1,height=rotate(fbm(5,1),1,1))").unwrap();
    let maps = super::bake(&p, 480, 270).unwrap();
    let heights = maps.pixels.iter().map(|p| p.height);
    assert!(heights.clone().max().unwrap() - heights.min().unwrap() > 40000);
}
#[test]
fn what_cannot_repeat_names_a_size_that_works() {
    let dense = "rotate(rotate(rotate(noise(512),16,16),16,16),16,16)";
    let deep = &format!("{}noise(3){}", "rotate(".repeat(40), ",16,16)".repeat(40));
    let blurs = (1..17).map(|k| format!("+blur(noise({k}),0.1)"));
    let blurs = blurs.collect::<String>();
    let large = &format!("rotate(noise(3),1,1)+scatter(disc(0.4,0.1),9){blurs}");
    for (field, (width, height), better) in [
        ("rotate(wave(1,0,0),1,1)", (128, 96), (96, 96)),
        ("rotate(disc(0.3,0.05),1,1)", (272, 256), (256, 256)),
        ("herringbone(1,6,0.03,0.07)", (272, 256), (256, 256)),
        ("rotate(herringbone(1,6),1,1)", (240, 135), (270, 135)),
        ("rotate(noise(3),1,1)", (100, 144), (100, 100)),
        // Half of the way across repeats the squares, but with the colors swapped.
        ("rotate(checker(2,2),2,1)", (144, 96), (192, 96)),
        // Only far more than five would be regular.
        ("hexagons(5)", (160, 256), (160, 320)),
        // No map is larger than 4096.
        ("rotate(noise(3),1,1)", (4096, 2700), (4096, 2048)),
        // Whole squares are no help against too many cells, or if they take too much memory.
        (dense, (512, 256), (256, 256)),
        (dense, (300, 256), (256, 256)),
        (deep, (512, 256), (256, 256)),
        (large, (3072, 2048), (2048, 2048)),
    ] {
        let p = compile(&format!("pbr(albedo=1,\nheight={field})")).unwrap();
        let error = super::bake(&p, width, height).err().unwrap_or_default();
        assert!(
            error.starts_with("line 2: ")
                && error.contains(&format!("{width}x{height}"))
                && error.ends_with(&format!("use {}x{}", better.0, better.1)),
            "{field} on {width}x{height}: {error}"
        );
        let (width, height) = better_shape(&error);
        super::bake(&p, width, height).unwrap();
    }
    // Errors for other reasons do not blame the shape.
    let p = compile(&format!("pbr(albedo={large})")).unwrap();
    let error = super::bake(&p, 4096, 2048).err().unwrap();
    assert!(error.ends_with("lower the resolution"), "{error}");
}
#[test]
fn everything_fits_on_whole_squares() {
    let fits = |field: &str, count: usize| {
        let p = compile(&format!("pbr(albedo={field})")).unwrap();
        for (width, height) in [(count * 16, 16), (16, count * 16)] {
            let scene = Scene::new(&p, width, height);
            assert!(
                !scene.misfits.contains(&true),
                "{field} on {width}x{height}"
            );
        }
    };
    for count in 1..=16 {
        for f in GENERATORS {
            for (x, y) in [
                (1, 0),
                (0, 1),
                (1, 1),
                (-1, 1),
                (2, -1),
                (5, 16),
                (-16, -15),
            ] {
                fits(&format!("rotate({f},{x},{y})"), count);
            }
            fits(
                &format!("rotate(warp(rotate({f},3,1),0.1,0.2),16,9)"),
                count,
            );
        }
        for n in (1..=64).chain([99, 100, 255, 256, 511, 512]) {
            fits(&format!("hexagons({n})"), count);
            fits(&format!("rotate(hexagons({n}),1,2)"), count);
        }
    }
    // As documented, the usual parquet fits every size in one of its directions.
    for (turn, wide) in [("1,-1", true), ("1,1", false)] {
        let p = compile(&format!("pbr(albedo=rotate(herringbone(1,6),{turn}))")).unwrap();
        for long in 64..=1024 {
            let (width, height) = if wide { (long, 64) } else { (64, long) };
            let scene = Scene::new(&p, width, height);
            assert!(!scene.misfits[p.albedo], "{turn} on {width}x{height}");
        }
    }
}
#[test]
fn zero_counts_span_the_whole_map() {
    // On a square it is the same as one tile.
    let show = |g: &str| {
        let src = format!("g={g} pbr(albedo=g.id,height=g,roughness=g.x+0.5,metallic=g.y+0.5)");
        bake(&compile(&src).unwrap(), 32).unwrap().pixels
    };
    assert_eq!(show("grid(0,0)"), show("grid(1,1)"));
    assert_eq!(show("grid(0,3,0.1,0.1)"), show("grid(1,3,0.1,0.1)"));
    for (shape, field, value) in [
        ((256, 64), "grid(0,0).x", -0.4),
        ((256, 64), "grid(0,0).y", 0.3),
        ((256, 64), "grid(1,1).x", -0.1),
        ((64, 256), "grid(0,0).y", 0.3),
        ((64, 256), "grid(3,0).y", 0.3),
        // Bands along the longer side.
        ((256, 64), "grid(0,4).y", -0.3),
        ((256, 64), "grid(0,4).x", -0.4),
        // Within a stamp or a turned field, it is the tile of these.
        ((256, 64), "at(grid(0,0).x,0.2,0.1)", 0.2),
        ((256, 64), "rotate(grid(0,0),0,1).x", 0.3),
    ] {
        let found = probe_on(shape, field)((0.1, 0.8));
        assert!(
            (found - value).abs() < 0.0001,
            "{field} on {shape:?}: {found}"
        );
    }
}
#[test]
fn warp_and_rotate_move_whole_subgraphs() {
    let near = |a: f32, b: f32, what: &str| assert!((a - b).abs() < 0.0001, "{what}: {a} {b}");
    for f in GENERATORS {
        // Everything under the call moves, including the phase and offset inputs.
        near(
            at(&format!("warp(1-{f}*0.5,0.25,0.125)"), (0.3, 0.6)),
            at(&format!("1-{f}*0.5"), (0.55, 0.725)),
            f,
        );
        // (0, 1) turns the pattern's x axis to point down the image.
        near(
            at(&format!("rotate({f},0,1)"), (0.3, 0.6)),
            at(f, (0.6, 0.7)),
            f,
        );
        // The outer move applies first, then the inner one.
        near(
            at(&format!("rotate(warp({f},0.1,0),0,1)"), (0.3, 0.6)),
            at(f, (0.7, 0.7)),
            f,
        );
    }
    // Fields of a moved pattern move with it.
    for f in ["bricks(6,3,0.05,0.1)", "voronoi(5)"] {
        assert_eq!(
            at(&format!("warp({f},0.25,0.125).id"), (0.3, 0.6)),
            at(&format!("{f}.id"), (0.55, 0.725))
        );
    }
    // A per-brick offset is constant within a brick and differs between bricks.
    let grain = "b=bricks(2,2,0,0.1) pbr(albedo=0,height=warp(noise(8),b.id,b.id*3))";
    let maps = bake(&compile(grain).unwrap(), 32).unwrap();
    let row = |x: usize| {
        (0..16)
            .map(|i| maps.pixels[x + i].height)
            .collect::<Vec<_>>()
    };
    assert_ne!(row(0), row(16));
}
#[test]
fn units_have_an_id_and_centered_coordinates() {
    // Cell 2, 1 of a 4x5 grid, a quarter from its left and a tenth from its top edge.
    let uv = (2.25 / 4.0, 1.1 / 5.0);
    for (field, value) in [
        ("grid(4,5).x", -0.25),
        ("grid(4,5).y", -0.4),
        // The second row of bricks is shifted by half a brick.
        ("bricks(10,4,0,0.1).x", -0.25),
        ("bricks(4,4,0,0.1).y", 0.38),
        // Gap and bevel count from the shorter side: 0.25 cells of 1/5 from the edge.
        ("grid(4,5,0.25,0.25)", 0.0),
        ("grid(4,1,0.25,0.25)", patterns::smooth(0.5)),
    ] {
        assert!((at(field, uv) - value).abs() < 0.0001, "{field}");
    }
    for pattern in [
        "grid(4,4)",
        "bricks(4,4,0,0.1)",
        "voronoi(4)",
        "rotate(grid(4,4),1,2)",
    ] {
        let id = |uv| at(&format!("{pattern}.id"), uv);
        assert!((0.0..1.0).contains(&id((0.4, 0.4))), "{pattern}");
        assert_ne!(id((0.4, 0.4)), id((0.9, 0.4)), "{pattern}");
    }
    let id = |uv| at("grid(4,4).id", uv);
    assert_eq!(id((0.26, 0.26)), id((0.49, 0.49)));
    // x and y of a voronoi cell point away from its site.
    let [x, y, distance] = ["x", "y", "distance"].map(|f| at(&format!("voronoi(4).{f}"), uv));
    assert!((x.hypot(y) - distance).abs() < 0.0001);

    // A pattern that a filter has rasterized still knows its units.
    let render = |height: &str| {
        let src = format!("p=voronoi(5) pbr(albedo=p.id,height={height},roughness=p.x+0.5)");
        bake(&compile(&src).unwrap(), 32).unwrap().pixels
    };
    for (a, b) in render("erode(p,0.05)+p").iter().zip(render("p")) {
        assert_eq!((a.albedo, a.roughness), (b.albedo, b.roughness));
    }
}
#[test]
fn columns_and_rows_belong_to_the_unit() {
    let (square, wide, tall) = ((128, 128), (256, 128), (128, 192));
    for (shape, pattern, columns, rows) in [
        (square, "grid(4,3,0.1,0.1)", 4, 3),
        (square, "bricks(6,3,0.1,0.1)", 3, 6),
        (square, "hexagons(7,0.1,0.1)", 7, 8),
        (
            square,
            "warp(bricks(6,3,0.1,0.1),noise(4)*0.1,noise(3)*0.1)",
            3,
            6,
        ),
        (square, "rotate(bricks(6,3,0.1,0.1),1,1)", 3, 6),
        (
            square,
            "at(bricks(4,2,0.1,0.1),grid(2,2).x,grid(2,2).y)",
            2,
            4,
        ),
        (square, "bricks(2,1,0.1,0.1)", 1, 2),
        (square, "grid(0,5,0.1,0.1)", 1, 5),
        // Longer sides have more of them.
        (wide, "grid(4,3,0.1,0.1)", 8, 3),
        (wide, "grid(0,3,0.1,0.1)", 1, 3),
        (tall, "bricks(6,3,0.1,0.1)", 3, 10),
        (tall, "hexagons(9,0.1,0.1)", 9, 16),
        // Turned there, columns that continue each other across an edge share a number.
        (wide, "rotate(grid(4,4,0.1,0.1),1,1)", 4, 4),
        (tall, "rotate(grid(4,4,0.1,0.1),1,1)", 2, 2),
        (wide, "rotate(bricks(6,3,0.1,0.1),1,1)", 3, 6),
        (square, "scatter(disc(0.5,0.1),4)", 4, 4),
        (
            square,
            "scatter(disc(0.5,0.1),3,rows=8,stagger=0.5,order=1)",
            3,
            8,
        ),
        (
            wide,
            "scatter(disc(0.5,0.1),3,rows=8,stagger=0.5,order=1)",
            6,
            8,
        ),
        (
            tall,
            "scatter(disc(0.5,0.1),3,rows=6,stagger=0.5,order=-1)",
            3,
            10,
        ),
        (
            wide,
            "rotate(scatter(disc(0.5,0.1),4,rows=8,stagger=0.5,order=1),1,1)",
            4,
            8,
        ),
    ] {
        let mask = pattern
            .contains("scatter")
            .then(|| probe_on(shape, &format!("{pattern}.mask")));
        let covered = |uv| mask.as_ref().is_none_or(|mask| mask(uv) > 0.0);
        let [relief, id, column, row] =
            ["", ".id", ".col", ".row"].map(|part| probe_on(shape, &format!("{pattern}{part}")));
        let place = |uv| (column(uv), row(uv));
        let (mut units, mut ids) = (HashMap::new(), std::collections::HashSet::new());
        for uv in points(4000).filter(|&uv| covered(uv)) {
            // One unit has one place, wherever it shows.
            let known = *units.entry(id(uv).to_bits()).or_insert(place(uv));
            assert_eq!(known, place(uv), "{pattern} on {shape:?} at {uv:?}");
            ids.insert([known.0 as i32, known.1 as i32]);
        }
        // All numbers from 0 are there, each for one unit unless the map is long and it is turned.
        let expected = (0..rows).flat_map(|j| (0..columns).map(move |i| [i, j]));
        assert_eq!(ids, expected.collect(), "{pattern} on {shape:?}");
        if shape == square || !pattern.starts_with("rotate") {
            assert_eq!(units.len(), ids.len(), "{pattern} on {shape:?}");
        }
        for (a, b) in edges(200) {
            if relief(a) > 0.01 && relief(b) > 0.01 && id(a) == id(b) {
                assert_eq!(place(a), place(b), "{pattern} on {shape:?} at {a:?}");
            }
        }
    }
    // Counted from the top left, with the brick that wraps around the edge first in its row.
    let brick = |part: &str, uv| at(&format!("bricks(4,2,0.1,0.1).{part}"), uv);
    for (uv, column, row) in [
        ((0.25, 0.1), 0.0, 0.0),
        ((0.75, 0.1), 1.0, 0.0),
        ((0.1, 0.3), 0.0, 1.0),
        ((0.5, 0.3), 1.0, 1.0),
        ((0.9, 0.3), 0.0, 1.0),
        ((0.1, 0.9), 0.0, 3.0),
    ] {
        assert_eq!((brick("col", uv), brick("row", uv)), (column, row));
    }
    for pattern in ["herringbone(1,3)", "voronoi(3)", "checker(2,2)"] {
        let error = compile(&format!("pbr(albedo={pattern}.col)")).err();
        let message = "all but herringbone and voronoi have .col and .row";
        assert!(error.unwrap().contains(message), "{pattern}");
    }
}
/// Points spread over the tile, away from the edges of small patterns.
fn points(count: usize) -> impl Iterator<Item = (f32, f32)> {
    (0..count).map(|i| ((i as f32 * 0.618034).fract(), (i as f32 * 0.754878).fract()))
}
#[test]
fn shapes_have_the_stated_size() {
    for (shape, inside, outside) in [
        ("disc(0.3,B)", (0.0, -0.29), (0.22, 0.22)),
        ("box(0.8,0.2,B)", (0.39, -0.09), (0.39, 0.11)),
        // A hexagon with a corner on top has flat sides on the left and right.
        ("polygon(6,0.4,B)", (0.0, -0.39), (0.35, 0.0)),
        ("polygon(3,0.4,B)", (0.33, 0.19), (0.0, 0.21)),
        // The tip is at the top and the stem at the bottom.
        ("leaf(0.6,B)", (0.0, -0.45), (0.1, -0.42)),
        ("leaf(0.6,B)/0.4", (0.0, 0.47), (0.03, 0.45)),
    ] {
        let hard = probe(&shape.replace('B', "0.001"));
        let place = |(x, y): (f32, f32)| (0.5 + x, 0.5 + y);
        assert_eq!(hard(place(inside)), 1.0, "{shape}");
        assert_eq!(hard(place(outside)), 0.0, "{shape}");
    }
    // The bevel rises inwards from the outline.
    let disc = probe("disc(0.4,0.2)");
    for (x, value) in [(0.4, 0.0), (0.3, 0.5), (0.2, 1.0), (0.0, 1.0)] {
        assert!((disc((0.5 + x, 0.5)) - value).abs() < 0.0001, "{x}");
    }
    let leaf = probe("leaf(0.6,0.001)");
    let widest = (0..100).flat_map(|y| (0..100).map(move |x| (x, y)));
    let widest = widest
        .filter(|&(x, y)| leaf((0.5 + x as f32 / 200.0, y as f32 / 100.0)) > 0.5)
        .map(|(x, _)| x)
        .max();
    assert!((58..=60).contains(&widest.unwrap()), "{widest:?}");
}
#[test]
fn scatter_draws_the_stamp_in_every_cell() {
    let compare = |scattered: &str, expected: &str, most: f32| {
        let (scattered, expected) = (probe(scattered), probe(expected));
        for uv in points(300) {
            let (a, b) = (scattered(uv), expected(uv));
            assert!((a - b).abs() < most, "{uv:?}: {a} {b}");
        }
    };
    let still = "jitter=0,turn=0,stack=0";
    let stamp = "polygon(3,0.5,0.4)";
    let grid = |x: &str, y: &str| format!("at({stamp},{x},{y})");
    // Without randomness, a scatter is the stamp repeated on a grid.
    let plain = format!("scatter({stamp},3,{still})");
    compare(&plain, &grid("grid(3,3).x", "grid(3,3).y"), 0.03);
    // Any field works, in the coordinates of the stamp square.
    let own = format!("scatter(0.7-abs(grid(1,1).x)-abs(grid(1,1).y),2,{still})");
    let repeated = "max(0,0.7-abs(grid(2,2).x)-abs(grid(2,2).y))";
    compare(&own, repeated, 0.03);
    // A quarter turn clockwise: the corner that pointed up points right.
    let turned = format!("scatter({stamp},3,jitter=0,turn=90,stack=0)");
    compare(&turned, &grid("grid(3,3).y", "0-grid(3,3).x"), 0.03);
    // Every other layer is shifted by half a cell.
    let layers = format!("scatter(disc(0.3,0.3),2,{still},layers=2)");
    let both = "max(at(disc(0.3,0.3),grid(2,2).x,grid(2,2).y),
        at(disc(0.3,0.3),warp(grid(2,2),0.25,0.25).x,warp(grid(2,2),0.25,0.25).y))";
    compare(&layers, both, 0.03);
    // A constant size and value, and what the pieces know about themselves.
    let half = format!("scatter(disc(0.5,0.4),1,{still},size=0.5,value=0.6)");
    assert!((at(&half, (0.5, 0.5)) - 0.6).abs() < 0.001);
    assert_eq!(at(&half, (0.76, 0.5)), 0.0);
    for (part, value) in [("x", -0.4), ("y", 0.2), ("mask", 1.0)] {
        let got = at(&format!("{half}.{part}"), (0.3, 0.6));
        assert!((got - value).abs() < 0.0001, "{part}: {got}");
    }
}
#[test]
fn scattered_pieces_vary_within_their_ranges() {
    let options = "jitter=0,stack=0,size=0.4..1,turn=-30..30,value=0.5..0.8";
    let field = |part: &str| probe(&format!("scatter(box(1,1,0.01),6,{options}){part}"));
    let (relief, x, y) = (field(""), field(".x"), field(".y"));
    let (mut sizes, mut turns, mut values) = (vec![], vec![], vec![]);
    for cell in 0..36 {
        let center = ((cell % 6) as f32 + 0.5, (cell / 6) as f32 + 0.5);
        // A step of a tenth of a cell to the right, seen by the piece.
        let uv = ((center.0 + 0.1) / 6.0, center.1 / 6.0);
        let (dx, dy) = (x(uv), y(uv));
        let size = 0.1 / dx.hypot(dy);
        sizes.push(size);
        turns.push((-dy).atan2(dx).to_degrees());
        // Smaller pieces are flatter in proportion.
        values.push(relief(uv) / size);
    }
    for (name, found, lo, hi) in [
        ("size", sizes, 0.4, 1.0),
        ("turn", turns, -30.0, 30.0),
        ("value", values, 0.5, 0.8),
    ] {
        let low = found.iter().copied().fold(f32::INFINITY, f32::min);
        let high = found.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let margin = (hi - lo) * 0.15;
        assert!(low > lo - 0.01 && low < lo + margin, "{name} from {low}");
        assert!(high < hi + 0.01 && high > hi - margin, "{name} to {high}");
    }
}
#[test]
fn small_pieces_are_flatter() {
    // As documented, a piece is value * size / largest size high.
    let options = "size=0.25..1,turn=0,jitter=0,stack=0,value=0.8";
    let field = |part: &str| probe(&format!("scatter(box(1,1,0.01),8,{options}){part}"));
    let (height, mask) = (field(""), field(".mask"));
    let mut sizes = vec![];
    for cell in 0..64 {
        let middle = |k: usize| (k as f32 + 0.5) / 8.0;
        let (u, v) = (middle(cell % 8), middle(cell / 8));
        // Share of the cell that the piece covers.
        let covered = (0..400).filter(|i| mask((u - 0.0625 + *i as f32 / 3200.0, v)) > 0.5);
        let size = covered.count() as f32 / 400.0;
        let expected = 0.8 * size;
        assert!((height((u, v)) - expected).abs() < 0.03, "{size}");
        sizes.push(size);
    }
    sizes.sort_by(f32::total_cmp);
    assert!(sizes[0] < 0.35 && sizes[63] > 0.9, "{sizes:?}");
}
#[test]
fn scattered_pieces_reappear_across_edges() {
    for options in ["size=1.5", "size=0.5..4,layers=2", "size=2,stack=0"] {
        let field = |part: &str| probe(&format!("scatter(disc(0.5,0.2),3,{options}){part}"));
        let (relief, id, x, mask) = (field(""), field(".id"), field(".x"), field(".mask"));
        let mut shared = 0;
        for (a, b) in edges(200) {
            assert!((relief(a) - relief(b)).abs() < 0.001, "{options} {a:?}");
            assert!((mask(a) - mask(b)).abs() < 0.001, "{options} {a:?}");
            // The same piece on both sides, continued at the same place.
            if mask(a) > 0.99 {
                assert_eq!(id(a), id(b), "{options} {a:?}");
                assert!((x(a) - x(b)).abs() < 0.001, "{options} {a:?}");
                shared += 1;
            }
        }
        assert!(shared > 100, "{options}: {shared}");
    }
}
#[test]
fn overlaps_resolve_by_rank_or_by_height() {
    let discs = |options: &str| format!("scatter(disc(0.5,0.4),4,size=1.8,jitter=0,{options})");
    // stack=1 leaves only the rank of the piece on top. Every layer covers the whole tile
    // here, so that piece is always one of the last layer.
    let pile = discs("layers=3,stack=1");
    let (relief, id) = (probe(&pile), probe(&format!("{pile}.id")));
    let mut seen: Vec<_> = points(400).map(|uv| (id(uv), relief(uv))).collect();
    seen.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert!(seen.iter().all(|(_, rank)| (0.666..=1.0).contains(rank)));
    let (mut pieces, mut agree) = (0, 0);
    for piece in seen.chunk_by(|a, b| a.0 == b.0) {
        // Points on an outline are a mix with the next piece.
        let rank = piece[piece.len() / 2].1;
        agree += piece.iter().filter(|p| (p.1 - rank).abs() < 0.001).count();
        pieces += 1;
    }
    assert!(
        (8..=16).contains(&pieces) && agree > 360,
        "{pieces} {agree}"
    );

    // stack=0 takes the highest point, so another layer can only add to the relief.
    let [one, two] = [1, 2].map(|n| discs(&format!("layers={n},stack=0")));
    let [low, high] = [&one, &two].map(|s| probe(s));
    let [low_id, high_id] = [&one, &two].map(|s| probe(&format!("{s}.id")));
    let mut kept = 0;
    for uv in points(300) {
        assert!(high(uv) >= low(uv), "{uv:?}");
        if low_id(uv) == high_id(uv) {
            assert_eq!(low(uv), high(uv), "{uv:?}");
            kept += 1;
        }
    }
    assert!((50..250).contains(&kept), "{kept}");
}
#[test]
fn ordered_rows_overlap_like_shingles() {
    for (n, rows, stagger, order, size) in [
        (6, 24, 0.5, 1, 1.0),
        (6, 24, 0.5, -1, 1.0),
        // Wide enough to overlap within a row, across both edges.
        (3, 10, 0.5, 1, 1.7),
        (4, 6, 0.3, -1, 1.7),
        (2, 3, 0.0, 1, 2.5),
        // So large that a piece lies on its own copies.
        (1, 2, 0.5, 1, 3.0),
        (1, 1, 0.0, -1, 3.0),
    ] {
        let s = format!(
            "scatter(disc(0.5,0.01),{n},rows={rows},stagger={stagger},order={order},size={size},jitter=0,turn=0)"
        );
        let [relief, id, x, y, mask, column, row] =
            ["", ".id", ".x", ".y", ".mask", ".col", ".row"]
                .map(|part| probe_on((512, 512), &format!("{s}{part}")));
        let (width, mut known, mut seen) = (size / n as f32, HashMap::new(), 0);
        for uv in points(1000) {
            // Try all pieces on this tile and those around it.
            let reach = 2;
            let cells = (-reach * rows..(reach + 1) * rows)
                .flat_map(|j| (-reach * n..(reach + 1) * n).map(move |i| (i, j)));
            let over = cells.map(|(i, j)| {
                let shift = (j & 1) as f32 * stagger;
                let center = (
                    (i as f32 + 0.5 + shift) / n as f32,
                    (j as f32 + 0.5) / rows as f32,
                );
                ((i, j), (uv.0 - center.0) / width, (uv.1 - center.1) / width)
            });
            let over: Vec<_> = over.filter(|(_, x, y)| x.hypot(*y) < 0.53).collect();
            // Leave out points on an outline, where the stamp is blurred.
            if over.iter().any(|(_, x, y)| x.hypot(*y) > 0.47) {
                continue;
            }
            seen += 1;
            let Some(((i, j), dx, dy)) = over.iter().max_by_key(|((i, j), ..)| (j * order, *i))
            else {
                assert_eq!((relief(uv), mask(uv)), (0.0, 0.0), "{s} at {uv:?}");
                continue;
            };
            // What is on top hides the rest, and has the height of the stamp.
            assert!(relief(uv) > 0.99 && mask(uv) > 0.99, "{s} at {uv:?}");
            assert!(
                (x(uv) - dx).abs() < 0.001 && (y(uv) - dy).abs() < 0.001,
                "{s} at {uv:?}"
            );
            let cell: [i32; 2] = [i32::rem_euclid(*i, n), i32::rem_euclid(*j, rows)];
            assert_eq!(
                [column(uv), row(uv)],
                cell.map(|k| k as f32),
                "{s} at {uv:?}"
            );
            assert_eq!(
                *known.entry(cell).or_insert(id(uv)),
                id(uv),
                "{s} at {uv:?}"
            );
        }
        assert!(seen > 30, "{s}: {seen}");
    }
    // A later layer lies on all rows of the one before.
    let s = "scatter(disc(0.5,0.1),4,rows=8,order=1,layers=2,size=2.4,jitter=0,turn=0)";
    let (row, y) = (probe(&format!("{s}.row")), probe(&format!("{s}.y")));
    for uv in points(300) {
        // Its rows are half a cell lower, and it covers everything.
        let center = uv.1 - y(uv) * 2.4 / 4.0;
        let from = (center * 8.0 - row(uv) - 1.0).rem_euclid(8.0);
        assert!(!(0.01..7.99).contains(&from), "{uv:?}: {from}");
    }
}
#[test]
fn chance_is_read_at_each_piece() {
    let mask = |chance: &str| {
        let options = format!("jitter=0,turn=0,chance={chance}");
        probe(&format!("scatter(box(1,1,0.01),8,{options}).mask"))
    };
    let covered = |chance: &str| {
        let mask = mask(chance);
        points(512).filter(|&uv| mask(uv) > 0.5).count()
    };
    assert_eq!((covered("0"), covered("1")), (0, 512));
    assert!((180..330).contains(&covered("0.5")));
    // Whole cells are there or not, by the field value at their center.
    let right = mask("threshold(0,grid(1,1).x+grid(1,1).y*0.1)");
    for (u, v) in points(300) {
        assert_eq!(right((u, v)) > 0.5, u > 0.5, "{u} {v}");
    }
}
#[test]
fn scatter_is_seeded_and_works_with_other_nodes() {
    let bake = |seed: u32, src: &str| {
        let p = compile(&format!("seed={seed} {src}")).unwrap_or_else(|e| panic!("{e}: {src}"));
        bake(&p, 64).unwrap().pixels
    };
    let leaves = "leaf(0.6,0.1),5,size=0.5..2,layers=2,chance=0.8";
    let show = |options: &str, height: &str| {
        format!(
            "s=scatter({leaves}{options}) pbr(albedo=s.id,height={height},roughness=s.x+0.5,metallic=s.mask)"
        )
    };
    let plain = bake(1, &show("", "s"));
    assert_eq!(plain, bake(1, &show("", "s")));
    assert_ne!(plain, bake(2, &show("", "s")));
    assert_ne!(plain, bake(1, &show(",seed=1", "s")));
    // The pieces keep their fields when a filter has rasterized the relief.
    let filtered = bake(1, &show("", "erode(s,0.05)"));
    for (a, b) in filtered.iter().zip(&plain) {
        assert_eq!(
            (a.albedo, a.roughness, a.metallic),
            (b.albedo, b.roughness, b.metallic)
        );
    }
    assert!(
        filtered
            .iter()
            .zip(&plain)
            .any(|(a, b)| a.height < b.height)
    );
    // Stamps and chances may use filters, and stamps may hold other scatters.
    let sharp = bake(1, "pbr(albedo=scatter(disc(0.4,0.01),3))");
    let small = bake(1, "pbr(albedo=scatter(erode(disc(0.4,0.01),0.1),3))");
    let sum = |pixels: &[Pixel]| pixels.iter().map(|p| p.albedo[0] as u32).sum::<u32>();
    assert!(sum(&small) < sum(&sharp) * 3 / 4);
    let flowers = "petal=scatter(leaf(0.5,0.1),2)*disc(0.5,0.1) s=scatter(petal,3,chance=erode(noise(3),0.1)*3)";
    let flowers = bake(1, &format!("{flowers} pbr(albedo=s.id,height=s)"));
    assert!(flowers.iter().any(|p| p.height == 0) && flowers.iter().any(|p| p.height > 9000));
}
#[test]
fn scatter_errors_and_limits() {
    let disc = "disc(0.3,0.1)";
    for (field, message) in [
        ("disc(0.6,0.1)", "radius must be above 0 and at most 0.5"),
        ("box(0.5,2,0.1)", "height must be"),
        ("polygon(2,0.4,0.1)", "integer in 3..32"),
        ("leaf(0.4,0)", "bevel must be above 0"),
        ("leaf(0.4,0.1).id", "scatter .mask"),
        ("grid(2,2).mask", "scatter .mask"),
        ("scatter(DISC)", "expected ','"),
        ("scatter(\"#ffffff\",4)", "scalar"),
        ("scatter(DISC,0)", "integer in 1..256"),
        ("scatter(DISC,4,2)", "name=value"),
        ("scatter(DISC,4,scale=2)", "use size, turn, value"),
        (
            "scatter(DISC,4,size=1,size=2)",
            "duplicate scatter option 'size'",
        ),
        ("scatter(DISC,4,size=2..1)", "low..high within 0.05..4"),
        ("scatter(DISC,4,size=noise(3))", "size: expected a constant"),
        ("scatter(DISC,4,turn=0..400)", "-360..360"),
        (
            "scatter(DISC,4,jitter=0..1)",
            "jitter: expected a constant within 0..1",
        ),
        (
            "scatter(DISC,4,chance=\"#ffffff\")",
            "chance: expected a scalar",
        ),
        (
            "scatter(DISC,4,layers=17)",
            "layers: expected integer in 1..16",
        ),
        (
            "scatter(DISC,4,seed=12345)",
            "seed: expected integer in 0..9999",
        ),
        ("scatter(DISC,4,size=4,layers=5)", "at most 64"),
        ("scatter(DISC,4,rows=0)", "rows: expected integer in 1..256"),
        (
            "scatter(DISC,4,stagger=0..1)",
            "stagger: expected a constant within 0..1",
        ),
        (
            "scatter(DISC,4,order=2)",
            "order: expected integer in -1..1",
        ),
        (
            "scatter(DISC,4,order=noise(3))",
            "order: expected a numeric constant",
        ),
        (
            "scatter(DISC,5,stagger=0.5)",
            "stagger needs an even number of rows",
        ),
        (
            "scatter(DISC,4,rows=7,stagger=0.5)",
            "stagger needs an even number of rows",
        ),
        (
            "scatter(DISC,4,stack=0,order=1)",
            "order and stack both tell",
        ),
        // More rows pile up more pieces.
        ("scatter(DISC,2,rows=130)", "size * rows / n at most 64"),
    ] {
        let field = field.replace("DISC", disc);
        let error = compile(&format!("pbr(\n\nalbedo={field})")).err().unwrap();
        assert!(error.contains(message), "{field}: {error}");
        assert!(error.starts_with("line 3: "), "{error}");
    }
    let many = |count: usize, options: &str| {
        let calls = (0..count).map(|i| format!("+\nscatter({disc},{options},seed={i})"));
        compile(&format!("pbr(albedo=0{})", calls.collect::<String>()))
    };
    assert!(many(16, "9").is_ok());
    let error = many(17, "9").err().unwrap();
    assert!(
        error.starts_with("line 18: ") && error.contains("16 scatter"),
        "{error}"
    );
    // What piles up over a point is limited for all calls together ...
    assert!(many(4, "8,size=2,layers=16").is_ok());
    let error = many(5, "8,size=2,layers=16").err().unwrap();
    assert!(
        error.starts_with("line 6: ") && error.contains("at most 256"),
        "{error}"
    );
    // ... including the copies that warp, rotate and at() make of them.
    let copies = |count: usize| {
        let copies = (0..count).map(|i| format!("\n+ warp(s, 0.1, {i})"));
        let copies = copies.collect::<String>();
        compile(&format!(
            "s = scatter({disc},8,size=2,layers=16)\npbr(albedo=0{copies})"
        ))
    };
    assert!(copies(3).is_ok());
    let error = copies(4).err().unwrap();
    assert!(
        error.starts_with("line 6: ") && error.contains("at most 256"),
        "{error}"
    );
    // The largest calls are refused together, before the first one is drawn.
    let greedy = many(4, "256,size=2,layers=16").unwrap();
    let error = bake(&greedy, 16).err().unwrap();
    assert!(
        error.starts_with("line 4: ") && error.contains("512 MiB"),
        "{error}"
    );
}
/// Both sides of the tile edges, at the same height or column.
fn edges(count: usize) -> impl Iterator<Item = ((f32, f32), (f32, f32))> {
    (0..count).flat_map(move |i| {
        let t = (i as f32 + 0.5) / count as f32;
        [((0.0, t), (0.999999, t)), ((t, 0.0), (t, 0.999999))]
    })
}
#[test]
fn units_continue_across_edges() {
    let (square, wide, tall) = ((128, 128), (192, 128), (128, 192));
    for (shape, pattern) in [
        (square, "hexagons(5,0.1,0.1)"),
        (square, "hexagons(9,0.1,0.1)"),
        (square, "herringbone(1,3,0.1,0.1)"),
        (square, "herringbone(2,4,0.1,0.1)"),
        (square, "rotate(herringbone(1,6,0.1,0.1),1,1)"),
        (wide, "hexagons(9,0.1,0.1)"),
        (wide, "rotate(herringbone(1,6,0.1,0.1),1,1)"),
        (tall, "rotate(herringbone(1,6,0.1,0.1),-1,1)"),
        (wide, "rotate(grid(4,4,0.1,0.1),1,1)"),
        // They repeat after an odd number of rows, which are the shifted ones.
        (wide, "rotate(bricks(6,3,0.1,0.1),1,1)"),
        (tall, "rotate(bricks(6,3,0.1,0.1),1,1)"),
        (wide, "rotate(hexagons(5,0.1,0.1),1,1)"),
        ((256, 128), "rotate(hexagons(5,0.1,0.1),1,2)"),
    ] {
        let [relief, id, x, y] =
            ["", ".id", ".x", ".y"].map(|part| probe_on(shape, &format!("{pattern}{part}")));
        let mut inside = 0;
        for (a, b) in edges(200) {
            assert!((relief(a) - relief(b)).abs() < 0.001, "{pattern} {a:?}");
            if relief(a) > 0.01 {
                assert_eq!(id(a), id(b), "{pattern} {a:?}");
                assert!((x(a) - x(b)).abs() < 0.001, "{pattern} {a:?}");
                assert!((y(a) - y(b)).abs() < 0.001, "{pattern} {a:?}");
                inside += 1;
            }
        }
        // Planks beside the edge do not cross it.
        assert!(inside > 80, "{pattern}: {inside}");
    }
}
/// How often each id occurs on an even raster of `side`² points.
fn areas(pattern: &str, side: usize) -> Vec<usize> {
    let id = probe(&format!("{pattern}.id"));
    let place = |k: usize| (k as f32 + 0.5) / side as f32;
    let mut ids: Vec<f32> = (0..side * side)
        .map(|k| id((place(k % side), place(k / side))))
        .collect();
    ids.sort_by(f32::total_cmp);
    ids.chunk_by(|a, b| a == b).map(<[f32]>::len).collect()
}
#[test]
fn hexagons_are_regular() {
    for n in 1..=100 {
        let p = compile(&format!("pbr(albedo=hexagons({n}))")).unwrap();
        let mesh = Scene::new(&p, 64, 64).meshes[p.albedo];
        let (columns, rows) = (mesh.across[0] / 2, mesh.down[1]);
        // Rows of regular hexagons are sqrt(3)/2 widths apart, and shifted ones need a pair.
        let stretch = rows as f32 * 0.75f32.sqrt() / columns as f32;
        assert!((0.96..1.04).contains(&stretch) && rows % 2 == 0, "{n}");
        assert!(n < 5 || (columns - n).abs() <= 1, "{n} became {columns}");
    }
    // Every hexagon of a 7x8 pattern has the same area and its own id.
    let found = areas("hexagons(7)", 224);
    assert_eq!(found.len(), 7 * 8);
    let even = 224 * 224 / found.len();
    assert!(
        found.iter().all(|&n| n.abs_diff(even) < even / 10),
        "{found:?}"
    );
    // Measured on the tile: the six sides are equally far from the center, corners farther.
    let [id, x, y] = ["id", "x", "y"].map(|part| probe(&format!("hexagons(7).{part}")));
    let start = (0.5, 0.5);
    let row = 0.75f32.sqrt();
    let center = (start.0 - x(start) / 7.0, start.1 - y(start) / (8.0 * row));
    let reach = |degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let point = |k: i32| {
            let r = k as f32 * 0.0002;
            (center.0 + r * cos, center.1 + r * sin)
        };
        (1..).find(|&k| id(point(k)) != id(center)).unwrap() as f32 * 0.0002
    };
    for k in 0..6 {
        let (side, corner) = (reach(k as f32 * 60.0), reach(k as f32 * 60.0 + 30.0));
        assert!((side * 14.0 - 1.0).abs() < 0.03, "{side}");
        assert!((corner / side * row - 1.0).abs() < 0.04, "{corner} {side}");
    }
    // Coordinates in widths, as documented: they are 1 wide and 1.155 tall.
    let most = |part: &dyn Fn((f32, f32)) -> f32| {
        points(20000).map(|uv| part(uv).abs()).fold(0.0, f32::max)
    };
    assert!((most(&x) - 0.5).abs() < 0.01 && (most(&y) - 0.577).abs() < 0.01);
}
#[test]
fn herringbone_planks_have_the_stated_ratio() {
    // 6x6 cells hold twelve planks of three cells each.
    assert_eq!(areas("herringbone(1,3)", 48), [48 * 48 / 12; 12]);
    assert_eq!(areas("herringbone(2,2)", 48), [48 * 48 / 32; 32]);
    let [id, x, y] = ["id", "x", "y"].map(|part| probe(&format!("herringbone(1,3).{part}")));
    let (mut flat, mut upright) = (0, 0);
    for a in points(400) {
        let b = (a.0 + 0.01, a.1);
        if id(a) != id(b) {
            continue;
        }
        // A step to the right, measured in plank widths by the plank itself.
        let (along, across) = ((x(b) - x(a)) * 3.0, y(b) - y(a));
        let near = |value: f32, to: f32| (value - to).abs() < 0.001;
        if near(along, 0.06) && near(across, 0.0) {
            flat += 1;
        } else {
            assert!(near(along, 0.0) && near(across, -0.06), "{along} {across}");
            upright += 1;
        }
    }
    assert!(flat > 120 && upright > 120, "{flat} {upright}");
}
#[test]
fn what_takes_too_long_is_refused_at_once() {
    // A field of many slow nodes, no two of them the same.
    let slow = |count: usize| {
        let filters = (0..count).map(|i| {
            let [r, depth] = [i / 15, i % 15].map(|k| (k + 1) as f32 / 100.0);
            format!("+occlusion(g,{r},{depth})")
        });
        let filters = filters.collect::<String>();
        format!("g=noise(3) r=0.1\nslow=0{filters}\n")
    };
    let size = 2048;
    let rehearse = |src: &str| {
        let p = compile(src).unwrap();
        assert!(p.nodes.len() <= 512, "{}", p.nodes.len());
        let mut budget = Budget {
            map: [size; 2],
            rehearsal: true,
            ..Budget::default()
        };
        prepare(&Scene::new(&p, size, size), &[p.albedo], &mut budget).map(|_| ())
    };
    // Whatever 1.2.0 accepted is fine: 512 nodes, for 16 filter inputs and for the maps.
    let inputs = (0..15).map(|i| format!("+erode(slow*{i},r)"));
    let most = slow(210) + "pbr(albedo=slow" + &inputs.collect::<String>() + ")";
    assert_eq!(rehearse(&most), Ok(()));
    // Not so if stamps with more pixels than the map repeat it, or the chances of many pieces, or
    // many images that it moves: how far is measured for each.
    let moved = (1..=100).map(|k| format!("+warp(i,slow,{k})"));
    let moved = moved.collect::<String>();
    let nested = (1..8).map(|k| format!("s{k}=scatter(s{},1,size=4)\n", k - 1));
    let nested = nested.collect::<String>();
    for greedy in [
        slow(20) + "\npbr(albedo=scatter(disc(0.4,0.1),256,size=0.05,layers=16,chance=slow))",
        slow(20) + &format!("\ns0=scatter(slow,1,size=4)\n{nested} pbr(albedo=s7)"),
        slow(200) + &format!("\ni=image(\"p.png\") pbr(albedo=i{moved})"),
    ] {
        let p = lang::compile(&greedy, &picture(8)).unwrap();
        let error = bake(&p, 16).err().unwrap();
        assert!(
            error.starts_with("line 4: ") && error.contains("too long"),
            "{error}"
        );
    }
    // Cells that lie askew on their tile take longer to find.
    let effort = |field: &str| {
        let p = compile(&format!("pbr(albedo={field})")).unwrap();
        let scene = Scene::new(&p, 64, 32);
        scene.effort(&scene.plan(&[p.albedo], &Ready::new(&scene)))
    };
    let (upright, turned) = (effort("fbm(2,8)"), effort("rotate(fbm(2,8),1,1)"));
    assert!(turned > upright * 1.8, "{upright} {turned}");
}
#[test]
fn equal_nodes_are_one() {
    let nodes = |src: &str| compile(src).unwrap().nodes.len();
    for (once, twice) in [
        // Written again, also in a function and with coordinates.
        (
            "h=fbm(4,3) pbr(albedo=h*h)",
            "pbr(albedo=fbm(4,3)*fbm(4,3))",
        ),
        (
            "fn f(x) { return sqrt(noise(x)) } h=f(4) pbr(albedo=h*h)",
            "fn f(x) { return sqrt(noise(x)) } pbr(albedo=f(4)*f(4))",
        ),
        (
            "h=warp(voronoi(4),0.1,noise(3)) pbr(albedo=h*h)",
            "pbr(albedo=warp(voronoi(4),0.1,noise(3))*warp(voronoi(4),0.1,noise(3)))",
        ),
        (
            "s=scatter(disc(0.4,0.1),3,layers=2) pbr(albedo=s*s.id)",
            "pbr(albedo=scatter(disc(0.4,0.1),3,layers=2)*scatter(disc(0.4,0.1),3,layers=2).id)",
        ),
    ] {
        assert_eq!(nodes(once), nodes(twice), "{twice}");
        let [a, b] = [once, twice].map(|src| bake(&compile(src).unwrap(), 32).unwrap().pixels);
        assert!(a == b, "{twice}");
    }
    // What differs in anything stays apart: a seed, the coordinates or the sign of a zero.
    let p = compile(
        "pbr(albedo=scatter(disc(0.4,0.1),3)+scatter(disc(0.4,0.1),3,seed=1),
         height=abs(noise(3)-warp(noise(3),0.1,0)),
         roughness=0.5+atan2(0,0-1)/8, metallic=0.5+atan2(-0,0-1)/8)",
    )
    .unwrap();
    assert_eq!(p.scatters.len(), 2);
    let pixels = bake(&p, 32).unwrap().pixels;
    assert!(pixels.iter().any(|p| p.height > 1000));
    assert!(pixels[0].roughness > 200 && pixels[0].metallic < 50);
}
#[test]
fn moving_a_field_again_takes_no_time() {
    // The most calls that a program can have. Each would copy hundreds of nodes, but finds them.
    let field = (1..150).map(|n| format!("+noise({n})")).collect::<String>();
    let moves = (0..40).map(|i| format!("x{i}=warp(s,a,a) "));
    let moves = moves.collect::<String>();
    let calls = (0..400).map(|i| format!("y{i}=f(0) ")).collect::<String>();
    let src =
        format!("a=noise(3) s=0{field} fn f(x) {{ {moves} return x }} {calls} pbr(albedo=y0)");
    let start = std::time::Instant::now();
    assert!(compile(&src).unwrap().nodes.len() < 800);
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}
#[test]
fn scatters_inside_stamps_are_laid_out_once() {
    // Every stamp holds all scatters before it.
    let bytes = |levels: usize| {
        let mut src = "s0=scatter(disc(0.4,0.1),1,size=0.05) sum0=s0".to_string();
        for k in 1..levels {
            let before = k - 1;
            src +=
                &format!(" s{k}=scatter(sum{before},1,size=0.05,seed={k}) sum{k}=sum{before}+s{k}");
        }
        let p = compile(&format!("{src} pbr(albedo=sum{})", levels - 1)).unwrap();
        let mut budget = Budget::default();
        prepare(&Scene::new(&p, 16, 16), &[p.albedo], &mut budget).unwrap();
        budget.bytes
    };
    let (few, many) = (bytes(4), bytes(8));
    assert!(many < few * 3, "{few} {many}");
}
#[test]
fn a_stamp_does_not_blur_the_map() {
    // The same scatter, first in a stamp that covers few pixels.
    let [alone, both] = ["0", "scatter(s,1,size=0.1)"].map(|other| {
        let p = compile(&format!(
            "s=scatter(disc(0.4,0.1),3) t={other} pbr(albedo=t,height=warp(s,0,0))"
        ));
        let pixels = bake(&p.unwrap(), 128).unwrap().pixels;
        pixels.iter().map(|p| p.height).collect::<Vec<_>>()
    });
    assert!(alone == both);
}
#[test]
fn moved_copies_of_a_scatter_share_its_pieces() {
    // The scatter itself is not drawn, only copies of it.
    let src = "s=scatter(disc(0.5,0.1),64,layers=4) d=0.1
        pbr(albedo=warp(s,d,0)+warp(s,0,d)+warp(s,d,d)+rotate(s,0,1))";
    let p = compile(src).unwrap();
    // A quarter turn needs the pieces of a lying tile, unless the map is square.
    for (width, height, kinds) in [(32, 32, 1), (48, 32, 2)] {
        let mut budget = Budget::default();
        let scene = Scene::new(&p, width, height);
        let ready = prepare(&scene, &[p.albedo], &mut budget).unwrap();
        let mut layouts: Vec<_> = ready.layouts.iter().flatten().map(Arc::as_ptr).collect();
        assert_eq!(layouts.len(), 4);
        layouts.sort();
        layouts.dedup();
        assert_eq!(layouts.len(), kinds, "{width}x{height}");
        let is_copy = |op: &Op| matches!(op, Op::Scatter(_));
        let copy = p.nodes.iter().rposition(is_copy).unwrap();
        let (tile, mesh) = (scene.tiles[copy], &scene.meshes[copy]);
        let bytes = Layout::bytes(&p.scatters[0], tile, mesh, 32);
        assert_eq!(budget.bytes, kinds * bytes);
    }
}
#[test]
fn one_property_of_a_unit_leads_to_the_others() {
    for (property, pattern) in [
        ("voronoi(5).distance", "voronoi(5)"),
        ("bricks(4,2,0.1,0.1).x", "bricks(4,2,0.1,0.1)"),
        (
            "warp(voronoi(5).id,0.1,noise(3))",
            "warp(voronoi(5),0.1,noise(3))",
        ),
    ] {
        for part in ["id", "x", "y"] {
            for uv in [(0.1, 0.2), (0.45, 0.6), (0.8, 0.95)] {
                assert_eq!(
                    at(&format!("({property}).{part}"), uv),
                    at(&format!("({pattern}).{part}"), uv),
                    "{property} {part}"
                );
            }
        }
    }
}
#[test]
fn at_reads_a_field_at_given_coordinates() {
    let near = |a: f32, b: f32, what: &str| assert!((a - b).abs() < 0.0001, "{what}: {a} {b}");
    let uv = (0.3, 0.6);
    for f in GENERATORS {
        let here = format!("p=grid(1,1) pbr(albedo=0,height=at({f},p.x,p.y))");
        assert!(compile(&here).is_ok(), "{f}");
        near(
            at(&format!("at({f},grid(1,1).x,grid(1,1).y)"), uv),
            at(f, uv),
            f,
        );
        // 0, 0 is the center of the tile and the coordinates wrap.
        near(
            at(&format!("at({f},0.25,-1.125)"), uv),
            at(f, (0.75, 0.375)),
            f,
        );
        // A move around at() moves the coordinates it was given.
        let moved = format!("warp(at({f},grid(2,2).x,grid(2,2).y),0.25,0.125)");
        near(at(&moved, uv), at(f, (0.1, 0.45)), &moved);
    }
}
#[test]
fn math_is_defined_everywhere_and_folds_constants() {
    for (math, value) in [
        ("sqrt(X)", [0.0, 1.5]),
        ("floor(X)", [-3.0, 2.0]),
        ("fract(X)", [0.75, 0.25]),
        ("mod(X,1.5)", [0.75, 0.75]),
        ("mod(X,-1.5)", [-0.75, -0.75]),
        ("mod(X,0)", [0.0, 0.0]),
        ("pow(X,2)", [0.0, 5.0625]),
        ("pow(X,0)", [1.0, 1.0]),
        ("pow(X,-1)", [0.0, 1.0 / 2.25]),
        ("sin(X*2*pi)", [-1.0, 1.0]),
        ("cos(X*pi)", [0.5f32.sqrt(), 0.5f32.sqrt()]),
        ("atan2(X,0)", [-1.5707964, 1.5707964]),
        ("atan2(0,0)", [0.0, 0.0]),
    ] {
        for (x, expected) in ["(0-2.25)", "2.25"].into_iter().zip(value) {
            // The same result from a constant and from a field.
            for x in [x.to_string(), format!("({x}+0*noise(2))")] {
                let src = math.replace('X', &x);
                let got = at(&src, (0.0, 0.0));
                assert!((got - expected).abs() < 0.0001, "{src}: {got}");
            }
        }
    }
    // Components of colors are treated one by one.
    let color = "pbr(albedo=pow(\"#ff8000\",2)*fract(1.5))";
    let m = bake(&compile(color).unwrap(), 16).unwrap();
    assert_eq!(m.pixels[0].albedo, [128, 32, 0]);
    // Results of constant math are constants.
    for src in [
        "n=2*3 pbr(albedo=noise(n+1))",
        "pbr(albedo=bricks(floor(6.5),max(3,2),abs(-0.1),0.2/2))",
        "pbr(albedo=ramp(0.5,0.1+0.1,0,sqrt(0.25),1),strength=pow(0.1,2))",
    ] {
        assert!(compile(src).is_ok(), "{src}");
    }
    // pi is a name like any other, so older programs may define their own.
    let own = "pi=0.2 pbr(albedo=pi)";
    let m = bake(&compile(own).unwrap(), 16).unwrap();
    assert_eq!(m.pixels[0].albedo, [51; 3]);
}
#[test]
fn coordinate_and_math_errors() {
    for (field, message) in [
        ("grid(-1,4)", "integer in 0..512"),
        ("grid(4,4,0.5,0.3)", "gap + 2*bevel"),
        ("grid(4,4,0.1)", "argument count"),
        ("hexagons(0)", "integer in 1..512"),
        ("hexagons(5,0.1)", "argument count"),
        ("hexagons(5,0.5,0.3)", "gap + 2*bevel"),
        ("herringbone(4)", "argument count"),
        ("herringbone(1,1)", "integer in 2..16"),
        ("herringbone(65,2)", "integer in 1..64"),
        ("noise(4).x", "bricks, grid, hexagons, herringbone"),
        ("grid(4,4).distance", "voronoi also has .distance"),
        ("at(noise(4),\"#ffffff\",0)", "scalar"),
        ("at(erode(noise(4),0.1),0,0)", "their input"),
        ("atan2(\"#ffffff\",1)", "scalar"),
        ("noise(5/2)", "integer"),
        ("noise(4/(2-2))", "no finite value"),
        ("noise(pow(10,30)*pow(10,30))", "no finite value"),
        ("1/0", "division by zero"),
    ] {
        let error = compile(&format!("pbr(\n\nalbedo={field})")).err().unwrap();
        assert!(error.contains(message), "{field}: {error}");
        assert!(error.starts_with("line 3: "), "{error}");
    }
    // Constant math needs a finite result only where a map uses it.
    let huge = "9".repeat(30);
    for math in ["1/(0.5-0.5)", "HUGE*HUGE", "-(HUGE*HUGE)"] {
        let math = math.replace("HUGE", &huge);
        let unused = format!("a={math}\nb=abs(a-a)+max(a,1)\npbr(albedo=1)");
        let p = compile(&unused).unwrap_or_else(|e| panic!("{math}: {e}"));
        assert!(bake(&p, 16).is_ok(), "{math}");
        let used = format!("a=1\nb={math}\npbr(albedo=b)");
        let error = bake(&compile(&used).unwrap(), 16).err().unwrap();
        assert!(
            error.starts_with("line 2: ") && error.contains("not a finite number"),
            "{error}"
        );
    }
    // Problems that depend on the position name the line as well.
    let p = compile("a = noise(4)\nb = 1 / (a - a)\npbr(albedo=b)").unwrap();
    let error = bake(&p, 16).err().unwrap();
    assert!(
        error.starts_with("line 2: ") && error.contains("max(x"),
        "{error}"
    );
}
#[test]
fn ramps_interpolate_between_stops() {
    let ramp = |x: &str| at(&format!("ramp({x}, -0.5, 0.2, 0.5, 0.6, 1, 0)"), (0.0, 0.0));
    for (x, y) in [
        ("-2", 0.2),
        ("0", 0.4),
        ("0.5", 0.6),
        ("0.75", 0.3),
        ("9", 0.0),
    ] {
        assert!((ramp(x) - y).abs() < 0.00001, "{x}");
    }
    let p = compile("pbr(albedo=ramp(0.5, 0, \"#000000\", 1, \"#ff8000\"))").unwrap();
    assert_eq!(bake(&p, 16).unwrap().pixels[0].albedo, [128, 64, 0]);
}
#[test]
fn move_ramp_and_tint_errors() {
    for (field, message) in [
        ("warp(noise(4), \"#ffffff\", 0)", "scalar"),
        ("warp(curvature(noise(4), 0.1), 0.1, 0)", "their input"),
        ("rotate(noise(4), 0, 0)", "direction"),
        ("rotate(noise(4), 0.5, 1)", "integer"),
        ("ramp(0.5, 0, 1)", "argument count"),
        ("ramp(0.5, 0, 1, 1)", "argument count"),
        ("ramp(0.5, 0, 1, 0, 2)", "increase"),
        ("ramp(\"#ffffff\", 0, 1, 1, 2)", "scalar"),
        ("1, height=ramp(0.5, 0, \"#808080\", 1, 1)", "scalar"),
        ("1, preview_tint=0.5", "preview_tint"),
        (
            "1, preview_tint=\"#ffffff\", preview_tint=\"#ffffff\"",
            "duplicate",
        ),
    ] {
        let error = compile(&format!("pbr(albedo={field})")).err().unwrap();
        assert!(error.contains(message), "{field}: {error}");
    }
    assert!(compile("pbr(surface(albedo=1, preview_tint=\"#ffffff\"))").is_err());
    // Each level samples the previous one twice; the node limit stops the doubling.
    let nested = (0..20).fold("a0=noise(4)".to_string(), |s, i| {
        format!("{s} a{}=warp(a{i},a{i},0)", i + 1)
    });
    let error = compile(&format!("{nested} pbr(albedo=a20)")).err().unwrap();
    assert!(error.contains("1024"), "{error}");
}
#[test]
fn functions_stand_for_their_body() {
    let bake = |src: &str| {
        let p = compile(src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        bake(&p, 32).unwrap().pixels
    };
    for (with, without) in [
        (
            "fn half(x) { return x / 2 } pbr(albedo=half(noise(4)) + half(0.5), height=half(1))",
            "pbr(albedo=noise(4) / 2 + 0.25, height=0.5)",
        ),
        // Constants stay constants, and patterns keep their fields.
        (
            "fn tiles(n, gap) { wide = n * 2 return grid(n, wide, gap, 0.1) }
             t = tiles(3, 0.1) pbr(albedo=t.id, height=tiles(2, 0).x + 0.5)",
            "t = grid(3, 6, 0.1, 0.1) pbr(albedo=t.id, height=grid(2, 4, 0, 0.1).x + 0.5)",
        ),
        // Surfaces go in and out, and a function may use the ones before it.
        (
            "fn dots4(r) { return dots(4, 4, r, r) }
             fn spotted(base, paint) {
               coat = surface(base, albedo=paint, metallic=1)
               return layer(base, coat, dots4(0.4))
             }
             s = surface(albedo=0.2, height=0.5)
             pbr(spotted(s, \"#ff0000\"), roughness=spotted(s, 1).metallic)",
            "m = dots(4, 4, 0.4, 0.4) s = surface(albedo=0.2, height=0.5)
             pbr(layer(s, surface(albedo=\"#ff0000\", height=0.5, metallic=1), m), roughness=m)",
        ),
        // Locals and parameters hide globals, and only within the function.
        (
            "x = 0.2 a = 0.1 fn f(a) { y = a + x x = y * 2 return x } pbr(albedo=f(0.1) + x + a)",
            "pbr(albedo=0.9)",
        ),
        // A function of the program goes before a built-in one.
        (
            "fn clamp(x) { return x / 2 } pbr(albedo=clamp(1))",
            "pbr(albedo=0.5)",
        ),
        (
            "fn one() { return 1 } seed = 4 pbr(albedo=one() * noise(3))",
            "seed = 4 pbr(albedo=noise(3))",
        ),
        // These words were ordinary names before there were functions.
        (
            "fn = 0.5 include = 0.25 return = 0.125 pbr(albedo=fn + include + return)",
            "pbr(albedo=0.875)",
        ),
    ] {
        assert_eq!(bake(with), bake(without), "{with}");
    }
}
#[test]
fn function_errors_name_both_lines() {
    let fail = |src: &str| {
        compile(src)
            .err()
            .unwrap_or_else(|| panic!("no error: {src}"))
    };
    for (program, message) in [
        (
            "fn f(a) {\n return a + b }\nb = 1\npbr(albedo=f(1))",
            "line 2 (called on line 4): unknown variable or token 'b'",
        ),
        (
            "fn f(a) { return f(a) }\npbr(albedo=f(1))",
            "line 1 (called on line 2): f cannot be called here",
        ),
        (
            "fn f(a) { return g(a) }\nfn g(a) { return a }\npbr(albedo=f(1))",
            "line 1 (called on line 3): g cannot be called here",
        ),
        (
            "fn f(a, b) { return a }\npbr(albedo=f(\n1))",
            "line 3: f(a, b) takes 2 arguments, not 1",
        ),
        (
            "fn f(a) { b = a }",
            "line 1: fn f needs a final 'return value'",
        ),
        (
            "\nfn f(a) { return a\npbr(albedo=f(1))",
            "line 2: fn f has no closing '}'",
        ),
        (
            "fn f(a) { fn g(b) { return b } return a }",
            "line 1: fn f has no closing '}'",
        ),
        (
            "fn f(a) { return a b = 1 }\npbr(albedo=f(1))",
            "line 1 (called on line 2): expected '}', got 'b'",
        ),
        (
            "fn f(a) { a = 1 return a }\npbr(albedo=f(1))",
            "line 1 (called on line 2): 'a' is already defined",
        ),
        ("fn f(a, a) { return a }", "line 1: duplicate parameter 'a'"),
        (
            "fn f(a) { return a }\nfn f(b) { return b }",
            "line 2: duplicate function 'f'",
        ),
        (
            "fn layer(a) { return a }",
            "line 1: 'layer' cannot be a name",
        ),
        (
            "fn scatter(a) { return a }",
            "line 1: 'scatter' cannot be a function",
        ),
        ("fn f(4) { return 1 }", "line 1: '4' cannot be a name"),
        ("a = 1\na = 2", "line 2: 'a' is already defined"),
        ("seed = 1\nseed = 2", "line 2: 'seed' cannot be a name"),
        (
            "s = surface(albedo=1)\npbr(albedo=s)",
            "line 2: expected a field, not a surface",
        ),
        (
            "s = surface(albedo=1)\npbr(albedo=noise(s))",
            "line 2: noise takes fields, not surfaces",
        ),
        (
            "s = surface(albedo=1)\npbr(s * 2)",
            "line 2: no math with surfaces",
        ),
        ("pbr(layer(1, 2, 0.5))", "line 1: expected a surface"),
    ] {
        let error = fail(program);
        assert!(error.starts_with(message), "{program}\n{error}");
    }
    // Errors that depend on the position know the call as well.
    let p = compile("fn inverse(x) {\n return 1 / x }\npbr(albedo=inverse(noise(4) * 0))").unwrap();
    let error = bake(&p, 16).err().unwrap();
    assert!(
        error.starts_with("line 2 (called on line 3): the result is not"),
        "{error}"
    );
}
#[test]
fn function_calls_are_bounded() {
    // Each function calls the one before it twice.
    let double = |body: &str| {
        let functions = (1..40).map(|i| {
            let (a, b) = (format!("f{}(x)", i - 1), format!("f{}(y)", i - 1));
            format!("fn f{i}(x) {{ y = {a} return {b} }}\n")
        });
        let functions = functions.collect::<String>();
        format!("fn f0(x) {{ return {body} }}\n{functions}pbr(albedo=f39(0.5))")
    };
    // Constants add nodes, names alone do not.
    let error = compile(&double("x * 1")).err().unwrap();
    assert!(error.contains("limit of 1024 operations"), "{error}");
    let error = compile(&double("x")).err().unwrap();
    assert!(error.contains("expand to too much code"), "{error}");
    // Nesting ends in an error, not in a stack overflow.
    let deep = |open: &str, close: &str| {
        let src = format!("pbr(albedo={}1{})", open.repeat(2000), close.repeat(2000));
        compile(&src).err().unwrap()
    };
    for (open, close) in [
        ("(", ")"),
        ("-", ""),
        ("abs(", ")"),
        ("surface(albedo=", ")"),
        ("1+(", ")"),
    ] {
        assert!(deep(open, close).contains("nested too deep"), "{open}");
    }
    let layers = format!("s = surface(albedo=1) pbr({}s", "layer(".repeat(2000));
    assert!(compile(&layers).err().unwrap().contains("nested too deep"));
    // The deepest nesting that 1.2.0 accepted.
    let mask = format!("{}0.5{}", "(".repeat(48), ")".repeat(48));
    let nested = (0..31).fold(format!("layer(s, s, {mask})"), |s, _| {
        format!("layer({s}, s, 0.5)")
    });
    compile(&format!("s = surface(albedo=1) pbr({nested})")).unwrap();
}
#[test]
fn reference_programs_render() {
    let reference = include_str!("../../docs/language.md").replace('\r', "");
    let programs: Vec<_> = reference.split("```text\n").skip(1).collect();
    assert_eq!(programs.len(), 3);
    for block in programs {
        let src = block.split("```").next().unwrap();
        bake(&compile(src).unwrap_or_else(|e| panic!("{e}\n{src}")), 32).unwrap();
    }
}

/// Images in memory instead of files.
struct Album(Vec<(&'static str, Vec<u8>)>);
impl Files for Album {
    fn load(&self, _: &str, path: &str, _: &dyn Fn(&str) -> bool) -> Result<Loaded, String> {
        let found = self.0.iter().find(|(name, _)| *name == path);
        let (name, bytes) = found.ok_or_else(|| format!("{path} is missing"))?;
        Ok((name.to_string(), Some(bytes.clone())))
    }
}
/// A picture without symmetry whose edges continue each other.
fn picture(n: usize) -> Album {
    let texel = |x: usize, y: usize| {
        let (u, v) = (x as f32 / n as f32 * TAU, y as f32 / n as f32 * TAU);
        [u.sin(), (v + 1.0).sin(), (u + 2.0 * v).cos(), 1.0].map(|c| byte(0.5 + 0.5 * c))
    };
    Album(vec![("p.png", draw(n, texel))])
}
#[test]
fn images_cover_the_tile_and_can_be_moved() {
    const N: usize = 32;
    let album = picture(N);
    let colors = |field: &str, size: usize| {
        let src = format!("i=image(\"p.png\") g=grid(2,2) pbr(albedo={field})");
        let p = lang::compile(&src, &album).unwrap_or_else(|e| panic!("{e}: {src}"));
        let pixels = bake(&p, size).unwrap().pixels;
        pixels.iter().map(|p| p.albedo).collect::<Vec<_>>()
    };
    let plain = colors("i", N);
    let image = Image::decode(&album.0[0].1, &[]).unwrap();
    for (i, found) in plain.iter().enumerate() {
        let place = |k: usize| (k as f32 + 0.5) / N as f32;
        let [r, g, b, _] = image.at(place(i % N), place(i / N));
        assert_eq!(*found, [r, g, b].map(byte));
    }
    // Moves by whole pixels rearrange them.
    let moved = |to: &dyn Fn(usize, usize) -> (usize, usize)| -> Vec<_> {
        let at = |i: usize| to(i % N, i / N);
        (0..N * N)
            .map(|i| plain[at(i).1 % N * N + at(i).0 % N])
            .collect()
    };
    let near = |a: &[[u8; 3]], b: &[[u8; 3]]| {
        let pairs = a.iter().flatten().zip(b.iter().flatten());
        pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap() <= 1
    };
    assert!(near(&colors("at(i,grid(1,1).x,grid(1,1).y)", N), &plain));
    assert!(near(
        &colors("warp(i,0.25,-0.5)", N),
        &moved(&|x, y| (x + 8, y + 16))
    ));
    assert!(near(
        &colors("rotate(i,0,1)", N),
        &moved(&|x, y| (y, 2 * N - 1 - x))
    ));
    // One copy on each tile is as good as an image at half the size.
    let half = colors("i", N / 2);
    let copies = colors("at(i,g.x,g.y)", N);
    for (i, copy) in copies.iter().enumerate() {
        let small = half[i / N % 16 * 16 + i % 16];
        let far = (0..3).any(|c| copy[c].abs_diff(small[c]) > 2);
        assert!(!far, "{i}: {copy:?} {small:?}");
    }
    // Brightness and alpha are fields like any other.
    let gray = colors("blur(i.gray,0.01)*0+i.gray", N);
    for (gray, [r, g, b]) in gray.iter().zip(&plain) {
        let luma = 0.2126 * *r as f32 + 0.7152 * *g as f32 + 0.0722 * *b as f32;
        assert!((gray[0] as f32 - luma).abs() < 1.1);
    }
    assert!(colors("i.alpha", N).iter().all(|c| *c == [255; 3]));
}
#[test]
fn images_keep_their_proportions() {
    // How often a picture of `shape` pixels shows on a map, by the position in the picture that
    // its red and green tell.
    let copies = |shape: (usize, usize), (width, height): (usize, usize), field: &str| {
        let bytes = draw_on(shape, |x, y| {
            let share = |k: usize, n: usize| ((k as f32 + 0.5) / n as f32 * 255.0) as u8;
            [share(x, shape.0), share(y, shape.1), 0, 255]
        });
        let src = format!("i=image(\"p.png\",0) pbr(albedo={field})");
        let p = lang::compile(&src, &Album(vec![("p.png", bytes)])).unwrap();
        let m = super::bake(&p, width, height).unwrap();
        // The positions jump back once for each copy.
        let count = |line: Vec<u8>| {
            line.windows(2)
                .filter(|w| w[1].saturating_add(100) < w[0])
                .count()
                + 1
        };
        let (row, column) = (height / 5, width / 5);
        [
            count(
                (0..width)
                    .map(|x| m.pixels[row * width + x].albedo[0])
                    .collect(),
            ),
            count(
                (0..height)
                    .map(|y| m.pixels[y * width + column].albedo[1])
                    .collect(),
            ),
        ]
    };
    for (shape, map, field, found) in [
        // Once over a square, whatever its shape is.
        ((64, 64), (64, 64), "i", [1, 1]),
        ((64, 32), (64, 64), "i", [1, 1]),
        // On longer maps as often as it fits.
        ((64, 64), (128, 64), "i", [2, 1]),
        ((64, 64), (64, 192), "i", [1, 3]),
        ((64, 32), (128, 64), "i", [1, 1]),
        ((32, 64), (128, 64), "i", [4, 1]),
        ((64, 32), (64, 128), "i", [1, 4]),
        // One that is longer than the map repeats across it.
        ((128, 32), (128, 64), "i", [1, 2]),
        ((32, 128), (64, 128), "i", [2, 1]),
        ((128, 32), (256, 64), "i", [1, 1]),
        // Once over each tile, as on a square.
        (
            (64, 32),
            (256, 128),
            "at(i,grid(2,2).x,grid(2,2).y)",
            [4, 2],
        ),
        (
            (64, 64),
            (256, 128),
            "at(i,grid(0,0).x,grid(0,0).y)",
            [1, 1],
        ),
        ((64, 64), (128, 64), "warp(i,0.25,0)", [3, 1]),
    ] {
        assert_eq!(
            copies(shape, map, field),
            found,
            "{shape:?} on {map:?}: {field}"
        );
    }
}
#[test]
fn a_tile_takes_the_mean_color_under_it() {
    // Noise from texel to texel, far above what 8 tiles can show.
    let speck = |x: usize, y: usize| (x * 7919 + y * 104_729 + x * y * 31) % 251;
    let bytes = draw(64, |x, y| {
        let light = if x / 32 == y / 32 { 0 } else { 5 };
        [speck(x, y) as u8, light * 50, (y / 8 * 30) as u8, 255]
    });
    let src = "g=grid(8,8) u=grid(1,1)
        pbr(albedo=at(image(\"p.png\",0),u.x-g.x/8,u.y-g.y/8))";
    let p = lang::compile(src, &Album(vec![("p.png", bytes)])).unwrap();
    for size in [40, 128, 200] {
        let m = bake(&p, size).unwrap();
        for (i, pixel) in m.pixels.iter().enumerate() {
            let (column, row) = (i % size * 8 / size, i / size * 8 / size);
            let texels = (0..64).map(|k| speck(column * 8 + k % 8, row * 8 + k / 8));
            let mean = texels.sum::<usize>() as f32 / 64.0;
            let light = if column / 4 == row / 4 { 0 } else { 250 };
            let [r, g, b] = pixel.albedo;
            assert!((r as f32 - mean).abs() < 1.0, "{size} {i}: {r} {mean}");
            assert_eq!([g, b], [light, row as u8 * 30]);
        }
    }
}
#[test]
fn small_copies_of_an_image_do_not_flicker() {
    // Lines of single black and white texels: any reduced copy is gray.
    let patterns: [fn(usize, usize) -> usize; 3] = [|x, y| x + y, |x, _| x, |_, y| y];
    // Pieces that cover little of the tile, in different places.
    let decals = (0..5).map(|seed| {
        let s = format!("scatter(box(1,1,0.01),1,size=0.2,seed={seed})");
        format!("mix(0.5,at(i,{s}.x,{s}.y),{s}.mask)")
    });
    let fields = [
        "i",
        "rotate(i,1,1)",
        "rotate(i,-1,3)",
        "warp(i,noise(3)*0.2,noise(2)*0.2)",
        "at(i,grid(3,3).x,grid(3,3).y)",
        "at(i,s.x,s.y)",
        "scatter(i.gray,1,jitter=0,turn=0,size=2,stack=0)",
    ];
    for field in fields.map(str::to_owned).into_iter().chain(decals) {
        let src = format!(
            "i=image(\"p.png\") s=scatter(disc(0.5,0.1),3,size=0.5..1.5) pbr(albedo={field})"
        );
        for (k, pattern) in patterns.iter().enumerate() {
            let texel = |x, y| [[0, 0, 0, 255], [255; 4]][pattern(x, y) % 2];
            let album = Album(vec![("p.png", draw(256, texel))]);
            let p = lang::compile(&src, &album).unwrap();
            for size in [32, 50, 100] {
                let m = bake(&p, size).unwrap();
                let off = m.pixels.iter().filter(|p| p.albedo[0].abs_diff(127) > 50);
                let share = off.count() as f32 / (size * size) as f32;
                assert!(share < 0.02, "{field}, pattern {k} at {size}: {share}");
            }
        }
    }
}
#[test]
fn image_errors() {
    let half = draw(16, |x, _| [x as u8 * 16, 0, 0, 255]);
    let mut album = picture(16);
    album.0.push(("open.png", half));
    album.0.push(("bad.png", b"GIF89a".to_vec()));
    let compile = |src: &str| lang::compile(src, &album);
    for (field, message) in [
        ("image(p)", "a path in quotes"),
        ("image()", "a path in quotes"),
        ("image(\"p.jpg\")", "a .png file"),
        ("image(\"png\")", "a .png file"),
        ("image(\"q.png\")", "q.png is missing"),
        ("image(\"bad.png\")", "bad.png is not a readable PNG"),
        (
            "image(\"open.png\")",
            "open.png does not tile: its left and right edges differ. image(\"open.png\", 0.2)",
        ),
        ("image(\"p.png\",0.6)", "0..0.5"),
        ("image(\"p.png\",-0.1)", "0..0.5"),
        ("image(\"p.png\",noise(3))", "constant"),
        ("image(\"p.png\",0,0)", "expected ')'"),
        ("image(\"p.png\").x", "an image has .gray and .alpha"),
        ("scatter(image(\"p.png\"),3)", "scalar"),
    ] {
        let error = compile(&format!("a=1\npbr(albedo={field})")).err().unwrap();
        assert!(
            error.starts_with("line 2: ") && error.contains(message),
            "{field}: {error}"
        );
    }
    let error = compile("fn image(a) { return a } pbr(albedo=1)").err();
    assert!(error.unwrap().contains("image"));
    // The word is still free for a variable. An image is kept once for each way to blend it.
    let kept = |src: &str| compile(src).unwrap().images.len();
    assert_eq!(kept("image=0.5 pbr(albedo=image)"), 0);
    let two = "a=image(\"open.png\",0) b=image(\"open.png\",0.5) c=image(\"open.png\",0)";
    assert_eq!(kept(&format!("{two} pbr(albedo=a*b*c)")), 2);
    // Different images, not uses of one, are counted.
    let names =
        |n: usize| -> Vec<&'static str> { (0..n).map(|k| &*format!("{k}.png").leak()).collect() };
    let bytes = &album.0[0].1;
    for (count, fits) in [(16, true), (17, false)] {
        let album = Album(names(count).iter().map(|n| (*n, bytes.clone())).collect());
        let uses = |name: &&str| format!("+image(\"{name}\")*0.01+image(\"{name}\")*0.01");
        let sum: String = names(count).iter().map(uses).collect();
        let result = lang::compile(&format!("a=1\npbr(albedo=0{sum})"), &album);
        assert_eq!(result.is_ok(), fits);
        if let Err(error) = result {
            assert!(error.starts_with("line 2: more than 16 images"), "{error}");
        }
    }
}
