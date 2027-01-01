//! Optimize and Retarget through the solve handler, against the direct desktop calls.
//!
//! Every built-in template pins all of its tiers, so the quick tests here cover what a
//! template does through the handlers: Optimize is refused with the tab's reason unless Vary
//! Anchored Tiers is on, and Retarget's Shift mode runs the desktop's check and carries the
//! masts it moved, or refuses in the check's words. `unpinned` unpins the Standard Round
//! Brilliant's optical tiers and pins that the same check answers for a design with nothing
//! pinned.
//!
//! The `#[ignore]`d tests run a real search, because each runs
//! Full-fidelity tilt sweeps and is slow unoptimized (as the equivalent tests in
//! `pleochroma-cut-core` are). Run them with `cargo test -p pleochroma-web-core -- --ignored`.

use std::cell::RefCell;

use super::*;
use crate::{
    protocol::{FromWorker, ToWorker, WorkerRole},
    solve::{SolveRequest, SolveResponse, design_to_toml, handle_solve},
    worker::WorkerHandler,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, Design, FreshDesignSpec, History, PreformSpec, ScheduleMeta, SearchHooks,
    free_tier_indices,
    meet_preservation::{MeetPreservationBaseline, PreservationPolicy},
    templates::TEMPLATES,
};
use pleochroma_editor::{
    EditorSession,
    material_lookup::StoneMaterial,
    optimize_view::{optimize_availability, prepare_optimize_material},
    retarget::{
        self, CrownShift, apply_with_anchors,
        check::{CheckInputs, MetricsRequest, check_retarget},
        search::{SearchInputs, run_search},
        view::{resolved_material_from_selection, resolved_material_from_selection_for_design},
    },
};
use pleochroma_vault::test_designs::{self, TestDesign};

mod lesson;
mod unpinned;
mod vary_tick;

/// "RBC-445" (PC 13.156): a small, genuinely meet-derived design, the same fixture the
/// editor's and the cut core's own tests use. It comes from the design library
/// (`pleochroma_vault::test_designs`); `None` when the library or the design is missing, and the
/// test then skips itself.
///
/// Each block's first tier is bootstrapped to a `ScaleReference` and every other tier keeps its
/// file's meet -- so three tiers are pinned and the rest free.
fn rbc_445() -> Option<Design> {
    let text = test_designs::asc(TestDesign::Rbc445)?;
    let schedule = pleochroma_formats::asc::parse_asc(&text).expect("fixture parses");
    Some(Design::from_asc_schedule_with_meets(
        PreformSpec::block(2.0, 1.0, 2.0),
        &schedule,
    ))
}

fn template_design(template_index: i32) -> Design {
    EditorSession::from_template(
        FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        },
        template_index,
    )
    .design
}

/// The catalog's decision for a named target; its schedule index is never read.
fn named_target(selection: MaterialSelectionData) -> StoneMaterial {
    resolved_material_from_selection(&selection.into(), &[], f64::NAN)
        .expect("a named target resolves")
}

fn quartz() -> MaterialSelectionData {
    MaterialSelectionData {
        name: Some("Quartz".to_string()),
        ..MaterialSelectionData::default()
    }
}

fn shift_params(
    crown_fraction: f64,
    scale_crown_by_ratio: bool,
    crown_follows_pavilion: bool,
) -> RetargetParams {
    RetargetParams {
        target: quartz(),
        crown_fraction,
        scale_crown_by_ratio,
        crown_follows_pavilion,
        mode: RetargetModeData::Shift,
        optimize: OptimizeParams::default(),
    }
}

