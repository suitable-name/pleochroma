//! The Stone tab's material row: what each control changes, and what its callbacks answer.

use std::sync::{Arc, Mutex};

use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::{GemMaterial, body_color::BODY_COLOR_PRESETS},
    zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
};
use pleochroma_cut_core::Edit;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::{
    material::design_material_name_from_index,
    material_pick::{named_material, repeats_selection},
};
use slint::ComponentHandle;

use super::{pick, push_options, row_of};
use crate::{
    EditorModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::editor::{
        BUSY_EDIT_TEXT,
        callbacks::{
            test_window::{TestWindow, round_brilliant},
            tier_actions::materials_symmetry::{
                material_row::{
                    MaterialRowEdit, apply_row, material_row_edit, setup_material_row_callbacks,
                },
                pick_catalog,
            },
        },
        state::EditorState,
    },
};

/// Every way the Stone tab and the explicit actions choose a material is a design edit:
/// the Material list (every row) and the named-material path (Save & Apply, Use
/// Color). Each changes `design.material` through `apply`, and one `undo` puts the design
/// back, so nothing ever changes only the picture (a "silent unlink"). The one remaining
/// non-edit path, "Preview as...", is pinned by the source scan in
/// `tests/parameter_panels.rs`.
#[test]
fn every_path_that_chooses_a_design_material_is_an_undoable_edit() {
    let mut state = EditorState::fresh();
    let options = state.material_combo_options(&[]);
    assert!(options.len() > 2, "the combo lists the built-in materials");
    let original = state.design.material.clone();

    let mut applied = 0;
    for index in 0..options.len() {
        let index = i32::try_from(index).expect("a small index");
        let edit = material_row_edit(&state, &MaterialRowEdit::Material(index), &options, &[])
            .expect("a row reads");
        if repeats_selection(&state.design, &edit) {
            continue;
        }
        state.apply(edit).expect("a list pick applies");
        assert_eq!(
            state.design.material.name,
            design_material_name_from_index(index, &options),
            "row {index}"
        );
        assert!(state.undo().expect("undoes").is_some(), "row {index} undoes");
        assert!(state.design.material == original, "row {index}");
        applied += 1;
    }
    assert!(applied > 0, "at least one row changes the material");

    let named = named_material(&original, state.design.meta.refractive_index, "Ruby");
    state
        .apply(Edit::SetMaterial {
            material: Box::new(named),
        })
        .expect("an explicit apply applies");
    assert_eq!(state.design.material.name.as_deref(), Some("Ruby"));
    assert!(state.undo().expect("undoes").is_some());
    assert_eq!(state.design.material, original);
}

#[test]
fn two_picks_in_the_list_keep_no_index() {
    let mut state = EditorState::fresh();
    state.design.meta.refractive_index = 1.76;
    let start = state.design.material.clone();
    let options = state.material_combo_options(&[]);
    let row = |name: &str| row_of(&options, name);
    for (edit, index) in [
        (MaterialRowEdit::Material(row("Quartz")), Some(1.76)),
        (MaterialRowEdit::Material(row("Diamond")), None),
        (MaterialRowEdit::Index("1.9"), Some(1.9)),
        (MaterialRowEdit::Color(1), Some(1.9)),
        (MaterialRowEdit::Index(""), None),
        (MaterialRowEdit::Material(0), None),
    ] {
        assert_eq!(apply_row(&mut state, &edit, &options, &[]), Ok(true));
        assert_eq!(state.design.material.refractive_index_override, index);
        if matches!(edit, MaterialRowEdit::Color(_)) {
            assert_eq!(
                state.design.material.body_color_override,
                Some(BODY_COLOR_PRESETS[0].absorption_rgb)
            );
            assert_eq!(state.design.material.name.as_deref(), Some("Diamond"));
        }
    }
    assert_eq!(state.design.material.name, None);
    for step in 0..6 {
        assert!(state.undo().expect("undoes").is_some(), "{step}");
    }
    assert_eq!(state.design.material, start);
}

