mod common;
use common::{Scratch, eval};
use std::{
    fs,
    process::{Command, Output, Stdio},
};

fn textura(root: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_textura"))
        .current_dir(root)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn reproducible_stdin_exports_and_overwrite_guard() {
    let tmp = Scratch::new("cli");
    let root = tmp.path();
    let program = |seed: u32| format!("seed = {seed}\nh = fbm(4,3)\npbr(albedo=h, height=h)");
    let [a, b, c] = ["a", "b", "c"].map(|p| root.join(p));
    for (name, seed) in [("a", 7), ("b", 7), ("c", 8)] {
        let run = eval(root, &program(seed), name, &[]);
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
    assert!(!eval(root, &program(8), "a", &[]).status.success());
    for name in [
        "albedo",
        "normal",
        "height",
        "roughness",
        "metallic",
        "preview",
    ] {
        let file = format!("{name}.png");
        let bytes = fs::read(a.join(&file)).unwrap();
        assert_eq!(bytes, fs::read(b.join(&file)).unwrap(), "{name}");
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        let dimensions = [16, 20].map(|i| u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap()));
        assert_eq!(
            dimensions,
            if name == "preview" {
                [636, 483] // fixed-size contact sheet, five channel panels
            } else {
                [32, 32]
            }
        );
        assert_eq!(bytes[24], if name == "height" { 16 } else { 8 });
    }
    assert_ne!(
        fs::read(a.join("height.png")).unwrap(),
        fs::read(c.join("height.png")).unwrap()
    );
    assert!(
        fs::read_to_string(a.join("material.tex"))
            .unwrap()
            .contains("seed = 7")
    );
}

#[test]
fn maps_need_not_be_square() {
    let tmp = Scratch::new("shape");
    let src = "h = hexagons(4) pbr(albedo=h, height=h, ao=h, emission=h, opacity=h)";
    let shape = |file: &std::path::Path| {
        let bytes = fs::read(file).unwrap();
        [16, 20].map(|i| u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap()))
    };
    for (size, expected) in [
        ("64x32", [64, 32]),
        ("32x48", [32, 48]),
        ("256x16", [256, 16]),
    ] {
        let run = eval(
            tmp.path(),
            src,
            size,
            &["--size", size, "--target", "godot"],
        );
        let message = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{message}");
        let message = String::from_utf8_lossy(&run.stdout).into_owned();
        assert!(
            message.starts_with(&format!("OK: {size}, seed ")),
            "{message}"
        );
        let maps = fs::read_dir(tmp.path().join(size)).unwrap();
        let maps = maps.map(|entry| entry.unwrap().path());
        let maps = maps.filter(|p| p.extension().is_some_and(|e| e == "png"));
        let (sheets, maps): (Vec<_>, Vec<_>) = maps.partition(|p| p.ends_with("preview.png"));
        assert_eq!((sheets.len(), maps.len()), (1, 9));
        assert_eq!(shape(&sheets[0])[0], 636);
        for map in maps {
            assert_eq!(shape(&map), expected, "{}", map.display());
        }
    }
    for (size, message) in [
        ("8x64", "expected size 16..4096"),
        ("64x4097", "expected size 16..4096"),
        ("512x16", "512x16 is too narrow"),
        ("64x", "or 1024x512"),
        ("64x32x16", "or 1024x512"),
        ("-64", "or 1024x512"),
    ] {
        let run = eval(tmp.path(), src, "bad", &["--size", size]);
        let error = String::from_utf8_lossy(&run.stderr);
        assert!(
            !run.status.success() && error.contains(message),
            "{size}: {error}"
        );
        assert!(!tmp.path().join("bad").exists());
    }
}
#[test]
fn errors_come_before_the_whole_source_is_read() {
    let tmp = Scratch::new("unread");
    // More than a pipe holds: writing this ends only when the CLI does.
    let long = "// long\n".repeat(100_000);
    for (args, message) in [
        (&["--target", "unknown"][..], "expected --target"),
        (&[], "source exceeds 65536 bytes"),
    ] {
        let run = eval(tmp.path(), &long, "out", args);
        let error = String::from_utf8_lossy(&run.stderr);
        assert!(
            !run.status.success() && error.contains(message),
            "{args:?}: {error}"
        );
        assert!(!tmp.path().join("out").exists());
    }
}

