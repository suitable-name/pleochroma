//! The names of the color spaces.

use pleochroma_cut_test_support::app_source::production_sources;

/// The names of the color spaces belong to `ColorSpace`; the app writes none of its own in Rust.
/// The workspace crates are held to the same in `pleochroma-rules`.
#[test]
fn the_names_of_the_color_spaces_stand_in_one_file() {
    let shipped = production_sources();
    assert!(!shipped.is_empty());
    let copies: Vec<String> = shipped
        .iter()
        .filter(|file| {
            file.literals()
                .iter()
                .any(|literal| literal.text == "Display P3")
        })
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(copies, [] as [String; 0]);
}
