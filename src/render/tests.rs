use super::*;
use crate::lang::{CellField, compile};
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
        let mut values = vec![[0.0; 3]; program.nodes.len()];
        let steps: Vec<_> = (0..program.nodes.len()).collect();
        let fields: Vec<_> = steps.iter().map(|_| None).collect();
        for i in 0..64 {
            let u = (i as f32 + 0.5) / 64.0;
            let mut sample = |x, y| {
                program
                    .sample((x, y), 0, &steps, &fields, &mut values)
                    .unwrap();
                program.pixel(&values)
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
#[test]
fn relief_wraps_and_shades_valleys_not_peaks() {
    let mut f = Field {
        size: 16,
        data: vec![1.0; 256],
    };
    f.data[0] = 0.0;
    let r = 1.0 / 16.0;
    let value = |i, filter| f.filter(i, filter, &[]);
    for i in [1, 15, 16, 240] {
        assert_eq!(value(i, Filter::Erode(r)), 0.0);
        assert!(value(i, Filter::Curvature(r)) > 0.5);
        assert_eq!(value(i, Filter::Occlusion(r, 0.1)), 1.0);
    }
    assert!(value(0, Filter::Curvature(r)) < 0.5);
    assert!(value(0, Filter::Occlusion(r, 0.1)) < 0.5);
    assert_eq!(value(0, Filter::Occlusion(r, 0.0)), 1.0);
}
#[test]
fn guide_controls_slope_blur() {
    let mut input = Field {
        size: 16,
        data: vec![0.0; 256],
    };
    input.data[15] = 1.0;
    let flat = Field {
        size: 16,
        data: vec![0.0; 256],
    };
    let blur = Filter::SlopeBlur(0, 1.0 / 16.0);
    assert_eq!(input.filter(0, blur, &[Some(flat)]), 0.0);
    let mut guide = Field {
        size: 16,
        data: vec![0.0; 256],
    };
    guide.data[15] = 1.0;
    assert!((input.filter(0, blur, &[Some(guide)]) - 0.5).abs() < 0.0001);
}
#[test]
fn seeded_wear_and_presets() {
    for src in [
        include_str!("../../examples/pavers.tex"),
        include_str!("../../examples/foundry.tex"),
    ] {
        let p = compile(src).unwrap();
        let a = bake(&p, 64).unwrap();
        let b = bake(&p, 64).unwrap();
        assert_eq!(a.pixels, b.pixels);
        assert!(a.has_ao && a.pixels.iter().any(|p| p.ao < 250));
    }
    let p = compile("pbr(albedo=scratches(5,0.15,32),height=directional_noise(2,32))").unwrap();
    let mut v = vec![[0.0; 3]; p.nodes.len()];
    let fields: Vec<_> = p.nodes.iter().map(|_| None).collect();
    let steps = p.plan(&[p.albedo, p.height], &fields);
    for i in 0..64 {
        let t = i as f32 / 64.0;
        let mut sample = |uv| {
            p.sample(uv, 0, &steps, &fields, &mut v).unwrap();
            p.pixel(&v)
        };
        assert_eq!(sample((t, 0.25)), sample((t - 1.0, 1.25)));
    }
}
#[test]
fn filter_errors_and_resource_limits() {
    for src in [
        "pbr(albedo=erode(1,0))",
        "pbr(albedo=curvature(1,0.3))",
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
    let deep = (0..17).fold("1".to_string(), |h, _| format!("erode({h},0.01)"));
    let p = compile(&format!("pbr(albedo={deep})")).unwrap();
    assert!(bake(&p, 16).is_err());
    let p = compile(&format!("unused={deep} pbr(albedo=1)")).unwrap();
    assert!(bake(&p, 16).is_ok());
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
                height: (height * 65535.0).round() as u16
            }
        );
        assert_eq!(graph.strength, 0.04);
    }
}

#[test]
fn cells_are_continuous_across_both_seams() {
    for field in [CellField::Edge, CellField::Distance] {
        for i in 0..64 {
            let v = i as f32 / 64.0;
            let sample = |x, y| cells(x, y, 9, 47, field);
            assert!((sample(0.0, v) - sample(0.999999, v)).abs() < 0.00005);
            assert!((sample(v, 0.0) - sample(v, 0.999999)).abs() < 0.00005);
        }
    }
}

#[test]
fn masks_and_component_math() {
    let src =
        "g = checker(2, 2) pbr(albedo=max(abs(-0.2),min(g,0.75)), height=threshold(0.5,g))";
    let m = bake(&compile(src).unwrap(), 16).unwrap();
    assert_eq!((m.pixels[0].albedo, m.pixels[0].height), ([51; 3], 0));
    assert_eq!((m.pixels[8].albedo, m.pixels[8].height), ([191; 3], 65535));
}

#[test]
fn wraps_normal_neighbors() {
    let mut m = bake(&compile("pbr(albedo=1, strength=0.5)").unwrap(), 4).unwrap();
    assert_eq!(m.normal(0), [0.0, 0.0, 1.0]);
    m.pixels[3].height = 65535;
    m.pixels[12].height = 65535;
    assert_eq!(m.normal(0), unit([1.0, -1.0, 1.0]));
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
