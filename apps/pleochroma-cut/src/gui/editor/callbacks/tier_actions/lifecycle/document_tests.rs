//! Tests of [`state_for_loaded_document`], the window-free half of `apply_loaded_design`, and of
//! how a load from the library ends on the window thread.

use super::super::planned_stone::{self, tests::hold_pending};
use super::document::{LoadedDocument, state_for_loaded_document};
use super::local_read::LocalDesign;
use super::{
    CatalogueLoad, OwnedHandles, RenderPreviewHandles, land_local, load_local_entry, messages,
    run_pending_unsaved_action, setup_load_selected_callback, show_material_suggestion,
};
use crate::{
    DiagramDetailData, EditorModel, LibraryModel, ViewportModel,
    bridge::library::source::LibrarySource,
    gui::{
        background::Lost,
        batch::test_records::angle_table_record,
        editor::{
            callbacks::test_window::{TestWindow, round_brilliant},
            landing::Landing,
            loading::AttachedDesign,
            material_lookup::nearest_built_in_material,
            state::{EditorState, EmbeddedMaterial, PendingUnsavedAction},
        },
        library::detail::target::CommittedDetail,
        vault_desk,
        window_local::release_all,
    },
    harness_support::refuse_next_thread,
    settings::WorkerSettings,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta,
    native::{CustomMaterialSnapshot, DesignMetadata},
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::loading::LoadedDesign;
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

const NATIVE_NAME: &str = "Shared Material";
const ALIAS: &str = "Shared Material (from design file)";

fn snapshot() -> CustomMaterialSnapshot {
    CustomMaterialSnapshot::new(1.62, 0.017, 0.0, None, "Cubic", "Isotropic")
}

fn embedded() -> EmbeddedMaterial {
    EmbeddedMaterial {
        selection_name: ALIAS.to_owned(),
        native_name: NATIVE_NAME.to_owned(),
        snapshot: Arc::new(snapshot()),
    }
}

fn document(
    native_attachment: bool,
    embedded: Option<EmbeddedMaterial>,
) -> LoadedDocument<'static> {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material.name = Some(ALIAS.to_owned());
    LoadedDocument {
        loaded: LoadedDesign {
            design,
            warnings: Vec::new(),
            used_placeholder: false,
            asc_filename: Some("loaded.asc".to_owned()),
            original_asc_text: None,
            metadata: DesignMetadata::default(),
            attachments: Vec::new(),
        },
        embedded,
        applied_library_material: None,
        catalogue_url: None,
        recovered: false,
        source_entry_id: None,
        printed_proportions: None,
        native_attachment,
    }
}

/// Catalogue Compare reads the selected attachment's snapshot: a design
/// that came from a native attachment installs itself as the compare snapshot; a bare `.asc`
/// installs none. Fails if the `native_attachment` branch of `state_for_loaded_document` goes.
#[test]
fn catalogue_compare_reads_the_selected_attachment_snapshot() {
    let state = state_for_loaded_document(document(true, None));
    let snapshot = state
        .compare_snapshot()
        .expect("a native attachment is the snapshot");
    assert_eq!(*snapshot, state.design);
    let bare = state_for_loaded_document(document(false, None));
    assert!(
        bare.compare_snapshot().is_none(),
        "a bare .asc has no attachment to compare with"
    );
}

/// The Load Selected half: the embedded material the attachment supplied
/// is the document's embedded material and the one a Save of the design reads back (no vault row
/// is involved, so it holds on another profile; the Save half is
/// `embedded_optics_round_trip_with_an_empty_conflicting_or_unreadable_vault` and
/// `an_embedded_material_restores_on_an_empty_catalogue_and_saves_back_identically`). Fails if
/// `.with_embedded_material(embedded)` is dropped from `state_for_loaded_document`.
#[test]
fn load_selected_keeps_the_embedded_material_of_the_attachment() {
    let state = state_for_loaded_document(document(true, Some(embedded())));
    let kept = state
        .file_extras
        .embedded_materials()
        .first()
        .expect("the snapshot is kept");
    assert_eq!(*kept.snapshot, snapshot());
    assert_eq!(kept.native_name, NATIVE_NAME);
    assert!(
        state
            .file_extras
            .embedded_material_for(&state.design)
            .is_some(),
        "the design selects the embedded identity, so a Save writes its snapshot"
    );
    let none = state_for_loaded_document(document(true, None));
    assert_eq!(none.file_extras.embedded_materials().len(), 0);
}

/// A window whose library has committed the detail of row 7.
fn window_with_row() -> TestWindow {
    let window = TestWindow::on(round_brilliant());
    let library = window.ui.global::<LibraryModel>();
    library.set_requested_entry_id(7);
    library.set_selected_entry_id(7);
    library.set_current_detail(DiagramDetailData {
        id: 7,
        url: "local://synthetic.asc".into(),
        ..DiagramDetailData::default()
    });
    library.set_detail_revision("5".into());
    window
}

