//! The live critical-angle guidance under the Tier form's Angle field.
//!
//! Shared by the desktop and the web inspector, so a value typed but not yet saved shows the same
//! bar as a saved row's MARGIN cell. The forms use [`form_live_margin`]; for an existing tier
//! it previews the full relation edit.
//!
//! The bar reads the margin of the tier under edit at the typed angle, on the side the tier is
//! saved on ([`crate::slider_ranges::angle_side`], the rule the angle slider and Save share),
//! through [`tier_margin`], the function the row's MARGIN cell uses.

use super::row_format::{representative_crown_and_pavilion_angles_deg, tier_margin};
use crate::{
    loading::{eval_number, naming::expression_design},
    slider_ranges::{AngleSide, GIRDLE_DEG, GIRDLE_TOLERANCE_DEG, TierKind, angle_side},
};
use pleochroma::geometry::meet_solver::Block;
use pleochroma_cut_core::{
    Design,
    design::{ExprError, TierId},
};

/// What the live margin bar shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveMargin {
    /// The signed margin, `"+3.2\u{b0}"`.
    pub text: String,
    /// `0` safe, `1` marginal, `2` windows.
    pub level: i32,
    /// A crown margin is an estimate against the design's representative pavilion angle.
    pub is_estimate: bool,
}

/// The tier whose Angle field the bar reads: an existing tier of the design, or a new tier not
/// yet saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarginTier<'a> {
    /// The existing tier at this position in the design.
    Loaded(usize),
    /// A new tier not yet saved, with the name typed in the Tier form.
    New { name: &'a str },
}

/// What is known about the side of the tier under edit before the typed value is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BarSide {
    /// A new tier, whose side comes from the value's sign or its name.
    New,
    /// A stored pavilion tier (a sign-negative stored angle), which stays a pavilion.
    Pavilion,
    /// A stored crown tier (a non-negative stored angle), which becomes a pavilion only when
    /// the evaluated value is sign-negative.
    Crown,
}

/// The side of the stone the tier of `kind` and `name` is saved on for `value_deg`.
///
/// The rule is [`angle_side`], the one the angle slider and Save follow: a loaded pavilion
/// stays a pavilion; a loaded crown becomes a pavilion only when the signed value is
/// sign-negative; a new tier is a pavilion when the signed value is sign-negative or its name
/// is a pavilion name.
fn side_of(kind: BarSide, value_deg: f64, name: &str) -> AngleSide {
    let tier_kind = match kind {
        BarSide::Pavilion => TierKind::Pavilion,
        BarSide::Crown => TierKind::Crown,
        BarSide::New => TierKind::New,
    };
    angle_side(tier_kind, Some(value_deg), "", name).unwrap_or(AngleSide::Crown)
}

/// The magnitude of an angle the bar can rate: finite and in `(0, 90]` degrees. Infinities,
/// `NaN` and values outside that range are not facet angles.
fn usable_angle(magnitude: f64) -> Option<f64> {
    (magnitude.is_finite() && magnitude > 0.0 && magnitude <= GIRDLE_DEG).then_some(magnitude)
}

/// The starting angle of a **new tier** typed as a relation, with or without `=`.
///
/// Its sign comes from the earliest referenced tier in schedule order, regardless
/// of expression order. A result must be strictly between 0 and 90 degrees in
/// magnitude and outside the girdle tolerance. Use [`tier_relation_angle_deg`]
/// when editing an existing tier.
#[must_use]
pub fn relation_angle_deg(design: &Design, text: &str) -> Option<f64> {
    let relation = expression_design(design).parse_relation(text).ok()?;
    let updates = crate::session::checked_relations(design).ok()?;
    let mut lookup = |id: &TierId| -> Result<f64, ExprError> {
        let position = design
            .index_of_tier_id(*id)
            .ok_or_else(|| ExprError::UnknownName("a tier is missing".to_owned()))?;
        updates
            .iter()
            .find(|(index, _)| *index == position)
            .map(|(_, angle)| angle.abs())
            .or_else(|| design.tiers.get(position).map(|tier| tier.angle_deg.abs()))
            .ok_or_else(|| ExprError::UnknownName("a tier is missing".to_owned()))
    };
    let magnitude = relation.angle.eval(&mut lookup).ok()?;
    if !crate::session::valid_relation_magnitude(magnitude) {
        return None;
    }
    let first_read = relation
        .references()
        .iter()
        .filter_map(|id| design.index_of_tier_id(*id))
        .min()
        .and_then(|position| design.tiers.get(position))?;
    Some(if first_read.angle_deg.is_sign_negative() {
        -magnitude
    } else {
        magnitude
    })
}

