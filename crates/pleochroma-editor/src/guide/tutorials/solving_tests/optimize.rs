//! The walks of the Deep Solve, Optimize, Retarget and angle sweep lessons, and the premises they
//! state about the design.

use super::{RICH, Sim, act, events, guide_named, material, read, walk};
use crate::{
    guide::{
        Goal, GoalContext, GuideFacts, InspectorTab, OptimizeView, StartingState, StepField,
        UiFact, goal_met,
    },
    material_lookup::{MaterialProblem, design_stone_material},
    optimize_view::{
        DEFAULT_STARTS, RunForm, Toggle, Toggles, apply_candidate, build_candidate_preview_design,
        build_run_plan, default_vary_anchored, prepare_anchor_hinges, prepare_optimize_material,
        preset_labels,
    },
    retarget::{
        CrownShift, RetargetPlan, apply_with_anchors, build_shift_plan,
        check::{CheckInputs, MetricsRequest, check_retarget},
        retarget_edit,
        search::{
            DEFAULT_RANGE_INDEX, EFFORT_CHOICES, RANGE_CHOICES_DEG, SearchInputs, SearchSettings,
            run_search,
        },
        take_target_material,
        view::resolved_material_from_selection_for_design,
    },
    solve_policy::design_to_gpu_planes_from_solved,
    sweep::{SweepRange, apply_sweep_angle, plan_sweep, sweepable_tiers},
};
use pleochroma::{
    cast::f64_to_f32,
    optics::materials::GemMaterial,
    render_setup::{material_for_stone, measure_model_width},
};
use pleochroma_cut_core::{
    CANONICAL_LIGHTING_PRESET, Design, Edit, MaterialSelection, OptimizeResult, Risk, SearchHooks,
    optimize_design_with, tier_margin_deg,
};
use std::sync::atomic::AtomicBool;

fn lesson_shift_plan(
    design: &Design,
    target: &MaterialSelection,
) -> Result<RetargetPlan, MaterialProblem> {
    let target = resolved_material_from_selection_for_design(target, &[], design)?;
    build_shift_plan(design, &target, CrownShift::default(), &[])
}

/// Retarget commits the checked geometry and the exact target selection as one undo step.
fn apply_retarget(sim: &mut Sim, edit: Edit, target: &MaterialSelection, checked: &Design) {
    let mut expected = checked.clone();
    take_target_material(&mut expected, target).expect("the target material applies");
    sim.apply(retarget_edit(&sim.session.design, edit, Some(target)));
    assert_eq!(
        sim.session.design, expected,
        "Apply delivers the validated tiers, constraints, relations, and target material"
    );
    assert!(sim.session.design.tier_ids_eq(&expected));
}

/// The Retarget dialog in Shift mode: the proposal for `target`, its verdict (which must allow
/// Apply), and Apply.
fn retarget_by_shift(sim: &mut Sim, target: &str) {
    let design = &sim.session.design;
    let source = design_stone_material(design, &[]).expect("the lesson's source material resolves");
    let selection = material(target);
    let plan = lesson_shift_plan(design, &selection).expect("the lesson's Shift plan builds");
    let check = check_retarget(&CheckInputs {
        girdle: None,
        design,
        plan: &plan,
        current_gem: Some(&source),
        metrics: MetricsRequest::Measure,
    });
    assert!(
        check.allows_apply(),
        "the lesson applies a Shift to {target}: {}",
        check.validity.headline()
    );
    assert!(check.metrics.current_in_current.is_some());
    // Apply the projected angles and masts together, exactly as the check delivered them.
    let edit = check.validated_edit(design).expect("preserved retarget");
    let checked = check
        .candidate
        .as_ref()
        .expect("the check carries a candidate");
    apply_retarget(sim, edit, &selection, checked);
}

/// The Retarget dialog in Optimize mode: a search for `target` with the lesson's own effort
/// (Quick, the first of the list), its best option, and Apply.
fn retarget_by_search(sim: &mut Sim, target: &str) {
    let design = &sim.session.design;
    let source = design_stone_material(design, &[]).expect("the lesson's source material resolves");
    let selection = material(target);
    let plan = lesson_shift_plan(design, &selection).expect("the lesson's Search plan builds");
    let settings = SearchSettings {
        evaluations: EFFORT_CHOICES[0],
        ..SearchSettings::default()
    };
    let report = run_search(
        &SearchInputs {
            design,
            plan: &plan,
            current_gem: Some(&source),
            settings: &settings,
            checked: None,
        },
        &AtomicBool::new(false),
        &|_, _| {},
    )
    .expect("the search runs");
    let best = report
        .candidates
        .first()
        .expect("the search offers at least one option");
    assert!(best.metrics.current_in_current.is_some());
    let proposal = plan.with_angles(design, &best.angles).proposal();
    let edit = apply_with_anchors(design, &proposal, &best.anchors).expect("preserved retarget");
    apply_retarget(sim, edit, &selection, &best.design);
}