/// The load of row 7 that the window would start now.
fn load_for(window: &TestWindow, landing: Landing) -> CatalogueLoad {
    let target = CommittedDetail::capture(&window.ui).expect("a committed detail");
    let request = window.state.borrow_mut().begin_load_request(&window.ui);
    CatalogueLoad {
        request,
        entry_id: 7,
        landing,
        action_token: None,
        source: Arc::new(Mutex::new(LibrarySource::default())),
        requested_source: LibrarySource::default(),
        target,
        state: Rc::downgrade(&window.state),
    }
}

const fn borrowed(window: &TestWindow) -> RenderPreviewHandles<'_> {
    RenderPreviewHandles {
        render_ctx: &window.render_ctx,
        preview_state: &window.preview_state,
        solid_last_solved: &window.solid_last_solved,
    }
}

fn handles(window: &TestWindow) -> OwnedHandles {
    borrowed(window).owned()
}

/// What a read of row 7 gives.
fn landed_design() -> LocalDesign {
    LocalDesign {
        full: angle_table_record(),
        loaded: AttachedDesign::without_snapshot(document(false, None).loaded),
        printed: None,
        preview_material: None,
        source: None,
    }
}

/// A failed load is told in a message for Load Selected and on the picture's line for a click.
fn assert_told(window: &TestWindow, landing: Landing, sentence: &str) {
    let viewport = window.ui.global::<ViewportModel>();
    if landing == Landing::FromSelection {
        assert_eq!(window.message().0, "");
        assert_eq!(viewport.get_view_only_reason(), 3);
        assert_eq!(viewport.get_view_only_text().as_str(), sentence);
    } else {
        assert_eq!(window.message(), (sentence.to_owned(), "error".to_owned()));
    }
}

fn a_failed_read_ends_the_load(landing: Landing) {
    let failures = [
        (
            Err(Lost::Panicked),
            "The design could not be opened: the work stopped because of an internal error.",
        ),
        (Ok(Err("Row gone.".to_owned())), "Row gone."),
    ];
    for (answer, sentence) in failures {
        let window = window_with_row();
        hold_pending(7);
        let load = load_for(&window, landing);
        land_local(&window.ui, &handles(&window), &load, answer);
        assert_told(&window, landing, sentence);
        assert!(planned_stone::take_for(Some(7)).is_none());
    }
}

fn a_read_nobody_waits_for_changes_nothing(landing: Landing) {
    let window = window_with_row();
    hold_pending(7);
    let load = load_for(&window, landing);
    window.state.borrow_mut().begin_load_request(&window.ui);
    let before = window.state.borrow().design.clone();
    land_local(&window.ui, &handles(&window), &load, Ok(Ok(landed_design())));
    assert_eq!(window.state.borrow().design, before);
    assert_eq!(window.message().0, "");
    assert_eq!(window.ui.global::<ViewportModel>().get_view_only_reason(), 0);
    assert!(planned_stone::take_for(Some(7)).is_some());
}

fn a_wanted_read_installs_the_design(landing: Landing) {
    let window = window_with_row();
    planned_stone::clear();
    let load = load_for(&window, landing);
    land_local(&window.ui, &handles(&window), &load, Ok(Ok(landed_design())));
    assert_eq!(window.state.borrow().source_entry_id, Some(7));
}

fn an_edit_during_the_read_keeps_the_design(landing: Landing) {
    let window = window_with_row();
    let load = load_for(&window, landing);
    window
        .state
        .borrow_mut()
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(6.0),
        })
        .expect("the width applies");
    let before = window.state.borrow().design.clone();
    land_local(&window.ui, &handles(&window), &load, Ok(Ok(landed_design())));
    assert_eq!(window.state.borrow().design, before);
    if landing == Landing::FromSelection {
        assert_eq!(window.ui.global::<ViewportModel>().get_view_only_reason(), 1);
    } else {
        let editor = window.ui.global::<EditorModel>();
        assert_eq!(
            editor.get_unsaved_dialog_message().as_str(),
            messages::EDITED_WHILE_LOADING
        );
    }
}

#[test]
fn every_answer_of_the_read_ends_the_load() {
    on_ui_thread(|| {
        for landing in [Landing::ShowEditView, Landing::FromSelection] {
            a_failed_read_ends_the_load(landing);
            a_read_nobody_waits_for_changes_nothing(landing);
            a_wanted_read_installs_the_design(landing);
            an_edit_during_the_read_keeps_the_design(landing);
        }
        release_all();
    });
}