fn preview_relation(design: &Design, target: usize, text: &str) -> Option<Design> {
    let mut trial =
        crate::EditorSession::with_history(design.clone(), pleochroma_cut_core::History::new());
    trial.set_tier_relation(target, text).ok()?;
    crate::session::check_delivered_relations(&trial.design).ok()?;
    Some(trial.design)
}

/// The signed angle an existing tier would have after setting this relation.
/// A missing target, cycle or refusal anywhere in the resulting chain gives `None`.
#[must_use]
pub fn tier_relation_angle_deg(design: &Design, target: usize, text: &str) -> Option<f64> {
    Some(
        preview_relation(design, target, text)?
            .tiers
            .get(target)?
            .angle_deg,
    )
}

/// The live bar for an existing tier. For a relation, evaluate the entire edit on
/// a copy and measure against its resulting pavilion, including moved followers.
#[must_use]
pub fn tier_angle_live_margin(
    design: &Design,
    target: usize,
    n_d: f64,
    text: &str,
) -> Option<LiveMargin> {
    design.tiers.get(target)?;
    if text.trim_start().starts_with('=') {
        let trial = preview_relation(design, target, text)?;
        angle_live_margin(&trial, n_d, MarginTier::Loaded(target), text)
    } else {
        angle_live_margin(design, n_d, MarginTier::Loaded(target), text)
    }
}

/// The bar of the Tier form: `loaded` is the saved tier the form shows, `None` for a new tier
/// with the typed `name`.
#[must_use]
pub fn form_live_margin(
    design: &Design,
    n_d: f64,
    loaded: Option<usize>,
    name: &str,
    text: &str,
) -> Option<LiveMargin> {
    loaded.map_or_else(
        || angle_live_margin(design, n_d, MarginTier::New { name }, text),
        |index| tier_angle_live_margin(design, index, n_d, text),
    )
}

