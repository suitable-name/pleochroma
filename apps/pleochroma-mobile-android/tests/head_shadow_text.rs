//! The phone's Head Shadow help names the same distance as the
//! desktop's slider.

const LIGHT_TAB: &str = include_str!("../ui/design/props/light_tab.slint");

/// The help text of the Head Shadow slider in `source`.
fn head_shadow_help(source: &str) -> &str {
    let (_, block) = source
        .split_once("title: \"Head Shadow\";")
        .expect("the Head Shadow slider");
    let (_, rest) = block.split_once("info-body: \"").expect("its help");
    rest.split_once('"').expect("a closed string").0
}

/// Whether the help names the default of 16 degrees as a head about 30 cm away.
fn names_the_distance(source: &str) -> bool {
    let help = head_shadow_help(source);
    help.contains("16 degrees is a head about 30 cm away")
        && !help.contains(concat!("arm", "'s length"))
}

/// Fails when the phone's help names another distance, such as the one it named before (the
/// second assertion puts it back).
#[test]
fn the_phone_names_the_same_distance() {
    assert!(
        names_the_distance(LIGHT_TAB),
        "{}",
        head_shadow_help(LIGHT_TAB)
    );
    let stale = LIGHT_TAB.replacen("about 30 cm away", concat!("at arm", "'s length"), 1);
    assert_ne!(stale, LIGHT_TAB);
    assert!(!names_the_distance(&stale));
}
