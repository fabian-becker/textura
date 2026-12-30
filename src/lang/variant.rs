//! Variants of a program: its text with another seed or other constants, given from outside.
use super::{Parser, Result, Value, rgb};
use crate::{
    graph::{Id, Op},
    source::{Files, Place, Source, number, tokens},
};
use std::ops::Range;

#[derive(Default)]
pub struct Overrides {
    pub seed: Option<u32>,
    /// Names of constants and their new values.
    pub set: Vec<(String, String)>,
}

/// `src` with the values of `overrides` in place of its own. Everything else keeps its bytes and
/// its line, so the result is an ordinary program that needs no overrides any more.
pub fn variant(src: &str, overrides: &Overrides, files: &dyn Files) -> Result<String> {
    let words = words(src);
    let span = |first: usize, count: usize| {
        let (at, last) = words[first + count - 1];
        words[first].0..at + last.len()
    };
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    if let Some(seed) = overrides.seed {
        edits.push(match definition(&words, "seed") {
            Some(value) => (span(value, 1), seed.to_string()),
            None => {
                let start = words.first().map_or(0, |word| word.0);
                (start..start, format!("seed = {seed} "))
            }
        });
    }
    if !overrides.set.is_empty() {
        let source = Source::link(src, files)?;
        let mut parser = Parser::new(&source)?;
        // An error matters only if it hides a name. Another value may be what repairs it.
        let result = parser.definitions();
        let place = parser.place();
        let result = result.map_err(|e| format!("{}: {e}", source.describe(place)));
        for (i, (name, value)) in overrides.set.iter().enumerate() {
            let fail = |why: &str| Err(format!("cannot set '{name}': {why}"));
            if overrides.set[..i].iter().any(|(other, _)| other == name) {
                return fail("it is given twice");
            }
            if name == "seed" {
                return fail("the seed has an option of its own, seed");
            }
            let Some(value) = literal(value) else {
                return fail(&format!(
                    "{value:?} is neither a number such as 0.5 or -2 nor a color \"#RRGGBB\""
                ));
            };
            let Some(tokens) = parser.spans.get(name.as_str()) else {
                result.clone()?;
                return fail(if parser.is_local(name) {
                    "it exists only inside a function"
                } else {
                    "the program does not define it"
                });
            };
            let line = parser.tokens[tokens.start].1;
            let place = source.describe(Place { line, call: None });
            if source.is_included(line) {
                return fail(&format!(
                    "{place} defines it, and only constants of the program itself can be set; \
                     an exported material.tex contains its includes"
                ));
            }
            if !parser.is_constant(parser.names[name.as_str()].1) {
                return fail(&format!("its value on {place} is not a constant"));
            }
            // The parser has read this definition, so it is there. A constant names no files,
            // so it has the same tokens before and after linking.
            let first = definition(&words, name).unwrap();
            edits.push((span(first, tokens.len()), value));
        }
    }
    edits.sort_by_key(|(range, _)| range.start);
    let mut text = src.to_owned();
    for (range, mut value) in edits.into_iter().rev() {
        // Later lines keep their numbers.
        value.extend(src[range.clone()].chars().filter(|c| "\r\n".contains(*c)));
        text.replace_range(range, &value);
    }
    Ok(text)
}
/// All tokens with their offsets in `src`. Skips what is not a token: compiling reports it.
fn words(src: &str) -> Vec<(usize, &str)> {
    let mut start = 0;
    let mut words = Vec::new();
    for line in src.split_inclusive('\n') {
        let found = tokens(line).map_while(Result::ok);
        words.extend(found.map(|(at, word)| (start + at, word)));
        start += line.len();
    }
    words
}
/// Index of the first word of the value that `name` has outside of functions and calls.
fn definition(words: &[(usize, &str)], name: &str) -> Option<usize> {
    let mut open = 0;
    let found = words.windows(3).position(|words| {
        match words[0].1 {
            "(" | "{" => open += 1,
            ")" | "}" => open -= 1,
            _ => {}
        }
        open == 0 && words[0].1 == name && words[1].1 == "="
    });
    found.map(|i| i + 2)
}
/// A number or color as it is written in a program. The quotes of a color are optional.
fn literal(text: &str) -> Option<String> {
    let quoted = text.strip_prefix('"').and_then(|t| t.strip_suffix('"'));
    let color = quoted.unwrap_or(text);
    if rgb(color).is_some() {
        return Some(format!("\"{color}\""));
    }
    let digits = text.strip_prefix('-').unwrap_or(text);
    let plain = digits.starts_with(|c: char| c.is_ascii_digit()) && number(digits) == digits.len();
    let finite = digits.parse::<f32>().is_ok_and(f32::is_finite);
    (plain && finite).then(|| text.to_owned())
}

