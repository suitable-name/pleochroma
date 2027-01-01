//! Auto-names for brand-new tiers created from the Tier form or the slice tool, and names
//! for tiers made through Duplicate, Mirror, or Generate Steps.
//!
//! The solver binds a name to the first matching tier. A later tier that shares
//! even one token of a slash-delimited name can become unreachable. Every
//! generator checks its candidates with [`name_collides`].

use pleochroma_cut_core::{Design, is_girdle_angle, is_horizontal_angle};
use pleochroma_formats::asc::asc_safe_tier_name;
use std::{borrow::Cow, collections::BTreeMap};

/// The suffix a mirrored tier's name gets when the caller supplies none (or only
/// whitespace).
const DEFAULT_MIRROR_SUFFIX: &str = "'";

/// Read legacy slash-delimited names without changing stored spelling or interior spaces.
pub(crate) fn name_tokens(name: &str) -> impl Iterator<Item = &str> {
    name.split('/')
        .map(str::trim)
        .filter(|token| !token.is_empty())
}

/// Let the core expression parser resolve the form's trimmed aliases against the
/// original tier IDs. Only a design with padded or empty tokens needs a copy.
pub(crate) fn expression_design(design: &Design) -> Cow<'_, Design> {
    let mut view = Cow::Borrowed(design);
    for (index, tier) in design.tiers.iter().enumerate() {
        let name = &tier.name;
        if !name.is_empty() && name.split('/').ne(name_tokens(name)) {
            view.to_mut().tiers[index].name = name_tokens(name).collect::<Vec<_>>().join("/");
        }
    }
    view
}

/// `text` as one whitespace-free name token: whitespace runs become `_` (the form a
/// plain `.asc` export writes) and so does the `/` that would split it into several
/// names.
fn name_token(text: &str) -> String {
    asc_safe_tier_name(text).replace('/', "_")
}

/// Whether any `/`-separated token of `candidate` collides with a token of `existing_names`.
///
/// Tokens compare equal ignoring ASCII case. This is the test `MeetNameResolver::name_match`
/// (`pleochroma::geometry::meet_solver::names`) effectively applies, since it binds a
/// reference to the first tier bearing ANY matching token.
#[must_use]
pub fn name_collides(candidate: &str, existing_names: &[String]) -> bool {
    name_tokens(candidate).any(|token| {
        existing_names
            .iter()
            .flat_map(|existing| name_tokens(existing))
            .any(|other| other.eq_ignore_ascii_case(token))
    })
}

/// The name for a copy of a tier mirrored to the other block (angle negated).
///
/// Each of the source's `/`-joined names gets `suffix` appended (`"P1"` becomes `"P1'"`;
/// a blank suffix means `'`), whitespace-free so it survives a plain `.asc` export, and
/// the candidate counts up (`"P1'"`, `"P1'2"`, `"P1'3"`, ...) until [`name_collides`]
/// finds no clash with `existing_names`. An unnamed source falls back to
/// [`next_free_block_name`] for the mirrored tier's own angle
/// (`mirrored_angle_deg`), since a bare suffix is no name.
#[must_use]
pub fn unique_mirror_name(
    source_name: &str,
    suffix: &str,
    mirrored_angle_deg: f64,
    existing_names: &[String],
) -> String {
    let mut tokens = Vec::new();
    for token in name_tokens(source_name).map(name_token) {
        // Distinct spellings may collapse to one token during ASC conversion.
        if !token.is_empty() && !name_collides(&token, &tokens) {
            tokens.push(token);
        }
    }
    if tokens.is_empty() {
        return next_free_block_name(mirrored_angle_deg, existing_names);
    }
    let suffix = name_token(suffix);
    let suffix = if suffix.is_empty() {
        DEFAULT_MIRROR_SUFFIX.to_string()
    } else {
        suffix
    };
    let mut n = 1_usize;
    loop {
        let counter = if n == 1 { String::new() } else { n.to_string() };
        let candidate = tokens
            .iter()
            .map(|token| format!("{token}{suffix}{counter}"))
            .collect::<Vec<_>>()
            .join("/");
        if !name_collides(&candidate, existing_names) {
            return candidate;
        }
        n += 1;
    }
}

