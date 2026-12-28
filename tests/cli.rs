mod common;
use common::{Scratch, eval};
use std::fs;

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
