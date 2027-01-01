//! The plan of a preview: the candidate is planned like a design, on a worker of its own, so
//! the Diagram and the hover texts carry its data and it never waits behind the open design's
//! solve.

use super::failed;
use crate::{
    MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        latest_worker::{LatestWorker, Turn},
        render::pose_camera::solid_camera,
        solid_preview::preview_state::{
            PictureSubject, ReplanRequest, SolidPreviewState, StampedPlan,
        },
    },
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_solid::preview::view::ReplanBasis;
use slint::ComponentHandle;
use std::sync::Arc;

/// What a plan of the preview depends on besides its camera and size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PlannedLook {
    /// The ticket the stone landed under.
    pub(super) ticket: u64,
    /// The Cut slider's position.
    pub(super) steps: Option<usize>,
    /// The Diagram's enlarged panel.
    pub(super) enlarged_panel: i32,
    /// Whether the faces of the rough are colored.
    pub(super) tint_preform: bool,
}

/// Whether the picture needs a new plan for `look`: it shows another stone (after a traced view
/// the render worker has forgotten the tables), or the look differs from the last plan's.
pub(super) const fn needs_a_plan(
    last: Option<PlannedLook>,
    on_picture: PictureSubject,
    look: PlannedLook,
) -> bool {
    let Some(last) = last else {
        return true;
    };
    let same_picture =
        matches!(on_picture, PictureSubject::Preview { ticket } if ticket == look.ticket);
    let same_steps = match (last.steps, look.steps) {
        (Some(before), Some(after)) => before == after,
        (None, None) => true,
        _ => false,
    };
    !same_picture
        || last.ticket != look.ticket
        || !same_steps
        || last.enlarged_panel != look.enlarged_panel
        || last.tint_preform != look.tint_preform
}

/// One plan on its way to the worker.
pub(super) struct PlanRequest {
    ticket: u64,
    plan: StampedPlan,
    preview_state: Arc<SolidPreviewState>,
}

/// The worker that plans previews.
pub(super) type Planner = LatestWorker<PlanRequest>;

/// The candidate and the view a plan is made for.
pub(super) struct PlanInputs {
    pub(super) design: Arc<Design>,
    pub(super) masts: Vec<SolvedTier>,
    pub(super) look: PlannedLook,
    pub(super) size: (u32, u32),
    pub(super) view_mode: u8,
}

/// A planner whose panics end the preview.
fn planner(ui: &MainWindow) -> Planner {
    let ui = ui.as_weak();
    LatestWorker::new_for_view(
        "preview-plan",
        |request: &PlanRequest| request.ticket,
        |request: PlanRequest, turn: &Turn| {
            #[cfg(feature = "ui-harness")]
            let _work = crate::harness_support::view_work::ViewWork::planning();
            request.preview_state.draw_plan(request.plan, || turn.superseded());
        },
        move |ticket: u64, reason: &str| {
            let reason = reason.to_owned();
            // Refused only when the event loop has ended: nobody is left to tell.
            let _ = ui.upgrade_in_event_loop(move |ui| failed(&ui, ticket, &reason));
        },
    )
}

/// Queues the plan of `inputs` and takes the picture for it. A refused worker ends the preview
/// in the next event-loop turn, since the caller holds the context lock.
pub(super) fn plan(
    ui: &MainWindow,
    preview_state: &Arc<SolidPreviewState>,
    ctx: &RenderContext,
    inputs: PlanInputs,
) {
    let PlanInputs {
        design,
        masts,
        look,
        size,
        view_mode,
    } = inputs;
    let n_d = design.effective_refractive_index_with(&ctx.custom_materials);
    let request = ReplanRequest {
        takes_picture: true,
        cut_steps: look.steps,
        design,
        basis: ReplanBasis::Current { masts },
        camera: solid_camera(ctx),
        size,
        // The selected row is a row of the open design.
        selected_tier: None,
        n_d,
        view_mode,
        generation: 0,
        tint_preform: look.tint_preform,
        enlarged_panel: look.enlarged_panel,
        // A candidate on the stone fills no panel.
        look: None,
    };
    let ticket = look.ticket;
    let Some(plan) = preview_state.preview_plan(ticket, request) else {
        return;
    };
    let job = PlanRequest {
        ticket,
        plan,
        preview_state: Arc::clone(preview_state),
    };
    let submitted = super::SERVICE.with_mut(|service| {
        service
            .planner
            .get_or_insert_with(|| planner(ui))
            .submit(job)
            .map(drop)
            .map_err(|refused| {
                let what = "The preview of the candidate could not be drawn";
                crate::gui::thread_start::refusal_sentence(what, &refused.error)
            })
    });
    if let Err(reason) = submitted {
        // Refused only when the event loop has ended: nobody is left to tell.
        let _ = ui
            .as_weak()
            .upgrade_in_event_loop(move |ui| failed(&ui, ticket, &reason));
    }
}

