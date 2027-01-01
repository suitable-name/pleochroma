//! The protocol ladder and the changelog of `messages/mod.rs`, read by the crate that owns the
//! file.

const MESSAGES: &str = include_str!("../../src/messages/mod.rs");

/// The text with the comment markers at the start of a line dropped and every run of white
/// space collapsed to one space, so a sentence wrapped over comment lines reads as one.
fn flat(text: &str) -> String {
    let unmarked: Vec<&str> = text
        .lines()
        .map(|line| {
            let line = line.trim_start();
            ["//!", "///", "//"]
                .iter()
                .find_map(|marker| line.strip_prefix(marker))
                .unwrap_or(line)
        })
        .collect();
    unmarked
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The protocol ladder says that 48, 49 and 50 first ship in the same release, and does not
/// say that 45 is not released yet.
#[test]
fn the_net_ladder_says_that_48_49_and_50_ship_in_the_same_release() {
    let net = flat(MESSAGES);
    assert!(net.contains("48, 49 and 50 first ship in the same release"));
    assert!(!net.contains("since 45 is not released yet"));
}

/// The protocol changelog names `WHITTED_VERSION` 5 as the one that renders the zones of a
/// zoned stone.
#[test]
fn the_net_changelog_names_the_whitted_version_that_renders_zones() {
    let net = flat(MESSAGES);
    assert!(net.contains("A Ray-Traced request of a zoned material is preceded by its `ZoningPayload` too; the Ray-Traced engine renders zones (from `WHITTED_VERSION` 5 on)."));
}