/// The names for a generated ladder of tiers at `angles_deg`, one per angle, appended to
/// a design whose tiers are named `existing_names`.
///
/// With a `prefix`, the names are `"<prefix><n>"` counting up from 1 and skipping every
/// number whose name [`name_collides`] with an existing tier (or an earlier name of this
/// ladder), so a second ladder with the same prefix continues the first instead of
/// repeating its names. A blank prefix names each tier [`next_free_block_name`] for its
/// own angle. The prefix is made whitespace-free and `/`-free first.
#[must_use]
pub fn series_names(prefix: &str, angles_deg: &[f64], existing_names: &[String]) -> Vec<String> {
    let prefix = name_token(prefix);
    let mut taken: Vec<String> = existing_names.to_vec();
    let mut next = 1_usize;
    let mut names = Vec::with_capacity(angles_deg.len());
    for &angle_deg in angles_deg {
        let name = if prefix.is_empty() {
            next_free_block_name(angle_deg, &taken)
        } else {
            loop {
                let candidate = format!("{prefix}{next}");
                next += 1;
                if !name_collides(&candidate, &taken) {
                    break candidate;
                }
            }
        };
        taken.push(name.clone());
        names.push(name);
    }
    names
}

/// The auto-name for a brand-new tier saved with a blank Name field.
///
/// A horizontal tier gets the descriptive name `Table` or `Culet` according to
/// the sign of its angle, including signed zero. This stored name is separate
/// from the computed row code. Girdle, pavilion and crown names start at
/// `G1`, `P1` and `C1`. Every block counts up from 2 after a collision.
#[must_use]
pub fn next_free_block_name(angle_deg: f64, existing_names: &[String]) -> String {
    let horizontal = is_horizontal_angle(angle_deg);
    let stem = if horizontal {
        if angle_deg.is_sign_negative() {
            "Culet"
        } else {
            "Table"
        }
    } else if is_girdle_angle(angle_deg) {
        "G"
    } else if angle_deg.is_sign_negative() {
        "P"
    } else {
        "C"
    };
    let mut n = 1_usize;
    loop {
        let candidate = if horizontal && n == 1 {
            stem.to_owned()
        } else {
            format!("{stem}{n}")
        };
        if !name_collides(&candidate, existing_names) {
            return candidate;
        }
        n += 1;
    }
}

/// Suffix each name token with the next free ` (N)`.
///
/// Numbering starts one past the highest counter read by
/// [`split_duplicate_suffix`], or at 2. Tokens with the same base take consecutive numbers. [`name_collides`]
/// checks the whole candidate against every occupied token. Returns `None`
/// for an unnamed source or if the entire counter range is occupied.
#[must_use]
pub fn unique_duplicate_name(source_name: &str, existing_names: &[String]) -> Option<String> {
    let mut counts = BTreeMap::new();
    let mut tokens = Vec::new();
    let mut highest = 1;
    for name in name_tokens(source_name) {
        let (base, number) = split_duplicate_suffix(name);
        highest = highest.max(number.unwrap_or(1));
        let offset = counts.entry(base.to_ascii_lowercase()).or_insert(0_u32);
        tokens.push((base, *offset));
        *offset = offset.checked_add(1)?;
    }
    if tokens.is_empty() {
        return None;
    }
    duplicate_counters(highest).find_map(|n| {
        let mut names = Vec::with_capacity(tokens.len());
        for &(base, offset) in &tokens {
            let next = n.checked_add(offset)?;
            let name = format!("{base} ({next})");
            // After wrapping, even a lower counter can belong to the source.
            if n <= highest && name_tokens(source_name).any(|s| s.eq_ignore_ascii_case(&name)) {
                return None;
            }
            names.push(name);
        }
        let candidate = names.join("/");
        (!name_collides(&candidate, existing_names)).then_some(candidate)
    })
}

/// A manually typed counter may be at or just below the limit. Try every
/// representable counter once, wrapping back to 2 after the maximum.
pub(crate) fn duplicate_counters(highest: u32) -> impl Iterator<Item = u32> {
    let start = highest.max(1).checked_add(1).unwrap_or(2);
    (start..=u32::MAX).chain(2..start)
}

/// Splits `name` into its base portion and a trailing `" (N)"` counter.
///
/// The counter is a whole, non-negative number in parentheses, preceded by exactly one
/// space (see [`unique_duplicate_name`]). A name without such a suffix comes back whole
/// with `None`, and so does one whose digits do not fit a `u32`: a suffix this cannot read
/// is part of the name the cutter typed, not a counter to continue.
#[must_use]
pub fn split_duplicate_suffix(name: &str) -> (&str, Option<u32>) {
    let Some((base, rest)) = name.rsplit_once(" (") else {
        return (name, None);
    };
    let Some(digits) = rest.strip_suffix(')') else {
        return (name, None);
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return (name, None);
    }
    digits
        .parse()
        .map_or((name, None), |number| (base, Some(number)))
}

