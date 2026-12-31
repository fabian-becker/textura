//! Reads the files that a program names, from one folder and nothing outside it.
use crate::source::{Files, Loaded};
use std::{fs::File, io::Read, path::PathBuf};

/// Largest file accepted, in MiB.
const MAX_MIB: u64 = 64;

/// A folder on disk that programs may read from.
pub struct Folder {
    root: PathBuf,
}
impl Folder {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
}
impl Files for Folder {
    fn load(&self, from: &str, path: &str, known: &dyn Fn(&str) -> bool) -> Result<Loaded, String> {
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
        let name = name.join("/");
        if known(&name) {
            return Ok((name, None));
        }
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
        Ok((name, Some(bytes)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_files_are_not_read() {
        let root = std::env::temp_dir().join(format!("textura-known-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        // Reading it fails, as it is too large.
        let file = File::create(root.join("a.png")).unwrap();
        file.set_len((MAX_MIB + 1) * 1024 * 1024).unwrap();
        let folder = Folder::new(&root);
        let unknown = folder.load("", "a.png", &|_| false);
        let known = folder.load("", "a.png", &|name| name == "a.png");
        let other = folder.load("", "b.png", &|_| true);
        std::fs::remove_file(root.join("a.png")).unwrap();
        std::fs::remove_dir(&root).unwrap();
        assert!(unknown.unwrap_err().contains("exceeds 64 MiB"));
        assert_eq!(known, Ok(("a.png".to_string(), None)));
        assert!(other.is_err());
    }
}
