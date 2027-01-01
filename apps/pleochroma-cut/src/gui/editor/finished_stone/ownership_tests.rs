//! Tests for who may hand the finished stone to an export: the context's owner and generation.

use super::*;

fn round_brilliant() -> Design {
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

fn context_owned_by(owner: PlanesOwner) -> Arc<Mutex<RenderContext>> {
    Arc::new(Mutex::new(RenderContext {
        planes_owner: owner,
        ..Default::default()
    }))
}

/// The context's planes are the finished stone only for the editor's live
/// generation at a Finished slider. A Finished slider over planes of an older edit (a replan
/// is pending) gets a job, like a cut slider does; other owners keep their own scene.
#[test]
fn the_context_holds_the_finished_stone_only_for_the_live_generation_at_finished() {
    let editor = |generation| PlanesOwner::Editor { generation };
    assert_eq!(plan(editor(5), 5, false), Plan::ContextHolds);
    assert_eq!(plan(editor(5), 5, true), Plan::Build, "cut back");
    assert_eq!(
        plan(editor(4), 5, false),
        Plan::Build,
        "a replan is pending"
    );
    assert_eq!(plan(editor(4), 5, true), Plan::Build);
    for other in [
        PlanesOwner::Builtin,
        PlanesOwner::Catalogue { entry_id: 3 },
        PlanesOwner::Job { job_id: 3 },
    ] {
        assert_eq!(plan(other, 5, true), Plan::ContextHolds, "{other:?}");
    }
}

/// A stone built for the editor's design is withheld once another owner took
/// the viewport; refusals and "the context already holds it" pass through untouched.
#[test]
fn a_stone_is_not_delivered_into_another_owners_scene() {
    let design = round_brilliant();
    let solved = design.solve().expect("every tier is pinned");
    let stone = cut_slider::cut_geometry(&design, Some(&solved), None);
    let editor = PlanesOwner::Editor { generation: 2 };
    assert_eq!(
        revalidated(editor, Ok(Some(stone.clone()))),
        Ok(Some(stone.clone()))
    );
    for other in [
        PlanesOwner::Builtin,
        PlanesOwner::Catalogue { entry_id: 3 },
        PlanesOwner::Job { job_id: 3 },
    ] {
        assert_eq!(
            revalidated(other, Ok(Some(stone.clone()))),
            Err(Withheld::ViewportMoved),
            "{other:?}"
        );
        assert_eq!(revalidated(other, Ok(None)), Ok(None));
        assert_eq!(
            revalidated(other, Err(Withheld::Stale)),
            Err(Withheld::Stale)
        );
    }
}

/// A worker-resolved job refuses to hand its stone over when the viewport
/// changed owner while it waited, and delivers it while the editor still owns it.
#[test]
fn a_job_resolved_after_the_viewport_changed_owner_is_withheld() {
    let design = round_brilliant();
    let solved = design.solve().expect("every tier is pinned");
    let whole = cut_slider::cut_geometry(&design, Some(&solved), None);
    let cache: SolidLastSolved = Arc::new(Mutex::new(Some(LastSolved::without_design(3, solved))));

    let editors = context_owned_by(PlanesOwner::Editor { generation: 3 });
    let shared = Arc::new(design);
    let job = FinishedStoneJob::for_design(Arc::clone(&shared), 3, Some(Arc::clone(&cache)))
        .watching(Arc::clone(&editors));
    assert_eq!(job.resolve(&|| false), Ok(whole));

    let library = context_owned_by(PlanesOwner::Catalogue { entry_id: 8 });
    let job = FinishedStoneJob::for_design(shared, 3, Some(cache)).watching(library);
    assert_eq!(job.resolve(&|| false), Err(Withheld::ViewportMoved));
}

/// Each owner sets the view mode and the held-back reason: the Diagram gives way to Solid for a
/// picture that is not the editor's design, and only a library design or a job's view keeps the
/// reason its click set.
#[test]
fn the_diagram_gives_way_to_a_picture_that_is_not_the_editors_design() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        // Owner, view mode after a Diagram, view owner, editor's design shown, reason.
        let rows = [
            (PlanesOwner::Builtin, 0, 0, false, 0),
            (PlanesOwner::Editor { generation: 1 }, 3, 1, true, 0),
            (PlanesOwner::Catalogue { entry_id: 9 }, 0, 2, false, 2),
            (PlanesOwner::Job { job_id: 9 }, 0, 3, false, 2),
        ];
        for (owner, after_diagram, code, editors, reason) in rows {
            for (before, after) in [(3, after_diagram), (1, 1)] {
                let preview = ui.global::<SolidPreviewModel>();
                let viewport = ui.global::<ViewportModel>();
                preview.set_view_mode(before);
                viewport.set_view_only_reason(2);
                push_viewport_owner(&ui, owner);
                assert_eq!(preview.get_view_mode(), after, "{owner:?} {before}");
                assert_eq!(viewport.get_view_owner(), code, "{owner:?}");
                assert_eq!(viewport.get_shows_editor_design(), editors, "{owner:?}");
                assert_eq!(viewport.get_view_only_reason(), reason, "{owner:?}");
            }
        }
    });
}
