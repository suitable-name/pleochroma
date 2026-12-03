//! The walks of the Deep Solve, Optimize, Retarget and angle sweep lessons, and the premises they
//! state about the design.

use super::{RICH, Sim, act, events, material, read, walk};
use crate::{
    guide::StartingState,
    material_lookup::{EditorMaterialLookup, resolved_gem_material},
    optimize_view::{
        DEFAULT_STARTS, RunForm, build_run_plan, default_vary_anchored, prepare_anchor_hinges,
        preset_labels,
    },
    retarget::{
        CrownShift, apply_with_anchors, build_shift_plan,
        check::{CheckInputs, check_retarget},
        search::{
            DEFAULT_RANGE_INDEX, EFFORT_CHOICES, RANGE_CHOICES_DEG, SearchInputs, SearchSettings,
            run_search,
        },
    },
    sweep::{SweepRange, apply_sweep_angle, plan_sweep, sweepable_tiers},
};
use pleochroma::optics::LightingPreset;
use pleochroma_cut_core::{
    BuiltinMaterials, CANONICAL_LIGHTING_PRESET, Edit, Risk, SearchHooks, optimize_design_with,
    tier_margin_deg,
};
use std::sync::atomic::AtomicBool;

/// `edit` and then the material choice, as ONE batch, which is how Apply commits a retarget.
fn with_material(edit: Edit, name: &str) -> Edit {
    let mut edits = match edit {
        Edit::Batch(edits) => edits,
        single => vec![single],
    };
    edits.push(Edit::SetMaterial {
        material: Box::new(material(name)),
    });
    Edit::Batch(edits)
}

/// The Retarget dialog in Shift mode: the proposal for `target`, its verdict (which must allow
/// Apply), and Apply.
fn retarget_by_shift(sim: &mut Sim, target: &str) {
    let design = sim.session.design.clone();
    let resolved = material(target).resolve(&BuiltinMaterials);
    let plan = build_shift_plan(&design, &resolved, CrownShift::default(), &[]);
    let check = check_retarget(&CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        lighting: LightingPreset::RingLights,
    });
    assert!(
        check.allows_apply(),
        "the lesson applies a Shift to {target}: {}",
        check.validity.headline()
    );
    // The checked candidate's own edit: the projection may turn a moving tier by a little more
    // or less than the plan asked for, so the plan's angles combined with the check's masts
    // would be a state nobody validated (and Apply, which re-validates, could refuse it).
    let edit = check.validated_edit(&design).expect("preserved retarget");
    sim.apply(with_material(edit, target));
    assert_eq!(
        Some(&sim.session.design.tiers),
        check.candidate.as_ref().map(|candidate| &candidate.tiers),
        "the lesson applies exactly the state the check validated"
    );
}

/// The Retarget dialog in Optimize mode: a search for `target` with the lesson's own effort
/// (Quick, the first of the list), its best option, and Apply.
fn retarget_by_search(sim: &mut Sim, target: &str) {
    let design = sim.session.design.clone();
    let resolved = material(target).resolve(&BuiltinMaterials);
    let plan = build_shift_plan(&design, &resolved, CrownShift::default(), &[]);
    let settings = SearchSettings {
        evaluations: EFFORT_CHOICES[0],
        ..SearchSettings::default()
    };
    let report = run_search(
        &SearchInputs {
            design: &design,
            plan: &plan,
            current_gem: None,
            lighting: LightingPreset::RingLights,
            settings: &settings,
        },
        &AtomicBool::new(false),
        &|_, _| {},
    )
    .expect("the search runs");
    let best = report
        .candidates
        .first()
        .expect("the search offers at least one option");
    let proposal = plan.with_angles(&design, &best.angles).proposal();
    let edit = apply_with_anchors(&design, &proposal, &best.anchors).expect("preserved retarget");
    sim.apply(with_material(edit, target));
    assert_eq!(
        sim.session.design.tiers, best.design.tiers,
        "the lesson applies exactly the option the search validated"
    );
}

