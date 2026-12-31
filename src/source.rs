//! Joins a program and the files it includes into one text, collects the images it names, and
//! remembers where every line came from. Text and images together need no other file.

type Result<T> = std::result::Result<T, String>;

/// Longest program accepted, together with everything it includes.
pub const MAX_BYTES: usize = 64 * 1024;
/// Files that include files that include files.
const MAX_DEPTH: usize = 8;
/// Different images of a program, and the size of all their files.
const MAX_IMAGES: usize = 16;
const MAX_IMAGE_MIB: usize = 128;

/// The host's side of file access. The compiler itself does no I/O.
pub trait Files {
    /// The file that `path` means when it is written in file `from`, which is empty for the
    /// program itself. Returns a name that is the same for every path to that file, and its
    /// content, unless that name is `known`: a program may name a file any number of times.
    fn load(&self, from: &str, path: &str, known: &dyn Fn(&str) -> bool) -> Result<Loaded>;
}
/// The name of a file, and its content unless that is known.
pub type Loaded = (String, Option<Vec<u8>>);
/// No files at all.
impl Files for () {
    fn load(&self, _: &str, path: &str, _: &dyn Fn(&str) -> bool) -> Result<Loaded> {
        Err(format!("cannot read {path}: no folder to read from"))
    }
}

/// A line of the joined text, and the line of the outermost function call that led there.
#[derive(Clone, Copy)]
pub struct Place {
    pub line: usize,
    pub call: Option<usize>,
}

/// An image file that the text names.
pub struct Asset {
    /// Where an exported material has it, and what the joined text calls it.
    pub name: String,
    pub bytes: Vec<u8>,
    /// The path that the program had, for messages.
    pub path: String,
    file: String,
}
#[derive(Default)]
pub struct Source {
    /// What an exported material consists of, next to its images. The program unchanged if it
    /// names no other files.
    pub text: String,
    pub assets: Vec<Asset>,
    /// Included files, and for each line of the text its file and line there. Index 0 is
    /// the program; no lines at all mean that nothing is included.
    files: Vec<String>,
    lines: Vec<(usize, usize)>,
}

/// Length of the number at the start of `s`. The dots of a range are not part of it.
pub fn number(s: &str) -> usize {
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let whole = digits(s);
    let rest = &s[whole..];
    if rest.starts_with('.') && !rest.starts_with("..") {
        whole + 1 + digits(&rest[1..])
    } else {
        whole
    }
}
/// The tokens of one line up to a comment, each with its offset.
pub fn tokens(line: &str) -> impl Iterator<Item = Result<(usize, &str)>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        at += line[at..].len() - line[at..].trim_start().len();
        let rest = &line[at..];
        let length = match rest.bytes().next()? {
            b'/' if rest.starts_with("//") => return None,
            b'0'..=b'9' => number(rest),
            // Ranges such as 0.5..2
            b'.' if rest.starts_with("..") => 2,
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => rest
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count(),
            b'"' => match rest[1..].find('"') {
                Some(end) => end + 2,
                None => return Some(Err("missing closing \"".into())),
            },
            _ => rest.chars().next()?.len_utf8(),
        };
        at += length;
        Some(Ok((at - length, &rest[..length])))
    })
}
/// Whether a definition can end with this token. An empty one is the start of the file.
fn can_end(token: &str) -> bool {
    token.is_empty() || token.contains(|c: char| c.is_ascii_alphanumeric() || "_\")}".contains(c))
}

