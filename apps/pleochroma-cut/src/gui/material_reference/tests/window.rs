//! What the window shows at once, on a real Material Reference window without an event loop.

use super::{
    super::{
        Host, LOCAL_DESIGNS_ONLY, ShownDetail, close_window, deps, designs, designs_changed,
        ensure_host, host, library_source_changed, materials_changed, open, open_design,
        prefs::ViewPrefs,
        refresh::{PageKey, Then, land_page},
        session::Session,
        setup,
    },
    built_in_rows,
};
use crate::{
    DesignsState, LibraryModel, MainWindow, MaterialReferenceModel, MaterialReferenceWindow,
    MessageModel, RemoteWorkerModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{material_reference::push_built_in_simple_optics, vault_desk},
    harness_support::refuse_next_thread,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_ui_units::{Calls, keyboard_is_held, keys, on_ui_thread, pump};
use pleochroma_editor::{
    material_lookup::EditorMaterialLookup,
    material_reference::{DetailContext, DetailProblem, material_detail},
};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle as _, Model as _};
use std::{
    rc::Rc,
    sync::{Arc, Mutex},
};

/// A window over `ui`, as the app creates it on the first opening.
fn host_on(ui: &MainWindow) -> Rc<Host> {
    setup(ui, &Arc::new(Mutex::new(RenderContext::default())));
    ensure_host(ui).expect("the window is built")
}

fn other_working_window() -> crate::CompareWindow {
    let other = crate::CompareWindow::new().expect("the other window is built");
    crate::gui::messages::install(&other);
    other.show().expect("the other window is open");
    assert!(crate::gui::messages::seams::work_in("CompareWindow"));
    other
}

