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
        (vec!["--target", "unknown"], "expected --target"),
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
