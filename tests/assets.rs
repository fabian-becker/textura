mod common;
use common::{Scratch, eval};
use serde_json::{Value, json};
use std::{fs, io::BufReader, path::Path};

const PANEL: &[u8] = include_bytes!("fixtures/panel.glb");

fn png(dir: &Path, name: &str) -> Vec<u8> {
    let mut reader = png::Decoder::new(BufReader::new(fs::File::open(dir.join(name)).unwrap()))
        .read_info()
        .unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut data).unwrap();
    assert_eq!((info.width, info.height), (32, 32));
    data.truncate(info.buffer_size());
    data
}
fn glb(bytes: &[u8]) -> (Value, &[u8]) {
    let word = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap()) as usize;
    assert_eq!(&bytes[..8], b"glTF\x02\0\0\0");
    assert_eq!(word(8), bytes.len());
    let end = 20 + word(12);
    assert_eq!(end % 4, 0);
    assert_eq!(&bytes[16..20], b"JSON");
    assert_eq!(&bytes[end + 4..end + 8], b"BIN\0");
    assert_eq!(word(end) + end + 8, bytes.len());
    let doc: Value = serde_json::from_slice(&bytes[20..end]).unwrap();
    let len = doc["buffers"][0]["byteLength"].as_u64().unwrap() as usize;
    assert!(word(end) >= len && word(end) - len < 4);
    (doc, &bytes[end + 8..end + 8 + len])
}

#[test]
fn targets_and_channel_order() {
    let tmp = Scratch::new("orm");
    let plain = "pbr(albedo=0.5, roughness=0.25, metallic=0.8)";
    let run = eval(tmp.path(), plain, "plain", &[]);
    assert!(run.status.success());
    assert!(!tmp.path().join("plain/orm.png").exists());
    let run = eval(tmp.path(), plain, "packed", &["--target", "orm"]);
    assert!(run.status.success());
    assert!(!tmp.path().join("packed/material.tres").exists());
    assert_eq!(
        png(&tmp.path().join("packed"), "orm.png"),
        [255, 64, 204].repeat(32 * 32)
    );
    let run = eval(
        tmp.path(),
        include_str!("../examples/foundry.tex"),
        "engine",
        &["--target", "godot"],
    );
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let dir = tmp.path().join("engine");
    let orm = png(&dir, "orm.png");
    for (i, name) in ["ao.png", "roughness.png", "metallic.png"]
        .into_iter()
        .enumerate()
    {
        let channel = orm.iter().skip(i).step_by(3).copied().collect::<Vec<_>>();
        assert_eq!(channel, png(&dir, name));
    }
    let tres = fs::read_to_string(dir.join("material.tres")).unwrap();
    assert!(tres.contains("ORMMaterial3D"));
    for file in ["albedo.png", "normal.png", "orm.png"] {
        assert!(tres.contains(&format!("path=\"{file}\"")));
        assert!(dir.join(file).is_file());
    }
}

#[test]
fn unreal_flips_green_and_unity_packs_a_mask() {
    let tmp = Scratch::new("engines");
    fs::write(tmp.path().join("panel.glb"), PANEL).unwrap();
    let bake = |src: &str, name: &str, args: &[&str]| {
        let run = eval(tmp.path(), src, name, args);
        let message = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{message}");
        tmp.path().join(name)
    };
    let foundry = include_str!("../examples/foundry.tex");
    let maps = bake(foundry, "maps", &[]);
    let unreal = bake(foundry, "unreal", &["--target", "unreal"]);
    let unity = bake(foundry, "unity", &["--target", "unity"]);
    let read = |dir: &Path, name: &str| fs::read(dir.join(name)).unwrap();

    let (gl, dx) = (png(&maps, "normal.png"), png(&unreal, "normal.png"));
    assert!(gl.iter().skip(1).step_by(3).any(|&g| g.abs_diff(128) > 9));
    for (gl, dx) in gl.as_chunks::<3>().0.iter().zip(dx.as_chunks::<3>().0) {
        assert_eq!([dx[0], dx[2]], [gl[0], gl[2]]);
        // Exactly level is between 127 and 128, and rounds up in both.
        let level = (gl[1], dx[1]) == (128, 128);
        assert!(level || dx[1] == 255 - gl[1], "{gl:?} {dx:?}");
    }
    let orm = bake(foundry, "orm", &["--target", "orm"]);
    assert_eq!(read(&unreal, "orm.png"), read(&orm, "orm.png"));
    assert!(!unreal.join("mask.png").exists() && !unreal.join("material.tres").exists());

    let channels = ["metallic.png", "ao.png", "roughness.png"].map(|name| png(&unity, name));
    let mask = png(&unity, "mask.png");
    assert_eq!(mask.len(), 32 * 32 * 4);
    for (i, texel) in mask.as_chunks::<4>().0.iter().enumerate() {
        let [metallic, ao, roughness] = [0, 1, 2].map(|c| channels[c][i]);
        assert_eq!(texel, &[metallic, ao, 255, 255 - roughness]);
    }
    assert!(!unity.join("orm.png").exists() && !unity.join("material.tres").exists());
    assert_eq!(read(&unity, "normal.png"), read(&maps, "normal.png"));
    // The convention of an engine never reaches the preview.
    for dir in [&unreal, &unity] {
        assert_eq!(read(dir, "preview.png"), read(&maps, "preview.png"));
    }

    // Without ao and relief.
    let plain = "pbr(albedo=0.5, roughness=0.25, metallic=0.8)";
    let dir = bake(plain, "flat", &["--target", "unreal"]);
    assert_eq!(png(&dir, "normal.png"), [128, 128, 255].repeat(32 * 32));
    let args = ["--target", "unity", "--mesh", "panel.glb"];
    let dir = bake(plain, "open", &args);
    assert_eq!(png(&dir, "mask.png"), [204, 255, 255, 191].repeat(32 * 32));

    // A GLB beside the mask map has OpenGL normals and its own packed map.
    let dir = bake(foundry, "model", &args);
    let bytes = read(&dir, "textured.glb");
    let (doc, data) = glb(&bytes);
    let material = doc["materials"].as_array().unwrap().last().unwrap();
    let normal = embedded(&doc, data, &material["normalTexture"]);
    assert_eq!(normal, read(&maps, "normal.png"));
    let packed = embedded(&doc, data, &material["occlusionTexture"]);
    assert_eq!(packed, read(&orm, "orm.png"));
}