#[test]
fn an_unavailable_material_answers_in_the_visible_reference() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let main = MainWindow::new().expect("the main window is built");
        let host = host_on(&main);
        host.window.show().expect("the reference is visible");
        let other = other_working_window();
        let mut old_page = shown("Sapphire");
        old_page.view.name = "No Such Gem".into();
        *host.detail.borrow_mut() = Some(old_page);

        host.window
            .global::<MaterialReferenceModel>()
            .invoke_use_variant("".into());

        let said = host.window.global::<MessageModel>();
        assert_eq!(said.get_text(), "This material is no longer available.");
        assert_eq!(said.get_kind(), "warning");
        assert!(!other.global::<MessageModel>().get_visible());
        assert!(!main.global::<MessageModel>().get_visible());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_color_without_an_open_design_answers_in_the_visible_reference() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let main = MainWindow::new().expect("the main window is built");
        let host = host_on(&main);
        host.window.show().expect("the reference is visible");
        let other = other_working_window();
        *host.detail.borrow_mut() = Some(shown("Sapphire"));

        host.window
            .global::<MaterialReferenceModel>()
            .invoke_use_variant("".into());

        let said = host.window.global::<MessageModel>();
        assert_eq!(said.get_text(), "Open a design to use this color for it.");
        assert_eq!(said.get_kind(), "info");
        assert!(!other.global::<MessageModel>().get_visible());
        assert!(!main.global::<MessageModel>().get_visible());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn reference_edit_and_duplicate_refusals_ignore_the_other_working_window() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let main = MainWindow::new().expect("the main window is built");
        let host = host_on(&main);
        host.window.show().expect("the reference is visible");
        let other = other_working_window();
        let model = host.window.global::<MaterialReferenceModel>();
        let said = host.window.global::<MessageModel>();

        model.invoke_edit_material("Sapphire".into());
        assert_eq!(
            said.get_text(),
            "Only your own materials can be edited. Use Duplicate as Custom... for this one."
        );
        assert_eq!(said.get_kind(), "info");
        model.invoke_duplicate_as_custom("No Such Gem".into());
        assert_eq!(said.get_text(), "No Such Gem is no longer a material.");
        assert_eq!(said.get_kind(), "info");
        assert!(!other.global::<MessageModel>().get_visible());
        assert!(!main.window().is_visible());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn an_answer_from_a_hidden_reference_uses_the_working_window() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let main = MainWindow::new().expect("the main window is built");
        let host = host_on(&main);
        assert!(!host.window.window().is_visible());
        let other = other_working_window();

        host.window
            .global::<MaterialReferenceModel>()
            .invoke_duplicate_as_custom("No Such Gem".into());

        assert!(!host.window.global::<MessageModel>().get_visible());
        assert!(!main.global::<MessageModel>().get_visible());
        let said = other.global::<MessageModel>();
        assert_eq!(said.get_text(), "No Such Gem is no longer a material.");
        assert_eq!(said.get_kind(), "info");
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_material_editor_handoff_and_busy_answer_go_to_main() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let main = MainWindow::new().expect("the main window is built");
        let host = host_on(&main);
        host.window.show().expect("the reference is visible");
        let other = other_working_window();
        let model = host.window.global::<MaterialReferenceModel>();
        let asked = Calls::<bool>::default();
        let note = asked.sink();
        let viewport = main.global::<ViewportModel>();
        viewport.on_open_material_editor_on(move |_, _, as_copy, _| note(as_copy));

        model.invoke_duplicate_as_custom("Peridot".into());
        assert_eq!(asked.take(), [false]);
        let said = main.global::<MessageModel>();
        assert!(said.get_text().starts_with("Started from Peridot:"));
        assert_eq!(said.get_kind(), "info");

        viewport.set_material_editor_open(true);
        assert!(crate::gui::messages::seams::work_in("CompareWindow"));
        model.invoke_duplicate_as_custom("Peridot".into());
        assert_eq!(asked.take(), [] as [bool; 0]);
        assert_eq!(
            said.get_text(),
            "The Material Editor is already open. Close it first."
        );
        assert_eq!(said.get_kind(), "info");
        assert!(!host.window.global::<MessageModel>().get_visible());
        assert!(!other.global::<MessageModel>().get_visible());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_reference_that_cannot_open_reports_to_the_working_window() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let main = MainWindow::new().expect("the main window is built");
        setup(&main, &Arc::new(Mutex::new(RenderContext::default())));
        let other = other_working_window();
        let _refused = crate::harness_support::refuse_next_window("MaterialReferenceWindow");

        open("Sapphire");

        let created = host().expect("the reference exists after the failed show");
        assert!(!created.window.window().is_visible());
        assert!(!created.window.global::<MessageModel>().get_visible());
        assert!(!main.global::<MessageModel>().get_visible());
        let said = other.global::<MessageModel>();
        assert_eq!(
            said.get_text(),
            "Could not open the Material Reference window."
        );
        assert_eq!(said.get_kind(), "error");
        crate::gui::window_local::release_all();
    });
}

/// A click on a design never hands a local id to a remote library.
#[test]
fn a_design_row_opens_nothing_while_a_remote_library_shows() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let ui = MainWindow::new().expect("the main window is built");
        let window = MaterialReferenceWindow::new().expect("the window is built");
        let asked = Calls::<i32>::default();
        ui.global::<LibraryModel>().on_select_diagram(asked.sink());

        ui.global::<RemoteWorkerModel>().set_library_is_remote(true);
        open_design(&window, &ui, 7);
        assert_eq!(asked.take(), [] as [i32; 0]);
        assert_eq!(
            window.global::<MessageModel>().get_text(),
            LOCAL_DESIGNS_ONLY
        );
        assert_eq!(window.global::<MessageModel>().get_kind(), "info");
        assert!(!ui.window().is_visible(), "the main window stays behind");

        ui.global::<RemoteWorkerModel>()
            .set_library_is_remote(false);
        open_design(&window, &ui, 7);
        assert_eq!(asked.take(), [7]);
        assert!(ui.window().is_visible());
        crate::gui::window_local::release_all();
    });
}