#[test]
fn the_same_row_again_is_no_step_and_a_refusal_changes_nothing() {
    let mut state = EditorState::fresh();
    pick(&mut state, "Sapphire");
    let options = state.material_combo_options(&[]);
    let sapphire = state.design.material.clone();
    for edit in [
        MaterialRowEdit::Material(row_of(&options, "Sapphire")),
        MaterialRowEdit::Color(0),
        MaterialRowEdit::Index(""),
    ] {
        assert_eq!(apply_row(&mut state, &edit, &options, &[]), Ok(false));
        assert_eq!(state.design.material, sapphire);
    }
    for (text, sentence) in [
        ("abc", "Refractive index 'abc' is not a number."),
        (
            "1",
            "Refractive index override must be a finite number greater than 1.0.",
        ),
    ] {
        let answer = apply_row(&mut state, &MaterialRowEdit::Index(text), &options, &[]);
        assert_eq!(answer, Err(sentence.to_owned()));
        assert_eq!(state.design.material, sapphire);
    }
    let outside = MaterialRowEdit::Material(9999);
    assert_eq!(apply_row(&mut state, &outside, &options, &[]), Ok(true));
    assert_eq!(state.design.material.name, None);
    assert!(state.undo().expect("undoes").is_some());
    assert!(state.undo().expect("undoes").is_some());
    assert!(state.undo().expect("nothing to undo").is_none());
}

/// The window of an open design with the material row's callbacks and the list pushed.
fn material_row_window(material: &str) -> (TestWindow, Vec<String>) {
    let mut design = round_brilliant();
    design.material.name = Some(material.to_owned());
    let w = TestWindow::on(design);
    w.state.borrow_mut().has_design = true;
    let viewport = w.ui.global::<ViewportModel>();
    viewport.set_shows_editor_design(true);
    viewport.set_viewport_material_linked(true);
    let options = push_options(&w);
    setup_material_row_callbacks(
        &w.ui,
        &w.state,
        &w.render_ctx,
        &w.preview_state,
        &w.solid_last_solved,
    );
    (w, options)
}

#[test]
fn each_control_of_the_material_row_has_its_own_callback() {
    on_ui_thread(|| {
        let (w, options) = material_row_window("Quartz");
        let editor = w.ui.global::<EditorModel>();
        let name = || w.state.borrow().design.material.name.clone();

        editor.invoke_material_picked(row_of(&options, "Sapphire"));
        assert_eq!(name().as_deref(), Some("Sapphire"));

        editor.invoke_body_color_picked(1);
        assert!(w.state.borrow().design.material.color_variant_override.is_some());
        assert_eq!(name().as_deref(), Some("Sapphire"));

        let before = w.state.borrow().design.clone();
        let held = w.state.borrow_mut();
        editor.invoke_material_picked(row_of(&options, "Ruby"));
        drop(held);
        assert_eq!(
            w.message(),
            (BUSY_EDIT_TEXT.to_owned(), "warning".to_owned())
        );
        assert_eq!(w.state.borrow().design, before);
    });
}

#[test]
fn picking_the_held_material_does_not_request_another_picture() {
    on_ui_thread(|| {
        let (w, options) = material_row_window("Quartz");
        let editor = w.ui.global::<EditorModel>();
        let sapphire = row_of(&options, "Sapphire");
        editor.invoke_material_picked(sapphire);
        let planned_view = w.preview_state.latest_view().expect("a pick submits a view");
        let generation = w.state.borrow().current_generation();
        assert_eq!(w.planned_generation(), generation);

        editor.set_material_suggestion_name("Ruby".into());
        editor.set_material_suggestion_text("Try Ruby".into());
        editor.invoke_material_picked(sapphire);

        assert_eq!(w.state.borrow().current_generation(), generation);
        assert_eq!(w.preview_state.latest_view(), Some(planned_view));
        assert_eq!(editor.get_material_suggestion_name().as_str(), "");
        assert_eq!(editor.get_material_suggestion_text().as_str(), "");
    });
}

