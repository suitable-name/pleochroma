//! The lines of `pleochroma-formats` that carry the forbidden spelling of "color".
//!
//! Each entry is one line of a file, its exact trimmed text; a line that occurs twice in a file
//! has two entries. All of them are the legacy British-spelled body color override key of the
//! design file (read for old files, never written) and the tests of that key: string literals
//! that must keep the old spelling to be the key. No `.md` file breaks the wording rule.
//!
//! The texts are built with `c!(before, after)` so that this file does not contain the
//! forbidden spelling itself.

use pleochroma_rules::{Allow, AllowFile, SPELLING, WORDING};

/// The forbidden spelling with a prefix and a suffix.
macro_rules! c {
    ($before:literal, $after:literal) => {
        concat!($before, "col", "our", $after)
    };
}

const REASON: &str = "Legacy file key of designs saved before the spelling change: read only, never written; the literal must keep the old spelling to be the key.";

const SCHEMA: &str = "src/native/schema.rs";
const BODY_TESTS: &str = "src/native/tests/body_color.rs";

const fn entry(path: &'static str, text: &'static str) -> Allow {
    Allow {
        path,
        rule: SPELLING,
        text,
        reason: REASON,
    }
}

const GREEK: &str = "The Greek-letter name of the middle ray of a biaxial crystal (a doc comment about the stored ray colors, or a test label for them); not a release status.";

const fn greek(path: &'static str) -> AllowFile {
    AllowFile {
        path,
        rule: WORDING,
        term: concat!("be", "ta"),
        reason: GREEK,
    }
}

/// The files whose doc comments or test labels name the middle ray of a biaxial crystal.
pub const FILES: &[AllowFile] = &[
    greek("src/native/custom_material.rs"),
    greek("src/native/schema.rs"),
    greek("src/native/tests/body_color.rs"),
    greek("src/native/tests/color_variant.rs"),
    greek("src/native/tests/f32_bits.rs"),
];

/// One entry per breach line.
pub const ALLOW: &[Allow] = &[
    entry(
        SCHEMA,
        concat!(
            "const LEGACY_BODY_CO",
            "LOUR_KEY: &str = \"body_",
            "col",
            "our",
            "_override\";"
        ),
    ),
    entry(
        SCHEMA,
        c!("#[serde(default, rename = \"body_", "_override\")]"),
    ),
    entry(
        BODY_TESTS,
        c!(
            "let old = sample_text_with_material_line(\"body_",
            "_override = [0.2, 0.4, 2.8]\");"
        ),
    ),
    entry(
        BODY_TESTS,
        c!("assert!(!saved.contains(\"body_", "\"), \"{saved}\");"),
    ),
    entry(
        BODY_TESTS,
        c!(
            "\"body_",
            "_override = [9.0, 9.0, 9.0]\\nbody_color_override = [0.2, 0.4, 2.8]\","
        ),
    ),
    entry(
        BODY_TESTS,
        c!("assert!(!saved.contains(\"body_", "\"), \"{saved}\");"),
    ),
    entry(
        BODY_TESTS,
        c!(
            "let odd = sample_text_with_material_line(\"body_",
            "_override = \\\"amber\\\"\");"
        ),
    ),
    entry(BODY_TESTS, c!(".get(\"body_", "_override\")")),
    entry(
        BODY_TESTS,
        c!("saved.contains(\"body_", "_override = \\\"amber\\\"\"),"),
    ),
];
