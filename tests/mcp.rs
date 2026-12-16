#![cfg(feature = "mcp")]
mod common;
use base64::{Engine, engine::general_purpose::STANDARD};
use common::Scratch;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

struct Client {
    child: Child,
    stdin: ChildStdin,
    receiver: mpsc::Receiver<String>,
    id: u64,
}

impl Client {
    fn start(root: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_textura"))
            .arg("mcp")
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if sender.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });

        Self {
            child,
            stdin,
            receiver,
            id: 0,
        }
    }

    fn exchange(&mut self, method: &str, params: Value) -> Value {
        let mut msg = json!({"jsonrpc":"2.0","method":method,"params":params});
        let notify = method.starts_with("notifications/");
        if !notify {
            self.id += 1;
            msg["id"] = json!(self.id);
        }
        writeln!(self.stdin, "{msg}").unwrap();
        self.stdin.flush().unwrap();
        if notify {
            return Value::Null;
        }
        let line = self
            .receiver
            .recv_timeout(Duration::from_secs(15))
            .unwrap_or_else(|e| panic!("no MCP response to {method}: {e}"));
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], self.id);
        reply
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let reply = self.exchange(method, params);
        assert!(reply.get("error").is_none(), "{reply}");
        reply["result"].clone()
    }

    fn initialize(&mut self) {
        let info = self.request(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name":"test","version":"1"}
            }),
        );
        assert_eq!(info["serverInfo"]["name"], "textura");
        assert_eq!(info["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
        self.request("notifications/initialized", json!({}));
        let list = self.request("tools/list", json!({}));
        assert_eq!(list["tools"].as_array().unwrap().len(), 4);
    }

    fn close(mut self) {
        drop(self.stdin);
        assert!(self.child.wait().unwrap().success());
    }
}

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
    let mut call = |name: &str, args: Value, err: bool| {
        let result = client.request("tools/call", json!({"name":name,"arguments":args}));
        assert_eq!(
            result["isError"].as_bool().unwrap_or(false),
            err,
            "{}",
            result["content"][0]
        );
        result["content"].clone()
    };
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
