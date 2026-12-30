//! Renders the examples, and the images of the README and the docs from them.
use super::*;
use std::path::Path;

fn compile(src: &str) -> crate::graph::Program {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let files = crate::files::Folder::new(examples);
    crate::lang::compile(src, &files).unwrap_or_else(|e| panic!("{e}\n{src}"))
}

/// Square studio sphere without captions, for the README gallery.
fn sphere_card(m: &Maps, px: usize) -> Result<Vec<u8>> {
    let mut canvas = Canvas {
        w: px,
        data: BACKGROUND.repeat(px * px),
        scale: 1,
        radius: 0,
    };
    let lit = Lit::new(m);
    canvas.panel((0, 0, px, px), 3, |u, v| sphere(&lit, u, v));
    let mut bytes = Vec::new();
    encode_png(
        &mut bytes,
        px,
        px,
        png::ColorType::Rgb,
        png::BitDepth::Eight,
        &canvas.data,
    )?;
    Ok(bytes)
}

/// Transparent sphere with a normal-map cutaway at the lower right: the icon source.
fn icon_sphere(m: &Maps, px: usize) -> Result<Vec<u8>> {
    const SS: usize = 4;
    let lit = Lit::new(m);
    let mut data = Vec::with_capacity(px * px * 4);
    for y in 0..px {
        for x in 0..px {
            let (mut sum, mut hits) = ([0u32; 3], 0u32);
            for k in 0..SS * SS {
                let sub =
                    |p: usize, q: usize| (p as f32 + (q as f32 + 0.5) / SS as f32) / px as f32;
                let (sx, sy) = (sub(x, k % SS) * 2.0 - 1.0, 1.0 - sub(y, k / SS) * 2.0);
                let cut = sx - sy - 0.62;
                if cut.abs() < 0.04 {
                    continue;
                }
                let Some((i, n)) = sphere_hit(m, sx, sy) else {
                    continue;
                };
                let rgb = if cut > 0.0 {
                    let z = (1.0 - sx * sx - sy * sy).max(0.0).sqrt();
                    let form = 0.78 + 0.27 * (-0.48 * sx + 0.64 * sy + 0.60 * z).max(0.0);
                    normal_rgb(m.normal(i)).map(|c| (c as f32 * form) as u8)
                } else {
                    shade(&lit, i, n)
                };
                (0..3).for_each(|c| sum[c] += rgb[c] as u32);
                hits += 1;
            }
            let rgb = sum.map(|v| v.checked_div(hits).unwrap_or(0) as u8);
            data.extend(rgb);
            data.push((hits * 255 / (SS * SS) as u32) as u8);
        }
    }
    let mut bytes = Vec::new();
    encode_png(
        &mut bytes,
        px,
        px,
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        &data,
    )?;
    Ok(bytes)
}

