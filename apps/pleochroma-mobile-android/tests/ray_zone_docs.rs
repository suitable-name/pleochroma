//! The Android Render page and README say that a color-zoned stone shows its
//! zones under Ray-Traced, traced on the CPU, and no longer say the engine leaves zones out.

/// `text` with every run of white space collapsed to one space, so a sentence wrapped over
/// lines reads as one.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

const CONTROLS: &str = include_str!("../ui/design/render/render_controls.slint");
const README: &str = include_str!("../README.md");

#[test]
fn the_ray_traced_note_no_longer_leaves_zones_out() {
    let controls = flat(CONTROLS);
    assert!(controls.contains("haze or rounding"));
    assert!(!controls.contains("zones or rounding"));
}

#[test]
fn the_readme_says_a_zoned_stone_is_traced_on_the_cpu() {
    assert!(flat(README).contains("Under Ray-Traced it is traced on the CPU"));
}
