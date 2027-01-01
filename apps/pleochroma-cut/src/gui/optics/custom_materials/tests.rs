//! The material editor's save path: both color payloads reach the vault row and the render
//! context, whichever mode is active, and saving in fantasy mode never deletes the recipe.

use super::{
    CustomMaterialForm, applied_somewhere, apply_custom_material_delete,
    apply_custom_material_save, gem_data_form::GemDataForm, inclusions::PhysicsForm, record_of,
    select_in_library_view,
};
use crate::{
    bridge::render_thread::RenderContext,
    gui::{optics::physics_state::PhysicsState, render::material::ExplicitApply},
};
use pleochroma::optics::{
    chromophore::{ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve},
    dispersion::DispersionModel,
    materials::GemMaterial,
};
use pleochroma_cut_core::{
    material::{ActiveColor, ColorMode},
    native::dispersion_model_to_json,
};
use pleochroma_editor::material_editor::{
    DefaultAxisForm,
    form::{
        CUSTOM_KEEP_COLOR_INDEX, Keep, absorption_rgb_for_color_index,
        color_index_for_absorption_rgb,
    },
    prefill, saved_toast,
};
use pleochroma_vault::{db::sqlite::Database, model::material::CustomMaterialRow};
use slint::SharedString;
use std::sync::{Arc, Mutex};

fn ruby_mode() -> ColorMode {
    let cat = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", cat.data_version);
    recipe.set_amount("Cr", 0.3);
    let (tensor, _) = resolve(&recipe, cat).expect("ruby resolves");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    ColorMode::physics(recipe, [0.1, 0.2, 0.3])
}

/// `mode` as the JSON the vault row keeps.
fn json_of(mode: &ColorMode) -> String {
    mode.try_to_json().expect("the mode serializes")
}

pub(in crate::gui::optics) fn form(name: &str, color_idx: i32, json: &str) -> CustomMaterialForm {
    CustomMaterialForm {
        name: SharedString::from(name),
        taken_names: Vec::new(),
        ri: 1.768,
        disp: 0.018,
        biref: -0.008,
        color_idx,
        crystal_system_idx: 3,
        optical_character_idx: 2,
        biaxial_delta_beta_alpha: 0.0,
        specific_gravity: 0.0,
        apply_to_live_render: false,
        color_recipe_json: SharedString::from(json),
        dispersion_model_json: SharedString::default(),
        body_bands: None,
        body_rays: None,
        default_axis: DefaultAxisForm::default(),
        physics: PhysicsForm::from_row(None),
        gem_data: GemDataForm::default(),
        relative_to_stone: None,
    }
}

/// The dialog form as it opens on `row`.
fn opened_on(row: &CustomMaterialRow) -> CustomMaterialForm {
    let opened = prefill(Some(&record_of(row))).form;
    let default_axis = match opened.default_axis {
        Keep::Set(axis) => axis,
        Keep::Stored => DefaultAxisForm::default(),
    };
    CustomMaterialForm {
        ri: opened.refractive_index,
        disp: opened.dispersion,
        biref: opened.birefringence,
        crystal_system_idx: opened.crystal_system_index,
        optical_character_idx: opened.optical_character_index,
        biaxial_delta_beta_alpha: opened.biaxial_delta_beta_alpha,
        specific_gravity: opened.specific_gravity_text.parse().unwrap_or(0.0),
        dispersion_model_json: SharedString::from(opened.dispersion_model_json.as_str()),
        body_bands: opened.body_bands,
        body_rays: opened.body_rays,
        default_axis,
        physics: PhysicsForm::from_row(Some(row)),
        gem_data: GemDataForm::from_json(row.gem_data_json.as_deref()),
        ..form(&row.name, opened.color_index, &opened.color_recipe_json)
    }
}

/// The dialog form as it opens on the stored material `name`.
fn reopened(db: &Arc<Mutex<Database>>, name: &str) -> CustomMaterialForm {
    opened_on(&stored(db, name))
}

/// A plain-swatch form carrying the Dispersion section's model text.
fn form_with_model(name: &str, model_json: &str) -> CustomMaterialForm {
    CustomMaterialForm {
        dispersion_model_json: SharedString::from(model_json),
        ..form(name, 3, "")
    }
}

