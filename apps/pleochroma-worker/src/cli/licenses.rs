//! The text `--licenses` prints: the license of the program, then the license of its font.
//!
//! Both texts are included from the one file each has in the workspace; nothing is copied into
//! this crate.

/// The license of the worker, included from the file where it lies.
const PROGRAM_LICENSE: &str = include_str!("../../LICENSE");

/// The text for standard output: the program's license, then the font's license under a heading
/// that names the font, its version and its source.
#[must_use]
pub fn licenses_text() -> String {
    format!(
        "pleochroma-worker {version}\n\n{program}\n\n\
         Font: {family} {font_version}, from https://github.com/notofonts/notofonts.github.io\n\
         The text drawn into pictures uses this font. Its license:\n\n{font}",
        version = env!("CARGO_PKG_VERSION"),
        program = PROGRAM_LICENSE.trim_end(),
        family = pleochroma_text::FAMILY,
        font_version = pleochroma_text::FONT_VERSION,
        font = pleochroma_text::LICENSE_TEXT,
    )
}

/// The first line of the program's own license, for the tests.
#[cfg(test)]
#[must_use]
pub fn program_license_first_line() -> &'static str {
    PROGRAM_LICENSE.lines().next().unwrap_or_default()
}
