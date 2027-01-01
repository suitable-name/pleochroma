use super::*;
use crate::gui::rough_colour::{
    store::load_material_zoning,
    test_store::{memory_library as db, store_relative_zones, store_zones, watermelon},
};
use crate::gui::color_pattern::read_section;
use pleochroma_editor::color_pattern::section::section_decision;
use pleochroma_rules::{SourceText, flat};
use pleochroma_vault::db::sqlite::CustomMaterialParams;
use slint::Model;

/// The strip has one color per zone: those of the stored zones (scaled to the width when they
/// are relative), else those of the built-in of that name, else none.
#[test]
fn the_color_strip_has_one_color_per_zone() {
    let library = db();
    store_relative_zones(&library, "Layered", &watermelon(), 6.0);
    let layered = load_material_zoning(&library, "Layered").unwrap().unwrap();
    let fixed = StoredZoning {
        zoning: watermelon(),
        relative_to_stone: false,
    };
    let mut soft = watermelon();
    soft.boundary_softness_mm = 100.0;
    let unscalable = StoredZoning {
        zoning: soft,
        relative_to_stone: true,
    };

    let melon = zone_colors(Some(&fixed), "Melon", 7.0);
    assert_eq!(melon.len(), 2);
    assert_ne!(melon[0], melon[1]);
    let ametrine = zone_colors(None, "Ametrine", 7.0);
    assert_eq!(ametrine.len(), 2);
    assert_ne!(ametrine[0], ametrine[1]);
    assert_eq!(zone_colors(None, "ametrine", 7.0), ametrine);
    for name in ["Nothing", "Citrine", "Ametrine Dream"] {
        assert_eq!(zone_colors(None, name, 7.0), [] as [[u8; 3]; 0], "{name}");
    }

    let small = zone_colors(Some(&layered), "Layered", 6.0);
    let large = zone_colors(Some(&layered), "Layered", 12.0);
    assert_eq!((small.len(), large.len()), (2, 2));
    let brightness = |color: [u8; 3]| color.iter().map(|&channel| u32::from(channel)).sum::<u32>();
    assert!(
        brightness(large[0]) < brightness(small[0]),
        "{large:?} {small:?}"
    );
    // A width of 0 means the default width.
    assert_eq!(
        zone_colors(Some(&layered), "Layered", 0.0),
        zone_colors(Some(&layered), "Layered", 7.0)
    );
    assert_eq!(
        zone_colors(Some(&unscalable), "x", 13.0),
        [] as [[u8; 3]; 0]
    );
}

/// Filling the section sets the check box and the strip of each kind of material.
#[test]
fn the_section_shows_the_strip_and_the_check_box() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let library = db();
        for name in ["Relative", "Fixed"] {
            library
                .save_custom_material(&CustomMaterialParams {
                    name,
                    refractive_index: 1.55,
                    dispersion: 0.01,
                    birefringence: 0.0,
                    absorption_rgb: [0.0; 3],
                    crystal_system: None,
                    optical_character: None,
                    biaxial_delta_beta_alpha: None,
                    per_axis_dispersion_json: None,
                    specific_gravity: None,
                    color_recipe_json: None,
                    dispersion_model_json: None,
                    absorption_bands_json: Some("[[550.0,40.0,0.5]]"),
                    c_axis_tilt_deg: None,
                    c_axis_azimuth_deg: None,
                    c_axis_second_azimuth_deg: None,
                    inclusion_families_json: None,
                    structure_json: None,
                    gem_data_json: None,
                })
                .unwrap();
        }
        store_relative_zones(&library, "Relative", &watermelon(), 6.0);
        store_zones(&library, "Fixed", &watermelon());
        let plain = section_decision(None, false).state;

        let ui = MainWindow::new().expect("the window is built");
        let zoning = ui.global::<Zoning>();
        for (name, relative, colors, state) in [
            ("Relative", true, 2, 1),
            ("Fixed", false, 2, 1),
            ("Ametrine", false, 2, 2),
            ("Citrine", false, 0, plain),
        ] {
            push_zone_section(&ui, name, &read_section(&library, name), 0.0);
            assert_eq!(zoning.get_material_relative_to_stone(), relative, "{name}");
            assert_eq!(zoning.get_pattern_swatches().row_count(), colors, "{name}");
            assert_eq!(zoning.get_pattern_state(), state, "{name}");
        }
    });
}

#[test]
fn a_refresh_keeps_the_cutters_own_tick() {
    for (shown, stored, expected) in [
        (None, false, false),
        (None, true, true),
        (Some((false, false)), true, true),
        (Some((true, true)), false, false),
        (Some((true, false)), false, true),
        (Some((false, true)), true, false),
    ] {
        assert_eq!(
            relative_after_refresh(shown, stored),
            expected,
            "{shown:?} {stored}"
        );
    }
}

