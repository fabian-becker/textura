//! From a compiled program to its preview and, if there is a folder for them, its files. The
//! command line and the MCP server both end here.
use crate::{
    export::{self, Options},
    graph::Program,
    preview, render,
    size::Size,
};
use std::{
    fs,
    io::{self, ErrorKind},
    path::Path,
    process, thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Draw `program` and write its files to the new folder `out`, if there is one. Returns the
/// preview image, a PNG, and the names of all optional files that were written.
pub fn evaluate(
    program: &Program,
    size: Size,
    out: Option<&Path>,
    options: Options,
) -> Result<(Vec<u8>, Vec<String>), String> {
    if let Some(dir) = out {
        vacant(dir)?;
    }
    let bundle = options.prepare(out.is_some())?;
    let maps = render::bake(program, size.width, size.height)?;
    let preview = preview::preview(&maps).map_err(|e| e.to_string())?;
    let Some(dir) = out else {
        return Ok((preview, Vec::new()));
    };
    let extra = publish(dir, |folder| {
        export::save(&maps, &program.source, folder, &preview, bundle).map_err(|e| e.to_string())
    })?;
    Ok((preview, extra))
}

/// For a program that fits a map of this size: a warning if it is refused on larger ones, which
/// names the largest that works.
pub fn size_warning(program: &Program, size: Size) -> Option<String> {
    render::limit(program, size.width, size.height)
}

fn vacant(dir: &Path) -> Result<(), String> {
    match dir.try_exists() {
        Ok(false) => Ok(()),
        Ok(true) => Err(format!("{} already exists", dir.display())),
        Err(e) => Err(e.to_string()),
    }
}
/// Create `dir` with all that `fill` writes, or not at all: the files get there under another
/// name, so that nobody finds half of them and a failure does not take the name.
fn publish<T>(dir: &Path, fill: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    let error = |e: io::Error| format!("{}: {e}", dir.display());
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |time| time.as_nanos());
    // Beside `dir`, as only a rename on the same drive is one step. Engines that watch the
    // folder skip names with a dot.
    let staging = dir.with_file_name(format!(".textura-{}-{now}", process::id()));
    fs::create_dir(&staging).map_err(error)?;
    let result = fill(&staging)
        .map_err(|e| format!("{}: {e}", dir.display()))
        .and_then(|value| {
            // A rename would replace an empty folder that came up in the meantime.
            vacant(dir)?;
            rename(&staging, dir).map_err(error)?;
            Ok(value)
        });
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}
/// Windows refuses to rename a folder while a virus scanner or indexer reads the new files in it.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    const RETRIES: i32 = if cfg!(windows) { 6 } else { 0 };
    let mut retry = 0;
    loop {
        match fs::rename(from, to) {
            Err(e) if e.kind() == ErrorKind::PermissionDenied && retry < RETRIES => {
                thread::sleep(Duration::from_millis(20 << retry));
                retry += 1;
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_published_whole_or_not_at_all() {
        let root = std::env::temp_dir().join(format!("textura-publish-{}", process::id()));
        let dir = root.join("out");
        fs::create_dir(&root).unwrap();
        let count = || fs::read_dir(&root).unwrap().count();
        let write = |folder: &Path| fs::write(folder.join("map"), "1").map_err(|e| e.to_string());

        let failed = publish(&dir, |folder| {
            write(folder)?;
            Err::<(), _>("disk full".into())
        });
        assert!(failed.unwrap_err().ends_with("out: disk full"));
        assert_eq!(count(), 0);

        // The name is still free, and nothing shows up under it before the end.
        publish(&dir, |folder| {
            write(folder)?;
            assert!(!dir.exists());
            Ok(())
        })
        .unwrap();
        assert_eq!((count(), dir.join("map").exists()), (1, true));

        // Someone else took the name while the files were written.
        let other = root.join("other");
        let taken = publish(&other, |folder| {
            fs::create_dir(&other).unwrap();
            write(folder)
        });
        assert!(taken.unwrap_err().ends_with("already exists"));
        assert_eq!((count(), other.join("map").exists()), (2, false));
        fs::remove_dir_all(&root).unwrap();
    }
}
