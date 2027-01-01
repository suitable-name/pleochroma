//! Tests for [`super::build_proposal`]/[`super::apply`], the plan and their shared helpers.
//!
//! The shared fixtures live in [`super::test_fixtures`]; the helpers of these tests live here.
//! `shift_arithmetic` (what the Shift moves and by how much), `apply_and_gate` (apply, undo,
//! risk bands, the legacy meet gate, the exported `.asc`, the catalogue and applying a
//! retarget through the session), `plan_rows` (the
//! table, the range guards, the crown estimates, the row views and the rows of tiers that
//! follow a relation), `crown_stretch` (the crown follows the pavilion's stretch),
//! `row_risk` (the words of the Risk column),
//! `shift_part` (the part of the change the Shift plans and the check that holds it),
//! `outcomes` (checked geometry and the strategy shown in the dialog),
//! `opposing` (followers with competing angle requirements) and
//! `targets` (target selection, source indices and geometry-specific optics).

mod apply_and_gate;
mod crown_stretch;
pub(super) mod opposing;
mod outcomes;
mod plan_rows;
mod row_risk;
mod shift_arithmetic;
mod shift_part;
mod signed_masts;
mod source_index;
mod targets;

use super::{
    view::{NO_VALUE, NOT_CHANGED_LABEL, RowRisk, plan_row_view},
    *,
};
use crate::{
    retarget::test_fixtures::{
        brilliant_at, brilliant_with_a_follower, follow, selection_named, target_at, tier_named,
    },
    view_model::row_format::representative_crown_and_pavilion_angles_deg,
};
use pleochroma_cut_core::{
    ConstraintTier, History, MaterialSelection, PreformSpec, ScheduleMeta, crown_window_margin_deg,
    optics_hints::AngleGuard, retarget_angle_deg, tier_margin_deg,
};
use pleochroma_vault::test_designs::{self, TestDesign};

thread_local! {
    pub(super) static OPTIMIZER_GEM: std::cell::Cell<Option<GemMaterial>> =
        const { std::cell::Cell::new(None) };
    pub(super) static OPTIMIZER_CONFIG: std::cell::Cell<Option<OptimizeConfig>> =
        const { std::cell::Cell::new(None) };
}

/// Builds a real `Design` with genuine meet-derived structure from a raw `.asc`
/// text: every tier keeps its file's real `MeetConstraint`, except that each
/// crown/pavilion/girdle `Block` present gets exactly one bootstrapped
/// `ScaleReference` (that block's first tier's real recorded mast) when the
/// file stated no explicit anchor of its own.
fn design_with_real_meet_structure(text: &str) -> Design {
    let schedule = pleochroma_formats::asc::parse_asc(text).expect("fixture must parse");
    Design::from_asc_schedule_with_meets(PreformSpec::block(2.0, 1.0, 2.0), &schedule)
}

/// "RBC-445" (PC 13.156) -- a small, genuinely meet-derived design (not a
/// synthetic worst case), the right fixture for exercising real editor behavior. Its text comes
/// from the design library (`pleochroma_vault::test_designs`); `None` when the library or the
/// design is missing, and the test then skips itself.
fn rbc_445() -> Option<Design> {
    let text = test_designs::asc(TestDesign::Rbc445)?;
    // The raw fixture text only carries the legacy `I 1.54` schedule field;
    // giving the design a real Diamond `MaterialSelection` makes
    // `effective_refractive_index` return Diamond's own resolved n_D (~2.417)
    // instead of the unrelated legacy 1.54 figure.
    let mut design = design_with_real_meet_structure(&text);
    design.material = selection_named("Diamond");
    Some(design)
}

pub(super) fn plan_for(
    design: &Design,
    target: &StoneMaterial,
    crown: CrownShift,
    custom: &[GemMaterial],
) -> RetargetPlan {
    build_plan(design, target, crown, custom).expect("valid source index")
}

fn shift_for(
    design: &Design,
    target: &StoneMaterial,
    crown: CrownShift,
    custom: &[GemMaterial],
) -> RetargetPlan {
    build_shift_plan(design, target, crown, custom).expect("valid source index")
}

pub(super) fn resolved(selection: &MaterialSelection) -> StoneMaterial {
    view::resolved_material_from_selection(selection, &[], f64::NAN)
        .expect("explicit test material")
}

fn quartz() -> StoneMaterial {
    resolved(&selection_named("Quartz"))
}

fn diamond_n_d() -> f64 {
    pleochroma_cut_core::built_in_refractive_index("Diamond").unwrap()
}

/// The whole change of the critical angle: the rows `build_plan` plans. A pinned fixture such
/// as RBC-445 (three tiers keep their masts while their angles shift) is refused by
/// `build_proposal`'s preservation gate, so the tests of the ARITHMETIC (which tier moves by
/// how much, which crown policy, which index it starts from) read the rows here; what the gate
/// refuses, and what it lets through, is pinned by
/// `build_proposal_refuses_a_pinned_design_instead_of_detaching_its_meets` and
/// `build_proposal_returns_the_plans_rows_when_nothing_moves`.
fn whole_change_rows(
    design: &Design,
    target: &StoneMaterial,
    crown: CrownShift,
    custom: &[GemMaterial],
) -> RetargetProposal {
    plan_for(design, target, crown, custom).proposal()
}

/// The RBC-445 tiers `classify_blocks` actually reports as `Block::Pavilion` --
/// notably NOT the two tiers authored at exactly -90 degrees (indices 2 and
/// 3): a facet at plus or minus 90 degrees from the girdle plane classifies as
/// `Block::Girdle`, not as an extreme pavilion angle.
fn true_pavilion_indices(design: &Design) -> Vec<usize> {
    let blocks = classify_blocks(&design.meet_tier_inputs());
    (0..design.tiers.len())
        .filter(|&i| blocks[i] == Block::Pavilion)
        .collect()
}

/// Every kind of crown policy. The first is the default (follow the pavilion), then the
/// explicit fractions (`follow_pavilion` off), the ratio rules, the fixed crown, and a
/// fraction with `follow_pavilion` left on (which must behave as follow).
fn crown_policies() -> [CrownShift; 7] {
    [
        CrownShift::default(),
        CrownShift {
            fraction: 0.33,
            ..CrownShift::fixed()
        },
        CrownShift {
            fraction: 1.0,
            ..CrownShift::fixed()
        },
        CrownShift {
            scale_by_ratio: true,
            ..CrownShift::fixed()
        },
        CrownShift {
            fraction: 0.5,
            scale_by_ratio: true,
            follow_pavilion: false,
        },
        CrownShift::fixed(),
        CrownShift {
            fraction: 0.33,
            follow_pavilion: true,
            ..CrownShift::fixed()
        },
    ]
}

/// RBC-445 on Quartz, or `None` without the design library (see `rbc_445`).
fn quartz_design() -> Option<Design> {
    let mut design = rbc_445()?;
    design.material = selection_named("Quartz");
    Some(design)
}

fn diamond_resolved() -> StoneMaterial {
    resolved(&selection_named("Diamond"))
}
