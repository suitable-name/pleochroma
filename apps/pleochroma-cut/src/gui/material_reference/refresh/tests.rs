//! When the window builds rows, a page or the weight alone, and which answers it takes.

use super::{
    super::{ensure_host, open, setup},
    *,
};
use crate::{
    EditorModel, MessageModel, ViewportModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::background::Posted,
    harness_support::refuse_next_thread,
};
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::{
        AbsorptionUnit, GemMaterial,
        variants::{MATERIAL_DEFAULT_REFERENCE_PATH_MM, VariantProvenance},
    },
};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_vault::db::sqlite::{CustomMaterialParams, Database};
use slint::Model as _;
use std::{
    rc::Rc,
    sync::{Arc, Mutex},
};

/// A window over `ui`, as the app creates it on the first opening.
fn host_on(ui: &MainWindow) -> Rc<Host> {
    setup(ui, &Arc::new(Mutex::new(RenderContext::default())));
    ensure_host(ui).expect("the window is built")
}

/// The finished page of the built-in material `name`.
fn shown(name: &str) -> ShownDetail {
    let asked = PageAsked {
        name: name.to_owned(),
        variant_key: String::new(),
        own: CustomMaterials {
            materials: Arc::new(Vec::new()),
            specific_gravity: Arc::new(Vec::new()),
            gem_data: Arc::new(Vec::new()),
        },
        width_mm: 0.0,
        volume_mm3: None,
    };
    build_page(&asked, Vec::new()).expect("a built-in material has a page")
}

fn key(name: &str, variant_key: &str) -> PageKey {
    PageKey {
        name: name.to_owned(),
        variant_key: variant_key.to_owned(),
    }
}

#[test]
fn an_edit_of_the_design_asks_for_no_more_than_it_changed() {
    for (visible, on_screen, shown_width, width, expected) in [
        (false, Page::Details, 7.0, 8.0, Follow::Nothing),
        (true, Page::Table, 7.0, 8.0, Follow::Nothing),
        (true, Page::Details, 7.0, 7.0, Follow::Weight),
        (true, Page::Details, 7.0, 7.1, Follow::Page),
        (true, Page::Details, 0.0, 0.0, Follow::Weight),
        (true, Page::Details, 7.0, 0.0, Follow::Page),
    ] {
        assert_eq!(
            follow(visible, on_screen, shown_width, width),
            expected,
            "{visible} {on_screen:?} {shown_width} {width}"
        );
    }
}

#[test]
fn many_changes_in_one_turn_are_one_update() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let ui = MainWindow::new().expect("the main window is built");
        let host = host_on(&ui);
        open("Topaz");
        land_page(
            &host,
            &ui,
            &key("Topaz", ""),
            Then::Open,
            Ok(Ok(shown("Topaz"))),
        );
        pump(0);
        let before = host.work.get();
        let model = host.window.global::<MaterialReferenceModel>();

        ui.global::<EditorModel>().set_has_design(true);
        ui.global::<ViewportModel>().set_shows_editor_design(true);
        for _ in 0..3 {
            design_changed();
        }
        assert_eq!(host.work.get(), before, "nothing before the turn ends");
        pump(0);
        assert_eq!(host.work.get().weights, before.weights + 1);
        assert!(model.get_can_use_for_design());
        assert_eq!(model.get_weight_design(), "Design weight unavailable");

        crate::gui::editor::push_viewport_owner(&ui, PlanesOwner::Catalogue { entry_id: 1 });
        pump(0);
        assert_eq!(host.work.get().weights, before.weights + 2);
        assert!(!model.get_can_use_for_design());
        assert_eq!(model.get_weight_design(), "");

        host.window.hide().expect("the window hides");
        design_changed();
        pump(0);
        assert_eq!(host.work.get().weights, before.weights + 2);
        assert_eq!(host.work.get().rows, before.rows);
        assert_eq!(host.work.get().pages, before.pages);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_first_opening_builds_the_rows_once() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let ui = MainWindow::new().expect("the main window is built");
        let host = host_on(&ui);
        assert_eq!(host.work.get().rows, 0);
        open("Diamond");
        assert_eq!(host.work.get().rows, 1);
        let model = host.window.global::<MaterialReferenceModel>();
        model.invoke_row_selected(1);
        assert_eq!(host.work.get().rows, 1);
        model.invoke_sort_clicked(3);
        assert_eq!(host.work.get().rows, 1);
        model.invoke_query_edited("topaz".into());
        assert_eq!(host.work.get().rows, 1);
        materials_changed();
        assert_eq!(host.work.get().rows, 2);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_page_lands_only_for_what_is_still_asked() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let ui = MainWindow::new().expect("the main window is built");
        let host = host_on(&ui);
        open("Topaz");
        let model = host.window.global::<MaterialReferenceModel>();
        let said = || host.window.global::<MessageModel>();
        let weights = host.work.get().weights;

        land_page(
            &host,
            &ui,
            &key("Topaz", ""),
            Then::Open,
            Ok(Ok(shown("Topaz"))),
        );
        pump(0);
        assert_eq!(model.get_page(), 1);
        assert_eq!(model.get_header().name, "Topaz");
        assert_eq!(host.work.get().weights, weights + 1);

        for other in [key("Sapphire", ""), key("Topaz", "old-variant")] {
            land_page(&host, &ui, &other, Then::Open, Ok(Ok(shown("Sapphire"))));
            pump(0);
            assert_eq!(model.get_page(), 1);
            assert_eq!(model.get_header().name, "Topaz");
            assert_eq!(
                host.detail.borrow().as_ref().map(|d| d.view.name.clone()),
                Some("Topaz".to_owned())
            );
        }

        land_page(
            &host,
            &ui,
            &key("Topaz", ""),
            Then::Stay,
            Ok(Err(DetailProblem::NotInCatalogue)),
        );
        pump(0);
        assert_eq!(model.get_page(), 0);
        assert_eq!(
            said().get_text(),
            "'Topaz' is no longer in the material list."
        );

        land_page(&host, &ui, &key("Topaz", ""), Then::Stay, Err(Lost::Panicked));
        pump(0);
        assert_eq!(model.get_page(), 0);
        assert_eq!(model.get_header().name, "Topaz");
        assert_eq!(
            said().get_text(),
            Lost::Panicked
                .sentence("The details could not be shown")
                .as_str()
        );
        assert_eq!(said().get_kind(), "error");
        crate::gui::window_local::release_all();
    });
}