/// Large clay bricks that stay readable at favicon size.
const ICON_MATERIAL: &str = "seed = 5
brick = bricks(4, 2, 0.07, 0.11)
grain = fbm(24, 3)
clay = mix(\"#a8462a\", \"#e8854f\", brick.id) * (0.82 + 0.3 * grain)
mortar = mix(\"#6e655a\", \"#a39886\", grain)
mask = smoothstep(0.02, 0.3, brick)
pbr(albedo=mix(mortar, clay, mask), height=brick * 0.8 + grain * 0.1,
    roughness=0.36 + grain * 0.2, strength=0.02)";

/// One thumbnail per building block for docs/functions.md, rendered as albedo.
const FUNCTIONS: &[(&str, &str)] = &[
    ("noise", "noise(8)"),
    ("fbm", "fbm(6, 5)"),
    ("directional_noise", "directional_noise(5, 128)"),
    ("scratches", "scratches(9, 0.04, 30)"),
    ("bricks", "bricks(8, 4, 0.065, 0.085)"),
    ("bricks_id", "bricks(8, 4, 0.065, 0.085).id"),
    ("voronoi", "voronoi(8)"),
    ("voronoi_id", "voronoi(8).id"),
    ("voronoi_distance", "voronoi(8).distance"),
    ("hexagons", "hexagons(7, 0.06, 0.1)"),
    ("herringbone", "herringbone(1, 4, 0.06, 0.1)"),
    ("zigzag", "rotate(herringbone(1, 6, 0, 0.1), 1, 1).id"),
    ("grid", "grid(4, 4, 0.06, 0.12)"),
    ("grid_x", "grid(4, 4).x + 0.5"),
    (
        "flower",
        "smoothstep(0, 0.03, 0.3 + 0.1 * cos(atan2(grid(3, 3).y, grid(3, 3).x) * 6)
             - sqrt(grid(3, 3).x * grid(3, 3).x + grid(3, 3).y * grid(3, 3).y))",
    ),
    (
        "at",
        "at(directional_noise(3, 40), bricks(6, 2, 0.05, 0.08).x + bricks(6, 2, 0.05, 0.08).id * 9,
             bricks(6, 2, 0.05, 0.08).y * 0.4) * bricks(6, 2, 0.05, 0.08)",
    ),
    (
        "bricks_row",
        "bricks(6, 3, 0.05, 0.08) * mix(\"#a5503a\", \"#40302c\",
             threshold(mod(bricks(6, 3, 0.05, 0.08).row, 3), 0))",
    ),
    ("disc", "disc(0.42, 0.2)"),
    ("box", "box(0.8, 0.4, 0.1)"),
    ("polygon", "polygon(5, 0.45, 0.15)"),
    ("leaf", "leaf(0.5, 0.12)"),
    (
        "scatter",
        "scatter(leaf(0.5, 0.12), 5, size=1..1.6, layers=3)",
    ),
    (
        "scatter_id",
        "scatter(leaf(0.5, 0.12), 5, size=1..1.6, layers=3).id",
    ),
    (
        "scatter_lumps",
        "scatter(disc(0.5, 0.5), 7, size=0.4..1.8, layers=3, stack=0)",
    ),
    (
        "scatter_chance",
        "scatter(polygon(3, 0.5, 0.2), 20, size=0.4..1.2, value=0.5..1,
             chance=smoothstep(0.45, 0.6, noise(4)))",
    ),
    (
        "scatter_rows",
        "scatter(disc(0.5, 0.2), 4, rows=16, stagger=0.5, order=1, jitter=0, turn=0)
             * (0.6 + 0.4 * scatter(disc(0.5, 0.2), 4, rows=16, stagger=0.5, order=1, jitter=0, turn=0).id)",
    ),
    ("checker", "checker(8, 8)"),
    ("dots", "dots(6, 6, 0.3, 0.12)"),
    ("wave", "wave(3, 2, 0)"),
    ("erode", "erode(fbm(6, 5), 0.03)"),
    ("slope_blur", "slope_blur(fbm(6, 5), fbm(3, 2), 0.04)"),
    ("curvature", "curvature(voronoi(6), 0.02)"),
    ("occlusion", "occlusion(voronoi(6), 0.04, 0.6)"),
    ("blur", "blur(voronoi(6), 0.05)"),
    (
        "distance",
        "distance(scatter(polygon(3, 0.5, 0.01), 3, chance=0.6).mask) * 5",
    ),
    (
        "warp",
        "warp(bricks(8, 4, 0.065, 0.085), (noise(9) - 0.5) * 0.03, (noise(8) - 0.5) * 0.03)",
    ),
    ("rotate", "rotate(bricks(4, 2, 0.065, 0.085), 1, 1)"),
    ("image", "image(\"images/fish.png\")"),
    (
        "image_tiles",
        "at(image(\"images/fish.png\"), grid(1, 1).x - grid(28, 28).x / 28,
             grid(1, 1).y - grid(28, 28).y / 28)",
    ),
    (
        "image_scatter",
        "mix(\"#3a3632\", at(image(\"images/fish.png\"), scatter(box(1, 1, 0.01), 3, layers=2).x,
             scatter(box(1, 1, 0.01), 3, layers=2).y), scatter(box(1, 1, 0.01), 3, layers=2).mask)",
    ),
    (
        "brick_offset",
        "warp(fbm(12, 5), bricks(8, 4, 0.065, 0.085).id * 9, 0)",
    ),
    (
        "ramp",
        "ramp(fbm(6, 5), 0.3, \"#402a28\", 0.5, \"#9c4a33\", 0.7, \"#c98d62\")",
    ),
    ("smoothstep", "smoothstep(0.45, 0.55, fbm(6, 5))"),
    ("threshold", "threshold(0.5, fbm(6, 5))"),
];

const EXAMPLES: &[&str] = &[
    "brick",
    "old_brick",
    "foundry",
    "marble",
    "paint",
    "pavers",
    "rust",
    "slate",
    "lava",
    "grate",
    "azulejo",
    "leaf_litter",
    "pebbles",
    "parquet",
    "tomettes",
    "hex_deck",
    "mossy_cobbles",
    "mosaic",
    "trim",
    "roof",
];
/// Also shown as a whole contact sheet in the README.
const SHEETS: &[&str] = &[
    "brick",
    "old_brick",
    "foundry",
    "slate",
    "leaf_litter",
    "trim",
];
/// Made for maps twice as wide as high.
const WIDE: &[&str] = &["trim"];

