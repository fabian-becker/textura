//! Joins a program and the files it includes into one text that needs no other file, and
//! remembers where every line came from.

type Result<T> = std::result::Result<T, String>;

/// Longest program accepted, together with everything it includes.
pub const MAX_BYTES: usize = 64 * 1024;
/// Files that include files that include files.
const MAX_DEPTH: usize = 8;

/// The host's side of file access. The compiler itself does no I/O.
pub trait Files {
    /// The file that `path` means when it is written in file `from`, which is empty for the
    /// program itself. Returns a name that is the same for every path to that file, and its
    /// content, unless that name is `known`: a program may name a file any number of times.
    fn load(&self, from: &str, path: &str, known: &dyn Fn(&str) -> bool) -> Result<Loaded>;
}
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

#[derive(Default)]
pub struct Source {
    /// What an exported material consists of. The program unchanged if it includes nothing.
    pub text: String,
    /// Included files, and for each line of the text its file and line there. Index 0 is
    /// the program; no lines at all mean that nothing is included.
    files: Vec<String>,
    lines: Vec<(usize, usize)>,
}

/// Length of the number at the start of `s`. The dots of a range are not part of it.
fn number(s: &str) -> usize {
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
        if source.files.len() == 1 {
            // Keep the bytes of a program that stands alone, down to its line endings.
            source.text = program.to_owned();
            source.lines.clear();
        }
        if source.text.len() > MAX_BYTES {
            return Err("source exceeds 64 KiB".into());
        }
        Ok(source)
    }
    fn push(&mut self, text: &str, origin: (usize, usize)) {
        self.text.push_str(text);
        self.text.push('\n');
        self.lines.push(origin);
    }
    fn add(&mut self, text: &str, file: usize, depth: usize, files: &dyn Files) -> Result<()> {
        // Open parentheses and braces, and the last token with its line.
        let (mut open, mut body) = (0, 0);
        let (mut last, mut end) = ("", (file, 1));
        // The line of the word `include`, if that is the last token.
        let mut include = None;
        for (i, line) in text.lines().enumerate() {
            let here = (file, i + 1);
            // Where the part begins that is not copied yet, and the word `include` if it came
            // right before this token.
            let (mut rest, mut word) = (0, None);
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
                if let Some(before) = include
                    && before != here
                    && token.starts_with('"')
                {
                    return Err(self.error(before, "put include and its path on one line"));
                }
                if let Some(start) = word
                    && token.starts_with('"')
                {
                    // What is missing would otherwise be looked for in the other file.
                    if open != 0 || body != 0 || !can_end(last) {
                        let message = "the definition before include is incomplete";
                        return Err(self.error(here, message));
                    }
                    if !line[rest..start].trim().is_empty() {
                        self.push(&line[rest..start], here);
                    }
                    rest = at + token.len();
                    self.include(token.trim_matches('"'), here, depth, files)?;
                }
                if token != "include" || word.is_some() {
                    (last, end) = (token, here);
                }
                word = (token == "include").then_some(at);
                include = word.map(|_| here);
            }
            if rest == 0 || !line[rest..].trim().is_empty() {
                self.push(&line[rest..], here);
            }
        }
        if file > 0 && (open != 0 || body != 0 || !can_end(last)) {
            return Err(self.error(end, "the last definition of this file is incomplete"));
        }
        Ok(())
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
        /// Counts how often the content of its only file is read.
        struct Counter(std::cell::Cell<usize>);
        impl Files for Counter {
            fn load(&self, _: &str, _: &str, known: &dyn Fn(&str) -> bool) -> Result<Loaded> {
                let name = "a.tex".to_string();
                if known(&name) {
                    return Ok((name, None));
                }
                self.0.set(self.0.get() + 1);
                Ok((name, Some(b"b = 1".to_vec())))
            }
        }
        let reads = |count: usize| {
            let files = Counter(0.into());
            let program = "include \"a.tex\"\n".repeat(count);
            let source = Source::link(&program, &files);
            (source.map(|source| source.text), files.0.get())
        };
        let joined = "// From a.tex:\nb = 1\n".to_string();
        assert_eq!(reads(1000), (Ok(joined), 1));
        let error = Err("source exceeds 64 KiB".to_string());
        assert_eq!(reads(5000), (error, 0));
    }
}