const CUSTOM: &str = "Reference Glass";

struct Reference {
    ui: MainWindow,
    host: Rc<Host>,
    db: Arc<Mutex<Database>>,
    render_ctx: Arc<Mutex<RenderContext>>,
}

impl Reference {
    fn new() -> Self {
        crate::gui::window_local::release_all();
        let db = Database::new(Some(":memory:")).expect("an in-memory library");
        let db = Arc::new(Mutex::new(db));
        vault_desk::install(&db);
        let ui = MainWindow::new().expect("the main window is built");
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup(&ui, &render_ctx);
        let host = ensure_host(&ui).expect("the reference is built");
        Self { ui, host, db, render_ctx }
    }

    fn save(&self, index: f32) {
        self.db
            .lock()
            .expect("the library")
            .save_custom_material(&CustomMaterialParams {
                name: CUSTOM,
                refractive_index: index,
                dispersion: 0.012,
                birefringence: 0.0,
                absorption_rgb: [0.0; 3],
                crystal_system: None,
                optical_character: None,
                biaxial_delta_beta_alpha: None,
                per_axis_dispersion_json: None,
                specific_gravity: None,
                color_recipe_json: None,
                dispersion_model_json: None,
                absorption_bands_json: None,
                c_axis_tilt_deg: None,
                c_axis_azimuth_deg: None,
                c_axis_second_azimuth_deg: None,
                inclusion_families_json: None,
                structure_json: None,
                gem_data_json: None,
            })
            .expect("the material saves");
        self.render_ctx.lock().expect("the render context").custom_materials =
            Arc::new(vec![GemMaterial::new_custom(CUSTOM, index, 0.012, 0.0, [0.0; 3])]);
    }

    fn remove(&self) {
        assert_eq!(
            self.db.lock().expect("the library").delete_custom_material(CUSTOM).unwrap(),
            1
        );
        self.render_ctx.lock().expect("the render context").custom_materials = Arc::default();
    }

    fn model(&self) -> MaterialReferenceModel<'_> {
        self.host.window.global::<MaterialReferenceModel>()
    }

    fn open_row(&self) {
        let model = self.model();
        let index = model.get_selected();
        assert_ne!(index, -1, "the table row is selected");
        model.invoke_row_opened(index);
    }
}

impl Drop for Reference {
    fn drop(&mut self) {
        crate::gui::window_local::release_all();
    }
}