#[test]
fn every_example_renders_and_is_in_the_gallery() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files: Vec<String> = std::fs::read_dir(root.join("examples"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter_map(|file| file.strip_suffix(".tex").map(str::to_owned))
        .collect();
    files.sort_unstable();
    let mut listed = EXAMPLES.to_vec();
    listed.sort_unstable();
    assert_eq!(files, listed);
    let readme = include_str!("../../README.md");
    for name in EXAMPLES {
        assert!(
            readme.contains(&format!("href=\"examples/{name}.tex\"")),
            "{name}"
        );
        assert!(
            readme.contains(&format!("docs/gallery/{name}.png")),
            "{name}"
        );
        // The published crate leaves the images out.
        let gallery = root.join("docs/gallery");
        assert!(
            !gallery.exists() || gallery.join(format!("{name}.png")).is_file(),
            "{name}"
        );
        let src = std::fs::read_to_string(root.join(format!("examples/{name}.tex"))).unwrap();
        crate::render::bake(&compile(&src), 32, 32).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

#[test]
fn library_functions_age_any_surface() {
    let bake = |last: &str| {
        let src = format!(
            "include \"lib/aging.tex\" b = bricks(4, 2, 0.1, 0.1)
                 s = surface(albedo=b.id, height=b * 0.6, roughness=0.3) pbr({last})"
        );
        crate::render::bake(&compile(&src), 64, 64).unwrap().pixels
    };
    let plain = bake("s");
    for call in [
        "moss(s, X)",
        "worn(s, preset(\"steel\"), X)",
        "trodden(s, X)",
    ] {
        let [none, all] = ["0", "1"].map(|amount| bake(&call.replace('X', amount)));
        let changed = |other: &[crate::render::Pixel]| {
            let pairs = other.iter().zip(&plain);
            pairs.filter(|(a, b)| a.roughness != b.roughness).count()
        };
        assert!(changed(&none) < 400, "{call}: {}", changed(&none));
        assert!(changed(&all) > 1200, "{call}: {}", changed(&all));
    }
}

/// Regenerates the README images at 2x: `cargo test --release -- --ignored docs_images`.
/// ONLY="lava noise" in the environment limits it to the images of these names.
#[test]
#[ignore]
fn docs_images() {
    let only = std::env::var("ONLY").ok();
    let wanted = |name: &str| {
        only.as_ref()
            .is_none_or(|names| names.split_whitespace().any(|n| n == name))
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let write = |path: String, png: Vec<u8>| std::fs::write(root.join(path), png).unwrap();
    let bake =
        |src: &str, width, height| crate::render::bake(&compile(src), width, height).unwrap();
    std::fs::create_dir_all(root.join("docs/gallery")).unwrap();
    std::fs::create_dir_all(root.join("docs/functions")).unwrap();
    std::thread::scope(|scope| {
        if wanted("icon") {
            let icon = icon_sphere(&bake(ICON_MATERIAL, 1024, 1024), 528).unwrap();
            write("target/icon-sphere.png".into(), icon);
        }
        for (name, field) in FUNCTIONS.iter().filter(|f| wanted(f.0)) {
            let maps = bake(&format!("seed = 7\npbr(albedo={field})"), 192, 192);
            let data: Vec<u8> = maps.pixels.iter().flat_map(|p| p.albedo).collect();
            let (color, depth) = (png::ColorType::Rgb, png::BitDepth::Eight);
            let mut image = Vec::new();
            encode_png(&mut image, 192, 192, color, depth, &data).unwrap();
            write(format!("docs/functions/{name}.png"), image);
        }
        for name in EXAMPLES.iter().filter(|name| wanted(name)) {
            scope.spawn(move || {
                let src = root.join(format!("examples/{name}.tex"));
                let width = if WIDE.contains(name) { 2048 } else { 1024 };
                let maps = bake(&std::fs::read_to_string(src).unwrap(), width, 1024);
                let card = sphere_card(&maps, 400).unwrap();
                write(format!("docs/gallery/{name}.png"), card);
                if SHEETS.contains(name) {
                    let sheet = contact_sheet(&maps, 2).unwrap();
                    write(format!("docs/{name}.png"), sheet);
                }
            });
        }
    });
}
