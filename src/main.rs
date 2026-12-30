mod export;
mod files;
mod glb;
mod graph;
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
  textura eval  <file.tex|-> --out <new-directory> [--size {} | --size 1024x512]
                [--target maps|orm|godot|unreal|unity] [--mesh model.glb [--slot material-name]]
  textura example
  textura --help | --version

Use - to read from stdin. Size: {}..{} pixels, square or width x height. Existing
directories are never overwritten.
Included files and images are read from the folder of the program, or the current one with -.",
        export::DEFAULT_SIZE,
        export::MIN_SIZE,
        export::MAX_SIZE
    )
}

/// Whether `args` of `command` ask for help. The value of an option is never a flag.
fn wants_help(command: &str, args: &[String]) -> bool {
    let known = matches!(command, "check" | "eval" | "example")
        || cfg!(feature = "mcp") && command == "mcp";
    // The first argument is the file, so options start at the second.
    let is_value = |i: usize| {
        command == "eval"
            && i > 1
            && matches!(
                args[i - 1].as_str(),
                "--size" | "--target" | "--mesh" | "--slot" | "--out"
            )
    };
    let mut args = args.iter().enumerate();
    known && args.any(|(i, arg)| matches!(arg.as_str(), "-h" | "--help") && !is_value(i))
}

/// The preview image and the names of all optional files that were written.
fn evaluate(
    program: &graph::Program,
    size: export::Size,
    out: Option<&Path>,
    options: export::Options,
) -> Result<(Vec<u8>, Vec<String>), String> {
    if let Some(dir) = out
        && dir.try_exists().map_err(|e| e.to_string())?
    {
        return Err(format!("{} already exists", dir.display()));
    }
    let bundle = options.prepare(out.is_some())?;
    let maps = render::bake(program, size.width, size.height)?;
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
    let mut command = args.next().unwrap_or_default();
    let args: Vec<_> = args.collect();
    if wants_help(&command, &args) {
        command = "--help".into();
    }
    let mut args = args.into_iter();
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
        "-V" | "--version" => {
            println!("textura {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        _ => return Err(help()),
    }
    let file = args.next().ok_or_else(help)?;
    let mut size = export::Size::new(export::DEFAULT_SIZE, None)?;
    let mut out = None;
    let mut options = export::Options::default();
    while let Some(flag) = args.next() {
        match (command.as_str(), flag.as_str()) {
            ("eval", "--size") => size = args.next().ok_or("missing size")?.parse()?,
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
        "OK: {size}, seed {}, preview: {}",
        program.seed,
        out.join("preview.png").display()
    );
    if let Some(warning) = render::limit(&program, size.width, size.height) {
        eprintln!("textura: warning: {warning}");
    }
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