fn no_hooks<R>(f: impl FnOnce(&SolveHooks<'_>) -> R) -> R {
    let cancel = AtomicBool::new(false);
    f(&SolveHooks::quiet(&cancel))
}

fn retargeted(response: SolveResponse) -> RetargetResultData {
    match response {
        SolveResponse::Retargeted(result) => result,
        other => panic!("expected a retarget answer, got {other:?}"),
    }
}

#[test]
fn the_default_params_are_the_desktops_default_config() {
    // The web runs one lane (sequential wasm), the only difference from the desktop default.
    assert_eq!(
        OptimizeParams::default().config(),
        OptimizeConfig {
            max_lanes: 1,
            ..OptimizeConfig::default()
        }
    );
    let mut params = OptimizeParams {
        seed: 9,
        max_evaluations: 12,
        polish: false,
        ..OptimizeParams::default()
    };
    let config = params.config();
    assert_eq!((config.seed, config.max_evaluations), (9, 12));
    assert_eq!(config.polish_start_step_deg, None);
    params.polish = true;
    assert_eq!(
        params.config().polish_start_step_deg,
        OptimizeConfig::default().polish_start_step_deg
    );
}

#[test]
fn an_outcome_round_trips_through_its_plain_data() {
    let outcome = OptimizeOutcome {
        provenance: None,
        before: ObjectiveComponents {
            windowing_pct: 12.5,
            extinction_pct: 8.0,
            tilt_brilliance_pct: 60.0,
        },
        before_score: 20.0,
        before_yield_loss_pct: 30.0,
        after: ObjectiveComponents {
            windowing_pct: 9.25,
            extinction_pct: 11.0,
            tilt_brilliance_pct: 65.0,
        },
        after_score: 15.0,
        after_yield_loss_pct: 25.0,
        evaluations: 42,
        changes: vec![AngleChange {
            index: 3,
            from_deg: 40.75,
            to_deg: 41.5,
        }],
        cancelled: true,
        polish_evaluations: 7,
        polish_improvement: 0.5,
    };
    let note = "Rated as Quartz, guessed from the refractive index 1.5400.".to_owned();
    let data = OptimizeResultData::from_outcome(&outcome, Some(note.clone()));
    assert_eq!(data.material_note, Some(note));
    assert_eq!(data.to_outcome(), outcome);
}

#[test]
fn with_the_switch_off_every_template_is_refused_with_the_tabs_reason() {
    let params = OptimizeParams::default();
    let budget = usize::try_from(params.max_evaluations).expect("a default budget fits usize");
    for (i, template) in TEMPLATES.iter().enumerate() {
        let design = template_design(i32::try_from(i).expect("a template index fits i32") + 1);
        let expected = optimize_availability(&design, budget, &optimize_options(&params)).1;
        let toml = design_to_toml(&design).expect("encodes");
        let response = handle_solve(
            &toml,
            &SolveRequest::Optimize {
                params: params.clone(),
                custom_materials: Vec::new(),
            },
        );
        match response {
            SolveResponse::AnalysisFailed {
                message,
                missing_anchor,
            } => {
                assert_eq!(message, expected, "{}", template.name);
                assert!(!missing_anchor);
            }
            other => panic!("{}: expected a refusal, got {other:?}", template.name),
        }
    }
}

#[test]
fn shift_retarget_through_the_handler_applies_or_refuses_in_the_checks_words_on_every_template() {
    // Every template pins all of its tiers, so none can take an angle-only change. The handler
    // answers with rows, the masts the projection moved and a verdict that Apply commits as one
    // validated edit, or refuses in the check's words with no rows.
    let mut applied = 0_usize;
    for (i, template) in TEMPLATES.iter().enumerate() {
        let design = template_design(i32::try_from(i).expect("a template index fits i32") + 1);
        let toml = design_to_toml(&design).expect("encodes");
        for (fraction, ratio, follow) in [
            (0.0, false, false),
            (0.5, false, false),
            (0.0, true, false),
            (0.0, false, true),
        ] {
            let params = shift_params(fraction, ratio, follow);
            let got = retargeted(handle_solve(
                &toml,
                &SolveRequest::Retarget {
                    params: params.clone(),
                    custom_materials: Vec::new(),
                },
            ));
            assert!(!got.validity_headline.is_empty(), "{}", template.name);

            if !got.solve_error.is_empty() {
                // Refused: the verdict, and nothing to apply.
                assert!(
                    got.solve_error.starts_with(&got.validity_headline),
                    "{}: {}",
                    template.name,
                    got.solve_error
                );
                assert!(
                    got.rows.is_empty() && got.anchors.is_empty(),
                    "{}: a refused change offers no rows",
                    template.name
                );
                continue;
            }

            // Accepted: the page rebuilds the proposal from the rows and applies it with the
            // transported masts; the edit validates and the original meets survive.
            applied += 1;
            let target = named_target(params.target);
            let rebuilt = got
                .to_proposal(target)
                .expect("a template has pavilion and crown tiers");
            let edit = apply_with_anchors(&design, &rebuilt, &got.to_anchors())
                .unwrap_or_else(|error| panic!("{}: {error}", template.name));
            let mut after = design.clone();
            History::new()
                .apply(&mut after, edit)
                .expect("the batch applies");
            MeetPreservationBaseline::capture(&design)
                .expect("a template captures")
                .validate(&after, PreservationPolicy::RETARGET)
                .unwrap_or_else(|error| panic!("{}: {error}", template.name));
        }
    }
    assert_ne!(
        applied, 0,
        "at least one template change must be valid by Shift on the worker"
    );
}

/// The standard brilliant as a 1.72 stone with every tier pinned, like an imported design.
fn pinned_brilliant_at_172() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = MaterialSelection {
        refractive_index_override: Some(1.72),
        ..MaterialSelection::none()
    };
    design.ensure_tier_ids();
    design
}