#[test]
fn texture_sculta_and_preserve_unselected_geometry() {
    let tmp = Scratch::new("sculta");
    // Add a second material slot to the real Sculta fixture, sharing geometry.
    let (mut original, bin) = glb(PANEL);
    original["materials"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"trim"}));
    let mut trim = original["meshes"][0]["primitives"][0].clone();
    trim["material"] = json!(1);
    original["meshes"][0]["primitives"]
        .as_array_mut()
        .unwrap()
        .push(trim.clone());
    let mut header = serde_json::to_vec(&original).unwrap();
    header.resize(header.len().next_multiple_of(4), b' ');
    let size = (28 + header.len() + bin.len()) as u32;
    let input = [
        &PANEL[..8],
        &size.to_le_bytes(),
        &(header.len() as u32).to_le_bytes(),
        b"JSON",
        &header,
        &(bin.len() as u32).to_le_bytes(),
        b"BIN\0",
        bin,
    ]
    .concat();
    fs::write(tmp.path().join("panel.glb"), &input).unwrap();
    let run = eval(
        tmp.path(),
        "pbr(albedo=1)",
        "result",
        &["--mesh", "panel.glb", "--slot", "panel"],
    );
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let out = tmp.path().join("result");
    assert_eq!(fs::read(tmp.path().join("panel.glb")).unwrap(), input);
    let bytes = fs::read(out.join("textured.glb")).unwrap();
    let (doc, data) = glb(&bytes);
    assert!(data.starts_with(bin));
    for name in ["nodes", "scenes", "accessors"] {
        assert_eq!(doc[name], original[name]);
    }
    let primitives = &doc["meshes"][0]["primitives"];
    assert_eq!(primitives[1], trim);
    assert_eq!(primitives[0]["material"], 2);
    assert_eq!(
        primitives[0]["attributes"],
        original["meshes"][0]["primitives"][0]["attributes"]
    );
    let m = &doc["materials"][2];
    let pbr = &m["pbrMetallicRoughness"];
    assert_eq!(
        m["occlusionTexture"]["index"],
        pbr["metallicRoughnessTexture"]["index"]
    );
    for (binding, name) in [
        (&pbr["baseColorTexture"], "albedo.png"),
        (&m["normalTexture"], "normal.png"),
        (&m["occlusionTexture"], "orm.png"),
    ] {
        let texture = &doc["textures"][binding["index"].as_u64().unwrap() as usize];
        let image = &doc["images"][texture["source"].as_u64().unwrap() as usize];
        assert_eq!(image["mimeType"], "image/png");
        let view = &doc["bufferViews"][image["bufferView"].as_u64().unwrap() as usize];
        let offset = view["byteOffset"].as_u64().unwrap() as usize;
        assert_eq!(offset % 4, 0);
        let len = view["byteLength"].as_u64().unwrap() as usize;
        assert_eq!(
            &data[offset..offset + len],
            fs::read(out.join(name)).unwrap()
        );
    }
}

/// The bytes of the image a texture binding of the last material points at.
fn embedded<'a>(doc: &Value, data: &'a [u8], binding: &Value) -> &'a [u8] {
    let texture = &doc["textures"][binding["index"].as_u64().unwrap() as usize];
    let image = &doc["images"][texture["source"].as_u64().unwrap() as usize];
    let view = &doc["bufferViews"][image["bufferView"].as_u64().unwrap() as usize];
    let [offset, len] = ["byteOffset", "byteLength"].map(|k| view[k].as_u64().unwrap() as usize);
    &data[offset..offset + len]
}