#[test]
fn the_deep_solve_lesson_can_be_played() {
    walk(
        "optimizing-deep-solve",
        vec![
            read(),
            act(|sim| sim.raise(events::DEEP_SOLVE_STARTED)),
            act(|sim| sim.raise(events::DEEP_SOLVE_FINISHED)),
            read(),
        ],
    );
}

#[test]
fn the_optimize_lesson_can_be_played() {
    walk(
        "optimizing-optimize",
        vec![
            act(|sim| sim.set_material("Quartz")),
            act(|sim| sim.open_tab(2)),
            act(|sim| sim.raise(events::OPTIMIZE_PRESET_CHOSEN)),
            act(|sim| sim.raise(events::OPTIMIZE_RANGES_OPENED)),
            act(|sim| sim.raise(events::OPTIMIZE_FINISHED)),
            act(|sim| sim.raise(events::OPTIMIZE_CANDIDATE_PICKED)),
            // Apply this candidate: the picked candidate's angles go in as one edit.
            act(|sim| sim.set_angle("Crown Main", "35.5")),
            read(),
        ],
    );
}

#[test]
fn the_optimize_tab_says_what_the_lesson_says_it_says() {
    assert!(preset_labels().contains(&"Low Windowing"));
    // "Vary anchored tiers" starts ticked on a design where every tier is pinned.
    let sim = Sim::start(&StartingState::Template(RICH));
    assert!(default_vary_anchored(&sim.session.design));
}

/// The lesson's own run: Quartz, Low Windowing, Budget 100, Candidates 2 and the tab's other
/// defaults. The step "Read and pick a candidate" needs a candidate row. The Standard Round
/// Brilliant gives none here (its break-facet network breaks a meet or scores no better), which
/// is why the lesson starts from the Rich Teaching Design.
#[test]
fn the_lesson_design_gives_the_short_search_a_candidate() {
    let mut sim = Sim::start(&StartingState::Template(RICH));
    sim.set_material("Quartz");
    let design = sim.session.design.clone();
    let preset_index = preset_labels()
        .iter()
        .position(|label| *label == "Low Windowing")
        .expect("the Objective list offers Low Windowing");
    let plan = build_run_plan(
        &design,
        &RunForm {
            preset_index,
            weight_windowing: "1.0",
            weight_extinction: "1.0",
            weight_tilt_brilliance: "1.0",
            yield_weight: 0.0,
            tone: 0.0,
            weight_lively: 0.0,
            vary_anchored: default_vary_anchored(&design),
            keep_girdle: true,
            keep_look: false,
            budget_text: "100",
            starts: DEFAULT_STARTS,
            seed_text: "0",
            polish: true,
            candidates: 2,
            ranges: &[],
        },
        CANONICAL_LIGHTING_PRESET,
    )
    .expect("the lesson's settings read");
    let mut options = plan.options;
    prepare_anchor_hinges(&design, &mut options, None).expect("the lesson's design solves");
    let material = resolved_gem_material(&design.material, &EditorMaterialLookup::new(&[]));

    let result = optimize_design_with(
        &design,
        &material,
        &plan.config,
        &options,
        &SearchHooks::default(),
    )
    .expect("the search runs");

    assert!(
        !result.candidates.is_empty(),
        "the lesson's search found no candidate in {} evaluation(s)",
        result.outcome.evaluations
    );
    assert!(
        result
            .candidates
            .iter()
            .all(|candidate| candidate.score <= result.outcome.before_score),
        "a candidate is never worse than the stone the search started from"
    );
}

