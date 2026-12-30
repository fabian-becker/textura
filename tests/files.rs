//! Files that programs name: where they may come from, and exports that need none of them.
mod common;
use common::{Scratch, eval};
use std::{fs, path::Path, process::Command};

fn write(root: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}
/// Run the program in `file` from the folder `root`, and return its error message, if any.
fn bake(root: &Path, file: &str, out: &str) -> Result<(), String> {
    let run = Command::new(env!("CARGO_BIN_EXE_textura"))
        .current_dir(root)
        .args(["eval", file, "--size", "32", "--out", out])
        .output()
        .unwrap();
    if run.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8(run.stderr).unwrap())
    }
}
/// Every file of `a` is also in `b` with the same bytes, and the other way round.
fn assert_same_files(a: &Path, b: &Path) {
    let names = |folder: &Path| {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    assert_eq!(names(a), names(b));
    for name in names(a) {
        let read = |folder: &Path| fs::read(folder.join(&name)).unwrap();
        if a.join(&name).is_dir() {
            assert_same_files(&a.join(&name), &b.join(&name));
        } else {
            assert!(read(a) == read(b), "{name:?} differs");
        }
    }
}
const LIBRARY: &[(&str, &str)] = &[
    (
        "mats/wall.tex",
        "seed = 3\ninclude \"lib/wear.tex\"\npbr(worn(surface(albedo=0.7, height=noise(5)), 0.5))\n",
    ),
    (
        "mats/lib/wear.tex",
        "include \"more/tint.tex\"\nfn worn(base, amount) {\n  mask = smoothstep(0.4, 0.6, fbm(6, 3)) * amount\n  return layer(base, surface(albedo=tint, height=0.2), mask)\n}\n",
    ),
    ("mats/lib/more/tint.tex", "tint = \"#884422\""),
];

#[test]
fn includes_are_found_beside_their_file_and_exports_need_none() {
    let tmp = Scratch::new("include");
    let root = tmp.path();
    write(root, LIBRARY);
    // From another working directory, through a path or from standard input.
    bake(root, "mats/wall.tex", "a").unwrap();
    let program = fs::read_to_string(root.join("mats/wall.tex")).unwrap();
    let moved = program.replace("lib/wear", "mats/lib/wear");
    let run = eval(root, &moved, "b", &[]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    for map in ["albedo.png", "height.png", "preview.png"] {
        let read = |folder: &str| fs::read(root.join(folder).join(map)).unwrap();
        assert_eq!(read("a"), read("b"), "{map}");
    }
    // The exported source holds everything: it works on its own and stays the same.
    fs::rename(root.join("mats"), root.join("elsewhere")).unwrap();
    bake(root, "a/material.tex", "again").unwrap();
    assert_same_files(&root.join("a"), &root.join("again"));
    let source = fs::read_to_string(root.join("a/material.tex")).unwrap();
    assert!(source.contains("// From lib/more/tint.tex:") && !source.contains("include"));
}
#[test]
fn files_outside_of_the_folder_are_refused() {
    let tmp = Scratch::new("outside");
    let root = tmp.path();
    write(root, LIBRARY);
    write(root, &[("secret.tex", "a = 1"), ("mats/folder.tex/x", "")]);
    write(root, &[("secret.png", "x"), ("mats/folder.png/x", "")]);
    let absolute = root.join("secret.tex");
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut cases = vec![
        ("../secret.tex", "without .."),
        ("lib/../../secret.tex", "without .."),
        ("lib/./wear.tex", "without .."),
        ("lib//wear.tex", "without .."),
        ("..\\secret.tex", "without .."),
        ("C:secret.tex", "without .."),
        (absolute.to_str().unwrap(), "without .."),
        ("missing.tex", "missing.tex: "),
        ("folder.tex", "is not a file"),
        ("secret.txt", ".tex file"),
        ("", ".tex file"),
    ];
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(&absolute, root.join("mats/link.tex")).unwrap();
        symlink(root.join("secret.png"), root.join("mats/link.png")).unwrap();
        symlink(root, root.join("mats/up")).unwrap();
        symlink("lib/more/tint.tex", root.join("mats/inside.tex")).unwrap();
        cases.push(("link.tex", "outside of the folder"));
        cases.push(("up/secret.tex", "outside of the folder"));
        // A link that stays inside is fine, and it is the same file as its target.
        let twice = "include \"inside.tex\" include \"lib/more/tint.tex\" pbr(albedo=tint)";
        write(root, &[("mats/twice.tex", twice)]);
        bake(root, "mats/twice.tex", "twice").unwrap();
    }
    for (path, message) in &cases {
        // Images follow the same rules.
        let picture = path.replace(".tex", ".png");
        let programs = [
            format!("a = 1\ninclude \"{path}\"\npbr(albedo=a)"),
            format!("a = 1\npbr(albedo=image(\"{picture}\"))"),
        ];
        for (program, kind) in programs.iter().zip(["tex", "png"]) {
            write(root, &[("mats/test.tex", program)]);
            let error = bake(root, "mats/test.tex", "never").unwrap_err();
            let message = message.replace("tex", kind);
            assert!(
                error.contains("line 2: ") && error.contains(&message),
                "{program}: {error}"
            );
            assert!(!root.join("never").exists());
        }
    }

    // The MCP server reads from its output root and refuses the same paths.
    #[cfg(feature = "mcp")]
    {
        use serde_json::json;
        let mut client = common::Client::start(&root.join("mats"));
        client.initialize();
        let program = &LIBRARY[0].1;
        client.call(
            "eval",
            json!({"code": program, "size": 32, "out": "wall"}),
            false,
        );
        client.call("export", json!({"size": 32, "out": "again"}), false);
        assert_same_files(&root.join("mats/wall"), &root.join("mats/again"));
        let active = client.call("inspect", json!({}), false);
        assert!(active[0]["text"].as_str().unwrap().contains(program));
        for (path, message) in &cases {
            let program = format!("include \"{path}\" pbr(albedo=1)");
            let reply = client.call("eval", json!({"code": program, "size": 32}), true);
            let error = reply[0]["text"].as_str().unwrap();
            assert!(error.contains(message), "{path}: {error}");
            // Messages do not tell where the folder is.
            assert!(!error.contains(tmp.path().to_str().unwrap()) || path.starts_with('/'));
        }
        client.close();
    }
}
/// Draw a tileable image with Textura itself.
fn draw(root: &Path, file: &str, color: &str) {
    let program = format!("pbr(albedo={color})");
    let out = file.replace(['/', '.'], "-");
    assert!(eval(root, &program, &out, &[]).status.success());
    let to = root.join(file);
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    fs::rename(root.join(&out).join("albedo.png"), to).unwrap();
    fs::remove_dir_all(root.join(&out)).unwrap();
}
#[test]
fn images_are_found_beside_their_file_and_copied_into_exports() {
    let tmp = Scratch::new("image");
    let root = tmp.path();
    // Two different images with one name, one of them used twice.
    draw(
        root,
        "mats/grain.png",
        "mix(\"#203040\", \"#ffcc88\", noise(4))",
    );
    draw(root, "mats/lib/grain.png", "voronoi(3)");
    let program = "include \"lib/rough.tex\"\ngrain = image(\"grain.png\")\n\
         pbr(rough(grain), height=image(\"lib/grain.png\").gray)\n";
    let library = "fn rough(color) {\n  g = image(\"grain.png\").gray\n  \
         return surface(albedo=color * g, roughness=g)\n}\n";
    write(
        root,
        &[("mats/wall.tex", program), ("mats/lib/rough.tex", library)],
    );
    bake(root, "mats/wall.tex", "a").unwrap();
    let read = |path: &str| fs::read(root.join(path)).unwrap();
    assert!(read("a/inputs/grain.png") == read("mats/lib/grain.png"));
    assert!(read("a/inputs/grain-2.png") == read("mats/grain.png"));
    assert_eq!(fs::read_dir(root.join("a/inputs")).unwrap().count(), 2);
    let source = String::from_utf8(read("a/material.tex")).unwrap();
    assert_eq!(source.matches("image(\"inputs/grain").count(), 3);
    // The colors come from one image and the relief from the other.
    let expected = "a = image(\"mats/grain.png\") b = image(\"mats/lib/grain.png\")\n\
         pbr(albedo=a*b.gray, roughness=b.gray, height=b.gray)";
    assert!(eval(root, expected, "b", &[]).status.success());
    for map in ["albedo.png", "roughness.png", "height.png", "preview.png"] {
        assert!(
            read(&format!("a/{map}")) == read(&format!("b/{map}")),
            "{map}"
        );
    }

    // The MCP server finds images below its root, and an exported material under its folder.
    #[cfg(feature = "mcp")]
    {
        use serde_json::json;
        let mut client = common::Client::start(&root.join("mats"));
        client.initialize();
        let args = json!({"code": program, "size": 32, "out": "wall"});
        let reply = client.call("eval", args, false);
        let text = reply[0]["text"].as_str().unwrap();
        assert!(text.contains(", inputs/grain.png, inputs/grain-2.png"));
        assert_same_files(&root.join("a"), &root.join("mats/wall"));
        let args =
            json!({"code": source.replace("inputs/", "wall/inputs/"), "size": 32, "out": "again"});
        client.call("eval", args, false);
        assert_same_files(&root.join("a"), &root.join("mats/again"));
        client.close();
    }

    // The export needs no other file.
    fs::rename(root.join("mats"), root.join("elsewhere")).unwrap();
    bake(root, "a/material.tex", "again").unwrap();
    assert_same_files(&root.join("a"), &root.join("again"));
}
#[test]
fn programs_without_includes_are_exported_unchanged() {
    let tmp = Scratch::new("unchanged");
    let program = "seed = 4\r\n\r\nh = noise(5) // note\r\npbr(albedo=h, height=h)";
    assert!(eval(tmp.path(), program, "a", &[]).status.success());
    let source = fs::read_to_string(tmp.path().join("a/material.tex")).unwrap();
    assert_eq!(source, program);
}

#[test]
fn variants_change_the_program_and_not_its_includes() {
    let tmp = Scratch::new("variant-include");
    let root = tmp.path();
    write(root, LIBRARY);
    draw(root, "grain.png", "noise(4)");
    let program = "include \"mats/lib/more/tint.tex\" gray = 0.5 // include\n\
         g = image(\"grain.png\")\npbr(albedo=tint * gray, height=g.gray)\n";
    let args = ["--set", "gray=0.75", "--seed", "3"];
    let run = eval(root, program, "a", &args);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let source = fs::read_to_string(root.join("a/material.tex")).unwrap();
    assert!(source.contains("seed = 3") && source.contains("gray = 0.75 // include"));
    bake(root, "a/material.tex", "again").unwrap();
    assert_same_files(&root.join("a"), &root.join("again"));

    let set = ["--set", "tint=#ffffff"];
    let error = String::from_utf8(eval(root, program, "never", &set).stderr).unwrap();
    let message = "cannot set 'tint': mats/lib/more/tint.tex line 1 defines it";
    assert!(error.contains(message), "{error}");
    let run = Command::new(env!("CARGO_BIN_EXE_textura"))
        .current_dir(root)
        .args(["check", "a/material.tex"])
        .args(set)
        .output()
        .unwrap();
    assert!(run.status.success());

    // The active source keeps its paths, so it can be changed and exported again.
    #[cfg(feature = "mcp")]
    {
        use serde_json::json;
        let mut client = common::Client::start(root);
        client.initialize();
        let args = json!({"code": program, "size": 32, "seed": 3, "set": {"gray": 0.25}});
        client.call("eval", args, false);
        let args = json!({"size": 32, "out": "b", "set": {"gray": 0.75}});
        client.call("export", args, false);
        assert_same_files(&root.join("a"), &root.join("b"));
        client.close();
    }
}
