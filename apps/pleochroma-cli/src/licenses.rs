//! The text `--licenses` prints: the license of the program, then the license of its font.
//!
//! The program's license is the file `LICENSE` of this package, a copy of the workspace license:
//! a packaged crate holds only its own folder, so the text cannot be included from the workspace
//! root. The font license is included by `pleochroma-text`, from its own package.

/// The MIT license of the program, included from the `LICENSE` file of this package.
const PROGRAM_LICENSE: &str = include_str!("../LICENSE");

/// The text for standard output: the program's license, then the font's license under a heading
/// that names the font, its version and its source.
pub fn text() -> String {
    format!(
        "pleochroma-cli {version}\n\n{program}\n\n\
         Font: {family} {font_version}, from https://github.com/notofonts/notofonts.github.io\n\
         The text drawn into pictures and onto sheets uses this font. Its license:\n\n{font}",
        version = env!("CARGO_PKG_VERSION"),
        program = PROGRAM_LICENSE.trim_end(),
        family = pleochroma_text::FAMILY,
        font_version = pleochroma_text::FONT_VERSION,
        font = pleochroma_text::LICENSE_TEXT,
    )
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::{PROGRAM_LICENSE, text};

    /// A license text with `\n` line ends and no blank end, as the program prints it.
    fn printed(license: &str) -> String {
        license.replace("\r\n", "\n").trim_end().to_owned()
    }

    /// The license is included from this package's own `LICENSE`, so the packaged crate
    /// compiles without the workspace around it.
    #[test]
    fn the_program_license_is_included_from_this_package() {
        let declaration = include_str!("licenses.rs")
            .lines()
            .find(|line| line.starts_with("const PROGRAM_LICENSE"))
            .expect("the declaration of the license text");
        assert_eq!(
            declaration.trim_end(),
            "const PROGRAM_LICENSE: &str = include_str!(\"../LICENSE\");"
        );
        let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("LICENSE");
        let own = fs::read_to_string(own).expect("the license file of this package");
        assert_eq!(printed(&own), printed(PROGRAM_LICENSE));
    }

    /// The copy in this package says what the workspace license says.
    #[test]
    fn the_program_license_is_the_workspace_license() {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../LICENSE");
        let workspace = fs::read_to_string(workspace).expect("the workspace license");
        assert_eq!(printed(PROGRAM_LICENSE), printed(&workspace));
    }

    /// The text holds the program's own license, the font name and the font license.
    #[test]
    fn the_licenses_text_holds_both_licenses() {
        let text = text();
        let first = PROGRAM_LICENSE.lines().next().expect("a first line");
        assert!(text.contains(first), "{text}");
        assert!(text.contains("Noto Sans 2.015"), "{text}");
        assert!(text.contains("SIL OPEN FONT LICENSE Version 1.1"), "{text}");
    }
}
