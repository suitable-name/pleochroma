//! The Retarget dialog's Optimize mode and lesson, its RI Override field, the check of a
//! design with nothing pinned, and the room of its comparison.

use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    Design, MaterialSelection,
    meet_preservation::{MeetPreservationBaseline, PreservationPolicy},
    templates::TEMPLATES,
};
use pleochroma_editor::retarget::{
    self, CrownShift, RetargetPlan,
    check::{CheckInputs, MetricsRequest, RetargetCheck, run_check},
    view::{plan_view, resolved_material_from_selection_for_design},
};
use pleochroma_web::{
    AppModel, CompareModel, GuideModel, OptimizeModel, RetargetModel, StoneModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    protocol::{FromWorker, ToWorker},
    solve::{
        BlockData, RetargetModeData, RetargetParams, RetargetResultData, RetargetRowData, RiskData,
        SolveRequest, SolveResponse,
    },
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{design_text, file_text, open},
    stones::{pick_target, propose_quartz, sapphire_stone},
    sweep::held_answer,
};

mod measured;

const LESSON: &str = "optimizing-retarget-optimize";
const SEARCH_STEP: &str = "Search and apply";

/// Beside the controls or on its own page, the comparison has room for its two switches. Fails
/// when a pill runs past the dialog's padding or a width shows no comparison.
#[test]
fn the_comparison_has_room_for_its_switches_at_every_width() {
    Browser::new().page(|page| {
        page.resize(1600, 1000);
        open(page, &sapphire_stone());
        propose_quartz(page);
        finish(page);
        for width in [390_u16, 780, 887, 888, 1600] {
            page.resize(width.into(), 900);
            page.wait_ms(300);
            if page.has("Comparison") {
                page.click_control("Comparison");
                page.wait_ms(300);
            }
            // The card is up to 1280 px wide, in the middle of the window, 16 px of it padding.
            let end = f32::midpoint(f32::from(width), f32::from(width.min(1328)) - 48.0) - 16.0;
            for pill in ["Split Slider", "Ray-Traced"] {
                let places = page.rects_of(pill);
                assert!(
                    !places.is_empty() && places.iter().all(|(x, _, w, _)| x + w <= end),
                    "{pill:?} at {width} px: {places:?}, the dialog's content ends at {end}"
                );
            }
        }
    });
}

fn design(page: &Page) -> Design {
    let app = page.app();
    app.design
        .as_ref()
        .expect("a design is open")
        .session
        .design
        .clone()
}

fn finish(page: &Page) {
    page.wait_ms(300);
    page.workers().finish_solves();
    page.wait_ms(300);
    // The view's figures are posted during that pause: they are done too, or they would keep
    // a later Retarget request waiting.
    page.workers().finish_solves();
}

fn model(page: &Page) -> RetargetModel<'_> {
    page.ui().global::<RetargetModel>()
}

/// The NEW column of the dialog's table.
fn new_angles(page: &Page) -> Vec<String> {
    model(page)
        .get_rows()
        .iter()
        .map(|row| row.new_angle.to_string())
        .collect()
}

fn pavilion_main(design: &Design) -> f64 {
    design
        .tiers
        .iter()
        .find(|tier| tier.name == "Pavilion Main")
        .expect("the lesson stone has a pavilion main")
        .angle_deg
}

/// The first Retarget request a Worker holds.
fn retarget_job(page: &Page) -> (WorkerId, u64, RetargetParams) {
    let _ = page.workers().boot();
    page.workers()
        .alive()
        .into_iter()
        .find_map(|worker| {
            page.workers()
                .inbox(worker.id)
                .into_iter()
                .find_map(|message| match message {
                    ToWorker::Solve {
                        job_id,
                        request: SolveRequest::Retarget { params, .. },
                        ..
                    } => Some((worker.id, job_id, params)),
                    _ => None,
                })
        })
        .expect("a Retarget request waits in a Worker")
}

fn answer(page: &Page, data: RetargetResultData) {
    let (worker, job_id, _) = retarget_job(page);
    page.workers().answer(
        worker,
        FromWorker::SolveResult {
            job_id,
            response: Box::new(SolveResponse::Retargeted(data)),
            elapsed_ms: 0.0,
        },
    );
}

/// Opens the dialog on the open design and asks for an Optimize-mode search into quartz.
pub fn ask_optimize_quartz(page: &Page) {
    model(page).invoke_open();
    finish(page);
    // The search takes the Optimize tab's budget; a short one keeps the test quick.
    page.ui()
        .global::<OptimizeModel>()
        .set_budget_text("12".into());
    pick_target(page, "Quartz");
    model(page).set_mode_index(1);
    model(page).invoke_proposal_changed();
    page.settle();
}

