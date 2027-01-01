//! The decisions of the preview service, and a request that meets a held editor state.

use super::*;
use crate::{
    gui::{solid_preview::preview_state::NullSink, window_local::release_all},
    harness_support::refuse_next_thread,
};
use glam::Vec3;
use pleochroma::geometry::GpuFacetPlane;
use pleochroma_cut_ui_units::on_ui_thread;

#[test]
fn the_status_of_a_preview_depends_on_owner_stage_and_view() {
    let asked = PreviewOwner::Trial { number: 1 };
    let other = PreviewOwner::TierCommand;
    let solving = Some((&asked, PreviewStage::Solving));
    let ready = Some((&asked, PreviewStage::Ready));
    let shown = [
        status(None, &asked, 0),
        status(Some((&other, PreviewStage::Ready)), &asked, 0),
        status(solving, &asked, 0),
        status(solving, &asked, 1),
        status(ready, &asked, 0),
        status(ready, &asked, 3),
        status(ready, &asked, 1),
        status(ready, &asked, 2),
        status(ready, &asked, 4),
        status(ready, &asked, 5),
    ];
    assert_eq!(
        shown,
        [
            PreviewStatus::Off,
            PreviewStatus::Off,
            PreviewStatus::Solving,
            PreviewStatus::Solving,
            PreviewStatus::Shown,
            PreviewStatus::Shown,
            PreviewStatus::OtherView,
            PreviewStatus::OtherView,
            PreviewStatus::OtherView,
            PreviewStatus::OtherView,
        ]
    );

    for reveal in [true, false] {
        for view_mode in [0, 1, 3, 4] {
            assert_eq!(
                switches_to_solid(reveal, view_mode),
                reveal && matches!(view_mode, 1 | 4),
                "reveal {reveal}, view {view_mode}"
            );
        }
    }

    assert!(!gives_the_picture_back(PlanesOwner::Builtin));
    assert!(!gives_the_picture_back(PlanesOwner::Editor { generation: 1 }));
    assert!(gives_the_picture_back(PlanesOwner::Catalogue { entry_id: 1 }));
    assert!(gives_the_picture_back(PlanesOwner::Job { job_id: 1 }));

    for has_stone in [true, false] {
        for view_mode in [0, 3, 1] {
            assert_eq!(
                stone_is_kept(has_stone, view_mode),
                has_stone && view_mode != 1,
                "stone {has_stone}, view {view_mode}"
            );
        }
    }
}

#[test]
fn a_refused_solve_thread_is_told_and_leaves_no_preview() {
    on_ui_thread(|| {
        release_all();
        let ui = MainWindow::new().expect("the main window builds");
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let preview_state = SolidPreviewState::new(Arc::new(NullSink));
        setup_stone_preview(
            &ui,
            &state,
            &render_ctx,
            &preview_state,
            &SolidLastSolved::default(),
        );
        let design = state.borrow().design.clone();

        let fault = refuse_next_thread("editor-solve");
        let shown = show(
            &ui,
            PreviewRequest {
                owner: PreviewOwner::TierCommand,
                design,
                reveal: false,
            },
        );

        assert!(!shown);
        assert!(fault.reached());
        assert!(
            ui.get_toast_message().starts_with(
                "The preview of the candidate could not be drawn: the worker thread could not \
                 be created"
            ),
            "the toast says {:?}",
            ui.get_toast_message()
        );
        assert_eq!(current(&ui), None);
        release_all();
    });
}

#[test]
fn a_preview_waits_for_nobody() {
    on_ui_thread(|| {
        release_all();
        let ui = MainWindow::new().expect("the main window builds");
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let preview_state = SolidPreviewState::new(Arc::new(NullSink));
        setup_stone_preview(
            &ui,
            &state,
            &render_ctx,
            &preview_state,
            &SolidLastSolved::default(),
        );
        let planes = [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ]
        .into_iter()
        .map(|normal| GpuFacetPlane::try_new(normal, -0.6).expect("a box plane"))
        .collect::<Vec<_>>();
        assert!(RenderContext::lock(&render_ctx).claim_active_geometry(
            Arc::new(planes),
            Arc::new(Vec::new()),
            Vec::new(),
            0,
            Some((96, 0.0)),
            PlanesOwner::Catalogue { entry_id: 1 },
        ));
        let design = state.borrow().design.clone();

        let held = state.borrow_mut();
        let shown = show(
            &ui,
            PreviewRequest {
                owner: PreviewOwner::TierCommand,
                design,
                reveal: false,
            },
        );
        drop(held);

        assert!(!shown);
        assert_eq!(ui.get_toast_message().as_str(), EDITOR_BUSY_TEXT);
        assert_eq!(current(&ui), None);
        release_all();
    });
}