/// The lesson's own form with "Keep the Design's Look" on: the run goes through and reports that it
/// searched with the look kept. Whether it finds a candidate is not asserted here.
#[test]
fn the_lesson_design_runs_with_the_look_kept() {
    let mut sim = Sim::start(&StartingState::Template(RICH));
    sim.set_material("Quartz");
    let design = sim.session.design.clone();
    let preset_index = preset_labels()
        .iter()
        .position(|label| *label == "Low Windowing")
        .expect("the Objective list offers Low Windowing");
    let plan = build_run_plan(
        &design,
        &RunForm {
            preset_index,
            weight_windowing: "1.0",
            weight_extinction: "1.0",
            weight_tilt_brilliance: "1.0",
            yield_weight: 0.0,
            tone: 0.0,
            weight_lively: 0.0,
            vary_anchored: default_vary_anchored(&design),
            keep_girdle: true,
            keep_look: true,
            budget_text: "100",
            starts: DEFAULT_STARTS,
            seed_text: "0",
            polish: true,
            candidates: 2,
            ranges: &[],
        },
        CANONICAL_LIGHTING_PRESET,
    )
    .expect("the lesson's settings read");
    let mut options = plan.options;
    prepare_anchor_hinges(&design, &mut options, None).expect("the lesson's design solves");
    let material = resolved_gem_material(&design.material, &EditorMaterialLookup::new(&[]));

    let result = optimize_design_with(
        &design,
        &material,
        &plan.config,
        &options,
        &SearchHooks::default(),
    )
    .expect("the search runs with the look kept");

    assert!(result.keep_look, "the run searched with the look kept");
}

#[test]
fn the_retarget_lessons_say_what_the_dialog_starts_with() {
    // Range 6 degrees either side, Effort Quick (100 steps) is the first choice of the list.
    assert!((RANGE_CHOICES_DEG[DEFAULT_RANGE_INDEX] - 6.0).abs() < 1e-12);
    assert_eq!(EFFORT_CHOICES[0], 100);
    let settings = SearchSettings::default();
    assert!((settings.range_deg - 6.0).abs() < 1e-12);
    assert_eq!(settings.keep, 3, "up to three options are listed");
    // "How Shift works" says the crown follows the pavilion's stretch, which is the policy the
    // dialog starts with and `retarget_by_shift` / `retarget_by_search` use.
    let crown = CrownShift::default();
    assert!(crown.follow_pavilion && !crown.scale_by_ratio);
}

#[test]
fn the_retarget_shift_lesson_can_be_played() {
    walk(
        "optimizing-retarget-shift",
        vec![
            act(|sim| sim.set_material("Sapphire")),
            read(),
            act(|sim| retarget_by_shift(sim, "Quartz")),
            act(Sim::undo),
            read(),
        ],
    );
}

/// "How Shift works" and "Retarget to quartz" say where the pavilion main stands in the two
/// materials and where the Shift puts it: these are the figures the dialog's table shows.
#[test]
fn the_shift_lesson_states_the_margins_the_dialog_shows() {
    let mut sim = Sim::start(&StartingState::Template(RICH));
    sim.set_material("Sapphire");
    let design = sim.session.design.clone();
    let pavilion = sim.row("Pavilion Main");
    let crown = sim.row("Crown Main");
    let index = |name: &str| material(name).resolve(&BuiltinMaterials).n_d;
    let old = design.tiers[pavilion].angle_deg;
    assert!(
        tier_margin_deg(old, index("Sapphire")) > 5.0,
        "more than 5 degrees over sapphire's critical angle"
    );
    let in_quartz = tier_margin_deg(old, index("Quartz"));
    assert!(
        (-1.0..0.0).contains(&in_quartz),
        "a little under quartz's critical angle, not {in_quartz}"
    );

    let quartz = material("Quartz").resolve(&BuiltinMaterials);
    let plan = build_shift_plan(&design, &quartz, CrownShift::default(), &[]);
    assert!(
        plan.part > 0.0 && plan.part < 1.0,
        "the pavilion moves by a part of the change of the critical angle, not {}",
        plan.part
    );
    let row = |tier: usize| {
        plan.rows
            .iter()
            .find(|row| row.tier_index == tier)
            .expect("the plan lists the tier")
    };
    let main = row(pavilion);
    let steeper = main.new_angle.abs() - main.old_angle.abs();
    assert!(
        steeper > 2.0 && steeper < 3.0,
        "a little over 2 degrees steeper, not {steeper}"
    );
    let margin = main.margin_deg.expect("a pavilion row has a margin");
    assert!(
        (margin - 2.0).abs() < 1e-6,
        "2 degrees over quartz's critical angle, not {margin}"
    );
    assert_eq!(main.risk, Some(Risk::Safe), "which reads Safe");
    assert!(
        row(crown).new_angle > row(crown).old_angle,
        "the crown main follows the pavilion"
    );
    assert!(
        plan.notes
            .iter()
            .any(|note| note.starts_with("The pavilion moves by ") && note.ends_with("no further.")),
        "a note says how far the pavilion moves, and why no further: {:?}",
        plan.notes
    );
}

