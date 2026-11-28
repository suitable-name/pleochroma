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
/// They live here so their embedded text does not count against that test's
/// `clippy::too_many_lines` budget.
pub(super) mod real_fixtures {
    /// The bar `crates/pleochroma/examples/meet_solver_validation/main.rs` reports
    /// against: every meet-derived tier within 10%.
    pub(in crate::design::tests) const TOLERANCE: f64 = 0.10;

    /// (name, source text, expected to pass at [`TOLERANCE`]). See
    /// `discard_resolve_gate::discard_and_resolve_gate_on_real_fixtures`.
    pub(in crate::design::tests) const ALL: [(&str, &str, bool); 5] = [
        ("Octahedron", OCTAHEDRON, true),
        ("Mini Square Barion #4", MINI_SQUARE_BARION, false),
        ("Six Main Hilite LB", SIX_MAIN_HILITE, false),
        ("RBC-445", RBC_445, false),
        ("Briolette of India Replica", BRIOLETTE, true),
    ];

    // "Octahedron" (PC 11.020): 2 tiers, one per block, related by mirror symmetry.
    // Each block's tier is its own anchor, so nothing is solved.
    const OCTAHEDRON: &str = "GemCad 4.41\ng 96 48.0\ny 4 n\nI 1.54\n\
         H PC 11.020  Octahedron\n\
         H Steele, Norman W; Seattle F Design, Oct 76\n\
         a 54.74 0.68041 0 72 48 24\n\
         a -54.74 0.68041 0 24 48 72\n";

    // "Mini Square Barion #4" (PC 11.051): 8 tiers across crown and pavilion, with no
    // `G` meet text, so every tier is an implicit `MeetExisting`.
    const MINI_SQUARE_BARION: &str = "GemCad 4.41\ng 96 0.0\ny 4 y\nI 1.54\n\
         H PC 11.051  Mini Square Barion #4\n\
         H (Watermeyer) Steele, Norman W; Seattle F Design, Dec 87\n\
         H Based on Watermeyer, Basil, FACETS, Sep 87 p10 diagram only\n\
         a -90.00 1.00000 0 72 48 24\n\
         a -68.00 0.86149 0 72 48 24\n\
         a -43.00 0.82799 86 10 62 82 38 58 14 34\n\
         a -41.00 0.85443 90 6 66 78 42 54 18 30\n\
         a -43.50 0.85132 0 72 48 24\n\
         a 47.00 0.88285 0 24 48 72\n\
         a 37.00 0.83439 0 24 48 72\n\
         a 0.00 0.62190 0\n";

    // "Six Main Hilite LB" (PC 01.298): 9 tiers, negative gear (mirrored index
    // convention), no stated anchor.
    const SIX_MAIN_HILITE: &str = "GemCad 4.51\ng -96 48.0\ny 6 y\nI 1.54\n\
         H PC 01.298 Six Main Hilite LB\n\
         H Long, R.H. & Steele, N.W.: Seattle F Design, Nov 83, p3\n\
         a 37.00 0.60182 0 16 32 48 64 80\n\
         a 42.00 0.66340 2 14 18 30 34 46 50 62 66 78 82 94\n\
         a 48.93 0.74746 8 24 40 56 72 88\n\
         a 22.00 0.50989 4 12 20 28 36 44 52 60 68 76 84 92\n\
         a 0.00 0.33119 48\n\
         a -43.00 0.71100 0 80 64 48 32 16\n\
         a -45.50 0.73494 94 82 78 66 62 50 46 34 30 18 14 2\n\
         a -48.37 0.76739 88 72 56 40 24 8\n\
         a -90.00 0.99144 94 88 82 78 72 66 62 56 50 46 40 34 30 24 18 14 8 2\n";

    // "RBC-445" (PC 13.156) -- 12 tiers with real prose `G` instructions
    // ("G TCP" / "G PCP", i.e. "table center point"/"pavilion center
    // point", not a stated scale dimension) and named references (`n 1`,
    // `n A`, ...) that partially resolve.
    const RBC_445: &str = include_str!("../../../tests/data/optimize_rbc_445.asc");

