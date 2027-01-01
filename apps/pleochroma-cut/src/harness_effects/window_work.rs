//! What the record of blocking work on the window thread means for a scenario.

/// The finding for the recorded `work`; `None` when there was none.
#[must_use]
pub fn window_work_finding(work: &[&'static str]) -> Option<String> {
    (!work.is_empty()).then(|| {
        format!(
            "The window thread did blocking work: {}.",
            work.join(", ")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::window_work_finding;

    /// Pins: a recorded read makes the scenario fail, with its name.
    #[test]
    fn the_harness_reports_work_on_the_window_thread() {
        assert_eq!(window_work_finding(&[]), None);
        assert_eq!(
            window_work_finding(&["a library read", "a library write"]).as_deref(),
            Some("The window thread did blocking work: a library read, a library write.")
        );
    }
}
