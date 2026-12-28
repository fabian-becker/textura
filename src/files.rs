//! Reads the files that a program names, from one folder and nothing outside it.
use crate::source::Files;
use std::{fs::File, io::Read, path::PathBuf};

/// Largest file accepted, in MiB.
const MAX_MIB: u64 = 64;

pub struct Folder {
    root: PathBuf,
}
impl Folder {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
}
impl Files for Folder {
    fn load(&self, from: &str, path: &str) -> Result<(String, Vec<u8>), String> {
        // Judge the text of the path before the file system sees it.
        let plain = !path.contains(['\\', ':', '\0'])
            && path.split('/').all(|part| !matches!(part, "" | "." | ".."));
        if !plain {
            return Err(format!(
                "{path:?}: use a path like lib/file.tex, relative to this file and without .."
            ));
        }
        let folder = from.rsplit_once('/').map_or("", |(folder, _)| folder);
        let error = |e: std::io::Error| format!("{path}: {e}");
        let root = self.root.canonicalize().map_err(error)?;
        let file = root.join(folder).join(path).canonicalize().map_err(error)?;
        // Links are resolved now. Two paths to one file also get the same name here.
        let Ok(inside) = file.strip_prefix(&root) else {
            return Err(format!("{path}: is a link to outside of the folder"));
        };
        let name: Vec<_> = inside.iter().map(|part| part.to_string_lossy()).collect();
        if !file.metadata().map_err(error)?.is_file() {
            return Err(format!("{path}: is not a file"));
        }
        let mut bytes = Vec::new();
        let limit = MAX_MIB * 1024 * 1024;
        File::open(&file)
            .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
            .map_err(error)?;
        if bytes.len() as u64 > limit {
            return Err(format!("{path}: exceeds {MAX_MIB} MiB"));
        }
        Ok((name.join("/"), bytes))
    }
}