/// Escape closes the window from the table and from the details, and the keyboard has a
/// holder after every change of the page.
#[test]
fn escape_closes_the_material_reference_from_both_pages() {
    on_ui_thread(|| {
        let window = MaterialReferenceWindow::new().expect("the window is built");
        crate::gui::keyboard_home::watch(&window);
        let closed = Calls::<()>::default();
        let sink = closed.sink();
        let model = window.global::<MaterialReferenceModel>();
        model.on_close(move || sink(()));

        for page in [0, 1] {
            model.set_page(page);
            pump(150);
            assert!(keyboard_is_held(&window), "page {page}");
            keys(&window, "Escape");
            assert_eq!(closed.take().len(), 1, "page {page}");
        }
        model.set_page(0);
        pump(150);
        assert!(keyboard_is_held(&window));
    });
}

/// The window learns of a changed library source, also when it is opened later.
#[test]
fn the_rows_are_linked_only_while_the_local_library_shows() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let ui = MainWindow::new().expect("the main window is built");
        library_source_changed(&ui);
        assert!(host().is_none());

        let remote = ui.global::<RemoteWorkerModel>();
        remote.set_library_is_remote(true);
        let created = host_on(&ui);
        let linked = || {
            created
                .window
                .global::<MaterialReferenceModel>()
                .get_designs_linked()
        };
        assert!(!linked());
        remote.set_library_is_remote(false);
        library_source_changed(&ui);
        assert!(linked());
        remote.set_library_is_remote(true);
        library_source_changed(&ui);
        assert!(!linked());
        crate::gui::window_local::release_all();
    });
}

/// The highlight stays on the clicked material when the materials change.
#[test]
fn a_material_saved_elsewhere_keeps_the_chosen_row() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let ui = MainWindow::new().expect("the main window is built");
        let created = host_on(&ui);
        open("Diamond");
        let model = created.window.global::<MaterialReferenceModel>();
        let name_at_selection = || {
            let index = usize::try_from(model.get_selected()).expect("a row is chosen");
            model.get_rows().row_data(index).expect("the row").name
        };
        let count = model.get_rows().row_count();
        let place = (0..count)
            .find(|&index| {
                model
                    .get_rows()
                    .row_data(index)
                    .is_some_and(|row| row.name == "Topaz")
            })
            .and_then(|index| i32::try_from(index).ok())
            .expect("Topaz is listed");

        model.invoke_row_selected(place);
        assert_eq!(model.get_selected(), place);
        assert_eq!(name_at_selection(), "Topaz");

        deps()
            .expect("the handles are set")
            .render_ctx
            .lock()
            .expect("the context")
            .custom_materials = Arc::new(vec![GemMaterial::new_custom(
            "Aaa Test", 1.6, 0.01, 0.0, [0.0; 3],
        )]);
        materials_changed();
        assert_eq!(model.get_rows().row_count(), count + 1);
        assert_eq!(model.get_selected(), place + 1);
        assert_eq!(name_at_selection(), "Topaz");

        for bad in [-1, 100_000] {
            model.invoke_row_selected(bad);
            assert_eq!(model.get_selected(), place + 1, "{bad}");
            assert_eq!(name_at_selection(), "Topaz", "{bad}");
        }
        model.invoke_sort_clicked(3);
        assert_eq!(name_at_selection(), "Topaz");
        crate::gui::window_local::release_all();
    });
}

/// The finished page of the built-in material `name`.
fn shown(name: &str) -> ShownDetail {
    let view = material_detail(
        name,
        &EditorMaterialLookup::new(&[]),
        &DetailContext::default(),
    )
    .expect("a built-in material has a page");
    ShownDetail {
        view,
        saved_variants: Vec::new(),
        width_mm: 0.0,
    }
}