#[test]
fn a_page_opened_during_a_save_shows_the_saved_values() {
    on_ui_thread(|| {
        let replies = Posted::default();
        replies.capture(|| {
            let reference = Reference::new();
            reference.save(1.61);
            open(CUSTOM);
            let host = &reference.host;
            let model = reference.model();
            let requests = host.work.get().pages;
            let designs = host.designs.asked.get();

            reference.open_row();
            replies.wait_for(1);
            assert_eq!(model.get_page(), 0, "the original answer is held");
            assert!(host.opening_page.get().is_some());
            reference.save(1.73);
            materials_changed();
            assert_eq!(host.work.get().pages, requests + 2, "one replacement read");
            replies.wait_for(2);
            assert_eq!(replies.land(), 2);

            assert_eq!(model.get_page(), 1);
            assert_eq!(model.get_header().name, CUSTOM);
            assert_eq!(model.get_ri_series().row_data(0).expect("the relabeled index").value, "1.7300");
            assert_eq!(host.designs.asked.get(), designs + 1, "the page opened once");
            assert!(host.opening_page.get().is_none());

            materials_changed();
            assert_eq!(host.work.get().pages, requests + 3, "one refresh of the shown page");
            assert!(host.opening_page.get().is_none());
            replies.wait_for(1);
            assert_eq!(replies.land(), 1);
            assert_eq!(host.designs.asked.get(), designs + 1, "refresh keeps the page");
            model.invoke_back();
            materials_changed();
            assert_eq!(host.work.get().pages, requests + 3, "no read for the table");
        });
    });
}

#[test]
fn a_held_opening_does_not_open_after_back_or_delete() {
    on_ui_thread(|| {
        let replies = Posted::default();
        replies.capture(|| {
            let reference = Reference::new();
            reference.save(1.61);
            open(CUSTOM);
            let model = reference.model();

            reference.open_row();
            replies.wait_for(1);
            model.invoke_back();
            assert!(reference.host.opening_page.get().is_none());
            assert_eq!(replies.land(), 1);
            assert_eq!(model.get_page(), 0);

            reference.open_row();
            replies.wait_for(1);
            reference.remove();
            materials_changed();
            assert!(reference.host.opening_page.get().is_none());
            assert_eq!(replies.land(), 1);
            assert_eq!(model.get_page(), 0);
            assert_eq!(model.get_selected(), -1);
            assert_eq!(
                reference.host.window.global::<MessageModel>().get_text(),
                "'Reference Glass' is no longer in the material list."
            );
        });
    });
}

#[test]
fn a_held_opening_is_reasked_when_the_stone_width_changes() {
    on_ui_thread(|| {
        let replies = Posted::default();
        replies.capture(|| {
            let reference = Reference::new();
            reference.save(1.61);
            open(CUSTOM);
            let editor = reference.ui.global::<EditorModel>();
            editor.set_has_design(true);
            reference.ui.global::<ViewportModel>().set_shows_editor_design(true);
            editor.set_design_girdle_diameter_text("5".into());
            reference.open_row();
            replies.wait_for(1);
            let requests = reference.host.work.get().pages;

            design_changed();
            pump(0);
            assert_eq!(reference.host.work.get().pages, requests, "identical measurement");

            editor.set_design_girdle_diameter_text("7".into());
            design_changed();
            pump(0);
            assert_eq!(reference.host.work.get().pages, requests + 1);
            replies.wait_for(2);
            assert_eq!(replies.land(), 2);
            assert_eq!(reference.model().get_page(), 1);
            assert_eq!(
                reference.host.detail.borrow().as_ref().unwrap().width_mm.to_bits(),
                7.0_f64.to_bits()
            );
        });
    });
}

#[test]
fn an_opening_that_lands_before_the_design_timer_still_waits_for_the_current_width() {
    on_ui_thread(|| {
        let replies = Posted::default();
        replies.capture(|| {
            let reference = Reference::new();
            reference.save(1.61);
            open(CUSTOM);
            let editor = reference.ui.global::<EditorModel>();
            editor.set_has_design(true);
            reference.ui.global::<ViewportModel>().set_shows_editor_design(true);
            editor.set_design_girdle_diameter_text("5".into());
            reference.open_row();
            replies.wait_for(1);
            let requests = reference.host.work.get().pages;
            let designs = reference.host.designs.asked.get();

            editor.set_design_girdle_diameter_text("7".into());
            design_changed();
            assert_eq!(replies.land(), 1, "the old answer lands before the timer");
            assert_eq!(reference.model().get_page(), 0);
            assert_eq!(reference.host.designs.asked.get(), designs);
            assert_eq!(reference.host.work.get().pages, requests + 1);

            pump(0);
            assert_eq!(reference.host.work.get().pages, requests + 1, "one replacement");
            replies.wait_for(1);
            assert_eq!(replies.land(), 1);
            assert_eq!(reference.model().get_page(), 1);
            assert_eq!(reference.host.designs.asked.get(), designs + 1);
            assert_eq!(
                reference.host.detail.borrow().as_ref().unwrap().width_mm.to_bits(),
                7.0_f64.to_bits()
            );
        });
    });
}