/// Starts the lesson, sets its sapphire and enters its search step.
fn start_lesson(page: &Page) {
    page.ui()
        .global::<GuideModel>()
        .invoke_start_guide(LESSON.into());
    page.settle();
    finish(page);
    let started = design(page);
    let (scope, _blocks) = retarget::retarget_scope(&started);
    assert_ne!(scope.len(), 0);
    assert_eq!(
        retarget::anchored_tiers_in(&started, &scope)
            .expect("the scope matches")
            .len(),
        scope.len(),
        "the lesson starts with every crown and pavilion tier pinned"
    );
    let stone = page.ui().global::<StoneModel>();
    let sapphire = stone
        .get_material_options()
        .iter()
        .position(|option| option.starts_with("Sapphire"))
        .expect("sapphire is listed");
    stone.invoke_material_picked(i32::try_from(sapphire).expect("an index"));
    finish(page);
    assert_eq!(design(page).material.name.as_deref(), Some("Sapphire"));
    page.wait_ms(3000);
    page.enter_lesson_step(LESSON, SEARCH_STEP);
}

/// The Retarget Optimize lesson can be carried out on its own pinned stone: the
/// search answers with a checked proposal, Apply keeps every pinned tier pinned and every
/// meet, completes the step, and one Undo takes it back. Fails when
/// every pinned tier is refused ("Adopt the meet constraint ... first") and offered nothing to apply.
#[test]
fn the_optimize_retarget_lesson_applies_a_checked_proposal_to_its_pinned_stone() {
    Browser::new().page(|page| {
        start_lesson(page);
        let before = design(page);
        let before_text = design_text(page);
        let step = page.ui().global::<GuideModel>().get_step_index();

        ask_optimize_quartz(page);
        finish(page);
        assert!(
            model(page).get_can_apply(),
            "{}",
            model(page).get_solve_error()
        );
        assert_ne!(new_angles(page), Vec::<String>::new());
        let verdict = model(page).get_notes().row_data(0).expect("a verdict");
        assert!(verdict.starts_with("Valid"), "{verdict}");

        model(page).invoke_apply();
        finish(page);
        let after = design(page);
        assert_eq!(after.material.name.as_deref(), Some("Quartz"));
        assert!((pavilion_main(&after) - pavilion_main(&before)).abs() > 0.05);
        for (was, is) in before.tiers.iter().zip(&after.tiers) {
            assert_eq!(
                matches!(was.constraint, MeetConstraint::ScaleReference(_)),
                matches!(is.constraint, MeetConstraint::ScaleReference(_)),
                "{}",
                was.name
            );
        }
        MeetPreservationBaseline::capture(&before)
            .expect("the lesson stone is closed")
            .validate(&after, PreservationPolicy::RETARGET)
            .expect("every original meet holds");
        page.wait_ms(3000);
        assert_eq!(page.ui().global::<GuideModel>().get_step_index(), step + 1);

        page.ui().global::<AppModel>().invoke_undo();
        finish(page);
        assert_eq!(design_text(page), before_text);
    });
}

/// The refusal control: a proposal that turns a pinned facet without its mast is
/// refused at Apply and changes nothing. Fails when Apply commits unchecked rows.
#[test]
fn a_proposal_that_breaks_the_lesson_stones_meets_changes_nothing() {
    Browser::new().page(|page| {
        start_lesson(page);
        let before = design(page);
        let before_text = design_text(page);
        ask_optimize_quartz(page);
        let (index, tier) = before
            .tiers
            .iter()
            .enumerate()
            .find(|(_, tier)| tier.name == "Pavilion Main")
            .expect("the lesson stone has a pavilion main");
        answer(
            page,
            RetargetResultData {
                rows: vec![RetargetRowData {
                    tier_index: u32::try_from(index).expect("a tier index"),
                    block: BlockData::Pavilion,
                    name: tier.name.clone(),
                    old_angle: tier.angle_deg,
                    new_angle: tier.angle_deg - 3.0,
                    margin_deg: 1.0,
                    risk: RiskData::Marginal,
                }],
                ..RetargetResultData::default()
            },
        );
        model(page).invoke_apply();
        page.wait_ms(300);
        assert_eq!(design_text(page), before_text);
        assert!(page.toasts().iter().any(|toast| toast.kind == "error"));
    });
}

