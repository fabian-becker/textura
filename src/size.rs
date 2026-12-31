//! Resolutions that maps can have.

/// Pixels of a map side, as accepted from the CLI and the MCP tools.
pub const MIN_SIZE: usize = 16;
pub const MAX_SIZE: usize = 4096;
/// Longer side of a map as a multiple of the shorter one.
const MAX_ASPECT: usize = 16;
/// Resolution used when the caller does not pass one. The MCP schema descriptions in
/// `mcp.rs` name these numbers, so keep the two in step.
pub const DEFAULT_SIZE: usize = 256;
/// The same for the final maps of the MCP server.
pub const DEFAULT_EXPORT_SIZE: usize = 2048;

/// Resolution of a map in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: usize,
    pub height: usize,
}
impl Size {
    /// Square, unless there is a height.
    pub fn new(width: usize, height: Option<usize>) -> Result<Self, String> {
        let height = height.unwrap_or(width);
        let allowed = MIN_SIZE..=MAX_SIZE;
        if !allowed.contains(&width) || !allowed.contains(&height) {
            return Err(format!("expected size {MIN_SIZE}..{MAX_SIZE}"));
        }
        if width.max(height) > MAX_ASPECT * width.min(height) {
            return Err(format!(
                "{width}x{height} is too narrow: one side can be {MAX_ASPECT} times the other"
            ));
        }
        Ok(Self { width, height })
    }
}
impl std::str::FromStr for Size {
    type Err = String;
    /// `512`, or `1024x512` with the width first.
    fn from_str(text: &str) -> Result<Self, String> {
        let number = |text: &str| {
            let number = text.parse().ok();
            number.ok_or_else(|| format!("expected --size {MIN_SIZE}..{MAX_SIZE} or 1024x512"))
        };
        match text.split_once('x') {
            Some((width, height)) => Self::new(number(width)?, Some(number(height)?)),
            None => Self::new(number(text)?, None),
        }
    }
}
impl std::fmt::Display for Size {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}
