//! A session belongs to one stdio connection. Only successful evaluations enter history.
use crate::{
    evaluate::evaluate,
    export::{Options, Target},
    files::Folder,
    lang, render,
    size::{DEFAULT_EXPORT_SIZE, DEFAULT_SIZE, Size},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rmcp::{
    RoleServer, ServerHandler, ServiceExt,
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock, Icon, Implementation, ServerCapabilities, ServerConfig},
    service::RequestContext,
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
use tokio::sync::Mutex;

/// Entries kept in the session history, including the active one.
const MAX_HISTORY: usize = 9;
/// Longest accepted name for a new output folder.
const MAX_OUT_NAME: usize = 80;

type Reply = Result<Vec<ContentBlock>, String>;

#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum Literal {
    Number(f64),
    Color(String),
}
type Set = Option<BTreeMap<String, Literal>>;
fn overrides(seed: Option<u32>, set: Set) -> lang::Overrides {
    let text = |value| match value {
        Literal::Number(n) => n.to_string(),
        Literal::Color(text) => text,
    };
    let set = set.unwrap_or_default().into_iter();
    lang::Overrides {
        seed,
        set: set.map(|(name, value)| (name, text(value))).collect(),
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Eval {
    /// Complete Textura program. Replaces the active source on success. Included files and
    /// images are read from the configured output root.
    code: String,
    /// Optional seed (u32) that replaces the one in code, or adds one. The active source
    /// becomes the program with this seed.
    seed: Option<u32>,
    /// Optional new values for constants that code defines at its top level, by name: numbers or
    /// "#RRGGBB" colors, such as {"clay": "#a04c34", "rows": 8}. The active source becomes the
    /// program with these values. Not for fields, names inside a fn or in included files.
    set: Set,
    /// Map resolution, 16..4096. Defaults to 256. Square, unless height is given as well.
    size: Option<usize>,
    /// Optional height in pixels for a map that is not square; size is then its width.
    height: Option<usize>,
    /// Optional new folder name under the configured output root. Omit for a memory-only preview.
    out: Option<String>,
    /// maps (default), orm (packed PNG), godot (packed PNG and .tres), unreal (packed PNG,
    /// DirectX normals; not with mesh), or unity (mask map).
    target: Option<Target>,
    /// Optional input GLB filename directly under the output root. Must have TEXCOORD_0.
    mesh: Option<String>,
    /// Replace only primitives using this material name. Defaults to all.
    slot: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Export {
    /// New folder name (ASCII letters, digits, underscores or hyphens).
    out: String,
    /// Optional seed (u32) for this export only, in place of the one in the active source.
    seed: Option<u32>,
    /// Optional new values for top-level constants of the active source, as in eval, for this
    /// export only: the active source and the history stay as they are.
    set: Set,
    /// Defaults to 2048. Square, unless height is given as well.
    size: Option<usize>,
    /// Optional height in pixels for a map that is not square; size is then its width.
    height: Option<usize>,
    /// maps (default), orm (packed PNG), godot (packed PNG and .tres), unreal (packed PNG,
    /// DirectX normals; not with mesh), or unity (mask map).
    target: Option<Target>,
    /// Optional input GLB filename directly under the output root. Must have TEXCOORD_0.
    mesh: Option<String>,
    /// Replace only primitives using this material name. Defaults to all.
    slot: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Action {
    Undo,
    Checkpoint,
    Rollback,
    Reset,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Transaction {
    action: Action,
}

#[derive(Default)]
struct Session {
    history: Vec<String>,
    checkpoint: Option<String>,
}
impl Session {
    fn current(&self) -> Result<&str, String> {
        self.history
            .last()
            .map(String::as_str)
            .ok_or_else(|| "No active material. Run eval first.".into())
    }
    fn remember(&mut self, code: String) {
        if self.history.last() != Some(&code) {
            if self.history.len() >= MAX_HISTORY {
                self.history.remove(0);
            }
            self.history.push(code);
        }
    }
    fn tx(&mut self, action: Action) -> Reply {
        match action {
            Action::Undo => {
                if self.history.len() < 2 {
                    return Err("No previous material".into());
                }
                self.history.pop();
            }
            Action::Checkpoint => self.checkpoint = Some(self.current()?.to_owned()),
            Action::Rollback => self.remember(self.checkpoint.clone().ok_or("No checkpoint")?),
            Action::Reset => *self = Session::default(),
        }
        Ok(vec![ContentBlock::text(
            self.current().unwrap_or("Session empty"),
        )])
    }
}

#[derive(Clone)]
struct Textura {
    root: PathBuf,
    state: Arc<Mutex<Session>>,
}
impl Textura {
    // Never block the protocol event loop with a bake. Calls wait for each other in the order
    // they came in: that avoids racing edits and several large CPU renders at once.
    async fn run(
        &self,
        context: RequestContext<RoleServer>,
        task: impl FnOnce(&mut Session, PathBuf) -> Reply + Send + 'static,
    ) -> CallToolResult {
        let mut session = self.state.clone().lock_owned().await;
        // The client may have given up on it while it waited.
        if context.ct.is_cancelled() {
            return CallToolResult::error(vec![ContentBlock::text("Cancelled")]);
        }
        let root = self.root.clone();
        let result = tokio::task::spawn_blocking(move || task(&mut session, root)).await;
        match result {
            Ok(Ok(items)) => CallToolResult::success(items),
            Ok(Err(message)) => CallToolResult::error(vec![ContentBlock::text(message)]),
            Err(e) => {
                CallToolResult::error(vec![ContentBlock::text(format!("Worker failed: {e}"))])
            }
        }
    }
}
fn render(
    root: PathBuf,
    src: &str,
    size: Size,
    out: Option<String>,
    target: Option<Target>,
    mesh: Option<String>,
    slot: Option<String>,
) -> Reply {
    let mesh = if let Some(name) = mesh {
        let path = std::path::Path::new(&name);
        if path.file_name() != Some(path.as_os_str())
            || name.contains(['/', '\\', ':'])
            || name.is_empty()
        {
            return Err("mesh must be a GLB filename directly under the MCP root".into());
        }
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let file = root
            .join(name)
            .canonicalize()
            .map_err(|e| format!("mesh: {e}"))?;
        if file.parent() != Some(&root) {
            return Err("mesh must be inside the MCP root".into());
        }
        Some(file)
    } else {
        None
    };
    let options = Options {
        target: target.unwrap_or_default(),
        mesh,
        slot,
    };
    let destination = if let Some(name) = out {
        if name.is_empty()
            || name.len() > MAX_OUT_NAME
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return Err(format!(
                "out must be a single new folder name (1–{MAX_OUT_NAME} ASCII letters, digits, _ or -)"
            ));
        }
        Some(root.join(name))
    } else {
        None
    };
    let program = lang::compile(src, &Folder::new(root))?;
    let (image, extra) = evaluate(&program, size, destination.as_deref(), options)?;
    let warning = render::limit(&program, size.width, size.height);
    let warning = warning.map_or_else(String::new, |text| format!("\nwarning: {text}"));
    let location = destination.map_or_else(
        || "preview only".into(),
        |dir| {
            let extra: String = extra.iter().map(|name| format!(", {name}")).collect();
            format!("maps and source{extra}: {}", dir.display())
        },
    );
    Ok(vec![
        ContentBlock::text(format!(
            "{size}, seed {}, {} nodes; {location}{warning}",
            program.seed,
            program.nodes.len()
        )),
        ContentBlock::image(STANDARD.encode(image), "image/png"),
    ])
}

#[tool_router]
impl Textura {
    #[tool(
        description = "Render a complete tileable PBR material, square or not, and return an inline contact sheet. Optional out writes the PNG maps (AO, emission and opacity only when used), source and preview. Example: seed = 7 h = fbm(5, 6) pbr(albedo=mix(\"#774422\", \"#ffcc88\", h), height=h). Use inspect for syntax and recipes: layered materials, scattered leaves or stones, your own PNG images."
    )]
    async fn eval(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(req): Parameters<Eval>,
    ) -> CallToolResult {
        self.run(context, move |session, root| {
            let changes = overrides(req.seed, req.set);
            let code = lang::variant(&req.code, &changes, &Folder::new(&root))?;
            let result = render(
                root,
                &code,
                Size::new(req.size.unwrap_or(DEFAULT_SIZE), req.height)?,
                req.out,
                req.target,
                req.mesh,
                req.slot,
            )?;
            session.remember(code);
            Ok(result)
        })
        .await
    }
    #[tool(description = "Get the active material source and Textura language reference.")]
    async fn inspect(&self, context: RequestContext<RoleServer>) -> CallToolResult {
        self.run(context, |session, _| {
            Ok(vec![ContentBlock::text(format!(
                "Active source:\n{}\n\n{}",
                session.current().unwrap_or("(none)"),
                include_str!("../docs/language.md")
            ))])
        })
        .await
    }
    #[tool(
        description = "Bake the active material at final resolution into a new output folder. With seed or set, bake a variant of it. Returns the preview and output location."
    )]
    async fn export(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(req): Parameters<Export>,
    ) -> CallToolResult {
        self.run(context, move |session, root| {
            let changes = overrides(req.seed, req.set);
            let code = lang::variant(session.current()?, &changes, &Folder::new(&root))?;
            render(
                root,
                &code,
                Size::new(req.size.unwrap_or(DEFAULT_EXPORT_SIZE), req.height)?,
                Some(req.out),
                req.target,
                req.mesh,
                req.slot,
            )
        })
        .await
    }
    #[tool(
        description = "Manage in-memory source history: undo, checkpoint, rollback or reset. Does not change exported files."
    )]
    async fn tx(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(req): Parameters<Transaction>,
    ) -> CallToolResult {
        self.run(context, move |session, _| session.tx(req.action))
            .await
    }
}
/// The mark clients may show for this server: a 256x256 PNG embedded as a `data:` URI,
/// so the icon travels inside the binary instead of pointing at the checkout that built
/// it, and stays small enough for every initialize response.
fn server_icons() -> Vec<Icon> {
    let png = STANDARD.encode(include_bytes!("../docs/icon-256.png"));
    vec![
        Icon::new(format!("data:image/png;base64,{png}"))
            .with_mime_type("image/png")
            .with_sizes(vec!["256x256".to_string()]),
    ]
}

#[tool_handler]
impl ServerHandler for Textura {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(
                Implementation::new(env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"))
                    .with_title("Textura")
                    .with_icons(server_icons()),
            )
            .with_instructions("Send a complete Textura script to eval. Omit out for an in-memory preview. Inspect returns the syntax, recipes for convincing materials and the current source. Calls run one after another, in the order they arrive.")
    }
}

pub fn serve(root: PathBuf) -> Result<(), String> {
    if !root.is_dir() {
        return Err(format!(
            "MCP output root must be an existing directory: {}",
            root.display()
        ));
    }
    let server = Textura {
        root: std::path::absolute(root).map_err(|e| e.to_string())?,
        state: Arc::default(),
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(async {
            let service = server
                .serve(rmcp::transport::stdio())
                .await
                .map_err(|e| e.to_string())?;
            service.waiting().await.map_err(|e| e.to_string())?;
            Ok(())
        })
}