/// 1.72 to 1.7681: the critical angle gets smaller, so the Shift changes no angle (it moves
/// the pavilion only as far as safety asks) and Apply would change the material only.
fn sapphire_shift() -> RetargetParams {
    RetargetParams {
        target: MaterialSelectionData {
            refractive_index_override: Some(1.7681),
            ..MaterialSelectionData::default()
        },
        ..shift_params(0.33, false, false)
    }
}

/// 1.72 to quartz with the crown following the pavilion: the critical angle rises by 4.8
/// degrees and the pavilion main (40.75 degrees, 5.2 over its critical angle) has to steepen by
/// 1.6 to stay 2 degrees over the new one, so the Shift moves it by that part of the change.
/// The census has this stone valid at a quarter and at half of the whole change.
fn quartz_shift() -> RetargetParams {
    shift_params(0.0, false, true)
}

#[test]
fn a_shift_that_has_nothing_to_move_answers_with_unchanged_rows_and_no_masts() {
    let design = pinned_brilliant_at_172();
    let params = sapphire_shift();
    let got = retargeted(no_hooks(|hooks| run_retarget(&design, &params, &[], hooks)));
    assert_eq!(got.solve_error, "");
    assert_ne!(got.rows, Vec::new(), "the rows are listed all the same");
    for row in &got.rows {
        assert_eq!(
            row.new_angle.to_bits(),
            row.old_angle.to_bits(),
            "{} keeps its angle",
            row.name
        );
    }
    assert_eq!(got.anchors, Vec::new(), "no mast moves either");
    assert!(
        got.validity_headline.starts_with("Valid"),
        "{}",
        got.validity_headline
    );
    assert!(
        got.notes
            .iter()
            .any(|note| note.starts_with("No angle has to move")),
        "{:?}",
        got.notes
    );
}

