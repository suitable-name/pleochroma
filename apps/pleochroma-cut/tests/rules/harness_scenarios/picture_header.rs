//! The header of the harness's test pictures is written in one place.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::SourceText;

use super::sample;

/// Whether the code or a string of `source` writes the header of a Radiance picture.
fn holds_the_header(source: &SourceText) -> bool {
    source.code_and_strings().contains("RADIANCE")
}

#[test]
fn the_one_pixel_picture_is_written_once() {
    for (text, expected) in [
        ("fn f() { let b = b\"#?RADIANCE\\n\"; }", true),
        ("// #?RADIANCE", false),
        ("fn load_env_map() {}", false),
    ] {
        assert_eq!(holds_the_header(&sample(text)), expected, "{text}");
    }

    let mut files = sources("src", "rs");
    files.retain(|file| file.path().starts_with("src/harness_"));
    for folder in ["tests/ui_harness", "tests/ui_screens", "tests/tutorial_videos"] {
        files.extend(sources(folder, "rs"));
    }
    let holders: Vec<&str> = files
        .iter()
        .filter(|&file| holds_the_header(file))
        .map(SourceText::path)
        .collect();
    assert_eq!(holders, ["src/harness_effects/pictures.rs"]);
}
