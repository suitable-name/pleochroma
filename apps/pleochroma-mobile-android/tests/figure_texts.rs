//! Where the phone's screens show what its figures were scored
//! under.

const VIEWPORT: &str = include_str!("../ui/design/viewport/design_viewport.slint");
const CHECKS_TAB: &str = include_str!("../ui/design/props/checks_tab.slint");
const PUSH: &str = include_str!("../src/design/props/metrics.rs");
const KIT_CARD: &str = include_str!("../../../crates/pleochroma-ui-kit/ui/shared/figures.slint");

/// The text of `source` from `start` to the next `end`.
fn block<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let (_, rest) = source.split_once(start).expect("the block's start");
    rest.split_once(end).expect("the block's end").0
}

/// Whether the card on the picture of `viewport` sets the line under its title.
fn binds_the_caption(viewport: &str) -> bool {
    block(viewport, "figures-card := PleoFigures {", "copy =>")
        .contains("subtitle: PropsModel.picture-card-caption;")
}

/// Fails when the card on the picture has no line under its title or the push does not fill
/// it with the reading's caption (the last assertion takes the binding away).
#[test]
fn the_card_binds_the_caption() {
    assert!(binds_the_caption(VIEWPORT));
    assert!(PUSH.contains(concat!("set_picture_card_caption(", "view.lines.caption")));
    let unbound = VIEWPORT.replacen("subtitle: PropsModel.picture-card-caption;", "", 1);
    assert!(!binds_the_caption(&unbound));
}

/// Fails when a long map name is cut off on the Checks tab instead of wrapping, or widens
/// the card instead of eliding.
#[test]
fn a_long_caption_wraps_on_the_checks_tab_and_elides_on_the_card() {
    let note = block(CHECKS_TAB, "text: PropsModel.metrics-note;", "}");
    assert!(note.contains("wrap: word-wrap;"), "{note}");
    let line = block(KIT_CARD, "subtitle_text := Text {", "accessible-role");
    assert!(line.contains("width: parent.width;"), "{line}");
    assert!(line.contains("overflow: elide;"), "{line}");
}