#[cfg(test)]
mod tests {
    use super::{
        name_collides, name_tokens, next_free_block_name, series_names, split_duplicate_suffix,
        unique_duplicate_name, unique_mirror_name,
    };

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn names_are_trimmed_and_never_empty() {
        assert_eq!(name_tokens(" P1 / P2 /").collect::<Vec<_>>(), ["P1", "P2"]);
        assert_eq!(name_tokens("/").next(), None);
        assert_eq!(name_tokens(" /  / ").next(), None);
        assert_eq!(
            name_tokens(" Main Cut / / p2 /").collect::<Vec<_>>(),
            ["Main Cut", "p2"]
        );
        assert!(name_collides("P2", &names(&["P1 / P2"])));
        assert!(name_collides(" / P2 / ", &names(&["p2"])));
        assert!(name_collides(
            " / main cut / ",
            &names(&["X / Main Cut / "])
        ));
        assert!(!name_collides(" / / ", &names(&[" / "])));
    }

    #[test]
    fn expression_lookups_borrow_clean_names_and_trim_only_the_copy() {
        let mut design = crate::test_support::brilliant_session().design;
        for tier in &mut design.tiers {
            tier.name.clear();
        }
        design.tiers[0].name = "C1/Main Cut".into();
        assert!(matches!(
            super::expression_design(&design),
            std::borrow::Cow::Borrowed(_)
        ));

        design.tiers[0].name = " C1 /  / Main Cut / ".into();
        design.tiers[1].name = " / / ".into();
        let view = super::expression_design(&design);
        assert_eq!(view.tiers[0].name, "C1/Main Cut");
        assert_eq!(view.tiers[1].name, "");
        assert_eq!(view.tier_ids, design.tier_ids);
        assert_eq!(design.tiers[0].name, " C1 /  / Main Cut / ");
        assert_eq!(design.tiers[1].name, " / / ");
    }

    #[test]
    fn padded_source_names_reserve_their_tokens_without_changing_the_tier() {
        let mut session = crate::test_support::brilliant_session();
        let tier = &mut session.design.tiers[0];
        tier.name = " p1 / Main Cut / ".to_owned();
        let existing = vec![tier.name.clone(), " Other / P1' ".to_owned()];
        assert_eq!(next_free_block_name(-40.0, &existing), "P2");
        assert_eq!(
            unique_mirror_name(&tier.name, "'", 40.0, &existing),
            "p1'2/Main_Cut'2"
        );
        assert_eq!(tier.name, " p1 / Main Cut / ");
    }

    #[test]
    fn name_collides_checks_every_slash_token_ignoring_case() {
        let existing = names(&["P1/P2", "Star"]);
        assert!(name_collides("p2", &existing));
        assert!(name_collides("X/STAR", &existing));
        assert!(!name_collides("P3", &existing));
        assert!(!name_collides("", &existing));
        assert!(!name_collides("P1", &[]));
    }

    #[test]
    fn next_free_block_name_skips_a_name_inside_a_multi_name() {
        assert_eq!(next_free_block_name(45.0, &names(&["C1/C2"])), "C3");
    }

    #[test]
    fn unique_mirror_name_suffixes_each_name_and_stays_asc_safe() {
        assert_eq!(unique_mirror_name("P1", "'", 41.0, &[]), "P1'");
        assert_eq!(unique_mirror_name("P1", "", 41.0, &[]), "P1'");
        assert_eq!(unique_mirror_name("P1", "a b", 41.0, &[]), "P1a_b");
        assert_eq!(
            unique_mirror_name("Crown Main", "'", -34.5, &[]),
            "Crown_Main'"
        );
        assert_eq!(unique_mirror_name("P2/P3", "'", 41.0, &[]), "P2'/P3'");
    }

    #[test]
    fn unique_mirror_name_counts_up_past_a_clash() {
        assert_eq!(
            unique_mirror_name("P1", "'", 41.0, &names(&["P1'"])),
            "P1'2"
        );
        assert_eq!(
            unique_mirror_name("P1", "'", 41.0, &names(&["P1'", "p1'2"])),
            "P1'3"
        );
        assert_eq!(
            unique_mirror_name("P1", "'", 41.0, &names(&["P1'/Z"])),
            "P1'2",
            "a clash with one name of a multi-name tier still counts"
        );
    }

