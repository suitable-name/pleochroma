//! What a shutdown of the harness left behind.

/// The names of the windows that are still shown after a close.
///
/// The main window comes first, then `others` in their order. `injected` is a fault a scenario
/// armed; it is named like a window.
#[must_use]
pub fn windows_left(
    main_shown: bool,
    others: &[(&'static str, bool)],
    injected: bool,
) -> Vec<&'static str> {
    main_shown
        .then_some("main")
        .into_iter()
        .chain(
            others
                .iter()
                .filter_map(|&(name, shown)| shown.then_some(name)),
        )
        .chain(injected.then_some("injected"))
        .collect()
}

/// The shutdown problem for one of those names.
#[must_use]
pub fn left_open_problem(name: &str) -> String {
    format!("close_all_windows left the {name} window open")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_window_left_open_is_named_once() {
        let none = [] as [&str; 0];
        assert_eq!(
            windows_left(false, &[("Help", false), ("Paths", false)], false),
            none
        );
        assert_eq!(windows_left(false, &[], false), none);
        assert_eq!(windows_left(true, &[("Help", false)], false), ["main"]);
        assert_eq!(
            windows_left(
                false,
                &[("Help", true), ("Rough Planner", false), ("Paths", true)],
                false
            ),
            ["Help", "Paths"]
        );
        assert_eq!(
            windows_left(false, &[("Help", false)], true),
            ["injected"]
        );
        assert_eq!(
            windows_left(true, &[("Help", true)], true),
            ["main", "Help", "injected"]
        );
        assert_eq!(
            left_open_problem("Help"),
            "close_all_windows left the Help window open"
        );
    }
}
