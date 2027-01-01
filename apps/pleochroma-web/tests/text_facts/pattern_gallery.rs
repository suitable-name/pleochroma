//! What the browser's "Start From" gallery offers, asks and shows, read from its sources.

const PATTERN_GALLERY: &str = include_str!("../../ui/editor/color_pattern/gallery.slint");
const PATTERN_PUSH: &str = include_str!("../../src/editor/color_pattern/push.rs");
const PATTERN_CALLBACKS: &str = include_str!("../../src/editor/color_pattern/callbacks.rs");

/// The browser's gallery offers the delete cross by the same fact as the desktop's.
#[test]
fn the_browser_gallery_offers_the_cross_like_the_desktop() {
    let count = |source: &str, needle: &str| source.matches(needle).count();
    assert_eq!(count(PATTERN_GALLERY, "deletable: !tile.built_in;"), 1);
    assert_eq!(count(PATTERN_GALLERY, "deletable: true;"), 0);
    assert_eq!(count(PATTERN_GALLERY, "The x deletes the preset."), 0);
    assert_eq!(count(PATTERN_GALLERY, "built-in preset "), 1);
    assert_eq!(
        count(PATTERN_GALLERY, "The cross or the Delete key deletes the preset."),
        1
    );
    assert_eq!(count(PATTERN_PUSH, "built_in: entry.built_in,"), 1);
}

/// The delete question and the name field stand in a bar outside the scrolled content.
#[test]
fn the_browser_pins_the_same_bar() {
    for needle in [
        "foot := Rectangle {",
        "height: foot.y - 56px;",
        "root.content_h + 64px + foot.height",
        "property <length> presets_h: 26px + root.presets_rows_h + 8px;",
    ] {
        assert_eq!(PATTERN_GALLERY.matches(needle).count(), 1, "{needle}");
    }
    assert!(!PATTERN_GALLERY.contains("y: 26px + root.presets_rows_h + 4px"));
    let foot = PATTERN_GALLERY
        .find("foot := Rectangle {")
        .expect("the bar");
    for needle in [
        "if root.has_delete_prompt: HorizontalLayout",
        "if ColorPatternModel.preset_naming: HorizontalLayout",
    ] {
        let at = PATTERN_GALLERY.find(needle).expect(needle);
        assert!(at > foot, "{needle}");
    }
}

/// The sentence about a taken name, which both programs share, names a button the browser has.
#[test]
fn the_browser_asks_with_the_same_button() {
    let count = |source: &str, needle: &str| source.matches(needle).count();
    for (source, needle) in [
        (
            PATTERN_GALLERY,
            "ColorPatternModel.preset_replaces ? \"Replace\" : \"Save\"",
        ),
        (PATTERN_GALLERY, "ColorPatternModel.preset_name_edited()"),
        (PATTERN_PUSH, "set_preset_replaces("),
        (PATTERN_CALLBACKS, "on_preset_name_edited("),
    ] {
        assert_eq!(count(source, needle), 1, "{needle}");
    }
}

/// No preset is deleted in the browser without the answer to the question.
#[test]
fn the_browser_asks_before_it_deletes_a_preset() {
    let count = |source: &str, needle: &str| source.matches(needle).count();
    assert_eq!(count(PATTERN_CALLBACKS, "DeletePlan::Now"), 0);
    assert_eq!(count(PATTERN_CALLBACKS, "presets::delete(ctx, &name)"), 1);
    assert_eq!(count(PATTERN_GALLERY, "Delete this preset. It asks first."), 1);
    assert_eq!(count(PATTERN_GALLERY, "Remove this preset for good."), 1);
    let window = include_str!("../../ui/editor/color_pattern.slint");
    let question = "ColorPatternModel.preset_delete_cancelled()";
    assert_eq!(count(window, question), 1);
    let asked = window.find(question).expect("the question is left first");
    let named = window
        .find("ColorPatternModel.preset_name_cancelled()")
        .expect("the name field is left");
    assert!(asked < named);
}

#[test]
fn every_form_of_the_browser_gallery_gives_the_keyboard_back() {
    let source = include_str!("../../ui/editor/color_pattern.slint");
    let source = source.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(
        source.matches("property <bool> naming_shown: ColorPatternModel.preset_naming;").count(),
        1,
    );
    for (name, guard) in [
        ("naming_shown", "!root.naming_shown && ColorPatternModel.preset_delete_prompt == \"\""),
        ("question_shown", "!root.question_shown && !ColorPatternModel.preset_naming"),
    ] {
        let start = format!("changed {name} => {{");
        let (_, body) = source.split_once(&start).unwrap_or_else(|| panic!("no focus handler for {name}"));
        let body = body.split_once("} }").expect("end of focus handler").0;
        assert!(body.contains(&format!("if {guard} {{ window_keys.focus();")), "{body}");
    }
}