#[test]
fn help_and_version_go_to_stdout() {
    let tmp = Scratch::new("help");
    let help = textura(tmp.path(), &["--help"]).stdout;
    assert!(help.starts_with("Textura — ".as_bytes()));
    let version = format!("textura {}\n", env!("CARGO_PKG_VERSION")).into_bytes();
    let mut cases = vec![
        (&["-h"][..], &help),
        (&["check", "--help"], &help),
        (&["check", "missing.tex", "-h"], &help),
        (&["eval", "--help"], &help),
        (&["eval", "-h"], &help),
        (&["eval", "missing.tex", "--help"], &help),
        (&["eval", "-", "--out", "out", "--help"], &help),
        (&["eval", "--size", "64", "--help"], &help),
        (&["example", "--help"], &help),
        (&["--version"], &version),
        (&["-V"], &version),
    ];
    if cfg!(feature = "mcp") {
        cases.push((&["mcp", "--help"], &help));
        cases.push((&["mcp", ".", "-h"], &help));
    }
    for (args, expected) in cases {
        let run = textura(tmp.path(), args);
        assert!(run.status.success() && run.stderr.is_empty(), "{args:?}");
        assert_eq!(&run.stdout, expected, "{args:?}");
    }
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn help_does_not_hide_wrong_arguments() {
    let tmp = Scratch::new("arguments");
    for (args, message) in [
        (&["unknown"][..], "Textura — "),
        (&["unknown", "--help"], "Textura — "),
        (
            &["check", "missing.tex", "--bad"],
            "unexpected argument: --bad",
        ),
        (
            &["check", "missing.tex", "--version"],
            "unexpected argument: --version",
        ),
        // The value of an option, not a flag.
        (
            &["eval", "missing.tex", "--size", "--help"],
            "expected --size",
        ),
    ] {
        let run = textura(tmp.path(), args);
        let error = String::from_utf8_lossy(&run.stderr);
        assert!(
            !run.status.success() && run.stdout.is_empty() && error.contains(message),
            "{args:?}: {error}"
        );
    }
}

#[test]
fn variants_are_exported_as_programs_that_need_no_options() {
    let tmp = Scratch::new("variant");
    let root = tmp.path();
    let src = "clay = \"#a04c34\"\nrows = 4\nlow = 0.1 * 2\n\
         b = bricks(rows, 3, 0.1, 0.1)\npbr(albedo=clay * noise(5), height=b, roughness=low + b.id)\n";
    let args = [
        "--set",
        "clay=#3466a0",
        "--seed",
        "9",
        "--set",
        "rows=8",
        "--set",
        "low=-0.25",
    ];
    let bake = |src: &str, out: &str, args: &[&str]| {
        let run = eval(root, src, out, args);
        let error = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{error}");
        String::from_utf8(run.stdout).unwrap()
    };
    assert!(bake(src, "a", &args).starts_with("OK: 32x32, seed 9, "));
    let expected = src
        .replace("clay = \"#a04c34\"", "seed = 9 clay = \"#3466a0\"")
        .replace("rows = 4", "rows = 8")
        .replace("0.1 * 2", "-0.25");
    let source = fs::read_to_string(root.join("a/material.tex")).unwrap();
    assert_eq!(source, expected);
    bake(&source, "b", &[]);
    bake(src, "plain", &[]);
    for entry in fs::read_dir(root.join("a")).unwrap() {
        let name = entry.unwrap().file_name();
        let read = |out: &str| fs::read(root.join(out).join(&name)).unwrap();
        assert!(read("a") == read("b"), "{name:?} differs");
        if name != "metallic.png" {
            assert!(read("a") != read("plain"), "{name:?} is the same");
        }
    }
    let plain = fs::read_to_string(root.join("plain/material.tex")).unwrap();
    assert_eq!(plain, src);

    fs::write(root.join("a.tex"), src).unwrap();
    let run = textura(
        root,
        &["check", "a.tex", "--seed", "3", "--set", "rows = 2"],
    );
    assert!(run.stdout.ends_with(b"nodes, seed 3\n"));
    for (args, message) in [
        (&["--set", "rows=3"][..], "line 4: "),
        (
            &["--set", "b=3"],
            "cannot set 'b': its value on line 4 is not",
        ),
        (
            &["--set", "row=3"],
            "cannot set 'row': the program does not",
        ),
        (
            &["--set", "rows=2 x=3"],
            "cannot set 'rows': \"2 x=3\" is neither",
        ),
        (
            &["--set", "rows=2", "--set", "rows=2"],
            "'rows': it is given twice",
        ),
        (&["--set", "rows"], "expected --set name=value"),
        (&["--set"], "missing name=value"),
        // The value of an option, not a flag.
        (&["--set", "--help"], "expected --set name=value"),
        (&["--seed", "-1"], "expected --seed 0..4294967295"),
        (&["--seed", "4294967296"], "expected --seed 0..4294967295"),
        (&["--seed"], "missing seed"),
    ] {
        for command in ["check", "eval"] {
            let run = textura(root, &[&[command, "a.tex"], args].concat());
            let error = String::from_utf8_lossy(&run.stderr);
            assert!(
                !run.status.success() && error.contains(message),
                "{args:?}: {error}"
            );
        }
    }
}