#[test]
fn choosing_another_row_or_hiding_withdraws_an_opening() {
    on_ui_thread(|| {
        let replies = Posted::default();
        replies.capture(|| {
            let reference = Reference::new();
            reference.save(1.61);
            open(CUSTOM);
            let model = reference.model();
            reference.open_row();
            replies.wait_for(1);
            let topaz = model.get_rows().iter().position(|row| row.name == "Topaz").unwrap();
            model.invoke_row_selected(i32::try_from(topaz).unwrap());
            assert!(reference.host.opening_page.get().is_none());
            assert_eq!(replies.land(), 1);
            assert_eq!(reference.host.session.borrow().selected(), Some("Topaz"));
            assert_eq!(model.get_page(), 0);

            reference.open_row();
            replies.wait_for(1);
            assert!(reference.host.window.window().is_visible());
            model.invoke_close();
            assert!(!reference.host.window.window().is_visible());
            assert!(reference.host.opening_page.get().is_none());
            assert_eq!(replies.land(), 1);
            assert_eq!(model.get_page(), 0);
        });
    });
}

#[test]
fn a_lost_opening_clears_the_intent_to_open() {
    on_ui_thread(|| {
        let replies = Posted::default();
        replies.capture(|| {
            let reference = Reference::new();
            reference.save(1.61);
            open(CUSTOM);
            let fault = refuse_next_thread("vault-read");
            reference.open_row();
            replies.wait_for(1);
            assert!(fault.reached());
            assert_eq!(replies.land(), 1);
            assert!(reference.host.opening_page.get().is_none());
            assert_eq!(reference.model().get_page(), 0);
            assert!(
                reference.host.window.global::<MessageModel>().get_text()
                    .starts_with("The details could not be shown")
            );
            let requests = reference.host.work.get().pages;
            materials_changed();
            assert_eq!(reference.host.work.get().pages, requests);
        });
    });
}

#[test]
fn both_finished_volume_and_width_are_part_of_the_opening_measurement() {
    let measured = DesignMeasure { width_mm: 6.0, volume_mm3: Some(12.0) };
    assert!(!measured.differs(measured));
    assert!(DesignMeasure { width_mm: 7.0, ..measured }.differs(measured));
    assert!(DesignMeasure { volume_mm3: Some(13.0), ..measured }.differs(measured));
    assert!(DesignMeasure { volume_mm3: None, ..measured }.differs(measured));
}

#[test]
fn a_page_is_built_from_its_request_alone() {
    let host = GemMaterial::new_custom("My Stone", 1.6, 0.012, 0.0, [0.9, 0.9, 0.9]);
    let variant = ColorVariant {
        key: "user.one".to_owned(),
        label: "Material Default".to_owned(),
        material: host.name.clone(),
        absorption: AbsorptionTensor::isotropic(vec![AbsorptionBand::new(500.0, 40.0, 0.1)]),
        unit: AbsorptionUnit::ModelUnit,
        reference_path_mm: MATERIAL_DEFAULT_REFERENCE_PATH_MM,
        provenance: VariantProvenance::User,
    };
    let own = CustomMaterials {
        materials: Arc::new(vec![host]),
        specific_gravity: Arc::new(vec![("My Stone".to_owned(), 3.52)]),
        gem_data: Arc::new(Vec::new()),
    };
    let asked = PageAsked {
        name: "My Stone".to_owned(),
        variant_key: "user.one".to_owned(),
        own,
        width_mm: 6.5,
        volume_mm3: Some(100.0),
    };
    let gone = PageAsked {
        name: "Gone".to_owned(),
        variant_key: String::new(),
        own: CustomMaterials {
            materials: Arc::new(Vec::new()),
            specific_gravity: Arc::new(Vec::new()),
            gem_data: Arc::new(Vec::new()),
        },
        width_mm: 6.5,
        volume_mm3: None,
    };

    let (page, missing) = std::thread::spawn(move || {
        (
            build_page(&asked, vec![variant]),
            build_page(&gone, Vec::new()).err(),
        )
    })
    .join()
    .expect("the thread ends");

    let page = page.expect("a page");
    assert_eq!(page.width_mm.to_bits(), 6.5_f64.to_bits());
    let selected = page
        .view
        .variants
        .iter()
        .find(|variant| variant.selected)
        .expect("a selected variant");
    assert_eq!(selected.key, "user.one");
    assert!(
        selected.label.ends_with("· saved (user.one)"),
        "{}",
        selected.label
    );
    assert_eq!(
        page.view.weight.design_line.as_deref(),
        Some("This design: about 1.76 ct at 6.5 mm")
    );
    assert_eq!(missing, Some(DetailProblem::NotInCatalogue));
}