/// The page key of `name` with its Material Default.
fn key(name: &str) -> PageKey {
    PageKey {
        name: name.to_owned(),
        variant_key: String::new(),
    }
}

/// The designs are asked for again only while the details are on screen.
#[test]
fn a_change_of_the_library_asks_again_only_while_the_details_show() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let ui = MainWindow::new().expect("the main window is built");
        designs_changed();
        let host = host_on(&ui);
        open("Sapphire");
        let asked = || host.designs.asked.get();

        let before = asked();
        designs_changed();
        assert_eq!(asked(), before, "the table lists no designs");

        land_page(
            &host,
            &ui,
            &key("Sapphire"),
            Then::Open,
            Ok(Ok(shown("Sapphire"))),
        );
        let before = asked();
        designs_changed();
        assert_eq!(asked(), before + 1);

        host.window.hide().expect("the window hides");
        let before = asked();
        designs_changed();
        assert_eq!(asked(), before);
        crate::gui::window_local::release_all();
    });
}

/// Each opening asks the table to bring the chosen row into view; "All Materials" does not.
#[test]
fn opening_the_window_again_asks_for_the_row() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let ui = MainWindow::new().expect("the main window is built");
        let host = host_on(&ui);
        let model = host.window.global::<MaterialReferenceModel>();
        let chosen = || {
            let index = usize::try_from(model.get_selected()).expect("a row is chosen");
            model.get_rows().row_data(index).expect("the row").name
        };
        open("Zircon");
        assert_eq!(model.get_reveal_request(), 1);
        assert_eq!(chosen(), "Zircon");
        open("Zircon");
        assert_eq!(model.get_reveal_request(), 2);
        assert_eq!(chosen(), "Zircon");
        model.invoke_back();
        assert_eq!(model.get_reveal_request(), 2);
        model.set_reveal_request(i32::MAX);
        open("Zircon");
        assert_eq!(model.get_reveal_request(), i32::MIN);
        assert_eq!(chosen(), "Zircon");
        crate::gui::window_local::release_all();
    });
}

/// Closing hides the window and keeps its state; the release of the windows drops it.
#[test]
fn closing_hides_the_reference_and_the_release_drops_it() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let ui = MainWindow::new().expect("the main window is built");
        let created = host_on(&ui);
        open("Diamond");
        close_window();
        let kept = host().expect("the state is kept");
        assert!(!kept.window.window().is_visible());
        assert_eq!(created.session.borrow().selected(), Some("Diamond"));
        drop((created, kept));
        crate::gui::window_local::release_all();
        assert!(host().is_none());
        assert!(deps().is_none());
        close_window();
    });
}

/// Page 1 opens only with its content, and a refused material leaves the table on screen with
/// the reason.
#[test]
fn a_material_without_details_leaves_the_table_on_screen() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let ui = MainWindow::new().expect("the main window is built");
        let window = MaterialReferenceWindow::new().expect("the window is built");
        let host = Host::new(window, Session::new(built_in_rows(), ViewPrefs::default()));
        host.session.borrow_mut().select("Topaz");
        let model = host.window.global::<MaterialReferenceModel>();
        let said = || host.window.global::<MessageModel>();

        land_page(
            &host,
            &ui,
            &key("Topaz"),
            Then::Open,
            Ok(Ok(shown("Topaz"))),
        );
        assert_eq!(model.get_page(), 1);
        assert_eq!(model.get_header().name, "Topaz");

        land_page(
            &host,
            &ui,
            &key("Topaz"),
            Then::Open,
            Ok(Err(DetailProblem::NoBiaxialSpread)),
        );
        assert_eq!(model.get_page(), 0);
        assert!(host.detail.borrow().is_none());
        assert_eq!(
            said().get_text(),
            "'Topaz' has no details: it is recorded as biaxial, but n\u{3b2} \u{2212} n\u{3b1} \
             is missing. Set it in the Material Editor."
        );
        assert_eq!(said().get_kind(), "warning");
        assert_eq!(host.session.borrow().selected(), Some("Topaz"));
        let land = |then: Then| {
            land_page(&host, &ui, &key("Topaz"), then, Ok(Ok(shown("Topaz"))));
        };
        land(Then::Stay);
        assert_eq!(model.get_page(), 0, "a refresh never opens the page");

        land(Then::Open);
        land(Then::Stay);
        assert_eq!(model.get_page(), 1);
        assert_eq!(model.get_header().name, "Topaz");

        land_page(
            &host,
            &ui,
            &key("Topaz"),
            Then::Stay,
            Ok(Err(DetailProblem::NotInCatalogue)),
        );
        assert_eq!(model.get_page(), 0);
        assert!(host.detail.borrow().is_none());
        assert_eq!(
            said().get_text(),
            "'Topaz' is no longer in the material list."
        );
        assert_eq!(said().get_kind(), "warning");
        assert_eq!(host.session.borrow().selected(), Some("Topaz"));
        crate::gui::window_local::release_all();
    });
}

