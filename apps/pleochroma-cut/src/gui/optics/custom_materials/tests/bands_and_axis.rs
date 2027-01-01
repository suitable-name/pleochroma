use super::*;

#[test]
fn deleting_a_material_clears_its_physics_flag() {
    let (_directory, db, ctx) = setup();
    apply_custom_material_save(
        &db,
        &ctx,
        form("Gone", CUSTOM_KEEP_COLOR_INDEX, &json_of(&ruby_mode())),
    )
    .expect("saves");
    super::apply_custom_material_delete(&db, &ctx, "Gone").expect("deletes");
    assert_eq!(
        ctx.lock().unwrap().custom_material_physics.as_slice(),
        [] as [String; 0]
    );
}

const BANDS: [[f32; 3]; 2] = [[460.0, 45.0, 0.25], [540.0, 45.0, 0.1]];

#[test]
fn the_lch_editors_bands_are_stored_beside_the_triple_and_colour_the_live_material() {
    let (_directory, db, ctx) = setup();
    let banded = CustomMaterialForm {
        body_bands: Some(BANDS.to_vec()),
        default_axis: DefaultAxisForm::default(),
        ..form("Banded Sapphire", 3, "")
    };
    apply_custom_material_save(&db, &ctx, banded).expect("saves");
    let row = stored(&db, "Banded Sapphire");
    let json = row.absorption_bands_json.as_deref().expect("bands stored");
    assert_eq!(
        pleochroma_cut_core::material::absorption_bands_from_json(json),
        Some(BANDS.to_vec())
    );
    assert_eq!(
        row.absorption_rgb,
        absorption_rgb_for_color_index(3),
        "the legacy triple is still written"
    );
    let plain = live(&ctx, "Banded Sapphire");
    assert!(
        plain.absorption_path_scale > 1.0,
        "the live copy renders from the bands"
    );

    // Saving again without bands (a preset was picked) clears the column.
    apply_custom_material_save(&db, &ctx, form("Banded Sapphire", 3, "")).expect("saves");
    assert_eq!(stored(&db, "Banded Sapphire").absorption_bands_json, None);
}

#[test]
fn a_physics_recipe_wins_over_bands() {
    let (_directory, db, ctx) = setup();
    let form = CustomMaterialForm {
        body_bands: Some(BANDS.to_vec()),
        default_axis: DefaultAxisForm::default(),
        ..form(
            "Physics Banded",
            CUSTOM_KEEP_COLOR_INDEX,
            &json_of(&ruby_mode()),
        )
    };
    apply_custom_material_save(&db, &ctx, form).expect("saves");
    assert_eq!(stored(&db, "Physics Banded").absorption_bands_json, None);
}

fn uniaxial_rays() -> pleochroma_cut_core::material::RayBandRows {
    pleochroma_cut_core::material::RayBandRows {
        o: vec![[460.0, 2500.0, 0.25]],
        e: vec![[540.0, 2500.0, 0.1]],
        beta: None,
    }
}

/// The color editor's per-direction rows of a uniaxial material are stored per ray in the band
/// column beside the triple and color the live material with a pleochroic tensor; the stored row
/// builds the same material when it is loaded again.
#[test]
fn per_direction_rows_of_a_uniaxial_material_are_stored_per_ray() {
    let (_directory, db, ctx) = setup();
    let rays = CustomMaterialForm {
        body_rays: Some(uniaxial_rays()),
        ..form("Pleochroic Own", 3, "")
    };
    apply_custom_material_save(&db, &ctx, rays).expect("saves");
    let row = stored(&db, "Pleochroic Own");
    let json = row.absorption_bands_json.as_deref().expect("rows stored");
    assert_eq!(
        pleochroma_cut_core::material::absorption_ray_bands_from_json(json),
        Some(uniaxial_rays())
    );
    assert_eq!(
        pleochroma_cut_core::material::absorption_bands_from_json(json),
        None,
        "an older reader finds no isotropic rows and uses the triple"
    );
    assert_eq!(row.absorption_rgb, absorption_rgb_for_color_index(3));
    let live = live(&ctx, "Pleochroic Own");
    assert!(live.absorption.is_pleochroic);
    assert_eq!(live.absorption, uniaxial_rays().to_tensor());
    assert_eq!(
        crate::gui::optics::crystal_optics::gem_material_from_row(&row).absorption,
        live.absorption
    );
}

/// Rows of another rank than the optical character are stored in the material's own shape; a
/// physics recipe's rows never reach the row.
#[test]
fn per_direction_rows_are_converted_to_the_material() {
    let (_directory, db, ctx) = setup();
    let three = pleochroma_cut_core::material::RayBandRows {
        beta: Some(vec![[500.0, 2500.0, 0.2]]),
        ..uniaxial_rays()
    };
    let wrong_rank = CustomMaterialForm {
        body_rays: Some(three),
        ..form("Wrong Rank", 3, "")
    };
    apply_custom_material_save(&db, &ctx, wrong_rank).expect("saves");
    let row = stored(&db, "Wrong Rank");
    let json = row.absorption_bands_json.as_deref().expect("rows stored");
    assert_eq!(
        pleochroma_cut_core::material::absorption_ray_bands_from_json(json),
        Some(uniaxial_rays())
    );
    assert_eq!(
        live(&ctx, "Wrong Rank").absorption,
        uniaxial_rays().to_tensor()
    );
    let physics = CustomMaterialForm {
        body_rays: Some(uniaxial_rays()),
        ..form(
            "Physics Rays",
            CUSTOM_KEEP_COLOR_INDEX,
            &json_of(&ruby_mode()),
        )
    };
    apply_custom_material_save(&db, &ctx, physics).expect("saves");
    assert_eq!(stored(&db, "Physics Rays").absorption_bands_json, None);
}

#[test]
fn the_default_crystal_axis_is_stored_and_cleared_with_the_material() {
    let (_directory, db, ctx) = setup();
    let axis = DefaultAxisForm {
        tilt: Some(30.0),
        azimuth: Some(45.5),
        second: Some(10.0),
    };
    // The form is uniaxial (negative): the Second Axis never reaches the row.
    let with_axis = CustomMaterialForm {
        default_axis: axis,
        ..form("Axis Probe", 3, "")
    };
    apply_custom_material_save(&db, &ctx, with_axis).expect("saves");
    let row = stored(&db, "Axis Probe");
    assert_eq!(row.c_axis_tilt_deg, Some(30.0));
    assert_eq!(row.c_axis_azimuth_deg, Some(45.5));
    assert_eq!(row.c_axis_second_azimuth_deg, None);

    // Saving again with "Not Set" clears the columns.
    apply_custom_material_save(&db, &ctx, form("Axis Probe", 3, "")).expect("saves");
    let row = stored(&db, "Axis Probe");
    assert_eq!(row.c_axis_tilt_deg, None);
    assert_eq!(row.c_axis_azimuth_deg, None);
}

#[test]
fn an_isotropic_material_never_stores_a_default_axis() {
    let (_directory, db, ctx) = setup();
    let isotropic = CustomMaterialForm {
        crystal_system_idx: 0,
        optical_character_idx: 0,
        biref: 0.0,
        default_axis: DefaultAxisForm {
            tilt: Some(30.0),
            azimuth: Some(45.0),
            second: None,
        },
        ..form("Iso Axis Probe", 3, "")
    };
    apply_custom_material_save(&db, &ctx, isotropic).expect("saves");
    assert_eq!(stored(&db, "Iso Axis Probe").c_axis_tilt_deg, None);
}