/// The NEW column the dialog's table writes for `plan`: every row the plan lists.
fn shown_angles(plan: &RetargetPlan) -> Vec<String> {
    plan_view(plan)
        .rows
        .into_iter()
        .map(|row| row.new_angle)
        .collect()
}

/// What the Worker's answer says for `stone` in quartz: its angles as the table writes them
/// and its verdict.
fn answered(stone: &Design, data: &RetargetResultData) -> (Vec<String>, String) {
    let selection = MaterialSelection {
        name: Some("Quartz".to_owned()),
        ..MaterialSelection::default()
    };
    let target = resolved_material_from_selection_for_design(&selection, &[], stone)
        .expect("quartz resolves");
    let plan = retarget::build_shift_plan(stone, &target, CrownShift::default(), &[])
        .expect("the sapphire index is usable");
    let angles: Vec<(usize, f64)> = data
        .rows
        .iter()
        .map(|row| (row.tier_index as usize, row.new_angle))
        .collect();
    assert!(!angles.is_empty(), "{}", data.solve_error);
    (
        shown_angles(&plan.with_angles(stone, &angles)),
        data.validity_headline.clone(),
    )
}

/// Opens the sapphire stone, sets the Keep the Design's Look switch and asks for the search.
/// Returns the stone, with the request checked and still waiting in its Worker.
fn asked_with(page: &Page, keep_look: bool) -> Design {
    open(page, &sapphire_stone());
    page.show_inspector_tab(2);
    page.wait_ms(300);
    let optimize = page.ui().global::<OptimizeModel>();
    if optimize.get_keep_look() != keep_look {
        page.scroll_into_view("Keep the Design's Look");
        page.click_control("Keep the Design's Look");
    }
    assert_eq!(optimize.get_keep_look(), keep_look);
    let stone = design(page);
    ask_optimize_quartz(page);
    let (_, _, params) = retarget_job(page);
    assert_eq!(params.mode, RetargetModeData::Optimize);
    assert_eq!(params.optimize.keep_look, keep_look);
    assert_eq!(params.optimize.max_evaluations, 12);
    stone
}

/// Keep the Design's Look reaches the request the page posts, and the page
/// shows the Worker's best option and verdict. That the search takes the request's settings is
/// pinned beside the Worker's handler. Fails when the switch is dropped or the verdict is left
/// out.
#[test]
fn keep_the_designs_look_reaches_the_retarget_search_and_its_verdict_is_shown() {
    // Without the switch the request says so; it is never run.
    Browser::new().page(|page| {
        asked_with(page, false);
    });
    Browser::new().page(|page| {
        let stone = asked_with(page, true);
        let reply = hold_reply(page);
        let Some(FromWorker::SolveResult { response, .. }) = reply.message() else {
            panic!("the search answers");
        };
        let SolveResponse::Retargeted(data) = *response else {
            panic!("a Retarget answer");
        };
        reply.deliver();
        finish(page);

        let (expected, headline) = answered(&stone, &data);
        assert_eq!(new_angles(page), expected);
        let notes: Vec<String> = model(page)
            .get_notes()
            .iter()
            .map(|note| note.to_string())
            .collect();
        assert_eq!(notes[0], headline);
        assert!(
            notes.iter().any(|note| note.contains("(keep the look)")),
            "{notes:?}"
        );
    });
}

/// Types `text` over the RI Override field.
fn type_index(page: &Page, text: &str) {
    page.click("auto");
    page.press("Ctrl+A");
    page.type_text(text);
}

/// The reply to the Retarget request that waits, computed and held back.
fn hold_reply(page: &Page) -> pleochroma_web_core::host::native::workers::HeldReply {
    let (worker, _, _) = retarget_job(page);
    held_answer(page, worker)
}

fn assert_inapplicable(page: &Page, before: &str, when: &str) {
    assert!(!model(page).get_can_apply(), "{when}");
    assert_eq!(model(page).get_rows().row_count(), 0, "{when}");
    assert!(
        !page.ui().global::<CompareModel>().get_embedded_open(),
        "{when}"
    );
    model(page).invoke_apply();
    page.wait_ms(100);
    assert_eq!(design_text(page), before, "{when}");
}