    // "Briolette of India Replica" -- 20 tiers, and almost every facet is
    // explicitly NAMED (`n P`, `n 1`, `n 2`, ...), but naming a facet is not the
    // same as this file ever instructing it to meet another named one: there is
    // no `G Meet ...` field anywhere in this raw text, so
    // `meet_tier_inputs_from_asc` classifies every tier here as `MeetExisting`
    // (implicit vertex incidence), not `MeetNamed`.
    const BRIOLETTE: &str = "GemCad 4.56\ng 96 0.0\ny 16 n\nI 2.15\n\
         H Briolette of India Replica\n\
         H by Robert W. Strickland  11/19/96. Based on photo in\n\
         H GIA Diamond Dictionary, 3rd Ed., p. 29.\n\
         H TFG Newsletter, Vol. 17 No. 4, Oct.-Dec. 96, p. 21\n\
         a -90.00 0.48700 9 15 21 27 33 39 45 51 57 63 69 75 81 87 93 3 n P\n\
         a -83.33 0.52267 3 n 1 9 15 21 27 33 39 45 51 57 63 69 75 81 87 93\n\
         a -79.71 0.54850 6 12 18 24 30 36 42 48 54 60 66 72 78 84 90 0 n 2\n\
         a -66.18 0.65694 24 30 36 42 48 54 60 66 72 78 84 90 0 n 3 6 12 18\n\
         a -62.24 0.68964 3 n 4 9 15 21 27 33 39 45 51 57 63 69 75 81 87 93\n\
         a -57.93 0.72861 3 n 5 9 15 21 27 33 39 45 51 57 63 69 75 81 87 93\n\
         a -55.00 0.75845 24 30 36 42 48 54 60 66 72 78 84 90 0 n 6 6 12 18\n\
         a -39.51 0.90361 24 30 36 42 48 54 60 66 72 78 84 90 0 6 n 7 12 18\n\
         a -37.66 0.91970 93 87 81 75 69 63 57 51 45 39 33 27 21 15 9 3 n 8\n\
         a -18.03 1.04662 21 75 9 63 93 51 81 39 69 27 57 15 45 3 n 9 33 87\n\
         a -17.08 1.05050 0 84 72 60 48 36 24 n A 12\n\
         a 86.77 0.47681 6 12 18 24 30 36 42 48 54 60 66 72 78 84 90 0 n a\n\
         a 80.47 0.47085 0 n b 6 12 18 24 30 36 42 48 54 60 66 72 78 84 90\n\
         a 77.27 0.47477 3 n c 9 15 21 27 33 39 45 51 57 63 69 75 81 87 93\n\
         a 72.34 0.49036 3 n d 9 15 21 27 33 39 45 51 57 63 69 75 81 87 93\n\
         a 69.96 0.50432 0 n e 6 12 18 24 30 36 42 48 54 60 66 72 78 84 90\n\
         a 64.62 0.54541 24 30 36 42 48 54 60 66 72 78 84 90 0 n f 6 12 18\n\
         a 62.68 0.56467 9 15 21 27 33 39 45 51 57 63 69 75 81 87 93 3 n g\n\
         a 53.04 0.66763 3 n h 9 15 21 27 33 39 45 51 57 63 69 75 81 87 93\n\
         a 51.38 0.68661 0 12 24 n i 36 48 60 72 84\n";
}

/// The one large (103-tier) real fixture `resolve_dirty_speed_on_a_large_real_design`
/// measures against, pulled out on its own so its ~110 embedded lines don't count
/// against that test's `clippy::too_many_lines` budget.
pub(super) mod large_fixture {
    // "PC 05.115 CrackOtto-Step" by Ottorino Invernizzi: a real `.asc` file from a design
    // catalogue, embedded so the test needs no external file, database or network.
    pub(in crate::design::tests) const PC_05_115_CRACKOTTO_STEP: &str =
        include_str!("../../../tests/data/optimize_cost_probe_crackotto_step.asc");
}