/// The live copy of the saved material called `name`, taken so the render context's lock is
/// released at once.
fn live(ctx: &Arc<Mutex<RenderContext>>, name: &str) -> GemMaterial {
    ctx.lock()
        .unwrap()
        .custom_materials
        .iter()
        .find(|m| m.name == name)
        .cloned()
        .expect("the material is in the live list")
}

/// The N-BK7 glass curve: a three-term Sellmeier that no refractive index and dispersion pair
/// can describe.
fn bk7() -> DispersionModel {
    GemMaterial::by_name("Glass (N-BK7)")
        .expect("N-BK7 is a built-in")
        .dispersion
}

pub(super) fn setup() -> (
    tempfile::TempDir,
    Arc<Mutex<Database>>,
    Arc<Mutex<RenderContext>>,
) {
    let directory = tempfile::tempdir().expect("temporary vault directory");
    let path = directory.path().join("vault.sqlite");
    let db = Database::new(path.to_str()).expect("file-backed vault");
    (
        directory,
        Arc::new(Mutex::new(db)),
        Arc::new(Mutex::new(RenderContext::default())),
    )
}

fn stored(db: &Arc<Mutex<Database>>, name: &str) -> CustomMaterialRow {
    db.lock()
        .unwrap()
        .get_custom_materials()
        .unwrap()
        .into_iter()
        .find(|r| r.name == name)
        .expect("row saved")
}

/// "Save & Apply" during a job view does not claim "and applied".
#[test]
fn only_a_design_or_a_library_view_counts_as_applied() {
    for (answer, expected) in [
        (ExplicitApply::Design, true),
        (ExplicitApply::Library, true),
        (ExplicitApply::Busy, false),
        (ExplicitApply::Job, false),
    ] {
        assert_eq!(applied_somewhere(answer), expected, "{answer:?}");
    }
    assert_eq!(
        saved_toast("Probe", false, applied_somewhere(ExplicitApply::Job), None),
        "Saved custom material 'Probe'"
    );
}

/// `refresh_draft_pattern` sizes the section for the width the context holds, and leaves the
/// section of another open material alone.
#[test]
fn the_section_is_sized_for_the_stone_on_view() {
    use crate::{
        MainWindow, ViewportModel, Zoning,
        gui::{
            color_pattern::read_section,
            rough_colour::{material_zones::zone_colors, test_store::store_relative_zones},
        },
    };
    use glam::DVec3;
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
    };
    use pleochroma_editor::color_pattern::section::stored_zones_summary;
    use slint::{Color, ComponentHandle as _, Model as _};

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let absorber = |centre_nm: f32, peak: f32| {
            ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
                centre_nm, 40.0, peak,
            )]))
        };
        let mut zoned = ZonedAbsorption::new(absorber(480.0, 0.05));
        zoned.zones.push(Zone {
            shape: ZoneShape::CoaxialCylinder {
                axis_point: DVec3::new(0.0, -3.0, 0.0),
                axis_dir: DVec3::X,
                r_in: 0.0,
                r_out: 3.25,
            },
            absorption: absorber(600.0, 0.9),
        });
        let (_directory, db, ctx) = setup();
        apply_custom_material_save(&db, &ctx, form("Zoned", 3, "")).expect("saves");
        store_relative_zones(&db.lock().unwrap(), "Zoned", &zoned, 7.0);
        let stored = read_section(&db.lock().unwrap(), "Zoned");
        let ui = MainWindow::new().expect("the window is built");
        let zoning = ui.global::<Zoning>();
        let shown = || {
            (
                zoning.get_pattern_summary().to_string(),
                zoning.get_pattern_swatches().iter().collect::<Vec<_>>(),
            )
        };
        let expected = |width: f32| {
            let colors: Vec<Color> = zone_colors(stored.zoning(), "Zoned", width)
                .into_iter()
                .map(|[r, g, b]| Color::from_rgb_u8(r, g, b))
                .collect();
            (stored_zones_summary(2, true), colors)
        };
        assert_ne!(
            expected(7.0),
            expected(14.0),
            "the two widths look different"
        );

        for width in [7.0, 14.0] {
            ctx.lock().unwrap().stone_width_mm = width;
            super::refresh_draft_pattern(&ui, "Zoned", &stored, &ctx);
            assert_eq!(shown(), expected(width), "{width}");
        }

        let model = ui.global::<ViewportModel>();
        model.set_material_editor_open(true);
        model.set_material_draft_source("Other".into());
        ctx.lock().unwrap().stone_width_mm = 7.0;
        super::refresh_draft_pattern(&ui, "Zoned", &stored, &ctx);
        assert_eq!(shown(), expected(14.0), "another material is open");
    });
}