/// Typing another index voids a pending and a held proposal at once, without leaving
/// the field; only the accepted index's own check is offered, compared and applied. Fails when
/// the first index's rows are offered for the second.
#[test]
fn typing_another_index_voids_the_proposal_at_once() {
    Browser::new().page(|page| {
        open(page, &sapphire_stone());
        model(page).invoke_open();
        finish(page);
        let before = design_text(page);

        // Index A is being checked when B is typed.
        type_index(page, "1.60");
        // The first key drops the comparison; the field must keep the focus for the rest.
        assert_eq!(model(page).get_target_ri_override_text(), "1.60");
        page.press("Return");
        let reply = hold_reply(page);
        type_index(page, "1.54");
        page.workers().deliver(reply);
        assert_inapplicable(page, &before, "A answered while B was typed");

        // B accepted, checked and held; unchanged, it stays.
        page.press("Return");
        finish(page);
        assert!(
            model(page).get_can_apply(),
            "{}",
            model(page).get_solve_error()
        );
        let for_b = new_angles(page);
        page.press("Return");
        assert!(
            model(page).get_can_apply(),
            "an unchanged index keeps its result"
        );
        assert_eq!(new_angles(page), for_b);

        // An edit after the result is held, an unusable value, and the value typed back.
        type_index(page, "1.57");
        assert_inapplicable(page, &before, "edited after the result");
        type_index(page, "abc");
        page.press("Return");
        finish(page);
        assert_ne!(model(page).get_target_error(), "");
        assert_inapplicable(page, &before, "an unusable index");
        type_index(page, "1.54");
        assert_inapplicable(page, &before, "typed back, not accepted");
        page.press("Return");
        finish(page);
        assert_eq!(new_angles(page), for_b);
        assert!(page.ui().global::<CompareModel>().get_embedded_open());

        model(page).invoke_apply();
        finish(page);
        assert_eq!(design(page).material.refractive_index_override, Some(1.54));
        assert_ne!(design_text(page), before);
    });
}

/// The Standard Round Brilliant with its optical tiers meeting the stone cut so far.
fn unpinned_brilliant() -> Design {
    let spec = &TEMPLATES[0];
    let mut design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
    design.material = spec.default_material_selection();
    let (scope, _blocks) = retarget::retarget_scope(&design);
    for &index in &scope {
        design.tiers[index].constraint = MeetConstraint::MeetExisting;
    }
    design
}

/// Opens the dialog and asks to Shift into quartz, without letting the Worker answer.
pub fn ask_shift_quartz(page: &Page) {
    model(page).invoke_open();
    finish(page);
    pick_target(page, "Quartz");
    model(page).invoke_proposal_changed();
    page.settle();
}

/// The Shift into quartz of `stone` and the shared check of it, worked out here, apart from
/// the page and its Worker.
fn independent_check(stone: &Design) -> (RetargetPlan, RetargetCheck) {
    let selection = MaterialSelection {
        name: Some("Quartz".to_owned()),
        ..MaterialSelection::default()
    };
    let target = resolved_material_from_selection_for_design(&selection, &[], stone)
        .expect("quartz resolves");
    let plan = retarget::build_shift_plan(stone, &target, CrownShift::default(), &[])
        .expect("the source index is usable");
    let (_, check) = run_check(
        &CheckInputs {
            girdle: None,
            design: stone,
            plan: &plan,
            current_gem: None,
            metrics: MetricsRequest::Skip,
        },
        None,
        &|| false,
    )
    .expect("the check completes");
    (plan, check)
}

/// A design with nothing pinned is checked by the Worker like any other: Apply waits
/// for the answer and commits the independently checked angles once. Fails when the page
/// offers an unpinned Shift without the check.
#[test]
fn an_unpinned_shift_is_checked_by_the_dialog_before_it_can_be_applied() {
    Browser::new().page(|page| {
        open(page, &file_text(&unpinned_brilliant()));
        let stone = design(page);
        let before = design_text(page);
        let (scope, _blocks) = retarget::retarget_scope(&stone);
        assert_eq!(
            retarget::anchored_tiers_in(&stone, &scope)
                .expect("the scope matches")
                .len(),
            0
        );
        ask_shift_quartz(page);
        assert_eq!(retarget_job(page).2.mode, RetargetModeData::Shift);
        assert!(model(page).get_is_busy());
        assert!(!model(page).get_can_apply(), "not checked yet");
        finish(page);

        let (plan, check) = independent_check(&stone);
        assert!(check.allows_apply(), "{}", check.validity.headline());
        let candidate = check.candidate.as_ref().expect("a candidate");
        let checked = plan.with_checked(&stone, candidate);
        let rows = checked.proposal().rows;
        // The table Apply is offered on lists every tier the notes can name, the
        // flat table included, not only the tiers that move.
        assert!(
            rows.len() < checked.rows.len(),
            "the table tier stays listed"
        );
        assert_eq!(new_angles(page), shown_angles(&checked));
        assert_eq!(
            model(page).get_notes().row_data(0).expect("a verdict"),
            check.validity.headline()
        );
        assert!(model(page).get_can_apply());

        model(page).invoke_apply();
        finish(page);
        let after = design(page);
        for row in &rows {
            assert!(
                (after.tiers[row.tier_index].angle_deg - row.new_angle).abs() < 1e-9,
                "{}",
                row.name
            );
        }
        page.ui().global::<AppModel>().invoke_undo();
        finish(page);
        assert_eq!(design_text(page), before);
        let app = page.app();
        let state = app.design.as_ref().expect("a design is open");
        assert!(!state.session.history().can_undo(), "one undo step");
    });
}

