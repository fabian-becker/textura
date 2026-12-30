//! Helpers shared by the integration test binaries.
#![allow(dead_code)]
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, ErrorKind, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Output, Stdio},
    sync::mpsc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Temporary directory that removes itself when the test ends, even on panic.
pub struct Scratch(PathBuf);
impl Scratch {
    pub fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "textura-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Run `textura eval - --size 32 --out <out>` inside `root`, feeding `src` on stdin.
pub fn eval(root: &Path, src: &str, out: &str, args: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_textura"))
        .current_dir(root)
        .args(["eval", "-", "--size", "32", "--out", out])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The CLI may exit without reading its input, for example over a wrong option.
    let written = child.stdin.take().unwrap().write_all(src.as_bytes());
    if let Err(error) = written {
        assert_eq!(error.kind(), ErrorKind::BrokenPipe, "{error}");
    }
    child.wait_with_output().unwrap()
}

/// Talks to `textura mcp <root>` over its pipes.
pub struct Client {
    child: Child,
    stdin: ChildStdin,
    receiver: mpsc::Receiver<String>,
    id: u64,
}

impl Client {
    pub fn start(root: &Path) -> Self {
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

    pub fn exchange(&mut self, method: &str, params: Value) -> Value {
        self.send(method, params);
        if method.starts_with("notifications/") {
            return Value::Null;
        }
        let reply = self.receive();
        assert_eq!(reply["id"], self.id, "{method}");
        reply
    }
    /// Does not wait for the reply. Returns the ID that it will have.
    pub fn send(&mut self, method: &str, params: Value) -> u64 {
        let mut msg = json!({"jsonrpc":"2.0","method":method,"params":params});
        if !method.starts_with("notifications/") {
            self.id += 1;
            msg["id"] = json!(self.id);
        }
        writeln!(self.stdin, "{msg}").unwrap();
        self.stdin.flush().unwrap();
        self.id
    }
    /// The next reply, to whatever request.
    pub fn receive(&mut self) -> Value {
        let line = self.receiver.recv_timeout(Duration::from_secs(15));
        let line = line.unwrap_or_else(|e| panic!("no MCP response: {e}"));
        serde_json::from_str(&line).unwrap()
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        let reply = self.exchange(method, params);
        assert!(reply.get("error").is_none(), "{reply}");
        reply["result"].clone()
    }

    pub fn initialize(&mut self) {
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

    /// Content of a tool result, which must be an error or not as stated.
    pub fn call(&mut self, name: &str, args: Value, err: bool) -> Value {
        let result = self.request("tools/call", json!({"name":name,"arguments":args}));
        assert_eq!(
            result["isError"].as_bool().unwrap_or(false),
            err,
            "{}",
            result["content"][0]
        );
        result["content"].clone()
    }

    pub fn close(mut self) {
        drop(self.stdin);
        assert!(self.child.wait().unwrap().success());
    }
}
