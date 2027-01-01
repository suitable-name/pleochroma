//! Links out of the planner to the design library and to the manual.
//!
//! The banner labels of a library narrowed to a layout's designs or to all layouts, and
//! the help fallback text, shared by the desktop window and the browser screen.

/// Shown in the view's hint line when the help cannot be opened.
pub const HELP_FALLBACK: &str = "Planning a rough: model the rough (base and cuts) on the left, press Plan, and \
     pick a layout to see its cuts in 3D. Star layouts to save them; Ctrl+S saves, Ctrl+O lists \
     the saved plans.";

/// "designs" with its count: "1 design", "17 designs".
#[must_use]
pub fn designs_text(count: usize) -> String {
    format!("{count} design{}", if count == 1 { "" } else { "s" })
}

/// The start of a banner: "Rough plan", or `Saved plan "name"` for a loaded plan.
#[must_use]
pub fn label_prefix(saved_name: Option<&str>) -> String {
    saved_name.map_or_else(
        || "Rough plan".to_string(),
        |name| format!("Saved plan \"{name}\""),
    )
}

/// The banner for the designs of one layout: "Rough plan · layout #3 (4 designs)".
#[must_use]
pub fn label_for_result(saved_name: Option<&str>, result_number: usize, designs: usize) -> String {
    format!(
        "{} \u{b7} layout #{result_number} ({})",
        label_prefix(saved_name),
        designs_text(designs)
    )
}

/// The banner for the designs of every layout: "Rough plan · all 10 layouts (17 designs)".
#[must_use]
pub fn label_for_all(saved_name: Option<&str>, results: usize, designs: usize) -> String {
    format!(
        "{} \u{b7} all {results} layout{} ({})",
        label_prefix(saved_name),
        if results == 1 { "" } else { "s" },
        designs_text(designs)
    )
}

/// `label` with the note that the library's own search and filters still apply.
///
/// The designs are shown through the id restriction and those filters, so the banner's
/// count is an upper bound while the note shows.
#[must_use]
pub fn narrowed_label(label: &str) -> String {
    format!("{label} \u{b7} within the current search and filters")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_banners_read_as_the_plan_specifies() {
        assert_eq!(
            label_for_result(None, 3, 4),
            "Rough plan \u{b7} layout #3 (4 designs)"
        );
        assert_eq!(
            label_for_all(None, 10, 17),
            "Rough plan \u{b7} all 10 layouts (17 designs)"
        );
        assert_eq!(
            label_for_result(Some("Aqua pebble"), 2, 3),
            "Saved plan \"Aqua pebble\" \u{b7} layout #2 (3 designs)"
        );
        assert_eq!(
            label_for_all(None, 1, 1),
            "Rough plan \u{b7} all 1 layout (1 design)"
        );
        assert!(HELP_FALLBACK.contains(
            "pick a layout to see its cuts in 3D. Star layouts to save them"
        ));
        assert!(!HELP_FALLBACK.contains("result"));
    }

    #[test]
    fn the_banner_says_when_the_library_filters_still_apply() {
        assert_eq!(
            narrowed_label(&label_for_all(None, 10, 17)),
            "Rough plan \u{b7} all 10 layouts (17 designs) \u{b7} within the current search and filters"
        );
    }
}