impl Parser<'_> {
    /// Whether a function has a parameter or variable of this name.
    fn is_local(&self, name: &str) -> bool {
        self.functions.values().any(|function| {
            // Unlike a definition, an option of a call follows a parenthesis or comma.
            let mut body = self.tokens[function.body.start - 1..function.body.end].windows(3);
            function.params.contains(&name)
                || body.any(|t| t[1].0 == name && t[2].0 == "=" && !matches!(t[0].0, "(" | ","))
        })
    }
    /// Whether a value is a number, a color or math on them.
    fn is_constant(&self, value: Value) -> bool {
        let Value::Field(id) = value else {
            return false;
        };
        let mut used = vec![false; id + 1];
        used[id] = true;
        (0..=id).rev().all(|i: Id| {
            let mut op = self.nodes[i];
            if used[i] {
                op.each_input(|a| used[*a] = true);
            }
            let math = matches!(
                op,
                Op::Number(_)
                    | Op::Color(_)
                    | Op::Binary(..)
                    | Op::Mix(..)
                    | Op::Clamp(_)
                    | Op::Abs(_)
                    | Op::Min(..)
                    | Op::Max(..)
                    | Op::Map(..)
                    | Op::Zip(..)
            );
            math || !used[i]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::compile;

    fn change(src: &str, seed: Option<u32>, set: &[(&str, &str)]) -> Result<String> {
        let set = set
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()));
        let set = set.collect();
        variant(src, &Overrides { seed, set }, &())
    }

    #[test]
    fn values_are_replaced_and_everything_else_stays() {
        let src = "// n = 1\r\nfn f(n) { k = n return k }\r\nn = (2 + // two\r\n  3) k = -0.5 seed = 4\r\n\
             c = \"#102030\" * 0.5\r\nh = scatter(noise(n), 5, seed=1)\r\npbr(albedo=c, height=h * f(k))";
        assert_eq!(change(src, None, &[]).unwrap(), src);
        let set = [("k", "2."), ("c", "#A04C34"), ("n", "-7")];
        let expected = "// n = 1\r\nfn f(n) { k = n return k }\r\nn = -7\r\n k = 2. seed = 9\r\n\
             c = \"#A04C34\"\r\nh = scatter(noise(n), 5, seed=1)\r\npbr(albedo=c, height=h * f(k))";
        assert_eq!(change(src, Some(9), &set).unwrap(), expected);
        // The order does not matter, and a color may have its quotes.
        let set = [("n", "-7"), ("c", "\"#A04C34\""), ("k", "2.")];
        assert_eq!(change(src, Some(9), &set).unwrap(), expected);
    }
    #[test]
    fn a_seed_is_added_before_the_first_definition() {
        let src = "// note\n\nh = scatter(1, 5, seed=1)\npbr(albedo=h)";
        let text = change(src, Some(u32::MAX), &[]).unwrap();
        assert_eq!(text, src.replace("h = ", "seed = 4294967295 h = "));
        assert_eq!(compile(&text, &()).unwrap().seed, u32::MAX);
        assert_eq!(
            change("pbr(albedo=1)", Some(0), &[]).unwrap(),
            "seed = 0 pbr(albedo=1)"
        );
        for src in [
            "",
            "// h",
            "seed",
            "seed =",
            "seed = \"",
            "\"",
            ") seed = 1",
        ] {
            assert!(
                compile(&change(src, Some(1), &[]).unwrap(), &()).is_err(),
                "{src}"
            );
        }
    }
    #[test]
    fn only_constants_of_the_program_can_be_set() {
        let src = "a = 2\nb = a * pi\nh = noise(3)\ns = surface(albedo=1)\n\
             fn f(p) {\n  q = scatter(p, 3, size=1)\n  return q }\nu = h.x_\npbr(albedo=h)";
        let valid = src.replace("u = h.x_\n", "");
        for (name, message) in [
            ("h", "cannot set 'h': its value on line 3 is not a constant"),
            ("s", "cannot set 's': its value on line 4 is not a constant"),
            ("p", "cannot set 'p': it exists only inside a function"),
            ("q", "cannot set 'q': it exists only inside a function"),
            ("f", "cannot set 'f': the program does not define it"),
            ("size", "cannot set 'size': the program does not define it"),
            (
                "albedo",
                "cannot set 'albedo': the program does not define it",
            ),
            ("", "cannot set '': the program does not define it"),
            (
                "seed",
                "cannot set 'seed': the seed has an option of its own, seed",
            ),
        ] {
            assert_eq!(change(&valid, None, &[(name, "1")]).unwrap_err(), message);
        }
        assert!(change(&valid, None, &[("a", "1"), ("b", "1")]).is_ok());
        let twice = change(&valid, None, &[("a", "1"), ("b", "1"), ("a", "1")]);
        assert_eq!(twice.unwrap_err(), "cannot set 'a': it is given twice");
        // An error in the program is reported if the name may come after it.
        assert!(change(src, None, &[("a", "1")]).is_ok());
        assert!(
            change(src, None, &[("z", "1")])
                .unwrap_err()
                .starts_with("line 8: no '.x_'")
        );
    }
    #[test]
    fn values_are_single_literals() {
        for value in [
            "0",
            "12",
            "0.5",
            "1.",
            "-3",
            "-0.25",
            "#a04C34",
            "\"#a04c34\"",
        ] {
            let text = change("a = 1 pbr(albedo=a)", None, &[("a", value)]).unwrap();
            assert!(compile(&text, &()).is_ok(), "{text}");
        }
        let huge = "9".repeat(50);
        for value in [
            "",
            "-",
            "--1",
            "- 1",
            "+1",
            ".5",
            "1e3",
            "1..2",
            "1.2.3",
            "1 b = 2",
            "1\nb = 2",
            "1+1",
            "1 // x",
            "1//",
            "(1)",
            "pi",
            "nan",
            "inf",
            "a",
            "#fff",
            "#a04c3g",
            "a04c34",
            "\"1\"",
            "\"#a04c34",
            "\"\"#a04c34\"\"",
            "#a04c34\" b = \"#a04c34",
            "\"rust\"",
            "é",
            "-é",
            &huge,
        ] {
            let error = change("a = 1 pbr(albedo=a)", None, &[("a", value)]).unwrap_err();
            assert!(
                error.contains("is neither a number such as"),
                "{value}: {error}"
            );
        }
    }
    #[test]
    fn new_values_are_checked_where_they_are_used() {
        let src = "n = (4 +\n 1)\nk = 2\nm = 1 / k\npbr(albedo=noise(n),\n  height=m)";
        let error = |set: &[(&str, &str)]| {
            let text = change(src, None, set).unwrap();
            compile(&text, &()).err().unwrap_or_default()
        };
        assert_eq!(error(&[("n", "0")]), "line 5: expected integer in 1..4096");
        assert_eq!(
            error(&[("n", "#ffffff")]),
            "line 5: expected a numeric constant"
        );
        assert_eq!(error(&[("k", "0")]), "line 4: division by zero");
        // What uses the old value is gone as well.
        assert_eq!(error(&[("k", "0"), ("m", "1")]), "");
        assert_eq!(
            change("a = 1 / 0 pbr(albedo=a)", None, &[("a", "1")]).unwrap_err(),
            "line 1: division by zero"
        );
    }
}