#[test]
fn the_deep_solve_lesson_can_be_played() {
    walk(
        "optimizing-deep-solve",
        vec![
            read(),
            act(|sim| sim.facts.deep_solve_available = Some(true)),
            act(|sim| sim.raise(events::DEEP_SOLVE_STARTED)),
            act(|sim| sim.raise(events::DEEP_SOLVE_FINISHED)),
            read(),
        ],
    );
}

/// The lesson leads to a usable Deep Solve button and never tells the learner to skip a step.
#[test]
fn the_deep_solve_lesson_leads_to_a_usable_button() {
    let guide = guide_named("optimizing-deep-solve");
    let step = guide.steps.get(1).expect("the lesson has a setup step");
    assert_eq!(step.title, "Make Deep Solve usable");
    assert!(
        matches!(step.goal, Goal::Ui(UiFact::DeepSolveAvailable(true))),
        "{:?}",
        step.goal
    );
    let design = Sim::start(&guide.starting_state).session.design;
    let ctx = GoalContext::new(&design);
    let unavailable = GuideFacts {
        deep_solve_available: Some(false),
        ..GuideFacts::UNKNOWN
    };
    let available = GuideFacts {
        deep_solve_available: Some(true),
        ..GuideFacts::UNKNOWN
    };
    assert!(!goal_met(&step.goal, &ctx));
    assert!(!goal_met(&step.goal, &ctx.facts(&unavailable)));
    assert!(goal_met(&step.goal, &ctx.facts(&available)));
    for step in &guide.steps {
        for field in step.fields() {
            let text = step.text(field);
            assert!(
                !text.contains("Skip Step") && !text.contains("start the lesson again"),
                "{} / {:?} {field:?}: {text}",
                guide.id,
                step.title
            );
        }
    }
}

/// The wait step tells the learner what to do when a run was cancelled or could not run.
#[test]
fn the_deep_solve_wait_step_says_what_to_do_after_a_cancel() {
    let guide = guide_named("optimizing-deep-solve");
    let step = guide
        .steps
        .get(3)
        .expect("the lesson waits for the verdict");
    assert_eq!(step.title, "Wait for the verdict");
    let sentence = "If you cancelled the run, or the messages say Deep Solve could not run, click Deep Solve again: this step goes on when a run finishes with a verdict.";
    let actions: Vec<String> = (0..step.actions.len())
        .map(|at| step.text(StepField::Action(at)).to_owned())
        .collect();
    assert!(
        actions.iter().any(|action| action == sentence),
        "{actions:?}"
    );
    assert_eq!(step.goal.events(), [events::DEEP_SOLVE_FINISHED]);
}
/// The Optimize search refits nothing: the lesson says what the search keeps (at least half
/// the girdle thickness and every original meet, and that the table and culet depths follow)
/// and never claims a refit of the table or culet heights.
#[test]
fn the_optimize_lesson_names_no_table_or_culet_refit() {
    let guide = super::guide_named("optimizing-retarget-optimize");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Shift or Optimize")
        .expect("the lesson compares Shift and Optimize");
    let action = step
        .actions
        .iter()
        .find(|action| action.starts_with("It never tilts the table or culet"))
        .expect("the lesson limits what the search moves");
    assert_eq!(
        action,
        "It never tilts the table or culet, moves the girdle or a tier whose angle follows a \
         relation; it keeps at least half the girdle thickness and every original meet. The \
         depths of the table and culet can follow the meets. With Keep the Design's Look (on by default) every \
         facet row also keeps its share of the crown or pavilion within a fifth, and the rows \
         keep their order."
    );
    assert!(
        !action.contains("refit"),
        "the search refits nothing: {action}"
    );
}

/// What Optimize does with the flat tiers and the girdle reads the same in the lesson and in
/// both lines of the browser's copy of it.
#[test]
fn the_lesson_and_the_browser_say_what_happens_to_the_table_and_culet() {
    const SENTENCE: &str = "The table and the culet are never turned. With Vary Anchored Tiers \
                            on, their depth can follow the meets. The girdle stays";
    let lesson = include_str!("../solving/optimize.rs");
    let web = include_str!("../../web_offer/data_solving.rs");
    assert_eq!(lesson.matches(SENTENCE).count(), 1);
    assert_eq!(web.matches(SENTENCE).count(), 2);
}

/// A run that leaves nothing to apply reports no event, so the lesson's run step
/// stays. Fails when every finished run reports it.
#[test]
fn only_a_run_with_a_change_finishes_the_run_step() {
    let guide = guide_named("optimizing-optimize");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Run a short search")
        .expect("the lesson runs a search");
    for (can_apply, met) in [(false, false), (true, true)] {
        let mut sim = Sim::start(&guide.starting_state);
        if let Some(event) = events::optimize_run_event(can_apply) {
            sim.raise(event);
        }
        assert_eq!(sim.met(&step.goal), met, "can apply: {can_apply}");
    }
}