#[cfg(test)]
mod tests {
    use super::{super::draws_previews, *};
    use crate::{
        gui::{
            solid_preview::preview_state::NullSink, view_modes::EditViewMode,
            window_local::release_all,
        },
        harness_support::{refuse_next_thread, view_workers::ViewWorkers},
    };
    use pleochroma_cut_test_support::markdown::Page;
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_solid::preview::test_pins::pin_design;

    #[test]
    fn the_manual_says_in_which_views_a_preview_is_drawn() {
        for raw in 0_u8..=5 {
            let mode = EditViewMode::from_raw(i32::from(raw));
            assert_eq!(
                draws_previews(raw),
                matches!(mode, EditViewMode::Solid | EditViewMode::Diagram),
                "view mode {raw}"
            );
        }

        let text = Page::topic("31-design-paths#preview-compare-apply-and-undo");
        for claim in [
            "in the **Solid** view and in the **Diagram**",
            "The **Path-Traced** and **Ray-Traced** views keep showing your own design",
            "In a traced view, pressing it switches to the **Solid** view",
        ] {
            assert!(text.contains(claim), "{claim}: {text}");
        }
        assert!(!text.contains("also ends it"), "{text}");

        let chapter = Page::topic("31-design-paths");
        for gone in [
            concat!("Edit ", "view"),
            concat!("Live ", "Render"),
            "ghost",
        ] {
            assert!(!chapter.contains(gone), "{gone}: {chapter}");
        }
    }

    #[test]
    fn a_refused_planner_thread_is_asked_for_again() {
        on_ui_thread(|| {
            release_all();
            let workers = ViewWorkers::begin();
            let ui = MainWindow::new().expect("the main window builds");
            let preview_state = SolidPreviewState::new(Arc::new(NullSink));
            let design = Arc::new(pin_design());
            let job = || {
                let request = ReplanRequest {
                    takes_picture: true,
                    design: Arc::clone(&design),
                    basis: ReplanBasis::FullSolve,
                    camera: solid_camera(&RenderContext::default()),
                    size: (16, 16),
                    selected_tier: None,
                    cut_steps: None,
                    n_d: design.effective_refractive_index(),
                    view_mode: 0,
                    generation: 0,
                    tint_preform: true,
                    enlarged_panel: -1,
                    look: None,
                };
                PlanRequest {
                    ticket: 1,
                    plan: preview_state
                        .preview_plan(1, request)
                        .expect("view mode 0 is known"),
                    preview_state: Arc::clone(&preview_state),
                }
            };
            let worker = planner(&ui);
            let fault = refuse_next_thread("preview-plan");
            assert!(worker.submit(job()).is_err());
            assert!(fault.reached());
            assert_eq!(workers.started(), [] as [&str; 0]);
            assert!(worker.submit(job()).is_ok());
            super::super::SERVICE.with_mut(|service| service.planner = Some(worker));
            release_all();
            assert!(super::super::SERVICE.peek(|service| service.planner.is_none()));
            drop(preview_state);
            workers.end();
            assert!(workers.started().contains(&"preview-plan"));
            assert!(workers.drained_within(std::time::Duration::from_secs(5)));
        });
    }

    #[test]
    fn turning_the_stone_keeps_the_preview_on_it() {
        assert_eq!(
            [0, 1, 2, 3, 4, 5].map(draws_previews),
            [true, false, false, true, false, false]
        );

        let look = PlannedLook {
            ticket: 4,
            steps: None,
            enlarged_panel: -1,
            tint_preform: true,
        };
        let same = PictureSubject::Preview { ticket: 4 };
        let last = |change: PlannedLook| needs_a_plan(Some(change), same, look);
        assert_eq!(
            [
                needs_a_plan(None, same, look),
                needs_a_plan(Some(look), same, look),
                needs_a_plan(Some(look), PictureSubject::Design, look),
                last(PlannedLook { ticket: 3, ..look }),
                last(PlannedLook {
                    steps: Some(2),
                    ..look
                }),
                last(PlannedLook {
                    enlarged_panel: 0,
                    ..look
                }),
                last(PlannedLook {
                    tint_preform: false,
                    ..look
                }),
            ],
            [true, false, true, true, true, true, true]
        );
    }
}
