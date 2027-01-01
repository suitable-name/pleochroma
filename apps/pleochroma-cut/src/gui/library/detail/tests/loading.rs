//! Rules and behaviour of the detail load: one function builds a library stone, and one redraws
//! it without pretending that the view mode changed.

use crate::{
    AngleItem, DiagramDetailData, FileItem, LibraryModel, MainWindow, SolidPreviewModel,
    ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        library::detail::{local_load::request_solid_redraw, target::DetailRequest},
        solid_preview::preview_state::{NullSink, SolidPreviewState},
    },
};
use pleochroma_cut_test_support::app_source;
use pleochroma_cut_ui_units::on_ui_thread;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{
    cell::Cell,
    rc::Rc,
    sync::{Arc, Mutex},
};

#[test]
fn a_landed_stone_never_pretends_that_the_view_mode_changed() {
    let mut redraws = 0;
    for source in app_source::sources("src/gui/library", "rs") {
        let code = source.code();
        assert!(
            !code.contains("invoke_view_mode_changed("),
            "{}",
            source.path()
        );
        if source.path().starts_with("src/gui/library/detail/") {
            redraws += code.matches("resubmit_at_current_pose(").count();
        }
    }
    assert_eq!(redraws, 1, "one redraw serves both loads");
}

#[test]
fn the_solid_layer_is_asked_for_only_where_it_is_drawn() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        let changes = Rc::new(Cell::new(0));
        let counted = Rc::clone(&changes);
        ui.global::<SolidPreviewModel>()
            .on_view_mode_changed(move |_| counted.set(counted.get() + 1));
        let render_ctx = Mutex::new(RenderContext::default());
        let preview_state = SolidPreviewState::new(Arc::new(NullSink));
        let redraw = |mode: i32| {
            ui.global::<SolidPreviewModel>().set_view_mode(mode);
            request_solid_redraw(&ui, &render_ctx, &preview_state);
        };

        // The Diagram view has no solid layer: the call returns while the context is held.
        let held = render_ctx.lock().expect("the render context");
        redraw(3);
        drop(held);
        for mode in [3, 1, 4, 0] {
            redraw(mode);
        }

        assert_eq!(changes.get(), 0);
    });
}

#[test]
fn every_load_starts_with_an_empty_pane() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        let model = ui.global::<LibraryModel>();
        model.set_current_detail(DiagramDetailData {
            id: 3,
            title: "Old".into(),
            ..DiagramDetailData::default()
        });
        model.set_selected_entry_id(3);
        model.set_current_angles(ModelRc::new(VecModel::from(vec![AngleItem::default()])));
        model.set_current_files(ModelRc::new(VecModel::from(vec![FileItem::default()])));
        model.set_detail_revision("1".into());
        model.set_detail_geometry_ready(true);
        model.set_detail_status("x".into());
        let request = model.get_detail_request();
        let owner = ui.global::<ViewportModel>().get_view_owner();

        DetailRequest::begin(&ui, 5);

        let detail = model.get_current_detail();
        assert_eq!((detail.id, detail.title.as_str()), (-1, ""));
        assert_eq!(model.get_selected_entry_id(), -1);
        assert_eq!(model.get_current_angles().row_count(), 0);
        assert_eq!(model.get_current_files().row_count(), 0);
        assert_eq!(model.get_detail_revision().as_str(), "");
        assert!(!model.get_detail_geometry_ready());
        assert_eq!(model.get_detail_status().as_str(), "");
        assert_eq!(model.get_requested_entry_id(), 5);
        assert_eq!(model.get_detail_request(), request + 1);
        assert_eq!(ui.global::<ViewportModel>().get_view_owner(), owner);
    });
}

#[test]
fn the_second_stone_builder_is_gone() {
    let gone = [
        "prepare_remote_geometry",
        "remote_tools",
        "facet_specs_from_rows",
        "placeholder_planes_and_gear",
        "ReconstructedPlanesInput",
    ];
    let mut callers = Vec::new();
    for source in app_source::production_sources() {
        let code = source.code();
        for name in gone {
            assert!(!code.contains(name), "{}: {name}", source.path());
        }
        if code.contains("tools_from_table_rows") {
            callers.push(source.path().to_owned());
        }
    }
    assert_eq!(callers, ["src/gui/editor/loading/catalogue_planes.rs"]);
}