    #[test]
    fn an_unnamed_source_mirrors_to_a_block_name() {
        assert_eq!(unique_mirror_name("", "'", 41.0, &[]), "C1");
        assert_eq!(unique_mirror_name("", "'", -41.0, &names(&["P1"])), "P2");
    }

    #[test]
    fn series_names_count_on_past_existing_numbers() {
        assert_eq!(series_names("Step", &[30.0, 32.0], &[]), ["Step1", "Step2"]);
        let existing = names(&["step1", "Step2/X"]);
        assert_eq!(
            series_names("Step", &[30.0, 32.0], &existing),
            ["Step3", "Step4"]
        );
    }

    #[test]
    fn series_names_with_a_blank_prefix_use_block_names() {
        assert_eq!(
            series_names("  ", &[30.0, 32.0, -20.0], &names(&["C1"])),
            ["C2", "C3", "P1"]
        );
    }

    #[test]
    fn a_series_prefix_is_made_whitespace_and_slash_free() {
        assert_eq!(series_names("Up per/x", &[30.0], &[]), ["Up_per_x1"]);
    }

    #[test]
    fn unique_duplicate_name_starts_at_2_when_nothing_collides() {
        assert_eq!(unique_duplicate_name("P1", &[]).as_deref(), Some("P1 (2)"));
    }

    #[test]
    fn unique_duplicate_name_skips_names_already_in_use() {
        let existing = vec!["P1".to_string(), "P1 (2)".to_string(), "P1 (3)".to_string()];
        assert_eq!(
            unique_duplicate_name("P1", &existing).as_deref(),
            Some("P1 (4)")
        );
    }

    #[test]
    fn unique_duplicate_name_collision_check_is_case_insensitive() {
        let existing = vec!["p1 (2)".to_string()];
        assert_eq!(
            unique_duplicate_name("P1", &existing).as_deref(),
            Some("P1 (3)")
        );
    }

    #[test]
    fn unique_duplicate_name_counts_up_instead_of_nesting() {
        // The empty `existing_names` is the point: this has to hold on the
        // function's own terms, not only because the real caller passes a list
        // that contains the source tier (which would make "P1 (2)" collide).
        assert_eq!(
            unique_duplicate_name("P1 (2)", &[]).as_deref(),
            Some("P1 (3)")
        );
    }

    #[test]
    fn unique_duplicate_name_continues_from_a_high_source_number() {
        assert_eq!(
            unique_duplicate_name("P1 (9)", &[]).as_deref(),
            Some("P1 (10)")
        );
    }

    #[test]
    fn unique_duplicate_name_treats_an_unreadable_suffix_as_part_of_the_name() {
        // Not reachable by duplicating, but a cutter can type any name they
        // like -- this must still produce something, never loop or panic.
        let huge = format!("P1 ({})", u128::from(u32::MAX) + 1);
        assert_eq!(
            unique_duplicate_name(&huge, &[]),
            Some(format!("{huge} (2)"))
        );
    }

    #[test]
    fn unique_duplicate_name_needs_a_name_token() {
        for name in ["", " ", "/", " / / "] {
            assert_eq!(unique_duplicate_name(name, &[]), None);
        }
    }

    #[test]
    fn unique_duplicate_name_suffixes_every_name_of_a_multi_name() {
        for (used, expected) in [
            (names(&["P1/P2"]), "P1 (2)/P2 (2)"),
            (names(&["P1/P2", "p2 (2)"]), "P1 (3)/P2 (3)"),
        ] {
            assert_eq!(
                unique_duplicate_name("P1/P2", &used).as_deref(),
                Some(expected)
            );
        }
    }

    #[test]
    fn duplicating_a_multi_name_tier_suffixes_every_name() {
        assert_eq!(
            unique_duplicate_name(" P1 (7) / Main Cut / P2 (3) / ", &[]).as_deref(),
            Some("P1 (8)/Main Cut (8)/P2 (8)")
        );
        assert_eq!(
            unique_duplicate_name("X/x (3)/Y", &[]).as_deref(),
            Some("X (4)/x (5)/Y (4)")
        );
        assert_eq!(unique_mirror_name("A B/a_b/C", "'", 41.0, &[]), "A_B'/C'");
    }