/// The pre-fill hands the gem's specific gravity to the dialog, and leaves the fields of a
/// saved material alone.
#[test]
fn the_editor_opens_with_the_weight_of_the_gem() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        let viewport = ui.global::<ViewportModel>();
        let weight = || viewport.get_selected_custom_material_specific_gravity();

        push_built_in_simple_optics(&ui, "Peridot");
        assert!(viewport.get_selected_custom_material_valid());
        assert_eq!(weight().to_bits(), 3.34_f32.to_bits());

        viewport.set_selected_custom_material_valid(false);
        push_built_in_simple_optics(&ui, " topaz ");
        assert_eq!(weight().to_bits(), 3.53_f32.to_bits());

        viewport.set_selected_custom_material_valid(false);
        push_built_in_simple_optics(&ui, "No Such Gem");
        assert!(!viewport.get_selected_custom_material_valid());
        assert_eq!(weight().to_bits(), 3.53_f32.to_bits());

        viewport.set_selected_custom_material_valid(true);
        viewport.set_selected_custom_material_specific_gravity(9.0);
        push_built_in_simple_optics(&ui, "Diamond");
        assert_eq!(weight().to_bits(), 9.0_f32.to_bits());
    });
}

/// Without an index the section says at once that nothing is computed, without a library that
/// the ranges cannot be read, and while a worker reads that it looks.
#[test]
fn asking_shows_that_it_looks() {
    on_ui_thread(|| {
        // No library is installed on this thread, whatever an earlier test left behind.
        crate::gui::window_local::release_all();
        let window = MaterialReferenceWindow::new().expect("the window is built");
        let host = Host::new(window, Session::new(built_in_rows(), ViewPrefs::default()));
        let model = host.window.global::<MaterialReferenceModel>();

        designs::ask(&host, None);
        assert_eq!(model.get_design_state(), DesignsState::NoneComputed);
        assert_eq!(host.designs.asked.get(), 1);

        designs::ask(&host, Some(1.768));
        assert_eq!(model.get_design_state(), DesignsState::ReadFailed);
        assert_eq!(host.designs.asked.get(), 2);

        let db = Database::new(Some(":memory:")).expect("opens");
        vault_desk::install(&Arc::new(Mutex::new(db)));
        let fault = refuse_next_thread("material-reference-designs");
        designs::ask(&host, Some(1.768));
        assert!(fault.reached());
        assert_eq!(model.get_design_state(), DesignsState::ReadFailed);

        // The same index again keeps what is on the card; another one says that it looks.
        designs::ask(&host, Some(1.768));
        assert_eq!(model.get_design_state(), DesignsState::ReadFailed);
        designs::ask(&host, Some(1.62));
        assert_eq!(model.get_design_state(), DesignsState::Looking);
        assert_eq!(host.designs.asked.get(), 5);
        crate::gui::window_local::release_all();
    });
}
