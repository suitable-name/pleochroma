//! The desktop's hint of the As Lit backdrop and the comments and labels of the figure
//! files, a part of `manual_figures.rs`.

use pleochroma_cut_test_support::markdown::{flat, glossary_entry};

use super::{CHAPTER, GLOSSARY, LIGHTING_TAB, POPOVER, list_entry};

/// The hint of the As Lit segment as the source writes it: what stands between the segment's
/// name and its `enabled` line, so no comment and no other hint of the tab can answer for it.
fn as_lit_hint() -> &'static str {
    let (_, segment) = LIGHTING_TAB
        .split_once("text: \"As Lit\";")
        .expect("the As Lit segment");
    let (hint, _) = segment.split_once("enabled:").expect("its enabled line");
    hint
}

/// The As Lit hint says what the manual and the glossary say of the Grading tray.
///
/// Fails when the hint measures the tray's ground from the girdle or names another program,
/// and when the Backdrop entry or the glossary no longer says where the tray is.
#[test]
fn the_as_lit_hint_says_what_the_manual_says() {
    let hint = as_lit_hint();
    let wanted = "The lighting's own ground. For the Grading tray that is no light\\n\
                  from behind the stone: windows look black.";
    assert!(hint.contains(wanted), "{hint}");
    assert!(!hint.contains(concat!("Gem", "Ray")), "{hint}");
    assert!(!LIGHTING_TAB.contains(concat!("below ", "the girdle")));
    let entry = list_entry(CHAPTER, "- **Backdrop** (Lighting tab");
    assert!(entry.contains("stays behind the stone"), "{entry}");
    let term = glossary_entry(GLOSSARY, "Backdrop").expect("the Backdrop term");
    assert!(term.contains("no light from behind the stone"), "{term}");
}

/// No desktop figure file measures the zones from the girdle, comments included.
///
/// Fails on "girdle plane" or "overhead" anywhere in the view card, the measurement popover
/// or the compare strip, and when the popover's drawing no longer labels its plane.
#[test]
fn no_figure_text_measures_the_zones_from_the_girdle_plane() {
    let card = include_str!("../../ui/components/gem_viewport/live_figures.slint");
    let strip = include_str!("../../ui/components/compare_metrics_strip.slint");
    for (name, text) in [("card", card), ("popover", POPOVER), ("strip", strip)] {
        let text = flat(text);
        for stale in [concat!("girdle ", "plane"), concat!("over", "head")] {
            assert!(!text.contains(stale), "the {name} says {stale:?}");
        }
    }
    // The control, without comments: the drawing's label and the zones' row name the plane.
    let code: Vec<&str> = POPOVER
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    let code = code.join("\n");
    assert!(code.contains("text: \"plane across your line of sight (0\\u{b0})\""));
    assert!(code.contains("heights above the plane across your line of sight."));
}
