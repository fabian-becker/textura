//! Programs written for 1.2.0 must keep rendering the same maps, preview and engine files.
//! The values were recorded with the 1.2.0 release binary. Floating-point library functions
//! differ slightly between platforms, so only the recording platform is checked.
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod common;
use common::{Scratch, eval};
use std::{collections::BTreeMap, fs, path::Path};

/// FNV-1a over decoded pixels, so that a new PNG encoder does not count as a new image.
fn digest(dir: &Path) -> BTreeMap<String, u64> {
    let hash = |bytes: &[u8]| {
        bytes.iter().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ *b as u64).wrapping_mul(0x100000001b3)
        })
    };
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            let bytes = fs::read(&path).unwrap();
            if !name.ends_with(".png") {
                return (name, hash(&bytes));
            }
            let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
                .read_info()
                .unwrap();
            let mut data = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut data).unwrap();
            data.truncate(info.buffer_size());
            data.extend(info.width.to_le_bytes());
            data.extend([info.color_type as u8, info.bit_depth as u8]);
            (name, hash(&data))
        })
        .collect()
}

macro_rules! example {
    ($name:literal) => {
        ($name, include_str!(concat!("../examples/", $name, ".tex")))
    };
}

#[test]
fn programs_without_new_features_render_as_in_1_2_0() {
    let tmp = Scratch::new("compat");
    fs::write(
        tmp.path().join("panel.glb"),
        include_bytes!("fixtures/panel.glb"),
    )
    .unwrap();
    let programs = [
        ("v1_2", include_str!("fixtures/v1_2.tex")),
        ("v1_2_corners", include_str!("fixtures/v1_2_corners.tex")),
        example!("brick"),
        example!("foundry"),
        example!("marble"),
        example!("old_brick"),
        example!("paint"),
        example!("pavers"),
        example!("rust"),
        example!("slate"),
    ];
    let render = |(name, src): (&str, &str)| {
        let mut args = vec!["--target", "godot"];
        if name == "v1_2" {
            args.extend(["--mesh", "panel.glb", "--slot", "panel"]);
        }
        let run = eval(tmp.path(), src, name, &args);
        let message = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{name}: {message}");
        // The model embeds PNG files, whose bytes depend on the encoder; all of them are
        // checked on their own.
        digest(&tmp.path().join(name))
            .into_iter()
            .filter(|(file, _)| file != "textured.glb" && file != "material.tex")
            .map(|(file, hash)| format!("{name}/{file} {hash:016x}\n"))
            .collect::<String>()
    };
    let actual: String = std::thread::scope(|scope| {
        let jobs = programs.map(|program| scope.spawn(move || render(program)));
        jobs.map(|job| job.join().unwrap()).concat()
    });
    let expected = include_str!("fixtures/v1_2.txt").replace('\r', "");
    for (new, old) in actual.lines().zip(expected.lines()) {
        assert_eq!(new, old, "output changed since 1.2.0");
    }
    assert_eq!(actual.lines().count(), expected.lines().count());
}