/// "How Shift works" says a move into a material with a higher index changes no angle.
#[test]
fn a_shift_to_a_higher_index_moves_no_angle_and_changes_the_material() {
    let mut sim = Sim::start(&StartingState::Template(RICH));
    sim.set_material("Quartz");
    let before = sim.session.design.clone();
    let sapphire = material("Sapphire").resolve(&BuiltinMaterials);
    let plan = build_shift_plan(&before, &sapphire, CrownShift::default(), &[]);
    assert!(plan.changes_nothing(), "no angle has to move");
    assert!(
        plan.notes
            .iter()
            .any(|note| note.starts_with("No angle has to move")),
        "{:?}",
        plan.notes
    );
    retarget_by_shift(&mut sim, "Sapphire");
    assert_eq!(
        sim.session.design.tiers, before.tiers,
        "Apply leaves every tier as it is"
    );
    assert_eq!(
        sim.session.design.material.name.as_deref(),
        Some("Sapphire"),
        "and changes the material"
    );
    sim.undo();
    assert_eq!(
        sim.session.design.material.name, before.material.name,
        "one undo takes the material back"
    );
}

#[test]
fn a_shift_to_quartz_moves_the_pavilion_and_is_one_undo_step() {
    let mut sim = Sim::start(&StartingState::Template(RICH));
    sim.set_material("Sapphire");
    let before = sim.session.design.clone();
    retarget_by_shift(&mut sim, "Quartz");
    let pavilion = sim.row("Pavilion Main");
    assert!(
        sim.session.design.tiers[pavilion].angle_deg.abs() - before.tiers[pavilion].angle_deg.abs()
            > 1.0,
        "the pavilion main gets steeper"
    );
    sim.undo();
    let angles = |design: &pleochroma_cut_core::Design| -> Vec<f64> {
        design.tiers.iter().map(|tier| tier.angle_deg).collect()
    };
    assert_eq!(
        angles(&sim.session.design),
        angles(&before),
        "one undo takes every angle back"
    );
    assert_eq!(
        sim.session.design.material.name, before.material.name,
        "and the material"
    );
}

#[test]
fn the_retarget_optimize_lesson_can_be_played() {
    walk(
        "optimizing-retarget-optimize",
        vec![
            act(|sim| sim.set_material("Sapphire")),
            read(),
            act(|sim| retarget_by_search(sim, "Quartz")),
            act(Sim::undo),
            read(),
        ],
    );
}

#[test]
fn the_sweep_lesson_can_be_played() {
    walk(
        "optimizing-sweep",
        vec![
            read(),
            act(|sim| {
                let pavilion = sim.row("Pavilion Main");
                apply_sweep_angle(&mut sim.session, pavilion, -42.0).expect("the angle is used");
                sim.solved = false;
            }),
            act(Sim::undo),
            read(),
        ],
    );
}

#[test]
fn the_sweep_can_reach_the_pavilion_and_marks_the_current_angle() {
    let sim = Sim::start(&StartingState::Template(RICH));
    let pavilion = sim.row("Pavilion Main");
    let tiers = sweepable_tiers(&sim.session.design);
    assert!(tiers.contains(&pavilion), "the pavilion main can be swept");
    assert!(
        !tiers.contains(&sim.row("Table")) && !tiers.contains(&sim.row("Girdle")),
        "the table and the girdle cannot"
    );
    let plan = plan_sweep(
        &sim.session.design,
        pavilion,
        SweepRange {
            from_deg: -42.0,
            to_deg: -38.0,
            step_deg: 1.0,
        },
    )
    .expect("the range is fine");
    assert_eq!(plan.angles.len(), 5, "-42, -41, -40, -39 and -38");
    assert!((plan.angles[plan.current_row] + 40.0).abs() < 1e-9);
}