#[test]
fn delete_checks_both_the_draft_name_and_the_confirmation_name() {
    use crate::{
        MainWindow, MessageModel, ViewportModel,
        gui::{background::Posted, messages, optics::draft_session::DraftSession, vault_desk},
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle;

    on_ui_thread(|| {
        const REFUSED: &str =
            "Delete removes the saved material this editor was opened on. Put its name back first.";

        let (directory, db, ctx) = setup();
        for name in ["Mine", "Neighbor"] {
            apply_custom_material_save(&db, &ctx, form(name, 3, "")).expect("a saved material");
        }
        transaction_save::connection(&directory)
            .execute(
                "UPDATE custom_gem_materials SET dispersion_model_json = ?1 WHERE name = ?2",
                ["unrecognized model", "Mine"],
            )
            .expect("an unreadable saved model");
        let rows = || db.lock().unwrap().get_custom_materials().unwrap();
        let before = rows();
        let ui = MainWindow::new().expect("the main window is built");
        messages::install(&ui);
        messages::work_in_main();
        vault_desk::install(&db);
        let drafts = DraftSession::default();
        super::opening::setup(&ui, &ctx, &drafts);
        super::setup_material_name_probe(&ui, &drafts);
        super::setup_delete_callback(&ui, &ctx, &drafts);
        super::landing::setup(&ui, &ctx, &drafts);

        let replies = Posted::default();
        let model = ui.global::<ViewportModel>();
        let open = || {
            replies.capture(|| {
                model.invoke_open_material_editor_on("Mine".into(), "".into(), false, "".into());
            });
            replies.wait_for(1);
            assert_eq!(replies.land(), 1);
            assert!(model.get_material_editor_open());
            assert_eq!(model.get_material_draft_source(), "Mine");
            assert_eq!(
                model.get_material_draft_error(),
                "The stored dispersion model of 'Mine' cannot be edited by this version."
            );
        };
        open();
        let done = model.get_material_editor_done();
        for (typed, request) in [
            ("Copy", "Mine"),
            (" ", "Mine"),
            ("Mine", "Neighbor"),
            ("Mine", " "),
        ] {
            model.invoke_material_name_edited(typed.into());
            replies.capture(|| model.invoke_delete_custom_material(request.into()));
            let notice = ui.global::<MessageModel>();
            assert_eq!(notice.get_kind(), "error");
            assert_eq!(notice.get_text(), REFUSED, "{typed:?}, {request:?}");
            messages::dismiss_test_window(&ui);
            assert!(!model.get_material_saving());
            assert!(model.get_material_editor_open());
            assert_eq!(model.get_material_editor_done(), done);
            assert_eq!(replies.land(), 0);
            assert_eq!(rows(), before);
        }

        model.invoke_material_name_edited("Copy".into());
        model.set_material_editor_open(false);
        model.invoke_material_editor_closed();
        assert_eq!(drafts.last_typed_name(), None);
        open();
        replies.capture(|| model.invoke_delete_custom_material(" MINE ".into()));
        assert!(model.get_material_saving());
        replies.wait_for(1);
        assert_eq!(replies.land(), 1);
        assert!(!model.get_material_saving());
        assert_eq!(model.get_material_editor_done(), done + 1);
        let neighbor = before
            .into_iter()
            .find(|row| row.name == "Neighbor")
            .unwrap();
        assert_eq!(rows(), [neighbor]);
        crate::gui::window_local::release_all();
    });
}

mod adopted_schema;
mod color_save;
mod transaction_save;

mod transaction_landing;

mod carried_copy;

mod dispersion_save;

mod bands_and_axis;

mod gem_data;

mod dialog_contract;

mod overwrite_save;

mod pattern_color;

mod zone_save;
