//! From a compiled program to its preview and, if there is a folder for them, its files. The
//! command line and the MCP server both end here.
use crate::{
    export::{self, Options},
    graph::Program,
    preview, render,
    size::Size,
};
use std::{fs, path::Path};

/// The preview image and the names of all optional files that were written.
pub fn evaluate(
    program: &Program,
    size: Size,
    out: Option<&Path>,
    options: Options,
) -> Result<(Vec<u8>, Vec<String>), String> {
    if let Some(dir) = out
        && dir.try_exists().map_err(|e| e.to_string())?
    {
        return Err(format!("{} already exists", dir.display()));
    }
    let bundle = options.prepare(out.is_some())?;
    let maps = render::bake(program, size.width, size.height)?;
    let preview = preview::preview(&maps).map_err(|e| e.to_string())?;
    let mut extra = Vec::new();
    if let Some(dir) = out {
        fs::create_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        extra = export::save(&maps, &program.source, dir, &preview, bundle)
            .map_err(|e| format!("{e}; incomplete output in {}", dir.display()))?;
    }
    Ok((preview, extra))
}
