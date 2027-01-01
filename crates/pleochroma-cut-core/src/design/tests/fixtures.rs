//! Shared real `.asc` fixtures for [`super`]'s topic modules.
//!
//! It also holds [`design_with_real_meet_structure`], which turns one of them into a real
//! [`Design`] with genuine meet-derived structure (unlike the all-pinned import of
//! [`Design::from_asc_schedule`]).

use crate::{
    design::{ConstraintTier, Design, ScheduleMeta},
    preform::PreformSpec,
};
use pleochroma::{
    geometry::meet_solver::{
        Block, MeetConstraint, MeetTierInput, SolvedTier, classify_blocks,
        meet_tier_inputs_from_asc,
    },
    optics::materials::GemMaterial,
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
pub fn design_with_real_meet_structure(name: &str, text: &str) -> Design {
    let schedule = pleochroma_formats::asc::parse_asc(text)
        .unwrap_or_else(|e| panic!("{name}: must parse: {e}"));
    Design::from_asc_schedule_with_meets(PreformSpec::block(2.0, 1.0, 2.0), &schedule)
}

pub use crate::test_support::PENTALUME_FREED;

/// The published Pentalume Sapphire (`designs/Pentalume_Sapphire/Pentalume_Sapphire.asc`),
/// whose depths are the meet-point re-issue's. Inlined verbatim, line endings aside. The one copy
/// of the text: the cut-meets and cutting-sheet tests read it from here.
pub const PENTALUME_REISSUE: &str = "\
GemCad 5.0
g 80 0
y 5 y
I 1.7680773735046387
H Pentalume Sapphire
H Designed by Niklas Gussek
a -44.6 0.7320997926 0 n P1_Five_broad_mains 16 32 48 64
a 90 1 0 n G1_Five_long_sides 16 32 48 64 G Set stone size.
a -41.9 0.7652954996 3 n P2_Ten_culet_splits 13 19 29 35 45 51 61 67 77
a 90 1.1280169178 8 n G2_Five_clipping_flats 24 40 56 72
a -44.4 0.8192817262 8 n P3_Five_corner_guards 24 40 56 72
a 37.9 0.6474728844 0 n C1_Five_broad_bezels 16 32 48 64
a 32 0.6334255166 8 n C2_Five_corner_bezels 24 40 56 72
a 29.9 0.5941508544 4 n C3_Ten_stars 12 20 28 36 44 52 60 68 76
a 0 0.3662153277 n Table
";

/// The standard round brilliant on a 2 x 1 x 2 block: the one design the export and cutting sheet
/// tests share.
pub fn round_brilliant_design() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// A custom [`GemMaterial`] named `"My Garnet"` with the given `n_D`.
pub fn custom_garnet(n_d: f32) -> GemMaterial {
    let mut gem = GemMaterial::diamond();
    gem.name = "My Garnet".to_string();
    gem.dispersion = pleochroma::optics::dispersion::DispersionModel::Cauchy {
        a: n_d,
        b: 0.0,
        c: 0.0,
    };
    gem
}

/// The round brilliant with its lower girdle (tier 6) cut to a corner of the girdle (tier 4) and
/// the pavilion mains (tier 5), solved.
pub fn brilliant_with_a_picked_lower_girdle() -> (Design, Vec<SolvedTier>) {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let solved = design.solve().expect("every tier is pinned");
    let corner = design
        .pick_corners(&solved, 6)
        .expect("the stone closes")
        .into_iter()
        .find(|corner| corner.tiers == [4, 5])
        .expect("the girdle and the pavilion mains form a corner");
    let edit = design
        .meet_pick_edit(6, &corner)
        .expect("every tier at the corner is named");
    design.apply_edit(edit).expect("the batch applies");
    let solved = design.solve().expect("the picked design solves");
    (design, solved)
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
    pub(in crate::design::tests) fn crackotto_step_pc_05_115() -> Option<String> {
        test_designs::asc(TestDesign::CrackOttoStep)
    }
}
