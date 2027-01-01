//! The rows of the shortcut list that say what Escape does.

use super::*;

/// The action of the row for `keys` in `context`.
fn action(keys: &str, context: Context) -> &'static str {
    SHORTCUTS
        .iter()
        .find(|row| row.keys == keys && row.context == context)
        .map_or_else(|| panic!("no row {keys}"), |row| row.action)
}

/// Fails when a row of Escape names the steps in another order than the handlers take them, or
/// leaves one out.
#[test]
fn the_shortcut_list_names_the_steps_of_escape_in_order() {
    let picture = action("Esc", Context::Viewport);
    let places: Vec<usize> = [
        "handle drag",
        "slice line",
        "enlarged Diagram panel",
        "explanation of the figures",
        "Pick mode",
        "slice tier not yet kept",
        "Slice mode",
        "tier selection",
    ]
    .into_iter()
    .map(|step| {
        picture
            .find(step)
            .unwrap_or_else(|| panic!("{step} is missing"))
    })
    .collect();
    assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "{places:?}");
    assert!(action("Esc", Context::Global).starts_with("On the Design place"));
    let list = action("Esc (list focused, nothing else open)", Context::TierList);
    assert!(list.contains("explanation of the figures"), "{list}");
}