#[test]
fn the_optimize_lesson_can_be_played() {
    walk(
        "optimizing-optimize",
        vec![
            act(|sim| sim.set_material("Quartz")),
            act(|sim| {
                sim.open_tab(InspectorTab::Optimize);
                sim.open_optimize_view(OptimizeView::Search);
            }),
            act(|sim| sim.raise(events::OPTIMIZE_PRESET_CHOSEN)),
            act(|sim| sim.raise(events::OPTIMIZE_RANGES_OPENED)),
            act(|sim| sim.raise(events::OPTIMIZE_FINISHED)),
            act(|sim| sim.raise(events::OPTIMIZE_CANDIDATE_PICKED)),
            // Apply this candidate: the first candidate the lesson's own search offers.
            act(|sim| {
                let result = lesson_search(&sim.session.design, false);
                let candidate = result
                    .candidates
                    .first()
                    .expect("the lesson's search offers a candidate");
                apply_candidate(&mut sim.session, candidate).expect("the candidate applies");
                sim.solved = false;
            }),
            read(),
        ],
    );
}

#[test]
fn the_optimize_tab_step_waits_for_the_search_view() {
    let guide = guide_named("optimizing-optimize");
    let step = &guide.steps[1];
    assert_eq!(step.title, "Open the Optimize tab");
    let mut sim = Sim::start(&guide.starting_state);
    sim.open_tab(InspectorTab::Optimize);
    assert!(!sim.met(&step.goal), "the view is not known yet");
    sim.open_optimize_view(OptimizeView::Tune);
    assert!(!sim.met(&step.goal), "Tune is not the Search view");
    sim.open_optimize_view(OptimizeView::Paths);
    assert!(!sim.met(&step.goal), "Paths is not the Search view");
    sim.open_optimize_view(OptimizeView::Search);
    assert!(
        sim.met(&step.goal),
        "the Optimize tab on Search meets the step"
    );
}

#[test]
fn the_optimize_tab_step_says_where_the_tab_opens() {
    let guide = guide_named("optimizing-optimize");
    let step = &guide.steps[1];
    assert_eq!(step.title, "Open the Optimize tab");
    let actions: Vec<String> = (0..step.actions.len())
        .map(|at| step.text(StepField::Action(at)).to_owned())
        .collect();
    let sentence =
        "The tab opens on Search, where a search is set up; Tune and Paths are the other views.";
    assert!(
        actions.iter().any(|action| action == sentence),
        "{actions:?}"
    );
    assert!(
        actions.iter().all(|action| !action.contains("is lit")),
        "{actions:?}"
    );
}

#[test]
fn the_optimize_tab_says_what_the_lesson_says_it_says() {
    assert!(preset_labels().contains(&"Low Windowing"));
    // "Vary anchored tiers" starts ticked on a design where every tier is pinned.
    let sim = Sim::start(&StartingState::Template(RICH));
    assert!(default_vary_anchored(&sim.session.design));
}

/// The lesson's own settings: Quartz, Low Windowing, Budget 100, Candidates 2.
fn lesson_run_form(design: &Design, keep_look: bool) -> RunForm<'static> {
    let preset_index = preset_labels()
        .iter()
        .position(|label| *label == "Low Windowing")
        .expect("the Objective list offers Low Windowing");
    RunForm {
        preset_index,
        weight_windowing: "1.0",
        weight_extinction: "1.0",
        weight_tilt_brilliance: "1.0",
        yield_weight: 0.0,
        tone: 0.0,
        weight_lively: 0.0,
        toggles: Toggles::NONE
            .with(Toggle::VaryAnchored, default_vary_anchored(design))
            .with(Toggle::KeepGirdle, true)
            .with(Toggle::KeepLook, keep_look)
            .with(Toggle::Polish, true),
        budget_text: "100",
        starts: DEFAULT_STARTS,
        seed_text: "0",
        candidates: 2,
        ranges: &[],
    }
}

/// The lesson's own search on `design`: its form, the plan, the starting masts prepared for
/// rating and the finished result.
fn lesson_search(design: &Design, keep_look: bool) -> OptimizeResult {
    let form = lesson_run_form(design, keep_look);
    let mut plan = build_run_plan(design, &form).expect("the lesson's settings read");
    assert_eq!(plan.config.lighting, CANONICAL_LIGHTING_PRESET);
    prepare_anchor_hinges(design, &mut plan.options, None).expect("the lesson's hinges measure");
    let solved = design.solve().expect("the lesson's design solves");
    let material = prepare_optimize_material(design, &solved, &[])
        .expect("the lesson's starting material can be rated");
    assert_eq!(material.gem.name, "Quartz");
    assert_eq!(material.source_note, None, "Quartz is an explicit choice");
    optimize_design_with(
        design,
        &material.gem,
        &plan.config,
        &plan.options,
        &SearchHooks::default(),
    )
    .expect("the search runs")
}