/// The live critical-angle bar of `tier` typed as `angle_text` on `design` at the design's
/// effective refractive index `n_d` (`Design::effective_refractive_index_with`).
///
/// The text may be a number, arithmetic (`41.5 + 0.3`) or a relation (`=P1 - 2`); it supplies
/// the angle's magnitude only. The side comes from the tier under edit ([`MarginTier`]): a
/// loaded pavilion stays a pavilion; a loaded crown becomes a pavilion only when the evaluated
/// value is sign-negative; a new tier is a pavilion when the evaluated value is sign-negative
/// or its name is a pavilion name; a relation keeps a loaded tier's side and takes its own sign
/// for a new tier ([`side_of`]). A pavilion reads the plain table-only critical-angle margin;
/// a crown reads the crown-window estimate against the design's representative pavilion angle,
/// through the same [`tier_margin`] a saved row's MARGIN cell uses.
///
/// `None` (nothing to show) for text that is not an angle, a magnitude that is not finite or
/// outside `(0, 90]` degrees, an angle at the girdle (within the girdle tolerance of 90
/// degrees), a horizontal angle (`pleochroma_cut_core::is_horizontal_angle`: a table or a
/// culet), a girdle tier, a crown tier in a design with no pavilion tier to estimate against,
/// or a position the design lacks.
#[must_use]
pub fn angle_live_margin(
    design: &Design,
    n_d: f64,
    tier: MarginTier<'_>,
    angle_text: &str,
) -> Option<LiveMargin> {
    let is_relation = angle_text.trim_start().starts_with('=');
    let value = if is_relation {
        relation_angle_deg(design, angle_text)?
    } else {
        eval_number(angle_text, None).ok()?
    };
    let magnitude = usable_angle(value.abs())?;
    if (magnitude - GIRDLE_DEG).abs() < GIRDLE_TOLERANCE_DEG {
        return None;
    }
    let (kind, name, signed) = match tier {
        MarginTier::Loaded(index) => {
            let stored = design.tiers.get(index)?;
            let negative = stored.angle_deg.is_sign_negative();
            let kind = if negative {
                BarSide::Pavilion
            } else {
                BarSide::Crown
            };
            let stored_sign = if negative { -1.0 } else { 1.0 };
            let signed = if is_relation {
                stored_sign * magnitude
            } else {
                value
            };
            (kind, stored.name.as_str(), signed)
        }
        MarginTier::New { name } => (BarSide::New, name, value),
    };
    let block = match side_of(kind, signed, name) {
        AngleSide::Pavilion => Block::Pavilion,
        AngleSide::Crown => Block::Crown,
    };
    let (_, pavilion_deg) = representative_crown_and_pavilion_angles_deg(design);
    let margin = tier_margin(magnitude, block, n_d, pavilion_deg)?;
    Some(LiveMargin {
        text: format!("{:+.1}\u{b0}", margin.margin_deg),
        level: margin.level,
        is_estimate: margin.is_estimate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EditorSession;

    fn design() -> Design {
        EditorSession::from_template(
            pleochroma_cut_core::FreshDesignSpec {
                gear_teeth: 96,
                symmetry_order: 8,
                mirror: true,
                material: pleochroma_cut_core::MaterialSelection::none(),
                preform: pleochroma_cut_core::PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
            },
            1,
        )
        .design
    }

    #[test]
    fn a_pavilion_angle_reads_the_plain_margin_and_a_crown_angle_an_estimate() {
        let design = design();
        let n_d = design.effective_refractive_index();
        let pavilion = angle_live_margin(&design, n_d, MarginTier::New { name: "" }, "-43.0")
            .expect("a pavilion bar");
        assert!(!pavilion.is_estimate);
        assert_eq!(
            pavilion.text,
            format!(
                "{:+.1}\u{b0}",
                pleochroma_cut_core::tier_margin_deg(-43.0, n_d)
            )
        );
        let crown = angle_live_margin(&design, n_d, MarginTier::New { name: "" }, " 34.5 ")
            .expect("a crown bar");
        assert!(crown.is_estimate);
        assert!((0..=2).contains(&crown.level));
    }

    #[test]
    fn nothing_is_shown_for_text_zero_or_a_crown_without_a_pavilion() {
        let design = design();
        let n_d = design.effective_refractive_index();
        let fresh = MarginTier::New { name: "" };
        assert_eq!(angle_live_margin(&design, n_d, fresh, "abc"), None);
        assert_eq!(angle_live_margin(&design, n_d, fresh, "0"), None);
        assert_eq!(angle_live_margin(&design, n_d, fresh, ""), None);
        let empty = EditorSession::fresh().design;
        assert_eq!(angle_live_margin(&empty, 1.54, fresh, "34.5"), None);
    }

    /// A pavilion tier P1 at 43 degrees and a crown tier C1 at 34.5.
    fn two_tiers() -> Design {
        design_with(&[("P1", -43.0), ("C1", 34.5)])
    }

    /// A design with these `(name, angle)` tiers in order.
    fn design_with(tiers: &[(&str, f64)]) -> Design {
        use pleochroma::geometry::meet_solver::MeetConstraint;
        use pleochroma_cut_core::{ConstraintTier, Edit};
        let mut session = EditorSession::fresh();
        for (index, &(name, angle)) in tiers.iter().enumerate() {
            let tier = ConstraintTier {
                angle_deg: angle,
                name: name.to_owned(),
                indices: vec![0.0, 24.0],
                constraint: MeetConstraint::ScaleReference(0.65),
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            };
            session
                .apply(Edit::AddTier { index, tier })
                .expect("a tier is added");
        }
        session.design
    }

    fn edited_session() -> EditorSession {
        let mut session =
            EditorSession::with_history(two_tiers(), pleochroma_cut_core::History::new());
        session.multi_selected.extend([0, 1]);
        session.mark_saved();
        crate::session::tests::saved::seed_pending_notice(&mut session);
        session
    }

    #[test]
    fn new_relation_previews_match_both_signed_commits_at_the_boundaries() {
        use pleochroma_cut_core::Edit;
        for (driver, sign) in [("P1", -1.0_f64), ("C1", 1.0_f64)] {
            let mut session = edited_session();
            let index = session.design.tiers.len();
            let mut target = session.design.tiers[0].clone();
            target.name = "Target".into();
            target.angle_deg = 40.0 * sign;
            session
                .apply(Edit::AddTier {
                    index,
                    tier: target,
                })
                .unwrap();
            let n_d = session.design.effective_refractive_index();
            let fresh = MarginTier::New { name: "" };
            for magnitude in ["0", "89.99995", "90", "91"] {
                let text = format!("={driver} - {driver} + {magnitude}");
                assert_eq!(relation_angle_deg(&session.design, &text), None, "{text}");
                assert_eq!(angle_live_margin(&session.design, n_d, fresh, &text), None);
                assert!(session.set_tier_relation(index, &text).is_err());
            }
            let text = format!("={driver} - {driver} + 89.9999");
            let angle = relation_angle_deg(&session.design, &text).unwrap();
            assert_eq!(angle, sign * 89.9999);
            let bar = angle_live_margin(&session.design, n_d, fresh, &text).unwrap();
            assert_eq!(bar.is_estimate, sign > 0.0);
            session.set_tier_relation(index, &text).unwrap().unwrap();
            assert_eq!(angle, session.design.tiers[index].angle_deg);
            // Ninety degrees is the girdle angle: no bar.
            assert_eq!(angle_live_margin(&session.design, n_d, fresh, "90"), None);
        }
    }

    #[test]
    fn a_new_tier_uses_schedule_order_even_when_the_expression_starts_with_the_crown() {
        let design = two_tiers();
        assert_eq!(relation_angle_deg(&design, "=(C1 + P1) / 2"), Some(-38.75));
    }

    #[test]
    fn an_existing_target_keeps_its_side_and_matches_the_saved_row() {
        use crate::session::tests::saved::session_state;
        use pleochroma::geometry::meet_solver::Block;
        for (index, text, expected, block) in [
            (0, "=C1 + 4", -38.5, Block::Pavilion),
            (1, "=P1 - 4", 39.0, Block::Crown),
        ] {
            let mut session = edited_session();
            let n_d = 1.54;
            let before = session_state(&session);
            let preview = tier_angle_live_margin(&session.design, index, n_d, text).unwrap();
            assert_eq!(
                tier_relation_angle_deg(&session.design, index, text),
                Some(expected)
            );
            assert_eq!(session_state(&session), before);

            session.set_tier_relation(index, text).unwrap().unwrap();
            let actual = session.design.tiers[index].angle_deg;
            assert_eq!(actual, expected);
            let (cell, level) =
                crate::view_model::row_format::tier_margin_and_risk(actual, block, n_d, Some(43.0));
            assert_eq!(preview.text, cell.trim_end_matches(" (est.)"));
            assert_eq!(preview.level, level);
            assert_eq!(preview.is_estimate, index == 1);
            assert_eq!(preview.is_estimate, cell.ends_with(" (est.)"));
        }
    }

    #[test]
    fn an_existing_crown_estimate_uses_its_moved_pavilion_follower() {
        use pleochroma_cut_core::Edit;
        let mut session = edited_session();
        let mut driver = session.design.tiers[1].clone();
        driver.name = "C2".to_owned();
        driver.angle_deg = 39.0;
        session
            .apply(Edit::AddTier {
                index: 2,
                tier: driver,
            })
            .unwrap();
        session.set_tier_relation(0, "C1 + 4").unwrap();
        let n_d = 1.54;
        let expected = format!(
            "{:+.1}°",
            pleochroma_cut_core::crown_window_margin_deg(43.0, 39.0, n_d)
        );
        let preview = tier_angle_live_margin(&session.design, 1, n_d, "=C2").unwrap();
        assert_eq!(preview.text, expected);
        assert!(preview.is_estimate);
        assert_eq!(
            preview.level,
            tier_margin(39.0, Block::Crown, n_d, Some(43.0))
                .expect("a crown margin")
                .level
        );
        session.set_tier_relation(1, "=C2").unwrap();
        assert_eq!(session.design.tiers[0].angle_deg, -43.0);
        assert_eq!(
            Some(preview),
            angle_live_margin(&session.design, n_d, MarginTier::New { name: "" }, "39")
        );
    }

    #[test]
    fn a_rejected_existing_relation_has_no_preview_or_side_effects() {
        use crate::session::tests::saved::session_state;
        use pleochroma_cut_core::Edit;
        let mut session = edited_session();
        let mut driver = session.design.tiers[1].clone();
        driver.name = "C2".to_owned();
        driver.angle_deg = 45.0;
        session
            .apply(Edit::AddTier {
                index: 2,
                tier: driver,
            })
            .unwrap();
        session.set_tier_relation(0, "C1 + 45").unwrap();
        let before = session_state(&session);
        for (target, text) in [
            (0, "=P1"),
            (1, "=P1"),
            (3, "=P1"),
            (1, "=C2"),
            (0, "=C2 + 45"),
        ] {
            assert_eq!(
                tier_relation_angle_deg(&session.design, target, text),
                None,
                "{text}"
            );
            assert_eq!(
                tier_angle_live_margin(&session.design, target, 1.54, text),
                None
            );
            assert_eq!(session_state(&session), before);
            assert!(session.set_tier_relation(target, text).is_err());
            assert_eq!(session_state(&session), before);
        }
    }

    #[test]
    fn arithmetic_reads_the_bar_of_its_result() {
        let design = two_tiers();
        let n_d = design.effective_refractive_index();
        let fresh = MarginTier::New { name: "" };
        let calculated = angle_live_margin(&design, n_d, fresh, "-40 + 0.5").expect("a bar");
        assert_eq!(
            Some(calculated),
            angle_live_margin(&design, n_d, fresh, "-39.5"),
            "the sum reads like the number it makes"
        );
        assert_eq!(angle_live_margin(&design, n_d, fresh, "-40 +"), None);
    }

    #[test]
    fn a_relation_reads_the_bar_of_the_angle_it_would_give() {
        let design = two_tiers();
        let n_d = design.effective_refractive_index();
        let fresh = MarginTier::New { name: "" };
        // P1 is a pavilion tier, so a relation on it stays on the pavilion side.
        assert_eq!(
            angle_live_margin(&design, n_d, fresh, "=P1 - 3"),
            angle_live_margin(&design, n_d, fresh, "-40")
        );
        let crown = angle_live_margin(&design, n_d, fresh, "= C1 + 1.5").expect("a crown bar");
        assert!(crown.is_estimate);
        assert_eq!(Some(crown), angle_live_margin(&design, n_d, fresh, "36"));
        // Not a usable relation: nothing to show.
        for text in ["=", "=Q9 - 3", "=P1 - 60", "=P1 +", "=P1 - 43"] {
            assert_eq!(
                angle_live_margin(&design, n_d, fresh, text),
                None,
                "{text:?}"
            );
        }
    }

    #[test]
    fn an_unsigned_pavilion_angle_reads_the_pavilion_margin() {
        let d = two_tiers();
        let n_d = d.effective_refractive_index();
        let bar =
            angle_live_margin(&d, n_d, MarginTier::Loaded(0), "41.5").expect("a pavilion bar");
        assert_eq!(
            bar.text,
            format!(
                "{:+.1}\u{b0}",
                pleochroma_cut_core::tier_margin_deg(41.5, n_d)
            )
        );
        assert!(!bar.is_estimate);
    }

    #[test]
    fn the_live_bar_of_every_saved_tier_reads_its_rows_margin() {
        let design = Design::new(
            pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 4.0),
            pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
            pleochroma_cut_core::ConstraintTier::standard_round_brilliant(),
        );
        let n_d = design.effective_refractive_index();
        let rows = crate::view_model::rows::tier_items_stale(&design, n_d);
        assert!(!rows.is_empty(), "the brilliant has tier rows");
        let (mut empty_rows, mut plain_rows, mut estimate_rows) = (0_usize, 0_usize, 0_usize);
        for (index, row) in rows.iter().enumerate() {
            let bar = angle_live_margin(&design, n_d, MarginTier::Loaded(index), &row.angle_full);
            if row.margin_text.is_empty() {
                empty_rows += 1;
                assert_eq!(bar, None, "{index} {}", row.name);
                continue;
            }
            let bar = bar.unwrap_or_else(|| panic!("{index} {}", row.name));
            let (cell, estimate) = row
                .margin_text
                .strip_suffix(" (est.)")
                .map_or((row.margin_text.as_str(), false), |cell| (cell, true));
            if estimate {
                estimate_rows += 1;
            } else {
                plain_rows += 1;
            }
            assert_eq!(bar.text, cell, "{index} {}", row.name);
            assert_eq!(bar.level, row.risk_level, "{index} {}", row.name);
            assert_eq!(bar.is_estimate, estimate, "{index} {}", row.name);
        }
        assert!(empty_rows > 0, "the flat and girdle tiers show no bar");
        assert!(plain_rows > 0, "some pavilion tiers show a plain margin");
        assert!(estimate_rows > 0, "some crown tiers show an estimate");
    }

    #[test]
    fn a_relation_on_a_crown_tier_reads_the_crown_side() {
        let d = two_tiers();
        let n_d = d.effective_refractive_index();
        let relation =
            angle_live_margin(&d, n_d, MarginTier::Loaded(1), "=P1 - 3").expect("a crown bar");
        assert!(relation.is_estimate);
        assert_eq!(
            Some(relation),
            angle_live_margin(&d, n_d, MarginTier::Loaded(1), "40")
        );
    }

    #[test]
    fn the_bar_takes_the_side_the_tier_is_saved_on() {
        let d = two_tiers();
        let n_d = d.effective_refractive_index();
        // A loaded crown typed with a minus is saved as a pavilion.
        let moved =
            angle_live_margin(&d, n_d, MarginTier::Loaded(1), "-34.5").expect("a pavilion bar");
        assert!(!moved.is_estimate);
        assert_eq!(
            moved.text,
            format!(
                "{:+.1}\u{b0}",
                pleochroma_cut_core::tier_margin_deg(34.5, n_d)
            )
        );
        // A new tier takes its side from the evaluated value and its name.
        let crown = angle_live_margin(&d, n_d, MarginTier::New { name: "" }, "-41+82")
            .expect("a crown bar");
        assert!(crown.is_estimate);
        for tier in [
            (MarginTier::New { name: "" }, "0-41", 41.0),
            (MarginTier::New { name: "P3" }, "41.5", 41.5),
        ] {
            let pavilion = angle_live_margin(&d, n_d, tier.0, tier.1).expect("a pavilion bar");
            assert!(!pavilion.is_estimate, "{}", tier.1);
            assert_eq!(
                pavilion.text,
                format!(
                    "{:+.1}\u{b0}",
                    pleochroma_cut_core::tier_margin_deg(tier.2, n_d)
                ),
                "{}",
                tier.1
            );
        }
        assert_eq!(
            angle_live_margin(&d, n_d, MarginTier::New { name: "" }, "90"),
            None
        );
    }

    #[test]
    fn no_bar_is_shown_for_an_angle_no_tier_can_have() {
        let d = two_tiers();
        let n_d = d.effective_refractive_index();
        for tier in [MarginTier::Loaded(0), MarginTier::Loaded(1)] {
            for text in [
                "inf",
                "-inf",
                "infinity",
                "1e999",
                "NaN",
                "95",
                "-120",
                "0.0000000001",
            ] {
                assert_eq!(angle_live_margin(&d, n_d, tier, text), None, "{text}");
            }
        }
    }

    #[test]
    fn the_forms_bar_equals_the_saved_row() {
        use AngleSide::{Crown, Pavilion};
        struct Row {
            loaded: Option<usize>,
            name: &'static str,
            text: &'static str,
            angle: f64,
            side: AngleSide,
        }
        let row = |loaded, name, text, angle, side| Row {
            loaded,
            name,
            text,
            angle,
            side,
        };
        let design = two_tiers();
        let n_d = 1.54;
        for case in [
            row(Some(0), "", "41.5+0.3", 41.8, Pavilion),
            row(Some(0), "", "41.5", 41.5, Pavilion),
            row(Some(0), "", "=C1+4", 38.5, Pavilion),
            row(Some(1), "", "34.5+1", 35.5, Crown),
            row(Some(1), "", "=P1-4", 39.0, Crown),
            row(Some(1), "", "-40", 40.0, Pavilion),
            row(None, "P4", "41.5+0.3", 41.8, Pavilion),
            row(None, "", "41.5", 41.5, Crown),
        ] {
            let block = match case.side {
                Pavilion => Block::Pavilion,
                Crown => Block::Crown,
            };
            let bar = form_live_margin(&design, n_d, case.loaded, case.name, case.text)
                .expect(case.text);
            let margin = tier_margin(case.angle, block, n_d, Some(43.0)).expect("a margin");
            assert_eq!(bar.level, margin.level, "{}", case.text);
            assert_eq!(bar.is_estimate, margin.is_estimate, "{}", case.text);
            assert_eq!(bar.is_estimate, case.side == Crown, "{}", case.text);
            assert_eq!(bar.text, format!("{:+.1}\u{b0}", margin.margin_deg), "{}", case.text);
        }
    }

    #[test]
    fn the_forms_bar_is_empty_where_there_is_nothing_to_rate() {
        let design = two_tiers();
        let n_d = 1.54;
        for text in ["abc", "", "0", "90", "91", "=Nobody", "=P1+1"] {
            assert_eq!(
                form_live_margin(&design, n_d, Some(0), "", text),
                None,
                "{text:?}"
            );
        }
        assert_eq!(form_live_margin(&design, n_d, Some(2), "", "41"), None);
        assert_eq!(form_live_margin(&design, n_d, None, "", "abc"), None);
        let crown_only = design_with(&[("C1", 34.5)]);
        assert_eq!(
            form_live_margin(&crown_only, n_d, Some(0), "", "34.5"),
            None
        );
    }

    #[test]
    fn the_ends_of_the_range_are_kept() {
        let d = two_tiers();
        let n_d = d.effective_refractive_index();
        let steep = angle_live_margin(&d, n_d, MarginTier::Loaded(0), "89.99")
            .expect("a pavilion bar just inside 90 degrees");
        assert!(!steep.is_estimate);
        assert_eq!(
            steep.text,
            format!(
                "{:+.1}\u{b0}",
                pleochroma_cut_core::tier_margin_deg(89.99, n_d)
            )
        );
        // Ninety degrees within the girdle tolerance is a girdle angle: no bar.
        assert_eq!(
            angle_live_margin(&d, n_d, MarginTier::Loaded(0), "90"),
            None
        );
        // The flat threshold is the horizontal tolerance of 1e-9 degrees: a facet just
        // under half a degree off the horizontal is still sloping and shows a bar, a
        // ten-billionth of a degree is flat and shows none.
        let shallow = angle_live_margin(&d, n_d, MarginTier::Loaded(0), "0.4999")
            .expect("a sloping facet under half a degree shows a bar");
        assert_eq!(
            shallow.text,
            format!(
                "{:+.1}\u{b0}",
                pleochroma_cut_core::tier_margin_deg(0.4999, n_d)
            )
        );
        assert_eq!(
            angle_live_margin(&d, n_d, MarginTier::Loaded(0), "0.0000000001"),
            None
        );
    }
}