#[test]
fn emission_and_opacity_reach_godot_and_glb() {
    let tmp = Scratch::new("channels");
    fs::write(tmp.path().join("panel.glb"), PANEL).unwrap();
    let args = ["--target", "godot", "--mesh", "panel.glb"];
    let bake = |channels: &str, name: &str| {
        let src = format!("m = checker(4, 4) pbr(albedo=\"#804020\", {channels})");
        let run = eval(tmp.path(), &src, name, &args);
        let message = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{message}");
        let dir = tmp.path().join(name);
        let tres = fs::read_to_string(dir.join("material.tres")).unwrap();
        let bytes = fs::read(dir.join("textured.glb")).unwrap();
        let (doc, data) = glb(&bytes);
        let material = doc["materials"].as_array().unwrap().last().unwrap().clone();
        let base = &material["pbrMetallicRoughness"]["baseColorTexture"];
        assert_eq!(
            embedded(&doc, data, base),
            fs::read(dir.join("albedo.png")).unwrap()
        );
        let glow = dir.join("emission.png");
        assert_eq!(glow.exists(), !material["emissiveTexture"].is_null());
        if glow.exists() {
            let image = embedded(&doc, data, &material["emissiveTexture"]);
            assert_eq!(image, fs::read(glow).unwrap());
        }
        (dir, tres, material, doc["extensionsUsed"].clone())
    };

    // Neither channel: no file, no alpha and nothing about them in the engine materials.
    let (dir, tres, material, extensions) = bake("roughness=0.4", "plain");
    assert!(!dir.join("opacity.png").exists());
    assert_eq!(png(&dir, "albedo.png").len(), 32 * 32 * 3);
    assert!(!tres.contains("transparency") && !tres.contains("emission"));
    assert!(material["alphaMode"].is_null() && extensions.is_null());

    // Emission at the default strength needs no extension; opacity blends by default.
    let (dir, tres, material, extensions) =
        bake("emission=m * \"#ff8000\", opacity=m*0.6", "blend");
    let (albedo, opacity) = (png(&dir, "albedo.png"), png(&dir, "opacity.png"));
    assert!(opacity.contains(&0) && opacity.contains(&153));
    for (texel, alpha) in albedo.as_chunks::<4>().0.iter().zip(&opacity) {
        assert_eq!(texel, &[128, 64, 32, *alpha]);
    }
    assert!(png(&dir, "emission.png").starts_with(&[0, 0, 0]));
    assert!(tres.contains("load_steps=5") && tres.contains("path=\"emission.png\""));
    assert!(tres.contains("\ntransparency = 1\n") && !tres.contains("scissor"));
    assert!(tres.contains("emission_enabled = true\nemission_energy_multiplier = 1.0\n"));
    assert!(tres.contains("emission_texture = ExtResource(\"4_emission\")"));
    assert_eq!(material["alphaMode"], "BLEND");
    assert_eq!(material["emissiveFactor"], json!([1, 1, 1]));
    assert!(extensions.is_null() && material["extensions"].is_null());

    // Both options.
    let (_, tres, material, extensions) = bake(
        "emission=m, emission_strength=2.3, opacity=m, cutout=0.3",
        "cut",
    );
    assert!(tres.contains("transparency = 2\nalpha_scissor_threshold = 0.3\ncull_mode = 2\n"));
    assert!(tres.contains("emission_energy_multiplier = 2.3\n"));
    assert_eq!(material["alphaMode"], "MASK");
    assert_eq!(material["alphaCutoff"], 0.3);
    assert_eq!(material["doubleSided"], true);
    let strength = &material["extensions"]["KHR_materials_emissive_strength"];
    assert_eq!(strength["emissiveStrength"], 2.3);
    assert_eq!(extensions, json!(["KHR_materials_emissive_strength"]));
}

#[test]
fn reject_invalid_handoffs_before_writing() {
    let tmp = Scratch::new("invalid");
    let mut missing_uv = PANEL.to_vec();
    let pos = missing_uv
        .windows(10)
        .position(|v| v == b"TEXCOORD_0")
        .unwrap();
    missing_uv[pos + 9] = b'1';
    fs::write(tmp.path().join("no-uv.glb"), missing_uv).unwrap();
    fs::write(tmp.path().join("bad.glb"), &PANEL[..17]).unwrap();
    fs::write(tmp.path().join("panel.glb"), PANEL).unwrap();
    for (args, message) in [
        (vec!["--mesh", "no-uv.glb"], "unwrap"),
        (vec!["--mesh", "bad.glb"], "GLB"),
        (vec!["--slot", "panel"], "requires mesh"),
        (
            vec!["--mesh", "panel.glb", "--slot", "other"],
            "no GLB primitives",
        ),
        (vec!["--target", "unknown"], "godot, unreal or unity"),
        (
            vec!["--target", "unreal", "--mesh", "panel.glb"],
            "needs OpenGL",
        ),
    ] {
        let run = eval(tmp.path(), "pbr(albedo=1)", "result", &args);
        assert!(!run.status.success());
        assert!(
            String::from_utf8_lossy(&run.stderr).contains(message),
            "{args:?}"
        );
        assert!(!tmp.path().join("result").exists());
    }
}