/// The lesson needs a candidate row, which the pinned Rich Teaching Design provides.
#[test]
fn the_lesson_design_gives_the_short_search_a_candidate() {
    let mut sim = Sim::start(&StartingState::Template(RICH));
    sim.set_material("Quartz");
    let before = sim.session.design.clone();
    let result = lesson_search(&before, false);
    assert!(!result.keep_look);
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

    let candidate = &result.candidates[0];
    let expected = build_candidate_preview_design(&before, candidate).expect("candidate preview");
    let changed = apply_candidate(&mut sim.session, candidate).expect("the lesson's Apply works");
    assert!(changed > 0, "the lesson needs an applied change");
    assert_eq!(
        sim.session.design, expected,
        "Apply delivers the previewed candidate"
    );
    assert_eq!(sim.session.design.material, before.material);
    sim.undo();
    assert_eq!(
        sim.session.design, before,
        "one undo restores the starting stone"
    );
}

/// The lesson's own form with "Keep the Design's Look" on.
#[test]
fn the_lesson_design_runs_with_the_look_kept() {
    let mut sim = Sim::start(&StartingState::Template(RICH));
    sim.set_material("Quartz");
    let result = lesson_search(&sim.session.design, true);
    assert!(result.keep_look, "the run searched with the look kept");
}

#[test]
fn optimize_prepares_the_solved_starting_stone_at_its_girdle_width() {
    let mut sim = Sim::start(&StartingState::Template(RICH));
    let design = &mut sim.session.design;
    let bands = [[560.0, 80.0, 0.4]];
    let width_mm = 11.0;
    design.material =
        material("Sapphire").with_body_color_bands(None, Some(bands.to_vec()), Some(1.0));
    design.girdle_diameter_mm = Some(width_mm);

    let solved = design.solve().expect("the teaching stone solves");
    let planes = design_to_gpu_planes_from_solved(design, &solved);
    let model_width = measure_model_width(&planes).expect("the teaching stone has a model width");
    let sapphire = GemMaterial::sapphire().with_body_color_bands(&bands, 1.0);
    let expected = material_for_stone(sapphire.clone(), f64_to_f32(width_mm), &planes);
    let unset_width = material_for_stone(sapphire.clone(), 0.0, &planes);

    let prepared = prepare_optimize_material(design, &solved, &[]).expect("Sapphire rates");
    let scale = prepared.gem.absorption_path_scale.to_bits();
    assert_eq!(scale, f64_to_f32(width_mm / model_width).to_bits());
    assert_ne!(scale, sapphire.absorption_path_scale.to_bits());
    assert_ne!(scale, unset_width.absorption_path_scale.to_bits());
    assert_ne!(
        prepared.gem.absorption.o_ray,
        [] as [pleochroma::optics::absorption::AbsorptionBand; 0]
    );
    assert_eq!(prepared.gem.absorption, sapphire.absorption);
    assert_eq!(
        design.material.body_color_bands_override.as_deref(),
        Some(bands.as_slice())
    );
    assert_eq!(prepared.gem, expected);
    assert_eq!(prepared.source_note, None);
}

#[test]
fn optimize_and_retarget_report_the_missing_lesson_species() {
    const MISSING: &str = "Missing Teaching Species";
    let mut sim = Sim::start(&StartingState::Template(RICH));
    sim.set_material("Sapphire");
    let missing = material(MISSING);
    let problem = MaterialProblem::NotInCatalog(MISSING.to_owned());

    assert_eq!(
        lesson_shift_plan(&sim.session.design, &missing),
        Err(problem.clone())
    );

    sim.set_material(MISSING);
    let design = &sim.session.design;
    let solved = design.solve().expect("geometry alone still solves");
    assert_eq!(
        prepare_optimize_material(design, &solved, &[]),
        Err(problem.sentence())
    );
    assert_eq!(lesson_shift_plan(design, &material("Quartz")), Err(problem));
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
    let plan = lesson_shift_plan(&design, &material("Quartz")).expect("the Shift plan builds");
    let old = design.tiers[pavilion].angle_deg;
    assert!(
        tier_margin_deg(old, plan.n_from) > 5.0,
        "more than 5 degrees over sapphire's critical angle"
    );
    let in_quartz = tier_margin_deg(old, plan.n_to);
    assert!(
        (-1.0..0.0).contains(&in_quartz),
        "a little under quartz's critical angle, not {in_quartz}"
    );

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
    let plan = lesson_shift_plan(&before, &material("Sapphire")).expect("the Shift plan builds");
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
