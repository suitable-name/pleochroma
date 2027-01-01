//! What the design library scenarios must see in the list.

/// The titles that stay when the one catalog design is filtered out.
///
/// # Errors
///
/// Not exactly one title contains `catalog_title`.
pub fn own_titles(listed: &[String], catalog_title: &str) -> Result<Vec<String>, String> {
    let needle = catalog_title.to_lowercase();
    let (catalog, own): (Vec<&String>, Vec<&String>) = listed
        .iter()
        .partition(|title| title.to_lowercase().contains(&needle));
    if catalog.len() != 1 {
        return Err(format!(
            "{} listed title(s) contain {catalog_title:?}: {listed:?}",
            catalog.len()
        ));
    }
    Ok(own.into_iter().cloned().collect())
}

/// Why the list does not show exactly `wanted`; the order does not count.
#[must_use]
pub fn list_problem(listed: &[String], wanted: &[String]) -> Option<String> {
    let mut shown = listed.to_vec();
    shown.sort_unstable();
    let mut expected = wanted.to_vec();
    expected.sort_unstable();
    (shown != expected).then(|| format!("the list shows {listed:?}, expected {wanted:?}"))
}

#[cfg(test)]
mod tests {
    use super::{list_problem, own_titles};

    fn titles(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    }

    #[test]
    fn the_filter_must_leave_exactly_the_own_designs() {
        let all = titles(&["Shah (Replica)", "For Fun", "Round Trichecker-12"]);
        let own = own_titles(&all, "for fun");
        assert_eq!(
            own,
            Ok(titles(&["Shah (Replica)", "Round Trichecker-12"]))
        );
        let none = own_titles(&all, "Large Texas Star");
        assert!(
            none.as_ref()
                .is_err_and(|why| why.starts_with("0 listed title(s) contain \"Large Texas Star\"")),
            "{none:?}"
        );
        let two = own_titles(&titles(&["Star A", "Star B"]), "star");
        assert!(
            two.as_ref()
                .is_err_and(|why| why.starts_with("2 listed title(s) contain \"star\"")),
            "{two:?}"
        );
        let empty = own_titles(&[], "For Fun");
        assert!(
            empty.as_ref().is_err_and(|why| why.starts_with("0 listed")),
            "{empty:?}"
        );

        let own = own.unwrap_or_default();
        let ignored = list_problem(&all, &own);
        assert!(
            ignored.as_ref().is_some_and(|why| why.contains(
                "the list shows [\"Shah (Replica)\", \"For Fun\", \"Round Trichecker-12\"]"
            )),
            "{ignored:?}"
        );
        assert_eq!(
            list_problem(&[], &own).as_deref(),
            Some("the list shows [], expected [\"Shah (Replica)\", \"Round Trichecker-12\"]")
        );
        assert_eq!(
            list_problem(&titles(&["Round Trichecker-12", "Shah (Replica)"]), &own),
            None
        );
        let twice = titles(&["Shah (Replica)", "Shah (Replica)"]);
        assert!(list_problem(&twice, &own).is_some());
    }
}
