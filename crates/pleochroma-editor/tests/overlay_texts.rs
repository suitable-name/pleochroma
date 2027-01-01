//! The legend and the note of the Optical Diagnostics overlay state no rule of an
//! earlier figure model.

/// The sources that hold the legend of an exported overlay and the note beside it.
const SOURCES: [(&str, &str); 2] = [
    (
        "optical_view/export.rs",
        include_str!("../src/optical_view/export.rs"),
    ),
    (
        "optical_view/text.rs",
        include_str!("../src/optical_view/text.rs"),
    ),
];

/// Fails when one of the two sources states a bounce limit of ten or calls the class shares
/// counts of hit rays.
#[test]
fn the_editor_crate_has_no_ten_bounce_text() {
    for (name, source) in SOURCES {
        for needle in [
            concat!("ten-", "bounce"),
            concat!("hit rays, ", "not radiance"),
        ] {
            assert!(
                !source.to_lowercase().contains(needle),
                "{name} states {needle:?}"
            );
        }
    }
}