    #[test]
    fn a_duplicate_name_is_tested_token_by_token() {
        let existing = names(&[" Other / p1 (2) / ", "X/P2 (3)"]);
        assert_eq!(
            unique_duplicate_name("P1/P2", &existing).as_deref(),
            Some("P1 (4)/P2 (4)")
        );
        let wrapped = format!("P1 ({})/P2 (2)", u32::MAX);
        assert_eq!(
            unique_duplicate_name(&wrapped, &[]).as_deref(),
            Some("P1 (3)/P2 (3)")
        );
        for counter in [u32::MAX - 1, u32::MAX] {
            let source = format!("P1 ({counter})");
            let occupied = vec![format!("P1 ({})", u32::MAX), "X/p1 (2)".to_owned()];
            assert_eq!(
                unique_duplicate_name(&source, &occupied).as_deref(),
                Some("P1 (3)")
            );
        }
    }

    #[test]
    fn split_duplicate_suffix_reads_a_trailing_parenthesized_number() {
        assert_eq!(split_duplicate_suffix("P1 (2)"), ("P1", Some(2)));
        assert_eq!(split_duplicate_suffix("P1 (12)"), ("P1", Some(12)));
    }

    #[test]
    fn split_duplicate_suffix_leaves_unrelated_text_alone() {
        assert_eq!(split_duplicate_suffix("P1"), ("P1", None));
        assert_eq!(split_duplicate_suffix("P1 (a)"), ("P1 (a)", None));
        assert_eq!(split_duplicate_suffix("P1 (2"), ("P1 (2", None));
        assert_eq!(split_duplicate_suffix("P1/P2 (2)"), ("P1/P2", Some(2)));
    }

    #[test]
    fn next_free_block_name_starts_at_1_for_a_crown_angle() {
        assert_eq!(next_free_block_name(45.0, &[]), "C1");
    }

    #[test]
    fn next_free_block_name_uses_p_for_a_negative_angle() {
        assert_eq!(next_free_block_name(-40.0, &[]), "P1");
    }

    #[test]
    fn a_blank_flat_tier_is_named_table_or_culet() {
        assert_eq!(next_free_block_name(0.0, &[]), "Table");
        assert_eq!(next_free_block_name(-0.0, &[]), "Culet");
        assert_eq!(next_free_block_name(0.0, &names(&["table"])), "Table2");
        assert_eq!(
            next_free_block_name(-0.0, &names(&["Culet", "Culet2"])),
            "Culet3"
        );
        assert_eq!(next_free_block_name(45.0, &[]), "C1");
        assert_eq!(
            next_free_block_name(0.0, &names(&["X / TABLE", " Table2 /Table3 "])),
            "Table4"
        );
        for angle in [1e-12, 1e-7, 1e-5, 1e-4, 0.01] {
            let horizontal = super::is_horizontal_angle(angle);
            assert_eq!(
                next_free_block_name(angle, &[]),
                if horizontal { "Table" } else { "C1" }
            );
            assert_eq!(
                next_free_block_name(-angle, &[]),
                if horizontal { "Culet" } else { "P1" }
            );
        }
    }

    #[test]
    fn an_unnamed_table_mirrors_to_a_culet() {
        assert_eq!(unique_mirror_name("", "'", -0.0, &[]), "Culet");
    }

    #[test]
    fn next_free_block_name_uses_g_for_a_girdle_angle_of_either_sign() {
        assert_eq!(next_free_block_name(90.0, &[]), "G1");
        assert_eq!(next_free_block_name(-90.0, &[]), "G1");
    }

    #[test]
    fn next_free_block_name_girdle_collision_check_is_case_insensitive() {
        let existing = vec!["g1".to_string()];
        assert_eq!(next_free_block_name(90.0, &existing), "G2");
    }

    #[test]
    fn next_free_block_name_keeps_c_just_below_the_girdle() {
        assert_eq!(next_free_block_name(89.99, &[]), "C1");
        assert_eq!(next_free_block_name(-89.99, &[]), "P1");
    }

    #[test]
    fn next_free_block_name_skips_names_already_in_use() {
        let existing = vec!["C1".to_string(), "C2".to_string()];
        assert_eq!(next_free_block_name(45.0, &existing), "C3");
    }

    #[test]
    fn next_free_block_name_collision_check_is_case_insensitive() {
        let existing = vec!["c1".to_string()];
        assert_eq!(next_free_block_name(45.0, &existing), "C2");
    }
}
