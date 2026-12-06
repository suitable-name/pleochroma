//! Shared real `.asc` fixtures for [`super`]'s topic modules.
//!
//! It also holds [`design_with_real_meet_structure`], which turns one of them into a real
//! [`Design`] with genuine meet-derived structure (unlike the all-pinned import of
//! [`Design::from_asc_schedule`]).

use crate::{design::Design, preform::PreformSpec};
use pleochroma::geometry::meet_solver::{
    Block, MeetConstraint, MeetTierInput, classify_blocks, meet_tier_inputs_from_asc,
};
use pleochroma_formats::asc::AscSchedule;

/// The solver inputs of `schedule` as its `G`-field text classifies them, plus one
/// bootstrapped [`MeetConstraint::ScaleReference`] at the recorded mast of the first tier of
/// each crown, pavilion and girdle block that states none.
pub(super) fn anchored_meet_inputs(schedule: &AscSchedule) -> Vec<MeetTierInput> {
    let mut inputs = meet_tier_inputs_from_asc(schedule);
    let blocks = classify_blocks(&inputs);
    for block in [Block::Crown, Block::Pavilion, Block::Girdle] {
        let anchored = inputs
            .iter()
            .zip(&blocks)
            .any(|(t, &b)| b == block && matches!(t.constraint, MeetConstraint::ScaleReference(_)));
        if anchored {
            continue;
        }
        if let Some(i) = (0..inputs.len()).find(|&i| blocks[i] == block) {
            inputs[i].constraint = MeetConstraint::ScaleReference(schedule.tiers[i].mast);
        }
    }
    inputs
}

/// Builds a real `Design` with genuine meet-derived structure.
///
/// Its `MeetExisting` and `MeetNamed` tiers are as the file's `G`-field text classifies
/// them, plus one bootstrapped [`MeetConstraint::ScaleReference`] per crown, pavilion and
/// girdle block ([`anchored_meet_inputs`], the anchoring of `worst_meet_derived_rel_err`).
/// Tests use it when they need an editable [`Design`], not a rederived mast list.
///
/// This is deliberately NOT what [`Design::from_asc_schedule`] produces, which pins every
/// tier to a `ScaleReference`: a solve of such a design has nothing to derive.
pub(super) fn design_with_real_meet_structure(name: &str, text: &str) -> Design {
    let schedule = pleochroma_formats::asc::parse_asc(text)
        .unwrap_or_else(|e| panic!("{name}: must parse: {e}"));
    Design::from_asc_schedule_with_meets(PreformSpec::block(2.0, 1.0, 2.0), &schedule)
}

/// The five real `.asc` fixtures checked by
/// `discard_resolve_gate::discard_and_resolve_gate_on_real_fixtures`.
///
/// They live here so their setup does not count against that test's
/// `clippy::too_many_lines` budget.
pub(super) mod real_fixtures {
    use pleochroma_vault::test_designs::{self, TestDesign};

    /// The bar `crates/pleochroma/examples/meet_solver_validation/main.rs` reports
    /// against: every meet-derived tier within 10%.
    pub(in crate::design::tests) const TOLERANCE: f64 = 0.10;

    /// (name, source text, expected to pass at [`TOLERANCE`]). See
    /// `discard_resolve_gate::discard_and_resolve_gate_on_real_fixtures`.
    ///
    /// The designs come from the design library (`pleochroma_vault::test_designs`); one that is
    /// missing from it is left out and the others remain.
    pub(in crate::design::tests) fn all() -> Vec<(&'static str, String, bool)> {
        let wanted = [
            ("Octahedron", TestDesign::Octahedron, true),
            (
                "Mini Square Barion #4",
                TestDesign::MiniSquareBarion4,
                false,
            ),
            ("Six Main Hilite LB", TestDesign::SixMainHiliteLb, false),
            ("RBC-445", TestDesign::Rbc445, false),
            (
                "Briolette of India Replica",
                TestDesign::BrioletteOfIndia,
                true,
            ),
        ];
        let mut fixtures = Vec::new();
        for (name, design, passes) in wanted {
            let Some(text) = test_designs::asc(design) else {
                continue;
            };
            // The library files wrap a long tier line onto an indented continuation line, and
            // Briolette carries `F` footnote lines. These fixtures were written with every
            // tier on one line and no footnotes, so the text is put in that form: the tiers
            // are the same, only the line breaks and the footnotes differ.
            fixtures.push((name, one_line_tiers(&text), passes));
        }
        fixtures
    }

    /// `text` with each indented continuation line joined to the line before it and the
    /// `F` footnote lines dropped.
    fn one_line_tiers(text: &str) -> String {
        let mut out = String::new();
        for line in text.lines() {
            if line.starts_with(' ') {
                out.push(' ');
                out.push_str(line.trim());
            } else if !line.starts_with("F ") {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(line);
            }
        }
        out.push('\n');
        out
    }
}

/// The one large (103-tier) real fixture `resolve_dirty_speed_on_a_large_real_design`
/// measures against.
pub(super) mod large_fixture {
    use pleochroma_vault::test_designs::{self, TestDesign};

    /// "PC 05.115 CrackOtto-Step" by Ottorino Invernizzi: a real `.asc` file from a design
    /// catalogue, read from the design library (`pleochroma_vault::test_designs`); `None`
    /// when the library or the design is missing, and the test skips itself.
    pub(in crate::design::tests) fn pc_05_115_crackotto_step() -> Option<String> {
        test_designs::asc(TestDesign::CrackOttoStep)
    }
}
