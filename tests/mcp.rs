#![cfg(feature = "mcp")]
mod common;
use base64::{Engine, engine::general_purpose::STANDARD};
use common::{Client, Scratch};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

#[test]
fn discovery_first_lists_tools_without_initialize() {
    let mut client = Client::start(Path::new("."));
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion":"2026-07-28",
        "io.modelcontextprotocol/clientInfo":{"name":"textura-test","version":"1"},
        "io.modelcontextprotocol/clientCapabilities":{}
    });
    let info = client.request("server/discover", json!({"_meta":meta}));
    assert!(
        info["supportedVersions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "2026-07-28")
    );
    assert!(info["capabilities"]["tools"].is_object());
    let list = client.request("tools/list", json!({"_meta":meta}));
    let mut names: Vec<_> = list["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["eval", "export", "inspect", "tx"]);
    client.close();
}

#[test]
fn rejected_discovery_allows_initialize_on_same_pipe() {
    let mut client = Client::start(Path::new("."));
    // Ticket 0001: the metadata-free probe is invalid, but must not end the session.
    let reply = client.exchange("server/discover", json!({}));
    assert_eq!(reply["error"]["code"], -32602, "{reply}");
    client.initialize();
    client.close();
}

#[test]
fn stdio_session_and_cli_agree() {
    let tmp = Scratch::new("mcp");
    let root = tmp.path().to_path_buf();
    let exe = env!("CARGO_BIN_EXE_textura");
    let mut client = Client::start(&root);
    client.initialize();
    let mut call = |name: &str, args: Value, err: bool| client.call(name, args, err);
    let src = include_str!("../examples/foundry.tex");
    let first = call("eval", json!({"code":src,"size":32}), false);
    assert_eq!(first[1]["mimeType"], "image/png");
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    fs::write(root.join("panel.glb"), include_bytes!("fixtures/panel.glb")).unwrap();
    call("tx", json!({"action":"checkpoint"}), false);
    call(
        "eval",
        json!({"code":"pbr(albedo=0)","out":"black","size":32,"target":"godot","mesh":"panel.glb"}),
        false,
    );
    assert!(!root.join("black/ao.png").exists());
    assert!(root.join("black/material.tres").exists());
    assert!(root.join("black/textured.glb").exists());
    call("tx", json!({"action":"rollback"}), false);
    for args in [
        json!({"code":"pbr(albedo=bogus)"}),
        json!({"code":"pbr(albedo=1)","out":"../parent"}),
        json!({"code":"pbr(albedo=1)","out":"black"}),
        json!({"code":"pbr(albedo=1)","size":0}),
        json!({"code":"pbr(albedo=1)","target":"godot"}),
        json!({"code":"pbr(albedo=1)","out":"bad","mesh":"../panel.glb"}),
        json!({"code":"pbr(albedo=1)","out":"bad","mesh":"panel.glb","slot":"missing"}),
    ] {
        call("eval", args, true);
    }
    let active = call("inspect", json!({}), false);
    assert!(active[0]["text"].as_str().unwrap().contains(src));
    assert!(!root.join("bad").exists());
    call(
        "export",
        json!({"out":"bake","size":32,"target":"godot","mesh":"panel.glb","slot":"panel"}),
        false,
    );
    let png = STANDARD.decode(first[1]["data"].as_str().unwrap()).unwrap();
    assert_eq!(png, fs::read(root.join("bake/preview.png")).unwrap());
    call("tx", json!({"action":"undo"}), false);
    call("tx", json!({"action":"reset"}), false);
    call("export", json!({"out":"empty"}), true);
    client.close();
    let cli = Command::new(exe)
        .args([
            "eval",
            "examples/foundry.tex",
            "--size",
            "32",
            "--target",
            "godot",
            "--mesh",
            "tests/fixtures/panel.glb",
            "--slot",
            "panel",
            "--out",
        ])
        .arg(root.join("cli"))
        .output()
        .unwrap();
    assert!(cli.status.success());
    for file in ["textured.glb", "material.tres", "orm.png"] {
        assert_eq!(
            fs::read(root.join("cli").join(file)).unwrap(),
            fs::read(root.join("bake").join(file)).unwrap(),
            "asset mismatch: {file}"
        );
    }
    for name in [
        "albedo",
        "height",
        "roughness",
        "metallic",
        "ao",
        "normal",
        "preview",
    ] {
        let read = |dir: &str| fs::read(root.join(dir).join(format!("{name}.png"))).unwrap();
        assert_eq!(read("cli"), read("bake"), "map mismatch: {name}");
    }
}

#[test]
fn engine_targets_work_over_mcp() {
    let tmp = Scratch::new("mcp-engines");
    let mut client = Client::start(tmp.path());
    client.initialize();
    fs::write(
        tmp.path().join("panel.glb"),
        include_bytes!("fixtures/panel.glb"),
    )
    .unwrap();
    let src = "pbr(albedo=0.5)";
    let mut call = |name: &str, args: Value, err: bool, part: &str| {
        let content = client.call(name, args, err);
        let text = content[0]["text"].as_str().unwrap();
        assert!(text.contains(part), "{text}");
    };
    call(
        "eval",
        json!({"code":src,"size":32,"out":"unity","target":"unity"}),
        false,
        "source, mask.png: ",
    );
    call(
        "export",
        json!({"size":32,"out":"unreal","target":"unreal"}),
        false,
        "source, orm.png: ",
    );
    call(
        "export",
        json!({"size":32,"out":"bad","target":"unreal","mesh":"panel.glb"}),
        true,
        "needs OpenGL",
    );
    assert!(tmp.path().join("unity/mask.png").exists());
    assert!(tmp.path().join("unreal/orm.png").exists());
    assert!(!tmp.path().join("bad").exists());
    client.close();
}

#[test]
fn a_preview_warns_of_sizes_that_do_not_work() {
    let tmp = Scratch::new("mcp-limit");
    let mut client = Client::start(tmp.path());
    client.initialize();
    let blurs = |count: usize| {
        let blurs = (0..count).map(|i| format!(" + blur(noise({}), 0.01)", i + 1));
        format!("pbr(albedo=0{})", blurs.collect::<String>())
    };
    let warning = "warning: the largest size that works is 3096x3096. Above it, line 1: filters, ";
    let mut texts = [14, 8].map(|count| {
        let content = client.call("eval", json!({"code":blurs(count),"size":32}), false);
        assert_eq!(content[1]["type"], "image");
        content[0]["text"].as_str().unwrap().to_owned()
    });
    assert!(
        texts[0].starts_with("32x32, seed 0, ") && texts[0].contains(&format!("\n{warning}")),
        "{}",
        texts[0]
    );
    assert!(!texts[1].contains("warning"), "{}", texts[1]);
    client.close();
    // The CLI keeps it apart from the result.
    texts = [14, 8].map(|count| {
        let run = common::eval(tmp.path(), &blurs(count), &format!("b{count}"), &[]);
        assert!(run.status.success());
        assert!(run.stdout.starts_with(b"OK: 32x32, seed 0, "));
        String::from_utf8(run.stderr).unwrap()
    });
    assert!(
        texts[0].starts_with(&format!("textura: {warning}")),
        "{}",
        texts[0]
    );
    assert_eq!(texts[1], "");
}

#[test]
fn maps_have_the_size_and_height_that_are_asked_for() {
    let tmp = Scratch::new("mcp-shape");
    let mut client = Client::start(tmp.path());
    client.initialize();
    let src = "h = bricks(6, 3, 0.1, 0.1) pbr(albedo=h.id, height=h)";
    let mut call = |name: &str, args: Value, start: &str| {
        let content = client.call(name, args, !start.starts_with(char::is_numeric));
        let text = content[0]["text"].as_str().unwrap();
        assert!(text.starts_with(start) || text.contains(start), "{text}");
    };
    call(
        "eval",
        json!({"code":src,"size":64,"height":32,"out":"wide"}),
        "64x32, seed 0",
    );
    // A size alone is square, and so is the default.
    call("eval", json!({"code":src,"size":32}), "32x32, seed 0");
    call("eval", json!({"code":src,"height":128}), "256x128, seed 0");
    call(
        "export",
        json!({"out":"tall","size":32,"height":64}),
        "32x64, seed 0",
    );
    call(
        "eval",
        json!({"code":src,"size":1024,"height":32}),
        "too narrow",
    );
    call(
        "eval",
        json!({"code":src,"size":64,"height":0}),
        "expected size 16..4096",
    );
    client.close();
    let cli = common::eval(tmp.path(), src, "cli", &["--size", "64x32"]);
    assert!(cli.status.success());
    for name in ["albedo", "normal", "height", "preview"] {
        let read = |dir: &str| fs::read(tmp.path().join(dir).join(format!("{name}.png"))).unwrap();
        assert_eq!(read("cli"), read("wide"), "map mismatch: {name}");
    }
}