#[test]
fn the_section_pushes_the_stored_setting_beside_the_tick() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let library = db();
        store_relative_zones(&library, "Layered", &watermelon(), 6.5);
        let ui = MainWindow::new().expect("the window is built");
        let zoning = ui.global::<Zoning>();
        let viewport = ui.global::<ViewportModel>();
        let push = |name: &str| push_zone_section(&ui, name, &read_section(&library, name), 0.0);
        let both = || {
            (
                zoning.get_material_relative_to_stone(),
                zoning.get_material_relative_stored(),
            )
        };

        push("Layered");
        assert_eq!(both(), (true, true));

        viewport.set_material_editor_open(true);
        zoning.set_show_relative_to_stone(true);
        zoning.set_material_relative_to_stone(false);
        push("Layered");
        assert_eq!(both(), (false, true), "the cutter's tick is kept");

        zoning.set_show_relative_to_stone(false);
        zoning.set_material_relative_to_stone(false);
        push("Layered");
        assert_eq!(both(), (true, true), "a hidden box keeps nothing");

        store_zones(&library, "Fixed", &watermelon());
        viewport.set_material_editor_open(false);
        for name in ["Fixed", "Nothing"] {
            push(name);
            assert_eq!(both(), (false, false), "{name}");
        }
    });
}

#[test]
fn a_hidden_box_says_nothing_to_the_save() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let zoning = ui.global::<Zoning>();
        for (drawn, ticked, expected) in [
            (false, true, None),
            (true, true, Some(true)),
            (true, false, Some(false)),
        ] {
            zoning.set_show_relative_to_stone(drawn);
            zoning.set_material_relative_to_stone(ticked);
            assert_eq!(relative_choice(&ui), expected);
        }
    });
}

/// The module says where the save gets the size rule, and nothing hands it over beside the form.
#[test]
fn the_doc_says_where_the_save_gets_the_size_rule() {
    let source = SourceText::new("material_zones.rs", include_str!("../material_zones.rs"))
        .expect("a Rust file");
    let module_doc: Vec<String> = source
        .comments()
        .into_iter()
        .enumerate()
        .take_while(|(index, comment)| comment.doc && comment.line == index + 1)
        .map(|(_, comment)| comment.text)
        .collect();
    let module_doc = flat(&module_doc.join(" "));
    assert!(
        module_doc.contains(
            "The Material Editor's save gets the size rule of the zones from its form and the \
             source of the zones from the material the dialog was opened on."
        ),
        "{module_doc}"
    );
    let code = source.code();
    for gone in [
        "DialogChoice",
        "DIALOG_CHOICE",
        "stash_dialog_choice",
        "take_dialog_choice",
    ] {
        assert!(!code.contains(gone), "{gone}");
    }
}

fn named(name: &str) -> GemMaterial {
    let mut material = GemMaterial::diamond();
    material.name = name.to_string();
    material
}

#[test]
fn the_cutter_is_told_once_about_zones_that_do_not_fit() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let mut soft = watermelon();
        soft.boundary_softness_mm = 100.0;
        let mut ctx = RenderContext {
            custom_materials: Arc::new(vec![named("Soft")]),
            stone_width_mm: 13.0,
            ..RenderContext::default()
        };
        ctx.relative_zones.set("Soft", Some(soft));
        assert!(!size_relative_materials(&mut ctx), "a plain entry stays plain");
        let problem = (
            "Soft".to_owned(),
            "The zones of 'Soft' cannot be scaled to a stone 13 mm wide".to_owned(),
        );
        let expected = library_load_warning(Some(&problem), &[]).expect("a warning");
        assert_eq!(
            expected,
            "The zones of 'Soft' could not be used; it renders in its base color. (The zones of \
             'Soft' cannot be scaled to a stone 13 mm wide)"
        );

        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(ctx));
        tell_zone_problems(&ui, &ctx);
        assert_eq!(ui.get_toast_message().as_str(), expected);
        assert_eq!(ui.get_toast_type().as_str(), "warning");
        crate::gui::messages::dismiss_test_window(&ui);
        tell_zone_problems(&ui, &ctx);
        assert_eq!(ui.get_toast_message().as_str(), "", "told only once");

        crate::gui::show_toast(&ui, &expected, crate::gui::messages::MessageKind::Warning);
        assert_eq!(
            ui.get_toast_message().as_str(),
            expected,
            "the dismissed card can be posted again"
        );

        let second = MainWindow::new().expect("the window is built");
        tell_zone_problems(&second, &Arc::new(Mutex::new(RenderContext::default())));
        assert_eq!(second.get_toast_message().as_str(), "");
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_custom_name_containing_a_built_in_name_does_not_borrow_its_zones() {
    assert!(built_in_zoning("Citrine").is_none());
    assert!(built_in_zoning("Ametrine Dream").is_none());
    assert!(built_in_zoning("ametrine").is_some(), "the case is ignored");
}
