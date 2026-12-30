//! Compile to a flat, topologically ordered graph. No host code or I/O in the language.
mod builtins;
mod nodes;
mod surface;
mod variant;

use crate::{
    graph::{Alpha, Id, Op, Part, Program, Scatter},
    image::Image,
    source::{Asset, Files, Place, Source, tokens},
};
use std::{collections::HashMap, ops::Range, sync::Arc};
use surface::{NO_EMISSION, OPAQUE, Surface};
pub use variant::{Overrides, variant};

type Result<T> = std::result::Result<T, String>;
/// Parentheses, layers and function calls within each other.
const MAX_DEPTH: u8 = 100;
/// Tokens read again for all function calls together. Calls that add no nodes are cheap, but
/// functions that call others twice double their number with each level.
const MAX_REPLAY: usize = 200_000;

#[derive(Clone, Copy)]
enum Value {
    Field(Id),
    Surface(Surface),
}
/// A function is kept as tokens and read again with other arguments on each call.
struct Function<'a> {
    params: Vec<&'a str>,
    body: Range<usize>,
    /// How many names were defined before. The body sees these and no later ones, so
    /// functions cannot call themselves.
    seen: usize,
}
/// A function call that is being expanded.
struct Call<'a> {
    names: HashMap<&'a str, Value>,
    seen: usize,
    line: usize,
}
struct Parser<'a> {
    tokens: Vec<(&'a str, usize)>,
    pos: usize,
    /// Each global with the number of names defined before it.
    names: HashMap<&'a str, (usize, Value)>,
    /// The tokens of the value of each global.
    spans: HashMap<&'a str, Range<usize>>,
    functions: HashMap<&'a str, Function<'a>>,
    defined: usize,
    calls: Vec<Call<'a>>,
    replayed: usize,
    nodes: Vec<Op>,
    uvs: Vec<Option<Id>>,
    places: Vec<Place>,
    colors: Vec<bool>,
    /// Result of the nodes that are math on constants, so that it can be a count or a setting.
    /// The graph keeps the math itself, so only a map that needs it asks for a finite result.
    constants: Vec<Option<f32>>,
    scatters: Vec<Scatter>,
    /// Cover of all scatter nodes so far.
    cover: f32,
    assets: &'a [Asset],
    images: Vec<Arc<Image>>,
    /// Asset and blending of each image.
    loaded: Vec<(usize, Option<f32>)>,
}