#[test]
fn a_load_without_a_library_says_so() {
    on_ui_thread(|| {
        release_all();
        let window = window_with_row();
        let load = load_for(&window, Landing::ShowEditView);
        load_local_entry(&window.ui, &borrowed(&window), load);
        assert_eq!(
            window.message(),
            ("The library is not open yet.".to_owned(), "error".to_owned())
        );

        let db = Database::new(Some(":memory:")).expect("an in-memory vault");
        vault_desk::install(&Arc::new(Mutex::new(db)));
        let before = window.state.borrow().design.clone();
        let load = load_for(&window, Landing::ShowEditView);
        let fault = refuse_next_thread("load-selected-read");
        load_local_entry(&window.ui, &borrowed(&window), load);
        assert!(fault.reached());
        assert_eq!(window.state.borrow().design, before);
        release_all();
    });
}

#[test]
fn the_released_window_leaves_no_editor_state() {
    on_ui_thread(|| {
        let window = window_with_row();
        let weak = Rc::downgrade(&window.state);
        let source = Arc::new(Mutex::new(LibrarySource::default()));
        setup_load_selected_callback(
            &window.ui,
            &window.state,
            &window.render_ctx,
            &window.preview_state,
            &window.solid_last_solved,
            &source,
        );
        let load = load_for(&window, Landing::ShowEditView);
        crate::gui::editor::release_window_state();
        release_all();
        drop(window);
        assert!(weak.upgrade().is_none());
        assert!(load.state.upgrade().is_none());
    });
}

#[test]
fn a_load_without_a_live_window_ends_quietly() {
    on_ui_thread(|| {
        let mut window = window_with_row();
        let load = load_for(&window, Landing::ShowEditView);
        assert!(load.live_state(&window.ui).is_some());

        window.ui.global::<LibraryModel>().set_selected_entry_id(8);
        assert!(load.live_state(&window.ui).is_none());
        window.ui.global::<LibraryModel>().set_selected_entry_id(7);

        let load = load_for(&window, Landing::ShowEditView);
        window.state.borrow_mut().begin_load_request(&window.ui);
        assert!(load.live_state(&window.ui).is_none());

        let load = load_for(&window, Landing::ShowEditView);
        *load.source.lock().expect("unpoisoned") =
            LibrarySource::Remote(WorkerSettings::default());
        assert!(load.live_state(&window.ui).is_none());

        let load = load_for(&window, Landing::ShowEditView);
        window.state = Rc::new(RefCell::new(EditorState::fresh()));
        assert!(load.live_state(&window.ui).is_none());

        let first = window_with_row();
        let load = load_for(&first, Landing::ShowEditView);
        let second = window_with_row();
        let _newer = load_for(&second, Landing::ShowEditView);
        let live = load.live_state(&first.ui).expect("its own window");
        assert!(Rc::ptr_eq(&live, &first.state));
        release_all();
    });
}

#[test]
fn a_suggestion_is_made_only_for_a_design_without_a_material() {
    on_ui_thread(|| {
        let window = window_with_row();
        let banner = || {
            let editor = window.ui.global::<EditorModel>();
            (
                editor.get_material_suggestion_name().to_string(),
                editor.get_material_suggestion_text().to_string(),
            )
        };
        let none = (String::new(), String::new());
        let (name, ri) = nearest_built_in_material(2.417, 0.01).expect("a material at 2.417");
        assert_eq!(name, "Diamond");

        show_material_suggestion(&window.ui, 2.417, false);
        assert_eq!(
            banner(),
            (name, format!("Set material to Diamond (RI {ri:.4})?"))
        );
        show_material_suggestion(&window.ui, 2.417, true);
        assert_eq!(banner(), none);
        show_material_suggestion(&window.ui, 9.0, false);
        assert_eq!(banner(), none);
        release_all();
    });
}

#[test]
fn a_changed_selection_drops_the_pending_load_with_a_sentence() {
    on_ui_thread(|| {
        let window = window_with_row();
        hold_pending(7);
        let target = CommittedDetail::capture(&window.ui).expect("a committed detail");
        window.ui.global::<LibraryModel>().set_selected_entry_id(8);
        let before = window.state.borrow().design.clone();
        run_pending_unsaved_action(
            Some(PendingUnsavedAction::LoadSelected {
                target,
                source: LibrarySource::default(),
            }),
            &window.ui,
            &window.state,
            &borrowed(&window),
            &Arc::new(Mutex::new(LibrarySource::default())),
        );
        assert_eq!(
            window.message(),
            (
                "The library selection changed. Choose Load Selected again.".to_owned(),
                "warning".to_owned()
            )
        );
        assert!(planned_stone::take_for(Some(7)).is_none());
        assert_eq!(window.state.borrow().design, before);
        release_all();
    });
}
