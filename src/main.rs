mod export;
mod files;
mod glb;
mod image;
mod lang;
#[cfg(feature = "mcp")]
mod mcp;
mod render;
mod source;

use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::ExitCode,
};

fn help() -> String {
    format!(
        "Textura — procedural material compiler
  textura check <file.tex|->
  textura eval  <file.tex|-> --out <new-directory> [--size {}]
                [--target maps|orm|godot] [--mesh model.glb [--slot material-name]]
  textura example

Use - to read from stdin. Size: {}..{}. Existing directories are never overwritten.
Included files and images are read from the folder of the program, or the current one with -.",
        export::DEFAULT_SIZE,
        export::MIN_SIZE,
        export::MAX_SIZE
    )
}

/// The preview image and the names of all optional files that were written.
fn evaluate(
    program: &lang::Program,
    size: usize,
    out: Option<&Path>,
    options: export::Options,
) -> Result<(Vec<u8>, Vec<String>), String> {
    if !(export::MIN_SIZE..=export::MAX_SIZE).contains(&size) {
        return Err(format!(
            "expected size {}..{}",
            export::MIN_SIZE,
            export::MAX_SIZE
        ));
    }
    if let Some(dir) = out
        && dir.try_exists().map_err(|e| e.to_string())?
    {
        return Err(format!("{} already exists", dir.display()));
    }
    let bundle = options.prepare(out.is_some())?;
    let maps = render::bake(program, size)?;
    let preview = export::preview(&maps).map_err(|e| e.to_string())?;
    let mut extra = Vec::new();
    if let Some(dir) = out {
        fs::create_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        extra = export::save(&maps, &program.source, dir, &preview, bundle)
            .map_err(|e| format!("{e}; incomplete output in {}", dir.display()))?;
    }
    Ok((preview, extra))
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let command = args.next().unwrap_or_default();
    match command.as_str() {
        #[cfg(feature = "mcp")]
        "mcp" => {
            let root = args
                .next()
                .ok_or("usage: textura mcp <existing-output-root>")?;
            if args.next().is_some() {
                return Err("usage: textura mcp <existing-output-root>".into());
            }
            return mcp::serve(PathBuf::from(root));
        }
        "check" | "eval" => (),
        "example" => {
            print!("{}", include_str!("../examples/brick.tex"));
            return Ok(());
        }
        "" | "-h" | "--help" => {
            println!("{}", help());
            #[cfg(feature = "mcp")]
            println!("  textura mcp <existing-output-root>");
            return Ok(());
        }
        _ => return Err(help()),
    }
    let file = args.next().ok_or_else(help)?;
    let mut size = export::DEFAULT_SIZE;
    let mut out = None;
    let mut options = export::Options::default();
    while let Some(flag) = args.next() {
        match (command.as_str(), flag.as_str()) {
            ("eval", "--size") => {
                size = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|v| (export::MIN_SIZE..=export::MAX_SIZE).contains(v))
                    .ok_or_else(|| {
                        format!("expected --size {}..{}", export::MIN_SIZE, export::MAX_SIZE)
                    })?
            }
            ("eval", "--target") => {
                options.target = args.next().ok_or("missing target")?.parse()?
            }
            ("eval", "--mesh") => {
                options.mesh = Some(args.next().ok_or("missing GLB input")?.into())
            }
            ("eval", "--slot") => options.slot = Some(args.next().ok_or("missing material name")?),
            ("eval", "--out") => {
                out = Some(PathBuf::from(
                    args.next().ok_or("missing output directory")?,
                ))
            }
            _ => return Err(format!("unexpected argument: {flag}")),
        }
    }
    // Files the program names are looked for beside it.
    let (input, folder): (Box<dyn Read>, _) = if file == "-" {
        (Box::new(io::stdin()), Path::new("."))
    } else {
        let folder = Path::new(&file).parent().unwrap_or(Path::new(""));
        let input = fs::File::open(&file).map_err(|e| format!("{file}: {e}"))?;
        (Box::new(input), folder)
    };
    let folder = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    let mut src = String::new();
    // A longer program is rejected rather than truncated, so a cut-off token can never compile
    // into a different material.
    input
        .take(source::MAX_BYTES as u64 + 1)
        .read_to_string(&mut src)
        .map_err(|e| e.to_string())?;
    if src.len() > source::MAX_BYTES {
        return Err(format!("source exceeds {} bytes", source::MAX_BYTES));
    }
    let program = lang::compile(&src, &files::Folder::new(folder))?;
    if command == "check" {
        println!("OK: {} nodes, seed {}", program.nodes.len(), program.seed);
        return Ok(());
    }
    let out = out.ok_or("eval requires --out <new-directory>")?;
    evaluate(&program, size, Some(&out), options)?;
    println!(
        "OK: {size}x{size}, seed {}, preview: {}",
        program.seed,
        out.join("preview.png").display()
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("textura: {e}");
            ExitCode::FAILURE
        }
    }
}