/// An unpinned design the real check refuses (its pavilion main follows a relation
/// that holds it at 41 degrees, below the floor quartz asks for) is computed by the Worker;
/// the dialog shows the verdict and reasons of the shared check and offers nothing. Fails
/// when the page offers its own unchecked rows or words the refusal itself.
#[test]
fn an_unpinned_design_the_check_refuses_cannot_be_applied() {
    let mut refused = unpinned_brilliant();
    refused.ensure_tier_ids();
    let main = refused
        .tiers
        .iter()
        .position(|tier| tier.name == "Pavilion Main")
        .expect("the brilliant has a pavilion main");
    let relation = refused.parse_relation("41").expect("the relation reads");
    let id = refused.tier_ids[main];
    refused.tier_relations.insert(id, relation);

    Browser::new().page(|page| {
        open(page, &file_text(&refused));
        let stone = design(page);
        assert!(stone.is_tier_driven(main), "the file keeps the relation");
        let before = design_text(page);
        ask_shift_quartz(page);
        finish(page);

        let (_, check) = independent_check(&stone);
        assert!(!check.allows_apply(), "{}", check.validity.headline());
        let mut expected = check.validity.headline();
        for line in check.validity.detail_lines() {
            expected.push_str("\n- ");
            expected.push_str(&line);
        }
        assert!(expected.starts_with("Not valid"), "{expected}");
        assert!(expected.contains("floor"), "{expected}");
        assert_eq!(model(page).get_solve_error(), expected.as_str());
        assert!(page.has(&expected), "the refusal is on screen");
        assert_inapplicable(page, &before, "a refused design");
    });
}

/// A refused, cancelled or superseded unpinned Shift cannot be applied. Fails when
/// the page offers its own unchecked rows.
#[test]
fn a_refused_cancelled_or_superseded_unpinned_shift_cannot_be_applied() {
    for ending in ["refused", "cancelled", "superseded"] {
        Browser::new().page(|page| {
            open(page, &file_text(&unpinned_brilliant()));
            let before = design_text(page);
            ask_shift_quartz(page);
            match ending {
                "refused" => answer(
                    page,
                    RetargetResultData {
                        solve_error: "Not valid: the girdle is lost.".to_owned(),
                        ..RetargetResultData::default()
                    },
                ),
                "cancelled" => {
                    let reply = hold_reply(page);
                    model(page).invoke_cancel_optimize();
                    page.workers().deliver(reply);
                }
                _ => {
                    let reply = hold_reply(page);
                    pick_target(page, "Spinel");
                    model(page).invoke_proposal_changed();
                    page.workers().deliver(reply);
                }
            }
            // The refusal is shown in the Worker's words; a refused check is not "the
            // design does not solve", which the old dialog put in front of it.
            assert_eq!(
                page.has("Not valid: the girdle is lost."),
                ending == "refused"
            );
            assert!(!model(page).get_can_apply(), "{ending}");
            model(page).invoke_apply();
            page.wait_ms(100);
            assert_eq!(design_text(page), before, "{ending}");
        });
    }
}

/// The routing control: the pinned stone's Shift takes the same Worker check.
#[test]
fn a_pinned_shift_is_checked_by_the_same_request() {
    Browser::new().page(|page| {
        open(page, &sapphire_stone());
        ask_shift_quartz(page);
        assert_eq!(retarget_job(page).2.mode, RetargetModeData::Shift);
        assert!(!model(page).get_can_apply());
        finish(page);
        assert!(model(page).get_can_apply());
    });
}
