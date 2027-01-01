//! A push writes only its part, and a list keeps its model.

use super::{PreviewOwner, PreviewStatus, preview_label, push_all, selection_part, window};
use crate::{
    PathsCard, PathsChip, PathsGridRow, PathsModel, PathsPictures, PathsTriedRow,
    PathsWeaknessRow,
    gui::editor::explore::{actions::on_tick, run::Tick, staged::PathsBench, state::with_panel},
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::explore_view::RunProgress;
use slint::{ComponentHandle, Model, ModelRc};

#[test]
fn the_label_names_the_path_drawn_in_the_picture() {
    use crate::gui::editor::explore::{
        staged::{path, result, stored_run},
        state::{Level, Origin, PanelState},
    };
    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_cut_core::explore::{ExploreResult, MoveFamily, MoveParams, PathId};
    use pleochroma_editor::EditorSession;
    use std::sync::Arc;

    assert_eq!(preview_label(true, "Culet facets"), "Preview: Culet facets");
    assert_eq!(preview_label(false, "Culet facets"), "");

    let session = EditorSession::fresh();
    let design = Arc::new(session.design.clone());
    let origin = Origin::of(&session);
    let open = origin.design.clone();
    let mut second = path(2, (*design).clone());
    second.family = MoveFamily::Table;
    second.params = MoveParams::new(second.family);
    second.chain = vec![second.params.clone()];
    let run = stored_run(
        5,
        "Standard",
        ExploreResult {
            paths: vec![path(1, (*design).clone()), second],
            ..result()
        },
        design,
        Arc::new(GemMaterial::diamond()),
        None,
        None,
    );
    let owner = PreviewOwner::Path { run: run.id, path: PathId(2) };
    let mut panel = PanelState {
        levels: vec![Level::new(Arc::new(run), "", origin)],
        ..PanelState::default()
    };
    for (owner, status, index, label) in [
        (owner.clone(), PreviewStatus::Shown, 1, "Preview: Table size"),
        (owner.clone(), PreviewStatus::OtherView, 1, ""),
        (PreviewOwner::Trial { number: 1 }, PreviewStatus::Shown, -1, ""),
    ] {
        let selection = selection_part(&mut panel, Some(&(owner, status)), Some(&open));
        assert_eq!((selection.previewed, selection.preview_label.as_str()), (index, label));
    }
    panel.levels.clear();
    let selection = selection_part(&mut panel, Some(&(owner, PreviewStatus::Shown)), Some(&open));
    assert_eq!(selection.preview_label, "");
}

/// Every list model of one instance.
#[derive(PartialEq)]
struct Lists {
    cards: ModelRc<PathsCard>,
    weaknesses: ModelRc<PathsWeaknessRow>,
    tried: ModelRc<PathsTriedRow>,
    pictures: ModelRc<PathsPictures>,
    rows: ModelRc<PathsGridRow>,
    base_chips: ModelRc<PathsChip>,
}

fn lists(model: &PathsModel<'_>) -> Lists {
    Lists {
        cards: model.get_cards(),
        weaknesses: model.get_weaknesses(),
        tried: model.get_tried_rows(),
        pictures: model.get_card_pictures(),
        rows: model.get_grid_rows(),
        base_chips: model.get_base_tile().chips,
    }
}

/// Writes the marker the next push must leave or replace.
fn mark(model: &PathsModel<'_>) {
    model.set_summary("x".into());
    model.set_estimate_text("x".into());
}

fn tick(done: usize, base: bool) -> Tick {
    Tick {
        progress: RunProgress {
            done,
            total: 10,
            ..RunProgress::default()
        },
        base: base.then(PathsBench::base),
        gave_up: false,
    }
}

#[test]
fn a_push_writes_only_its_part() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        bench.show(3, false);
        let model = bench.ui.global::<PathsModel>();
        bench.quietly(|_| model.invoke_pop_out());
        model.invoke_grid_shape_changed(3);
        let before = lists(&model);

        mark(&model);
        let pending = bench.pending();
        with_panel(|panel| {
            panel.epoch = 4;
            panel.pending = Some(pending);
        });
        on_tick(&bench.ui, 4, tick(5, false));
        assert_eq!(model.get_done(), 5);
        assert_eq!(model.get_summary().as_str(), "x");
        assert_eq!(model.get_estimate_text().as_str(), "x");
        assert!(lists(&model) == before);

        mark(&model);
        model.invoke_form_edited();
        assert_ne!(model.get_estimate_text().as_str(), "x");
        assert_eq!(model.get_summary().as_str(), "x");
        assert!(lists(&model) == before);

        mark(&model);
        bench.quietly(|_| model.invoke_select(1));
        assert_eq!(model.get_selected(), 1);
        assert_eq!(model.get_summary().as_str(), "x");
        assert_eq!(model.get_estimate_text().as_str(), "x");
        assert!(lists(&model) == before);

        mark(&model);
        bench.quietly(push_all);
        assert_ne!(model.get_summary().as_str(), "x");
        assert!(lists(&model) == before);

        mark(&model);
        on_tick(&bench.ui, 4, tick(6, true));
        assert_eq!(model.get_summary().as_str(), "x");
        assert_eq!(model.get_estimate_text().as_str(), "x");
        assert!(lists(&model) == before);

        let other = window().expect("Pop Out made the window");
        assert_ne!(other.global::<PathsModel>().get_cards(), before.cards);

        model.invoke_grid_shape_changed(3);
        assert_eq!(model.get_grid_rows(), before.rows);
        model.invoke_grid_shape_changed(1);
        assert_ne!(model.get_grid_rows(), before.rows);
        // The base tile and three cards, one to a row, then the row with "What Was Tried".
        assert_eq!(model.get_grid_rows().row_count(), 5);
    });
}
