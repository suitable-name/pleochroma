//! The error of the operations that can fail.

use core::fmt;

/// Why an operation of the crate failed.
///
/// Shaping and drawing never fail: an invalid size or an empty text gives an empty run. Only
/// opening the compiled-in fonts and building font subsets can fail, and then only if a font
/// file is damaged, which the tests of the crate rule out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextError {
    /// A compiled-in font file could not be read.
    Font(String),
    /// The glyph subset could not be made.
    Subset(String),
    /// The font face for a web page could not be assembled.
    Face(String),
}

impl fmt::Display for TextError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Font(reason) => write!(formatter, "the font file cannot be read: {reason}"),
            Self::Subset(reason) => write!(formatter, "the font subset cannot be made: {reason}"),
            Self::Face(reason) => write!(formatter, "the font face cannot be built: {reason}"),
        }
    }
}

impl core::error::Error for TextError {}
