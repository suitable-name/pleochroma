//! What the phone's Backdrop help says of the picture's ground.

const LIGHT_TAB: &str = include_str!("../ui/design/props/light_tab.slint");

/// The help of the Backdrop setting: the `info-body` line between the block's title and its
/// buttons, or nothing. A comment line is not the help.
fn backdrop_help(source: &str) -> &str {
    source
        .split_once("title: \"Backdrop\";")
        .and_then(|(_, rest)| rest.split_once("Segmented {"))
        .and_then(|(block, _)| {
            block
                .lines()
                .map(str::trim)
                .find(|line| line.starts_with("info-body:"))
        })
        .unwrap_or("")
}

/// Whether the help of `source` says what the picture shows behind the stone.
fn follows_the_picture(source: &str) -> bool {
    let help = backdrop_help(source);
    [
        "with As Lit, the Grading Tray has no light from behind the stone, so windows look black",
        "Under the Grading Tray and the Contrast View it stays behind the stone in every view.",
        "White: paper, 90% reflectance, the default.",
    ]
    .iter()
    .all(|said| help.contains(said))
        && !help.contains(concat!("below the ", "girdle"))
}

/// Fails when the help measures the ground from the girdle, drops the As Lit condition or the
/// default paper, or says the right words in a comment or another control only.
#[test]
fn the_phone_backdrop_help_follows_the_picture() {
    assert!(
        follows_the_picture(LIGHT_TAB),
        "{}",
        backdrop_help(LIGHT_TAB)
    );
    assert!(!LIGHT_TAB.contains(concat!("below the ", "girdle")));

    let condition = "with As Lit, the Grading Tray";
    let unconditional = LIGHT_TAB.replacen(condition, "the Grading Tray", 1);
    assert_ne!(unconditional, LIGHT_TAB);
    assert!(!follows_the_picture(&unconditional));

    let help = backdrop_help(LIGHT_TAB);
    let in_a_comment = LIGHT_TAB.replacen(help, "info-body: \"Backdrop.\";", 1) + "\n// " + help;
    assert!(in_a_comment.contains(condition));
    assert!(!follows_the_picture(&in_a_comment));
}
