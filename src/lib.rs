//! Compiles small material programs to seeded, tileable PBR textures.
//!
//! The `textura` command and its MCP server use nothing but what is public here, and so can any
//! other frontend. [`compile`] turns a program into a [`Program`], and [`evaluate`] draws its
//! preview and writes its files:
//!
//! ```
//! use textura::{Options, Size, compile, evaluate};
//!
//! let program = compile("h = fbm(5, 6) pbr(albedo=h, height=h)", &())?;
//! let (preview, _) = evaluate(&program, Size::new(64, None)?, None, Options::default())?;
//! assert!(preview.starts_with(b"\x89PNG"));
//! # Ok::<(), String>(())
//! ```
//!
//! A program that includes files or names images needs a [`Folder`] to read them from, or another
//! implementation of [`Files`].
mod evaluate;
mod export;
mod files;
mod glb;
mod graph;
mod image;
mod lang;
mod preview;
mod render;
mod size;
mod source;

pub use evaluate::{evaluate, size_warning};
pub use export::{Options, Target};
pub use files::Folder;
pub use graph::Program;
pub use lang::{Overrides, compile, variant};
pub use size::{DEFAULT_EXPORT_SIZE, DEFAULT_SIZE, MAX_SIZE, MIN_SIZE, Size};
pub use source::{Files, Loaded, MAX_BYTES as MAX_SOURCE_BYTES};