pub fn compile(src: &str, files: &dyn Files) -> Result<Program> {
    let source = Source::link(src, files)?;
    let mut p = Parser::new(&source)?;
    let result = p.program();
    let place = p.place();
    match result {
        Ok(program) => Ok(Program { source, ..program }),
        Err(message) => Err(format!("{}: {message}", source.describe(place))),
    }
}
/// The parts of a color such as #ff8000, without its quotes.
fn rgb(text: &str) -> Option<[f32; 3]> {
    let hex = text
        .strip_prefix('#')
        .filter(|v| v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let part = |i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap() as f32 / 255.0;
    Some([0, 2, 4].map(part))
}

impl<'a> Parser<'a> {
    fn new(source: &'a Source) -> Result<Self> {
        let mut words = Vec::new();
        for (i, line) in source.text.lines().enumerate() {
            for token in tokens(line) {
                let place = Place {
                    line: i + 1,
                    call: None,
                };
                let (_, word) = token.map_err(|e| format!("{}: {e}", source.describe(place)))?;
                words.push((word, i + 1));
            }
        }
        words.push(("", source.text.lines().count().max(1)));
        Ok(Parser {
            tokens: words,
            pos: 0,
            names: HashMap::new(),
            spans: HashMap::new(),
            functions: HashMap::new(),
            defined: 0,
            calls: vec![],
            replayed: 0,
            nodes: vec![],
            uvs: vec![],
            places: vec![],
            colors: vec![],
            constants: vec![],
            scatters: vec![],
            cover: 0.0,
            assets: &source.assets,
            images: vec![],
            loaded: vec![],
        })
    }
    fn peek(&self) -> &'a str {
        self.tokens[self.pos].0
    }
    fn next(&self) -> &'a str {
        self.tokens.get(self.pos + 1).map_or("", |t| t.0)
    }
    /// Line of the token read last.
    fn line(&self) -> usize {
        self.tokens[self.pos.saturating_sub(1)].1
    }
    fn place(&self) -> Place {
        Place {
            line: self.line(),
            call: self.calls.first().map(|call| call.line),
        }
    }
    fn take(&mut self) -> Result<&'a str> {
        let t = self.peek();
        if t.is_empty() {
            return Err("unexpected end of program".into());
        }
        self.pos += 1;
        Ok(t)
    }
    fn eat(&mut self, t: &str) -> bool {
        if self.peek() != t {
            return false;
        }
        self.pos += 1;
        true
    }
    fn expect(&mut self, t: &str) -> Result<()> {
        let got = self.take()?;
        if got == t {
            Ok(())
        } else {
            Err(format!("expected '{t}', got '{got}'"))
        }
    }
    /// After an argument: true at a comma, false at the closing parenthesis.
    fn another(&mut self) -> Result<bool> {
        if self.eat(")") {
            return Ok(false);
        }
        self.expect(",").map(|()| true)
    }
    /// Everything up to the final `pbr`. Returns the seed, if there is one.
    fn definitions(&mut self) -> Result<Option<u32>> {
        let mut seed = None;
        while !self.eat("pbr") {
            match (self.peek(), self.next()) {
                ("", _) => return Err("missing final pbr(...)".into()),
                ("seed", "=") if seed.is_none() => {
                    self.pos += 2;
                    let n = self.take()?.parse();
                    seed = Some(n.map_err(|_| "seed must be an unsigned 32-bit integer")?);
                }
                ("fn", next) if next != "=" => self.function()?,
                _ => self.assignment(0)?,
            }
        }
        Ok(seed)
    }
    fn program(&mut self) -> Result<Program> {
        let seed = self.definitions()?;
        self.expect("(")?;
        let (surface, finish) = self.channels(true, 0)?;
        if !self.peek().is_empty() {
            return Err("unexpected content after pbr(...)".into());
        }
        let strength = finish.strength.unwrap_or(0.01);
        if !(0.0..=1.0).contains(&strength) {
            return Err("strength must be 0..1".into());
        }
        let Surface {
            albedo,
            height,
            roughness,
            metallic,
            emission,
            opacity,
        } = surface;
        if finish.emission_strength.is_some() && emission.is_none() {
            return Err("emission_strength needs an emission=... channel".into());
        }
        if finish.cutout.is_some() && opacity.is_none() {
            return Err("cutout needs an opacity=... channel".into());
        }
        Ok(Program {
            nodes: std::mem::take(&mut self.nodes),
            uvs: std::mem::take(&mut self.uvs),
            places: std::mem::take(&mut self.places),
            source: Source::default(),
            scatters: std::mem::take(&mut self.scatters),
            images: std::mem::take(&mut self.images),
            seed: seed.unwrap_or(0),
            albedo,
            height,
            roughness,
            metallic,
            strength,
            ao: finish.ao,
            emission: emission.map(|color| (color, finish.emission_strength.unwrap_or(1.0))),
            opacity: opacity.map(|mask| (mask, finish.cutout.map_or(Alpha::Blend, Alpha::Cutout))),
            preview_tint: finish.preview_tint,
        })
    }
    /// A name that can be given to a variable, function or parameter.
    fn name(&mut self) -> Result<&'a str> {
        let name = self.take()?;
        if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            || matches!(name, "seed" | "surface" | "layer")
        {
            return Err(format!("'{name}' cannot be a name"));
        }
        Ok(name)
    }
    /// `name = value`, in the function call being read or else in the program.
    fn assignment(&mut self, depth: u8) -> Result<()> {
        let name = self.name()?;
        let taken = match self.calls.last() {
            Some(call) => call.names.contains_key(name),
            None => self.names.contains_key(name),
        };
        if taken {
            return Err(format!(
                "'{name}' is already defined; every name is set once"
            ));
        }
        self.expect("=")?;
        let start = self.pos;
        let value = self.value(0, depth)?;
        if let Some(call) = self.calls.last_mut() {
            call.names.insert(name, value);
        } else {
            self.names.insert(name, (self.defined, value));
            self.spans.insert(name, start..self.pos);
            self.defined += 1;
        }
        Ok(())
    }
    /// `fn name(a, b) { c = ... return ... }`. The body is only checked for its end here.
    fn function(&mut self) -> Result<()> {
        self.expect("fn")?;
        let name = self.name()?;
        if matches!(name, "scatter" | "image" | "preset" | "pbr" | "return") {
            return Err(format!("'{name}' cannot be a function"));
        }
        self.expect("(")?;
        let mut params = Vec::new();
        let mut more = !self.eat(")");
        while more {
            let param = self.name()?;
            if params.contains(&param) {
                return Err(format!("duplicate parameter '{param}'"));
            }
            params.push(param);
            more = self.another()?;
        }
        self.expect("{")?;
        let start = self.pos;
        let mut returns = false;
        while !self.eat("}") {
            match self.take() {
                Ok("return") => returns = true,
                Ok("{") | Err(_) => {
                    self.pos = start;
                    return Err(format!("fn {name} has no closing '}}'"));
                }
                Ok(_) => {}
            }
        }
        if !returns {
            return Err(format!("fn {name} needs a final 'return value'"));
        }
        let function = Function {
            params,
            body: start..self.pos,
            seen: self.defined,
        };
        if self.functions.insert(name, function).is_some() {
            return Err(format!("duplicate function '{name}'"));
        }
        self.defined += 1;
        Ok(())
    }
    /// Read the body of a function with its parameters standing for `args`.
    fn expand(&mut self, name: &str, args: &[Value], line: usize, depth: u8) -> Result<Value> {
        let Function { params, body, seen } = &self.functions[name];
        if params.len() != args.len() {
            return Err(format!(
                "{name}({}) takes {} arguments, not {}",
                params.join(", "),
                params.len(),
                args.len()
            ));
        }
        self.replayed += body.len();
        if self.replayed > MAX_REPLAY {
            return Err("these function calls expand to too much code".into());
        }
        let call = Call {
            names: params.iter().copied().zip(args.iter().copied()).collect(),
            seen: *seen,
            line,
        };
        let back = std::mem::replace(&mut self.pos, body.start);
        // An error leaves the call in place, so that its message can name the caller.
        self.calls.push(call);
        while !self.eat("return") {
            self.assignment(depth + 1)?;
        }
        let value = self.value(0, depth + 1)?;
        self.expect("}")?;
        self.calls.pop();
        self.pos = back;
        Ok(value)
    }
    /// Whether the code being read may use a global that has `before` names before it.
    fn sees(&self, before: usize) -> bool {
        self.calls.last().is_none_or(|call| before < call.seen)
    }
    fn lookup(&self, name: &str) -> Option<Value> {
        let local = self.calls.last().and_then(|call| call.names.get(name));
        let global = || {
            let (before, value) = self.names.get(name)?;
            self.sees(*before).then_some(value)
        };
        local.or_else(global).copied()
    }
    fn expr(&mut self, min: u8, depth: u8) -> Result<Id> {
        match self.value(min, depth)? {
            Value::Field(id) => Ok(id),
            Value::Surface(_) => {
                Err("expected a field, not a surface; name one channel, such as s.height".into())
            }
        }
    }
    /// A field or a surface. Operators bind to a field if they are at least as strong as `min`.
    fn value(&mut self, min: u8, depth: u8) -> Result<Value> {
        if depth > MAX_DEPTH {
            return Err("nested too deep; use more variables".into());
        }
        let mut value = self.primary(depth)?;
        // A channel of a surface can be a pattern, whose units have properties again.
        while self.eat(".") {
            value = Value::Field(self.part(value)?);
        }
        loop {
            let prec = match self.peek() {
                "+" | "-" => 1,
                "*" | "/" => 2,
                _ => break,
            };
            if prec < min {
                break;
            }
            let Value::Field(left) = value else {
                return Err("no math with surfaces; use layer(), or one channel".into());
            };
            let op = self.take()?.chars().next().unwrap();
            let right = self.expr(prec + 1, depth + 1)?;
            if op == '/' && matches!(self.nodes[right], Op::Number(0.0)) {
                return Err("division by zero".into());
            }
            value = Value::Field(self.push(Op::Binary(op, left, right))?);
        }
        Ok(value)
    }
    fn primary(&mut self, depth: u8) -> Result<Value> {
        let t = self.take()?;
        let line = self.line();
        let field = match t {
            "(" => {
                let value = self.value(0, depth + 1)?;
                self.expect(")")?;
                return Ok(value);
            }
            "-" => {
                let a = self.expr(3, depth + 1)?;
                if let Op::Number(n) = self.nodes[a] {
                    self.push(Op::Number(-n))?
                } else {
                    let zero = self.push(Op::Number(0.0))?;
                    self.push(Op::Binary('-', zero, a))?
                }
            }
            "surface" => {
                self.expect("(")?;
                return Ok(Value::Surface(self.channels(false, depth)?.0));
            }
            "layer" => {
                self.expect("(")?;
                return Ok(Value::Surface(self.layer(depth)?));
            }
            "preset" if self.eat("(") => {
                let name = self.take()?;
                self.expect(")")?;
                return Ok(Value::Surface(self.preset(name)?));
            }
            "scatter" if self.eat("(") => self.scatter(depth)?,
            "image" if self.eat("(") => self.image(depth)?,
            _ if t.starts_with('"') => {
                let color = rgb(t.trim_matches('"')).ok_or("expected color \"#RRGGBB\"")?;
                self.push(Op::Color(color))?
            }
            _ if t.as_bytes()[0].is_ascii_digit() => {
                let n = t.parse::<f32>().ok().filter(|x| x.is_finite());
                self.push(Op::Number(n.ok_or("invalid number")?))?
            }
            _ if self.eat("(") => {
                let mut args = vec![];
                let mut more = !self.eat(")");
                while more {
                    args.push(self.value(0, depth + 1)?);
                    more = self.another()?;
                }
                return match self.functions.get(t) {
                    Some(function) if self.sees(function.seen) => {
                        self.expand(t, &args, line, depth)
                    }
                    Some(_) => Err(format!(
                        "{t} cannot be called here: a function can use only what is defined before it"
                    )),
                    None => self.builtin(t, &args).map(Value::Field),
                };
            }
            _ => match self.lookup(t) {
                Some(value) => return Ok(value),
                None if t == "pi" => self.push(Op::Number(std::f32::consts::PI))?,
                None => return Err(format!("unknown variable or token '{t}'")),
            },
        };
        Ok(Value::Field(field))
    }
    /// What follows a dot: a channel of a surface, or a property of the unit of a pattern.
    fn part(&mut self, value: Value) -> Result<Id> {
        let name = self.take()?;
        let field = match value {
            // One property of a unit leads to the others.
            Value::Field(field) => match self.nodes[field] {
                Op::Unit(pattern, _) => pattern,
                _ => field,
            },
            Value::Surface(s) => {
                return match name {
                    "albedo" => Ok(s.albedo),
                    "height" => Ok(s.height),
                    "roughness" => Ok(s.roughness),
                    "metallic" => Ok(s.metallic),
                    "emission" => self.or_absent(s.emission, NO_EMISSION),
                    "opacity" => self.or_absent(s.opacity, OPAQUE),
                    _ => Err(format!("unknown surface channel '{name}'")),
                };
            }
        };
        let units = matches!(
            self.nodes[field],
            Op::Bricks(..)
                | Op::Grid(..)
                | Op::Hexagons(..)
                | Op::Herringbone(..)
                | Op::Cells(..)
                | Op::Scatter(_)
        );
        let rows = matches!(
            self.nodes[field],
            Op::Bricks(..) | Op::Grid(..) | Op::Hexagons(..) | Op::Scatter(_)
        );
        let part = match (self.nodes[field], name) {
            (_, "id") if units => Part::Id,
            (_, "x") if units => Part::X,
            (_, "y") if units => Part::Y,
            (_, "col") if rows => Part::Column,
            (_, "row") if rows => Part::Row,
            (Op::Image(_), "gray") => Part::Id,
            (Op::Cells(..), "distance") | (Op::Scatter(_), "mask") | (Op::Image(_), "alpha") => {
                Part::Extra
            }
            _ => {
                return Err(format!(
                    "no '.{name}' here: bricks, grid, hexagons, herringbone, voronoi and scatter \
                     have .id, .x and .y; all but herringbone and voronoi have .col and .row; \
                     voronoi also has .distance, scatter .mask; an image has .gray and .alpha"
                ));
            }
        };
        self.push(Op::Unit(field, part))
    }
}