#[test]
fn a_pinned_design_shifts_through_the_worker_and_keeps_its_meets() {
    let design = pinned_brilliant_at_172();
    let params = quartz_shift();
    let toml = design_to_toml(&design).expect("encodes");
    let got = retargeted(handle_solve(
        &toml,
        &SolveRequest::Retarget {
            params: params.clone(),
            custom_materials: Vec::new(),
        },
    ));
    assert_eq!(got.solve_error, "");
    assert_ne!(got.rows, Vec::new(), "the shift must offer rows");
    assert_ne!(
        got.anchors,
        Vec::new(),
        "a pinned design's masts move with its angles"
    );
    assert!(
        got.validity_headline.starts_with("Valid"),
        "{}",
        got.validity_headline
    );

    // It is the desktop's own check, transported.
    let target = named_target(params.target.clone());
    let plan = retarget::build_shift_plan(
        &design,
        &target,
        CrownShift {
            fraction: params.crown_fraction,
            scale_by_ratio: params.scale_crown_by_ratio,
            follow_pavilion: params.crown_follows_pavilion,
        },
        &[],
    )
    .expect("the design's source index is usable");
    let direct = check_retarget(&CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    });
    assert!(direct.allows_apply(), "{}", direct.validity.headline());
    assert_eq!(got.validity_headline, direct.validity.headline());
    assert_eq!(got.to_anchors(), direct.anchors);
    let candidate = direct
        .candidate
        .as_ref()
        .expect("a valid check has a candidate");
    for row in &got.rows {
        assert_eq!(
            candidate.tiers[row.tier_index as usize].angle_deg.to_bits(),
            row.new_angle.to_bits(),
            "row {} carries the checked angle",
            row.name
        );
    }

    // What the page does on Apply: rebuild the proposal, apply it with the masts.
    let rebuilt = got
        .to_proposal(target)
        .expect("rows come back as a proposal");
    let edit = apply_with_anchors(&design, &rebuilt, &got.to_anchors())
        .expect("the transported rows and masts are preserved");
    let mut applied = design.clone();
    History::new()
        .apply(&mut applied, edit)
        .expect("the batch applies");
    assert_eq!(&applied, candidate, "Apply reproduces the checked state");
    let facts = MeetPreservationBaseline::capture(&design)
        .expect("the original captures")
        .validate(&applied, PreservationPolicy::RETARGET)
        .expect("the original meets survive");
    assert!(facts.original_meets > 0);
}

#[test]
fn the_same_rows_without_the_masts_are_refused_on_a_pinned_design() {
    // Why the answer carries the masts: the angles alone detach the meets of a pinned design.
    let design = pinned_brilliant_at_172();
    let params = quartz_shift();
    let got = retargeted(no_hooks(|hooks| run_retarget(&design, &params, &[], hooks)));
    let target = named_target(params.target);
    let rebuilt = got
        .to_proposal(target)
        .expect("rows come back as a proposal");
    assert!(
        apply_with_anchors(&design, &rebuilt, &[]).is_err(),
        "angles alone must not be offered as an edit on a pinned design"
    );
}

