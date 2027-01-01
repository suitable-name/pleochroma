//! Whether a press on a place segment of the header opened that place.

/// Why the place `name` does not count as opened: the press failed, or another place is open.
#[must_use]
pub fn place_problem(
    name: &str,
    pressed: Result<(), &str>,
    active: i32,
    wanted: i32,
) -> Option<String> {
    pressed.map_or_else(
        |why| Some(format!("{name}: {why}")),
        |()| {
            (active != wanted)
                .then(|| format!("{name}: place {active} is open, expected {wanted}"))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_counts_only_when_its_segment_opened_it() {
        let lost = "no visible, enabled control \"Files & Downloads\"";
        assert_eq!(
            place_problem("Files and Downloads", Err(lost), 2, 2),
            Some(
                "Files and Downloads: no visible, enabled control \"Files & Downloads\"".to_owned()
            )
        );
        assert_eq!(
            place_problem("Files and Downloads", Ok(()), 0, 2),
            Some("Files and Downloads: place 0 is open, expected 2".to_owned())
        );
        assert_eq!(place_problem("Design", Ok(()), 0, 0), None);
        assert_eq!(place_problem("Files and Downloads", Ok(()), 2, 2), None);
    }
}