impl Source {
    pub fn link(program: &str, files: &dyn Files) -> Result<Self> {
        // Before any file is read for it.
        if program.len() > MAX_BYTES {
            return Err("source exceeds 64 KiB".into());
        }
        let mut source = Source {
            files: vec![String::new()],
            ..Source::default()
        };
        source.add(program, 0, 0, files)?;
        if source.files.len() == 1 && source.assets.is_empty() {
            // Keep the bytes of a program that stands alone, down to its line endings.
            source.text = program.to_owned();
            source.lines.clear();
        }
        if source.text.len() > MAX_BYTES {
            let message =
                "source exceeds 64 KiB once its includes are joined and its images are in inputs/";
            return Err(message.into());
        }
        Ok(source)
    }
    fn push(&mut self, text: &str, origin: (usize, usize)) {
        self.text.push_str(text);
        self.text.push('\n');
        self.lines.push(origin);
    }
    fn add(&mut self, text: &str, file: usize, depth: usize, files: &dyn Files) -> Result<()> {
        // Open parentheses and braces, the last two tokens and the line of the last one.
        let (mut open, mut body) = (0, 0);
        let (mut before, mut end) = (["", ""], (file, 1));
        for (i, line) in text.lines().enumerate() {
            let here = (file, i + 1);
            // The line as it will be in the joined text, and the rest that is not copied yet.
            let (mut out, mut rest) = (String::new(), 0);
            for token in tokens(line) {
                let (at, token) = token.map_err(|message| self.error(here, &message))?;
                match token {
                    "(" => open += 1,
                    ")" => open -= 1,
                    "{" => body += 1,
                    "}" => body -= 1,
                    // Within parentheses, `seed` is an option of scatter.
                    "pbr" | "seed" if file > 0 && open == 0 => {
                        let message = format!("included files hold only definitions, no {token}");
                        return Err(self.error(here, &message));
                    }
                    _ => {}
                }
                let path = token.trim_matches('"');
                if before[1] == "include" && token.starts_with('"') {
                    if end != here {
                        return Err(self.error(end, "put include and its path on one line"));
                    }
                    // What is missing would otherwise be looked for in the other file.
                    if open != 0 || body != 0 || !can_end(before[0]) {
                        let message = "the definition before include is incomplete";
                        return Err(self.error(here, message));
                    }
                    let word = line[..at].rfind("include").unwrap_or(rest).max(rest);
                    out.push_str(&line[rest..word]);
                    if !out.trim().is_empty() {
                        self.push(&out, here);
                    }
                    out.clear();
                    rest = at + token.len();
                    self.include(path, here, depth, files)?;
                }
                if before == ["image", "("] && token.starts_with('"') {
                    out.push_str(&line[rest..at]);
                    out.push_str(&format!("\"{}\"", self.image(path, here, files)?));
                    rest = at + token.len();
                }
                (before, end) = ([before[1], token], here);
            }
            let whole = out.is_empty() && rest == 0;
            out.push_str(&line[rest..]);
            if whole || !out.trim().is_empty() {
                self.push(&out, here);
            }
        }
        if file > 0 && (open != 0 || body != 0 || !can_end(before[1])) {
            return Err(self.error(end, "the last definition of this file is incomplete"));
        }
        Ok(())
    }
    /// Load an image unless it is there already, and return its name in the joined text.
    fn image(&mut self, path: &str, here: (usize, usize), files: &dyn Files) -> Result<String> {
        let kind = path.rsplit_once('.').map(|(_, kind)| kind);
        if !kind.is_some_and(|kind| kind.eq_ignore_ascii_case("png")) {
            return Err(self.error(here, "image takes the path of a .png file"));
        }
        let loaded = |file: &str| self.assets.iter().find(|asset| asset.file == file);
        let (file, bytes) = files
            .load(&self.files[here.0], path, &|file| loaded(file).is_some())
            .map_err(|message| self.error(here, &message))?;
        if let Some(asset) = loaded(&file) {
            return Ok(asset.name.clone());
        }
        let bytes = bytes.unwrap_or_default();
        let total = self
            .assets
            .iter()
            .map(|asset| asset.bytes.len())
            .sum::<usize>()
            + bytes.len();
        if self.assets.len() >= MAX_IMAGES || total > MAX_IMAGE_MIB * 1024 * 1024 {
            let message = format!("more than {MAX_IMAGES} images or {MAX_IMAGE_MIB} MiB of them");
            return Err(self.error(here, &message));
        }
        // Images from different folders may have the same name.
        let plain = path.rsplit('/').next().unwrap_or(path);
        let stem = &plain[..plain.len() - 4];
        let name = (1..)
            .map(|k| match k {
                1 => format!("inputs/{plain}"),
                _ => format!("inputs/{stem}-{k}.png"),
            })
            .find(|name| {
                let taken = |asset: &Asset| asset.name.eq_ignore_ascii_case(name);
                !self.assets.iter().any(taken)
            })
            .unwrap();
        self.assets.push(Asset {
            name: name.clone(),
            bytes,
            path: path.to_owned(),
            file,
        });
        Ok(name)
    }
    fn include(
        &mut self,
        path: &str,
        here: (usize, usize),
        depth: usize,
        files: &dyn Files,
    ) -> Result<()> {
        if !path.ends_with(".tex") {
            return Err(self.error(here, "include takes the path of a .tex file"));
        }
        if depth >= MAX_DEPTH {
            let message = format!("includes are nested more than {MAX_DEPTH} levels deep");
            return Err(self.error(here, &message));
        }
        let known = |name: &str| self.files.iter().any(|file| file == name);
        let (name, bytes) = files
            .load(&self.files[here.0], path, &known)
            .map_err(|message| self.error(here, &message))?;
        // Once is enough: two libraries may share a third one.
        let Some(bytes) = bytes.filter(|_| !known(&name)) else {
            return Ok(());
        };
        let text = String::from_utf8(bytes)
            .map_err(|_| self.error(here, &format!("{name} is not a text file")))?;
        if self.text.len() + text.len() > MAX_BYTES {
            return Err(self.error(here, "the program and its includes exceed 64 KiB"));
        }
        self.push(&format!("// From {name}:"), here);
        self.files.push(name);
        self.add(&text, self.files.len() - 1, depth + 1, files)
    }
    fn name(&self, (file, line): (usize, usize)) -> String {
        match file {
            0 => format!("line {line}"),
            _ => format!("{} line {line}", self.files[file]),
        }
    }
    fn error(&self, here: (usize, usize), message: &str) -> String {
        format!("{}: {message}", self.name(here))
    }
    /// Whether a line of the text comes from an included file.
    pub fn is_included(&self, line: usize) -> bool {
        self.lines.get(line - 1).is_some_and(|origin| origin.0 > 0)
    }
    /// How an error message names a place.
    pub fn describe(&self, place: Place) -> String {
        let name = |line: usize| self.name(self.lines.get(line - 1).copied().unwrap_or((0, line)));
        match place.call {
            Some(call) => format!("{} (called on {})", name(place.line), name(call)),
            None => name(place.line),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Files in memory, named by their path from the program.
    struct Shelf(&'static [(&'static str, &'static str)]);
    impl Files for Shelf {
        fn load(&self, from: &str, path: &str, _: &dyn Fn(&str) -> bool) -> Result<Loaded> {
            let folder = from.rfind('/').map_or("", |end| &from[..=end]);
            let name = format!("{folder}{path}");
            let file = self.0.iter().find(|file| file.0 == name);
            let (_, text) = file.ok_or_else(|| format!("{name} is missing"))?;
            Ok((name, Some(text.as_bytes().to_vec())))
        }
    }
    fn fail(program: &str, shelf: &'static [(&'static str, &'static str)]) -> String {
        Source::link(program, &Shelf(shelf)).err().unwrap()
    }

    #[test]
    fn a_program_that_stands_alone_keeps_its_bytes() {
        let program = "a = 1\r\n\r\n include = 2 // include \"x.tex\"\npbr(albedo=a)";
        let source = Source::link(program, &()).unwrap();
        assert_eq!(source.text, program);
        let place = |line, call| source.describe(Place { line, call });
        assert_eq!(place(4, None), "line 4");
        assert_eq!(place(1, Some(4)), "line 1 (called on line 4)");
    }
    #[test]
    fn includes_are_joined_once_and_remember_their_lines() {
        // Paths start at the file that names them, and files may include each other.
        let shelf = &[
            ("lib/a.tex", "// a\ninclude \"more/b.tex\"\na = 1"),
            ("lib/more/b.tex", "include \"c.tex\" b = 2 // note"),
            ("lib/more/c.tex", "c = scatter(x, 5, seed=1)\n"),
        ];
        let program = "x = 0 include \"lib/a.tex\" y = 3\ninclude \"lib/a.tex\"\npbr(albedo=y)\n";
        let source = Source::link(program, &Shelf(shelf)).unwrap();
        let lines: Vec<_> = source.text.lines().map(str::trim).collect();
        let expected = [
            ("x = 0", "line 1"),
            ("// From lib/a.tex:", "line 1"),
            ("// a", "lib/a.tex line 1"),
            ("// From lib/more/b.tex:", "lib/a.tex line 2"),
            ("// From lib/more/c.tex:", "lib/more/b.tex line 1"),
            ("c = scatter(x, 5, seed=1)", "lib/more/c.tex line 1"),
            ("b = 2 // note", "lib/more/b.tex line 1"),
            ("a = 1", "lib/a.tex line 3"),
            ("y = 3", "line 1"),
            ("pbr(albedo=y)", "line 3"),
        ];
        assert_eq!(lines, expected.map(|line| line.0));
        for (i, (_, place)) in expected.iter().enumerate() {
            let line = i + 1;
            assert_eq!(source.describe(Place { line, call: None }), *place);
        }
        // The joined text needs no files and is not changed any more.
        assert_eq!(Source::link(&source.text, &()).unwrap().text, source.text);
    }
    #[test]
    fn includes_may_follow_any_finished_definition() {
        let shelf = &[("a.tex", "// nothing\n"), ("b.tex", "x_ = 1. // note")];
        for before in [
            "",
            "// note =\n",
            "a = 1.",
            "a = 0.5 include \"b.tex\"",
            "a = \"#ff0000\"\n",
            "fn f(a) { return a }",
            "a = max(1, 2)",
            "include = 3 a = include",
            "_ = 1 a = _",
        ] {
            let program = format!("{before} include \"a.tex\" pbr(albedo=1)");
            if let Err(error) = Source::link(&program, &Shelf(shelf)) {
                panic!("{program}: {error}");
            }
        }
    }
    #[test]
    fn images_get_the_names_they_have_in_an_export() {
        let shelf = &[
            ("lib/a.tex", "a = image(\"stone.png\") // image(\"no.png\")"),
            ("stone.png", "1"),
            ("lib/stone.png", "2"),
            ("Stone.PNG", "3"),
            ("x/stone-2.png", "4"),
        ];
        let program = "include \"lib/a.tex\"\nimage = image(\"stone.png\", 0) \
             b = image (\n \"x/stone-2.png\") + image(\"Stone.PNG\")*image(\"lib/stone.png\")\r\npbr(albedo=b)";
        let source = Source::link(program, &Shelf(shelf)).unwrap();
        let lines: Vec<_> = source.text.lines().collect();
        let expected = [
            "// From lib/a.tex:",
            "a = image(\"inputs/stone.png\") // image(\"no.png\")",
            "image = image(\"inputs/stone-2.png\", 0) b = image (",
            " \"inputs/stone-2-2.png\") + image(\"inputs/Stone-3.png\")*image(\"inputs/stone.png\")",
            "pbr(albedo=b)",
        ];
        assert_eq!(lines, expected);
        let place = |line| source.describe(Place { line, call: None });
        assert_eq!([2, 4].map(place), ["lib/a.tex line 1", "line 3"]);
        let content = |asset: &Asset| (asset.name.clone(), asset.bytes.clone());
        let files: Vec<_> = source.assets.iter().map(content).collect();
        let names = files.iter().map(|file| file.0.as_str());
        let expected = ["stone.png", "stone-2.png", "stone-2-2.png", "Stone-3.png"];
        assert!(names.eq(expected.map(|name| format!("inputs/{name}"))));
        assert!(files.iter().map(|file| file.1[0]).eq(*b"2143"));

        // An export that is exported again stays the same.
        struct Export(Vec<(String, Vec<u8>)>);
        impl Files for Export {
            fn load(&self, _: &str, path: &str, _: &dyn Fn(&str) -> bool) -> Result<Loaded> {
                let (name, bytes) = self.0.iter().find(|file| file.0 == path).unwrap();
                Ok((name.clone(), Some(bytes.clone())))
            }
        }
        let again = Source::link(&source.text, &Export(files.clone())).unwrap();
        assert_eq!(again.text, source.text);
        assert!(again.assets.iter().map(content).eq(files));
    }
    #[test]
    fn include_errors_name_the_file_and_line() {
        const LOOP: &[(&str, &str)] = &[
            ("1.tex", "include \"2.tex\""),
            ("2.tex", "include \"3.tex\""),
            ("3.tex", "include \"4.tex\""),
            ("4.tex", "include \"5.tex\""),
            ("5.tex", "include \"6.tex\""),
            ("6.tex", "include \"7.tex\""),
            ("7.tex", "include \"8.tex\""),
            ("8.tex", "include \"9.tex\""),
            ("9.tex", ""),
        ];
        for (program, shelf, message) in [
            ("\ninclude \"no.tex\"", &[][..], "line 2: no.tex is missing"),
            (
                "include \"a.png\"",
                &[],
                "line 1: include takes the path of a .tex file",
            ),
            ("include \"a.tex", &[], "line 1: missing closing \""),
            (
                "include \"a.tex\"",
                &[("a.tex", "x = 1\npbr(albedo=x)")],
                "a.tex line 2: included files hold only definitions, no pbr",
            ),
            (
                "include \"a.tex\"",
                &[("a.tex", "seed = 4")],
                "a.tex line 1: included files hold only definitions, no seed",
            ),
            // The line that is not finished is named, not the first one after it.
            (
                "a = 1\nseed =\ninclude \"a.tex\"",
                &[("a.tex", "b = 2")],
                "line 3: the definition before include is incomplete",
            ),
            (
                "a = noise(3\n\ninclude \"a.tex\" pbr(albedo=a)",
                &[("a.tex", "b = 2")],
                "line 3: the definition before include is incomplete",
            ),
            (
                "fn f(a) { include \"a.tex\" return a }",
                &[("a.tex", "b = 2")],
                "line 1: the definition before include is incomplete",
            ),
            (
                "include \"a.tex\"\npbr(albedo=b)",
                &[("a.tex", "b = 1 +\n\n// more")],
                "a.tex line 1: the last definition of this file is incomplete",
            ),
            (
                "include \"a.tex\"\npbr(albedo=b)",
                &[("a.tex", "b = 1\nfn f(a) {\n return a")],
                "a.tex line 3: the last definition of this file is incomplete",
            ),
            (
                "a = 1 include // lines\n\n\"a.tex\" pbr(albedo=b)",
                &[("a.tex", "b = 1")],
                "line 1: put include and its path on one line",
            ),
            (
                "include \"1.tex\"",
                LOOP,
                "8.tex line 1: includes are nested more than 8",
            ),
        ] {
            let error = fail(program, shelf);
            assert!(error.starts_with(message), "{error}");
        }
        let long: &'static str = "a = 1 // long enough\n".repeat(3500).leak();
        let shelf: &'static [(&str, &str)] = Box::leak(Box::new([("long.tex", long)]));
        assert!(fail("include \"long.tex\"", shelf).contains("exceed 64 KiB"));
        assert!(fail(long, &[]).contains("exceeds 64 KiB"));
    }
    #[test]
    fn files_are_read_once_and_not_for_a_program_that_is_too_long() {
        /// Counts how often the content of a file is read.
        struct Counter(std::cell::Cell<usize>);
        impl Files for Counter {
            fn load(&self, _: &str, path: &str, known: &dyn Fn(&str) -> bool) -> Result<Loaded> {
                if known(path) {
                    return Ok((path.to_owned(), None));
                }
                self.0.set(self.0.get() + 1);
                Ok((path.to_owned(), Some(b"b = 1".to_vec())))
            }
        }
        let reads = |line: &str, count: usize| {
            let files = Counter(0.into());
            let source = Source::link(&line.repeat(count), &files);
            (source.map(|source| source.text), files.0.get())
        };
        let joined = "// From a.tex:\nb = 1\n".to_string();
        assert_eq!(reads("include \"a.tex\"\n", 1000), (Ok(joined), 1));
        let joined = "image(\"inputs/a.png\")\n".repeat(1000);
        assert_eq!(reads("image(\"a.png\")\n", 1000), (Ok(joined), 1));
        let error = Err("source exceeds 64 KiB".to_string());
        assert_eq!(reads("image(\"a.png\")\n", 5000), (error, 0));
        // The names that the images get are longer.
        let (joined, _) = reads("image(\"a.png\")\n", 4000);
        assert!(joined.unwrap_err().ends_with("images are in inputs/"));
    }
}
