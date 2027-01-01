//! The sentences that tell a user why a stone does not draw, with correct singular and plural.
//!
//! They hold no plane index, no bracket and no debug list: an escaping plane is named by the
//! tier that owns it (the caller resolves that through the facet provenance and passes the
//! names), a stone without such a name gets the sentence without one.

/// `names` without repeats, in first-seen order.
fn distinct(names: &[String]) -> Vec<&str> {
    let mut unique: Vec<&str> = Vec::new();
    for name in names {
        if !unique.contains(&name.as_str()) {
            unique.push(name);
        }
    }
    unique
}

/// Why an arrangement does not close.
///
/// `names` are the escaping planes: `Tier 5 (Girdle) does not close the stone.` for one,
/// `Tier 2 (Star) and tier 4 (Groove) do not close the stone.` for several, and a sentence
/// without a name when the builder named no plane.
#[must_use]
pub fn unbounded_sentence(names: &[String]) -> String {
    let mut sentence = match distinct(names).as_slice() {
        [] => "The planes do not close the stone.".to_string(),
        [only] => format!("{only} does not close the stone."),
        [head @ .., last] => format!("{} and {last} do not close the stone.", head.join(", ")),
    };
    // Tier labels and the preform both start with ASCII text.
    if let Some(first) = sentence.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    sentence
}

/// Why a stone with `vertex_count` distinct corners has no solid to draw.
#[must_use]
pub fn degenerate_sentence(vertex_count: usize) -> String {
    let corners = match vertex_count {
        0 => "no corner".to_string(),
        1 => "only 1 corner".to_string(),
        many => format!("only {many} corners"),
    };
    format!("The planes meet in {corners}, so there is no solid to draw.")
}

/// Why a stone that closes still cannot be drawn.
#[must_use]
pub fn too_many_facets_sentence() -> String {
    "The stone has more facets than the viewer can number.".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_string()).collect()
    }

    /// A sentence the user reads: no bracket, no quote and no raw plane index.
    fn reads_as_a_sentence(text: &str) {
        assert!(text.ends_with('.'), "{text}");
        assert!(
            text.chars().next().is_some_and(char::is_uppercase),
            "{text}"
        );
        assert!(!text.contains(['[', ']', '{', '}', '"']), "{text}");
        assert!(!text.contains("plane "), "{text}");
        assert!(!text.contains("(es)") && !text.contains("(s)"), "{text}");
    }

    /// A mesh whose facet count does not fit a `u32` id is refused with a typed error; the
    /// conversion is tested with a count, no such mesh is allocated.
    #[test]
    fn a_facet_count_past_u32_is_refused() {
        use crate::mesh_cache::{FacetCountError, check_facet_count};
        assert_eq!(check_facet_count(0), Ok(0));
        assert_eq!(check_facet_count(202), Ok(202));
        assert_eq!(check_facet_count(u32::MAX as usize), Ok(u32::MAX));
        if let Some(too_many) = (u32::MAX as usize).checked_add(1) {
            assert_eq!(
                check_facet_count(too_many),
                Err(FacetCountError { facets: too_many })
            );
        } else {
            pleochroma_vault::test_designs::report_skip(
                "a_facet_count_past_u32_is_refused: usize is too small to count more facets than \
                 a u32 id",
            );
        }
        let message = FacetCountError { facets: 7 }.to_string();
        assert!(message.contains('7'), "{message}");
    }

    #[test]
    fn one_escaping_tier_reads_as_a_singular_sentence() {
        let text = unbounded_sentence(&names(&["tier 5 (Girdle)"]));
        assert_eq!(text, "Tier 5 (Girdle) does not close the stone.");
        reads_as_a_sentence(&text);
    }

    #[test]
    fn several_escaping_tiers_read_as_a_plural_sentence() {
        let two = unbounded_sentence(&names(&["tier 2 (Star)", "tier 4 (Groove)"]));
        assert_eq!(
            two,
            "Tier 2 (Star) and tier 4 (Groove) do not close the stone."
        );
        let three = unbounded_sentence(&names(&["tier 1 (G1)", "tier 2 (P1)", "tier 3 (C1)"]));
        assert_eq!(
            three,
            "Tier 1 (G1), tier 2 (P1) and tier 3 (C1) do not close the stone."
        );
        reads_as_a_sentence(&two);
        reads_as_a_sentence(&three);
    }

    #[test]
    fn a_tier_named_twice_is_one_tier() {
        let text = unbounded_sentence(&names(&["tier 5 (Girdle)", "tier 5 (Girdle)"]));
        assert_eq!(text, "Tier 5 (Girdle) does not close the stone.");
    }

    #[test]
    fn no_name_gives_a_sentence_without_one() {
        let text = unbounded_sentence(&[]);
        assert_eq!(text, "The planes do not close the stone.");
        reads_as_a_sentence(&text);
    }

    #[test]
    fn the_corner_count_takes_its_singular_and_plural() {
        assert_eq!(
            degenerate_sentence(0),
            "The planes meet in no corner, so there is no solid to draw."
        );
        assert_eq!(
            degenerate_sentence(1),
            "The planes meet in only 1 corner, so there is no solid to draw."
        );
        assert_eq!(
            degenerate_sentence(3),
            "The planes meet in only 3 corners, so there is no solid to draw."
        );
        for count in 0..4 {
            reads_as_a_sentence(&degenerate_sentence(count));
        }
        reads_as_a_sentence(&too_many_facets_sentence());
    }
}