#[test]
fn an_index_answers_with_its_sentence_and_no_message() {
    on_ui_thread(|| {
        let (w, _) = material_row_window("Sapphire");
        let editor = w.ui.global::<EditorModel>();
        let silent = (String::new(), String::new());
        let start = w.message();
        assert_eq!(start.0, silent.0);
        let commit = |text: &str| {
            let answer = editor.invoke_commit_ri_override(text.into()).to_string();
            assert_eq!(w.message(), start, "{text:?} raised a message");
            answer
        };
        let index = || w.state.borrow().design.material.refractive_index_override;

        assert_eq!(commit("1.9"), "");
        assert_eq!(index(), Some(1.9));
        assert_eq!(
            w.state.borrow().design.material.name.as_deref(),
            Some("Sapphire")
        );
        assert_eq!(editor.get_design_ri_override_text().as_str(), "1.9000");
        let planned_view = w.preview_state.latest_view();
        editor.set_design_ri_override_text("1.9".into());
        assert_eq!(commit("1.9"), "");
        assert_eq!(editor.get_design_ri_override_text().as_str(), "1.9000");
        assert_eq!(w.preview_state.latest_view(), planned_view);
        assert_eq!(commit("abc"), "Refractive index 'abc' is not a number.");
        assert_eq!(index(), Some(1.9));
        let held = w.state.borrow_mut();
        assert_eq!(commit("1.8"), BUSY_EDIT_TEXT);
        drop(held);
        assert_eq!(commit(""), "");
        assert_eq!(index(), None);
        assert_eq!(editor.get_design_ri_override_text().as_str(), "");

        assert!(w.state.borrow_mut().undo().expect("undoes").is_some());
        assert!(w.state.borrow_mut().undo().expect("undoes").is_some());
        assert!(w.state.borrow_mut().undo().expect("nothing to undo").is_none());
    });
}

/// A custom material with one color zone.
fn melon() -> GemMaterial {
    let absorber = |center_nm: f32, peak: f32| {
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            center_nm, 40.0, peak,
        )]))
    };
    let mut zoned = ZonedAbsorption::new(absorber(480.0, 0.05));
    zoned.zones.push(Zone {
        shape: ZoneShape::CoaxialCylinder {
            axis_point: glam::DVec3::new(0.0, -3.0, 0.0),
            axis_dir: glam::DVec3::X,
            r_in: 0.0,
            r_out: 3.0,
        },
        absorption: absorber(600.0, 0.9),
    });
    let mut material = GemMaterial::diamond().with_zoning(zoned);
    material.name = "Melon - Round color".to_owned();
    material
}

#[test]
fn a_zoned_pick_is_read_through_a_poisoned_lock() {
    let ctx = Mutex::new(RenderContext {
        custom_materials: Arc::new(vec![melon()]),
        ..RenderContext::default()
    });
    let before = pick_catalog(&ctx);
    std::thread::scope(|scope| {
        let poisoner = scope.spawn(|| {
            let _guard = ctx.lock().expect("sound until now");
            panic!("wanted");
        });
        assert!(poisoner.join().is_err());
    });
    let after = pick_catalog(&ctx);
    assert!(ctx.is_poisoned());
    assert!(Arc::ptr_eq(&before, &after));

    let mut state = EditorState::fresh();
    state.design.material.name = Some("Melon - Round color".to_owned());
    let options = state.material_combo_options(&before);
    let edit_with = |custom: &[GemMaterial]| {
        material_row_edit(&state, &MaterialRowEdit::Color(1), &options, custom).expect("reads")
    };
    let first = edit_with(&before);
    assert_eq!(first, edit_with(&after));
    let Edit::SetMaterial { material } = &first else {
        panic!("a plain material edit: {first:?}");
    };
    assert_eq!(material.body_color_override, None, "its color is its zones");
    assert_ne!(first, edit_with(&[]), "an empty list would keep the color");
}