#[test]
fn a_design_that_does_not_solve_is_refused_in_the_checks_words() {
    let mut design = pinned_brilliant_at_172();
    for tier in &mut design.tiers {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    let got = retargeted(no_hooks(|hooks| {
        run_retarget(&design, &sapphire_shift(), &[], hooks)
    }));
    assert!(got.rows.is_empty() && got.anchors.is_empty());
    assert!(
        got.solve_error.starts_with("Could not check this change"),
        "{}",
        got.solve_error
    );
    assert!(got.solve_error.starts_with(&got.validity_headline));
}

/// Retarget's Optimize mode through the worker answers with the best option of the desktop's
/// own search, run with the Optimize tab's settings.
#[test]
#[ignore = "runs Full-fidelity tilt sweeps: over a minute unoptimized"]
fn an_optimize_mode_retarget_equals_build_proposal() {
    let design = pinned_brilliant_at_172();
    let params = RetargetParams {
        mode: RetargetModeData::Optimize,
        optimize: OptimizeParams {
            seed: 3,
            max_evaluations: 6,
            ..OptimizeParams::default()
        },
        ..quartz_shift()
    };
    let got = retargeted(no_hooks(|hooks| run_retarget(&design, &params, &[], hooks)));

    let selection: MaterialSelection = params.target.clone().into();
    let target = resolved_material_from_selection_for_design(&selection, &[], &design)
        .expect("a named target resolves");
    let crown = CrownShift {
        fraction: params.crown_fraction,
        scale_by_ratio: params.scale_crown_by_ratio,
        follow_pavilion: params.crown_follows_pavilion,
    };
    let plan = retarget::build_shift_plan(&design, &target, crown, &[])
        .expect("the design's source index is usable");
    let settings = super::handlers::search_settings(&params.optimize);
    let report = run_search(
        &SearchInputs {
            design: &design,
            plan: &plan,
            current_gem: None,
            settings: &settings,
            checked: None,
        },
        &AtomicBool::new(false),
        &|_, _| {},
    )
    .expect("the search runs");
    let best = report.best().expect("the search offers an option");
    assert!(best.validity.allows_apply(), "{}", best.validity.headline());
    let shown = plan.with_angles(&design, &best.angles).proposal();
    let mut notes = plan.notes;
    notes.extend(report.notes());
    assert_eq!(
        got,
        RetargetResultData {
            rows: shown.rows.iter().map(RetargetRowData::from).collect(),
            notes,
            anchors: best.anchors.iter().map(AnchorChangeData::from).collect(),
            validity_headline: best.validity.headline(),
            ..RetargetResultData::default()
        }
    );
}

/// finding: a target the catalog cannot resolve is refused with the catalog's sentence, in
/// both Retarget modes, instead of being rated as another material.
#[test]
fn an_unusable_retarget_target_is_refused_with_the_catalogs_sentence() {
    let mut design = pinned_brilliant_at_172();
    design.meta.refractive_index = 1.54;
    let missing = |refractive_index_override| MaterialSelectionData {
        name: Some("Unobtainium".to_string()),
        refractive_index_override,
        ..MaterialSelectionData::default()
    };
    let unknown = "Material Unobtainium is not in the library. Pick a material in the Stone tab, \
                   or save the custom material again.";
    for (target, message) in [
        (MaterialSelectionData::default(), "Pick a target material."),
        (missing(None), unknown),
        (missing(Some(1.76)), unknown),
    ] {
        for mode in [RetargetModeData::Shift, RetargetModeData::Optimize] {
            let params = RetargetParams {
                target: target.clone(),
                mode,
                ..shift_params(0.0, false, true)
            };
            let got = retargeted(no_hooks(|hooks| run_retarget(&design, &params, &[], hooks)));
            assert_eq!(
                got,
                RetargetResultData {
                    solve_error: message.to_owned(),
                    ..RetargetResultData::default()
                }
            );
            assert!(got.to_proposal(named_target(quartz())).is_none());
        }
    }
}

/// finding: Optimize scores under the grading tray whatever the viewport shows; the request
/// carries no lighting to follow.
#[test]
fn optimize_always_scores_under_the_grading_tray() {
    assert_eq!(
        OptimizeParams::default().config().lighting,
        pleochroma_editor::rating::RATING_LIGHTING
    );
}

/// finding: a design that names no material and whose index matches none is refused by
/// Optimize with the catalog's sentence (no flat "typed" index nobody chose); one that matches
/// is rated as the guessed material and says so.
#[test]
fn optimize_refuses_a_nameless_design_that_matches_no_material() {
    let Some(mut design) = rbc_445() else {
        return;
    };
    design.material = MaterialSelection::none();
    design.meta.refractive_index = 1.2;
    let got = no_hooks(|hooks| run_optimize(&design, &OptimizeParams::default(), &[], hooks));
    match got {
        SolveResponse::AnalysisFailed { message, .. } => {
            assert!(message.contains("matches no listed material"), "{message}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_raised_cancel_flag_ends_a_shift_check_without_rows() {
    let design = pinned_brilliant_at_172();
    let cancel = AtomicBool::new(true);
    let hooks = SolveHooks::quiet(&cancel);
    let got = retargeted(run_retarget(&design, &sapphire_shift(), &[], &hooks));
    assert!(got.rows.is_empty() && got.anchors.is_empty());
    assert!(got.solve_error.contains("cancelled"), "{}", got.solve_error);
}

#[test]
fn anchor_changes_round_trip_through_their_plain_data() {
    let anchors = vec![
        AnchorChange {
            tier_index: 3,
            old_mast: 0.61,
            new_mast: 0.625,
        },
        AnchorChange {
            tier_index: 11,
            old_mast: 0.4,
            new_mast: 0.3875,
        },
    ];
    let data = RetargetResultData {
        anchors: anchors.iter().map(AnchorChangeData::from).collect(),
        ..RetargetResultData::default()
    };
    assert_eq!(data.to_anchors(), anchors);
}

#[test]
fn selecting_tiers_restricts_variables_without_replacing_authored_meets() {
    let Some(design) = rbc_445() else {
        return;
    };
    let before = design.clone();
    let free = free_tier_indices(&design);
    assert!(free.len() >= 2);
    let params = OptimizeParams {
        only_tiers: Some(vec![u32::try_from(free[0]).expect("tier index")]),
        ..Default::default()
    };
    assert_eq!(
        pleochroma_cut_core::free_tier_indices_with(&design, &optimize_options(&params)),
        vec![free[0]]
    );
    // No restriction is every tier; an empty one is no tier. Fails when an empty
    // list is dropped and the whole design is searched.
    for (only_tiers, expected) in [(None, free), (Some(Vec::new()), Vec::new())] {
        let params = OptimizeParams {
            only_tiers,
            ..Default::default()
        };
        assert_eq!(
            pleochroma_cut_core::free_tier_indices_with(&design, &optimize_options(&params)),
            expected
        );
    }
    assert_eq!(design, before);
}

#[test]
fn keep_look_reaches_the_options() {
    let on = optimize_options(&OptimizeParams {
        keep_look: true,
        ..OptimizeParams::default()
    });
    assert_eq!(on.preservation_policy, PreservationPolicy::KEEP_LOOK);
    assert!(on.look_guard.is_some());
    assert!(on.row_search.is_none(), "the row search is asked for");
    assert!(!on.look_badges);
    let off = optimize_options(&OptimizeParams::default());
    assert!(off.look_guard.is_none());
    assert!(off.row_search.is_none());
    assert!(off.look_badges);
    assert_ne!(off.preservation_policy, PreservationPolicy::KEEP_LOOK);
}

#[test]
fn vary_anchored_reaches_the_options() {
    let on = optimize_options(&OptimizeParams {
        vary_anchored: true,
        ..OptimizeParams::default()
    });
    assert!(on.vary_anchored);
    let off = optimize_options(&OptimizeParams::default());
    assert!(!off.vary_anchored);
}

/// A real search through a Worker handler: streams progress, and its result equals the
/// direct `optimize_design` call the desktop makes (same seed, same material).
#[test]
#[ignore = "runs Full-fidelity tilt sweeps: over a minute unoptimized"]
fn an_optimize_search_through_the_worker_equals_a_direct_call() {
    let Some(design) = rbc_445() else {
        return;
    };
    let params = OptimizeParams {
        seed: 3,
        max_evaluations: 6,
        polish: false,
        ..OptimizeParams::default()
    };
    let toml = design_to_toml(&design).expect("encodes");
    let mut worker = WorkerHandler::new();
    worker.handle(
        ToWorker::Init {
            protocol_version: crate::protocol::PROTOCOL_VERSION,
            role: WorkerRole::Solve,
            worker_index: 0,
        },
        &|| 0.0,
    );
    let streamed = RefCell::new(Vec::new());
    let clock = std::cell::Cell::new(0.0);
    let ticking = || {
        clock.set(clock.get() + 250.0);
        clock.get()
    };
    let reply = worker.handle_streaming(
        ToWorker::Solve {
            job_id: 1,
            design_toml: toml,
            request: SolveRequest::Optimize {
                params: params.clone(),
                custom_materials: Vec::new(),
            },
        },
        &ticking,
        &|message| streamed.borrow_mut().push(message),
    );
    let Some(FromWorker::SolveResult { response, .. }) = reply else {
        panic!("expected an optimize result, got {reply:?}");
    };
    let SolveResponse::Optimized(got) = *response else {
        panic!("expected an optimize result");
    };

    let solved = design.solve().expect("the fixture solves");
    let material = prepare_optimize_material(&design, &solved, &[]).expect("the material resolves");
    let direct = pleochroma_cut_core::optimize_design(
        &design,
        &material.gem,
        &params.config(),
        &SearchHooks::default(),
    )
    .expect("the fixture solves");
    // A free run also carries the look badge of its best candidate; the outcome is the same.
    let got_outcome = OptimizeResultData {
        look_label: None,
        look_lines: Vec::new(),
        ..got
    };
    assert_eq!(
        got_outcome,
        OptimizeResultData::from_outcome(&direct, material.source_note)
    );

    let streamed = streamed.into_inner();
    assert!(streamed.len() >= 2, "{streamed:?}");
    assert!(
        streamed
            .iter()
            .all(|m| matches!(m, FromWorker::Progress { job_id: 1, .. }))
    );
}
