//! Tests of the rough-color storage API against an in-memory vault. Deliberately outside
//! `gui::rough_plan`: nothing here starts the planner.

use super::{
    accept_guard::{FitWrite, write_fit},
    preview::{
        PoseCommit, PoseOption, StoredColor, commit_poses, read_plan_color, score_poses,
        stone_colour,
    },
    store::{
        AdoptRequest, HostMaterial, PoseChoices, apply_stored_zoning, attach_job_zoning,
        attach_zoning_reporting, cached_views, delete_job_zoning, load_material_zoning,
        load_pose_choices, load_rough_colour, load_rough_colour_zones, prune_orphans,
        with_stored_zoning,
    },
    test_store::{
        adopt_stone, cached_photo, layout_of, memory_library as db, save_colour,
        save_legacy_job_zoning, save_rows, stone_at, store_relative_zones, store_zones, watermelon,
    },
};
use crate::gui::{optics::crystal_optics::gem_material_from_row, vault_desk::Vault};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::{AbsorptionUnit, GemMaterial},
        raytracer::LightingPreset,
        zoning::{ZoneShape, ZonedAbsorption},
    },
};
use pleochroma_cut_core::rough_plan::{
    RoughLayout,
    fit::StonePose,
    photometry::{PixelMask, ResampledImage, WorkingGrid, flag},
    orientation::PlanSettingsOverrides,
    zoned_plan::{
        DesignPlacement, FaceUpPredictor, RoughColour, StonePlacement, ZONING_FORMAT_VERSION,
        adopt_colour, choose_poses, encode_zoned,
    },
};
use pleochroma_editor::rough_planner::hand_off::effective_layout;
use pleochroma_net::{SceneState, scene::SceneEnvironment};
use pleochroma_vault::{
    db::sqlite::Database,
    model::zoning::{PoseRevision, RoughColourRow},
};
use std::sync::{Arc, Mutex, PoisonError};

fn colour(zoned: ZonedAbsorption) -> RoughColour {
    RoughColour {
        zoned,
        fit_json: "{\"fit\":true}".to_string(),
        version: ZONING_FORMAT_VERSION,
        created: 1_700_000_123,
    }
}

fn pose(mm_per_unit: f64) -> StonePose {
    StonePose {
        center_mm: [0.0; 3],
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        mm_per_unit,
    }
}

fn layout(stones: usize, exact_fit: bool) -> RoughLayout {
    layout_of(vec![stone_at([0.0; 3]); stones], exact_fit)
}

// ---- rough color ----------------------------------------------------------------------------

#[test]
fn a_rough_colour_round_trips_for_its_plan_only() {
    let db = db();
    assert_eq!(load_rough_colour(&db, 4).unwrap(), None);
    let stored = colour(watermelon());
    save_colour(&db, 4, &stored, &[]);
    assert_eq!(load_rough_colour(&db, 4).unwrap(), Some(stored));
    assert_eq!(load_rough_colour(&db, 5).unwrap(), None);
}

#[test]
fn an_unusable_or_newer_rough_colour_row_is_an_error_not_a_panic() {
    let db = db();
    save_rows(
        &db,
        &RoughColourRow {
            plan_id: 1,
            zoned_json: "{ not json".to_string(),
            fit_json: "{}".to_string(),
            version: ZONING_FORMAT_VERSION,
            created: 0,
        },
        &[],
    );
    let message = format!("{:#}", load_rough_colour(&db, 1).unwrap_err());
    assert!(message.contains("saved plan 1"), "{message}");

    save_rows(
        &db,
        &RoughColourRow {
            plan_id: 2,
            zoned_json: encode_zoned(&watermelon()).unwrap(),
            fit_json: "{}".to_string(),
            version: ZONING_FORMAT_VERSION + 1,
            created: 0,
        },
        &[],
    );
    assert!(format!("{:#}", load_rough_colour(&db, 2).unwrap_err()).contains("newer"));
}

// ---- photos ----------------------------------------------------------------------------------

fn view_image() -> ResampledImage {
    let mut mask = PixelMask::new(2, 2).expect("a small mask");
    mask.set(0, 1, flag::SATURATED);
    ResampledImage {
        grid: WorkingGrid {
            width: 2,
            height: 2,
            origin: [3.5, 4.25],
            scale: 2.0,
        },
        values: vec![
            [0.5, 0.25, 0.125],
            [1.0, 0.0, 0.5],
            [0.75, 0.75, 0.75],
            [0.0; 3],
        ],
        variance: vec![[1e-4; 3], [f32::INFINITY; 3], [2e-4; 3], [3e-4; 3]],
        coverage: vec![1.0, 0.5, 1.0, 0.0],
        mask,
    }
}

/// A fit restored on a smaller rig and accepted unchanged keeps every stored view; a
/// genuine refit stores only the views it used.
#[test]
fn accepting_a_restored_fit_keeps_the_views_the_rig_no_longer_has() {
    let db = db();
    let image = view_image();
    let all: Vec<(u32, &ResampledImage)> = (0..8).map(|view| (view, &image)).collect();
    save_colour(&db, 3, &colour(watermelon()), &all);

    // The window prepared two views of the smaller rig; the restored fit keeps the rest.
    let db = Arc::new(Mutex::new(db));
    let vault = Vault::for_test(Arc::clone(&db), None);
    let accept = |keep_cached: bool| {
        let loaded = db.lock().unwrap().colour_revision(3).unwrap();
        let fit = FitWrite {
            plan_id: 3,
            colour: colour(watermelon()),
            photos: vec![(0, view_image()), (1, view_image())],
            keep_cached,
            loaded: Some(crate::gui::rough_colour::wizard::state::LoadedColour {
                revision: loaded,
                plan_saved: false,
            }),
        };
        write_fit(&vault, fit, &std::sync::atomic::AtomicBool::new(false), |_| {
            Ok(())
        })
        .unwrap();
        cached_views(&db.lock().unwrap(), 3).unwrap()
    };
    assert_eq!(accept(true), (0..8).collect::<Vec<u32>>());

    // A genuine refit supersedes the older set.
    assert_eq!(accept(false), [0, 1]);
}

#[test]
fn cached_photos_round_trip_per_view_and_go_with_a_colour_saved_without_them() {
    let db = db();
    let image = view_image();
    assert_eq!(cached_photo(&db, 3, 0), None);
    save_colour(&db, 3, &colour(watermelon()), &[(2, &image), (5, &image)]);
    assert_eq!(cached_views(&db, 3).unwrap(), vec![2, 5]);
    assert_eq!(cached_photo(&db, 3, 2), Some(view_image()));
    assert_eq!(cached_photo(&db, 3, 3), None);

    // A color stored without photos removes the cached ones.
    save_colour(&db, 3, &colour(watermelon()), &[]);
    assert_eq!(cached_views(&db, 3).unwrap(), [] as [u32; 0]);
}

#[test]
fn accepting_again_replaces_the_colour_and_drops_the_stale_views() {
    let db = db();
    let image = view_image();
    save_colour(&db, 3, &colour(watermelon()), &[(2, &image), (5, &image)]);
    assert_eq!(cached_views(&db, 3).unwrap(), vec![2, 5]);
    assert_eq!(cached_photo(&db, 3, 5), Some(view_image()));

    // The second Accept prepared only view 2: view 5 must not linger.
    let mut second = colour(watermelon());
    second.fit_json = "{\"fit\":\"second\"}".to_string();
    save_colour(&db, 3, &second, &[(2, &image)]);
    assert_eq!(cached_views(&db, 3).unwrap(), vec![2]);
    assert_eq!(load_rough_colour(&db, 3).unwrap(), Some(second));
    assert_eq!(cached_photo(&db, 3, 5), None);
}

/// A color saved on its own does not keep the photos made for the color before it, and
/// the zones-only read returns the same zones without the fit report.
#[test]
fn a_colour_saved_alone_drops_the_old_photos_and_the_zones_read_skips_the_fit_report() {
    let db = db();
    let image = view_image();
    save_colour(&db, 3, &colour(watermelon()), &[(2, &image)]);
    assert_eq!(cached_views(&db, 3).unwrap(), vec![2]);

    save_colour(&db, 3, &colour(watermelon()), &[]);
    assert_eq!(cached_views(&db, 3).unwrap(), [] as [u32; 0]);

    let full = load_rough_colour(&db, 3).unwrap().expect("stored");
    let zones = load_rough_colour_zones(&db, 3).unwrap().expect("stored");
    assert_eq!(full.fit_json, "{\"fit\":true}");
    assert_eq!(zones.fit_json, "", "the fit report is not read");
    assert_eq!(zones.zoned, full.zoned);
    assert_eq!(zones.created, full.created);
    assert_eq!(load_rough_colour_zones(&db, 99).unwrap(), None);
}

// ---- pose choice -----------------------------------------------------------------------------

/// Chooses `option` for every stone of plan `plan`'s `layouts` the way the planner does: scored,
/// then committed by the job that owns the results.
fn choose_option(db: &Mutex<Database>, plan: i64, layouts: &[RoughLayout], option: PoseOption) {
    let revision = revision_of(db, plan);
    let scored = score_poses(revision, plan, layouts, option, choose_poses).expect("scored");
    let db = db.lock().unwrap_or_else(PoisonError::into_inner);
    let outcome = commit_poses(&db, plan, &scored, &|| true);
    drop(db);
    assert_eq!(outcome.expect("committed"), PoseCommit::Stored);
}

/// The stored state of plan `plan` as the job reads it.
fn revision_of(db: &Mutex<Database>, plan: i64) -> PoseRevision {
    db.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pose_revision(plan)
        .expect("readable")
}

/// A vault whose plan 8 has the watermelon color.
fn coloured() -> Mutex<Database> {
    let db = db();
    save_colour(&db, 8, &colour(watermelon()), &[]);
    Mutex::new(db)
}

fn choices_of(db: &Mutex<Database>) -> PoseChoices {
    load_pose_choices(&db.lock().unwrap_or_else(PoisonError::into_inner), 8).expect("readable")
}

#[test]
fn the_pose_choice_is_stored_per_stone_and_read_back() {
    let db = coloured();
    // An exact single-stone fit has a unique pose; the second result may turn.
    let layouts = [layout(1, true), layout(2, false)];

    // The default keeps the planner's poses and stores nothing.
    choose_option(&db, 8, &layouts, PoseOption::Keep);
    assert!(choices_of(&db).is_empty());

    // "Best Color" for the core turns both stones of the second result over.
    choose_option(&db, 8, &layouts, PoseOption::BestColour);
    let stored = choices_of(&db);
    assert_eq!(stored.len(), 2);
    assert_eq!(stored.get(&(1, 0)), Some(&1));

    let none = PlanSettingsOverrides::default();
    let turned = effective_layout(&layouts[1], 1, &none, &stored);
    assert!(
        (turned.stones[0].pose.axes[1][1] + 1.0).abs() < 1e-12,
        "the table faces down now"
    );
    // A stone of another layout, or one without a choice, keeps the planner's pose.
    let kept = effective_layout(&layouts[1], 0, &none, &stored);
    assert_eq!(kept.stones[0].pose, layouts[1].stones[0].pose);

    // Going back to the default clears the choices.
    choose_option(&db, 8, &layouts, PoseOption::Keep);
    assert!(choices_of(&db).is_empty());
}

/// A pose index no stone has is refused before anything is committed. It fails when the job
/// stores whatever its evaluator answers.
#[test]
fn a_pose_index_out_of_range_is_refused() {
    let db = coloured();
    let layouts = [layout(2, false)];
    let score = |poses: [u8; 2]| {
        let revision = revision_of(&db, 8);
        score_poses(revision, 8, &layouts, PoseOption::BestColour, move |_, _, _| {
            poses.to_vec()
        })
    };
    let error = score([0, 4]).map(|_| ()).expect_err("there is no pose 4");
    assert!(
        format!("{error:#}").contains("Pose 4 does not exist"),
        "{error:#}"
    );
    assert!(score([0, 3]).is_ok(), "the last pose exists");
    let gone = score_poses(
        revision_of(&db, 9),
        9,
        &layouts,
        PoseOption::BestColour,
        choose_poses,
    );
    let error = gone.map(|_| ()).expect_err("color deleted since");
    assert!(
        format!("{error:#}").contains("The plan has no rough color any more"),
        "{error:#}"
    );
    assert!(choices_of(&db).is_empty());
}

/// Keep clears the wizard's poses and leaves the planner's own choices of the same stones
/// (zeroing the planner's box pose would keep its lock and Reason only).
#[test]
fn keep_clears_the_wizards_poses_and_leaves_the_planners_own_choices() {
    let db = coloured();
    let layouts = [layout(1, true), layout(2, false)];
    db.lock()
        .unwrap()
        .set_stone_choice(
            8,
            &pleochroma_vault::model::zoning::StoneChoiceRow {
                layout_index: 1,
                stone_index: 0,
                pose: 3,
                free_pose_json: None,
                locked: true,
                reason: "mine".to_string(),
            },
        )
        .unwrap();
    let planner_choices = || db.lock().unwrap().stone_choices(8).unwrap();
    choose_option(&db, 8, &layouts, PoseOption::BestColour);
    let own = planner_choices();
    assert_eq!(own.len(), 1, "the wizard's poses are no planner choices");
    assert_eq!((own[0].pose, own[0].locked), (3, true));
    assert_eq!(choices_of(&db).len(), 2);

    choose_option(&db, 8, &layouts, PoseOption::Keep);
    assert!(choices_of(&db).is_empty());
    let own = planner_choices();
    assert_eq!(own.len(), 1);
    assert_eq!((own[0].pose, own[0].reason.as_str()), (3, "mine"));
}

// ---- planner preview -------------------------------------------------------------------------

#[test]
fn the_planner_previews_a_stone_with_the_plans_zones() {
    let db = db();
    assert_eq!(read_plan_color(&db, 6).unwrap().color, StoredColor::Absent);
    save_colour(&db, 6, &colour(watermelon()), &[]);
    let StoredColor::Ready(inputs) = read_plan_color(&db, 6).unwrap().color else {
        panic!("the plan has a color");
    };
    assert_eq!(inputs.rough_zoned.zones.len(), 1);
    let predictor = FaceUpPredictor::new(&inputs.rough_zoned);
    let stone = stone_at([0.0; 3]);
    let identity = DesignPlacement::IDENTITY;
    assert!(stone_colour(&inputs, &predictor, &stone, identity, None).is_some());
}

// ---- adopt, and resolution re-attaching the zones --------------------------------------------

fn request<'a>(rough: &'a ZonedAbsorption, host: HostMaterial<'a>) -> AdoptRequest<'a> {
    AdoptRequest {
        rough_name: "Melon",
        design_title: "Round",
        rough_zoned: rough,
        placement: StonePlacement {
            pose: pose(2.0),
            design: DesignPlacement::IDENTITY,
        },
        stone_width_mm: 7.0,
        host,
    }
}

#[test]
fn adopting_a_stone_creates_the_material_row_and_the_zoning_row() {
    let db = db();
    let rough = watermelon();
    let host = GemMaterial::by_name("Quartz").unwrap_or_else(GemMaterial::diamond);
    let asked = request(&rough, HostMaterial::BuiltIn(&host));
    let (name, replaced) = adopt_stone(&db, &asked).unwrap();
    assert_eq!(name, "Melon - Round color");
    assert!(!replaced);
    let adopted = adopt_colour("Melon", "Round", &rough, &asked.placement, 7.0).expect("adoptable");

    // The ordinary row carries the BASE zone as band rows, so a build that ignores zones shows it.
    let rows = db.get_custom_materials().unwrap();
    let row = rows
        .iter()
        .find(|r| r.name == "Melon - Round color")
        .expect("material row");
    assert!(row.color_recipe_json.is_none());
    let bands = row.absorption_bands_json.as_deref().expect("band rows");
    assert!(bands.contains("480"), "{bands}");
    assert_ne!(
        gem_material_from_row(row).absorption.o_ray,
        [] as [pleochroma::optics::absorption::AbsorptionBand; 0]
    );

    // The zones are in the side table, in mm, not relative to the stone.
    let stored = load_material_zoning(&db, "melon - ROUND color")
        .unwrap()
        .expect("zoning row");
    assert!(!stored.relative_to_stone);
    assert_eq!(stored.zoning, adopted.zoning);

    // Adopting again replaces both rows.
    let (_, replaced) = adopt_stone(&db, &asked).unwrap();
    assert!(replaced);
    assert_eq!(db.get_custom_materials().unwrap().len(), 1);
}

#[test]
fn adopting_from_a_catalogue_host_copies_its_optics() {
    let db = db();
    let rough = watermelon();
    let host_material = GemMaterial::by_name("Quartz").unwrap_or_else(GemMaterial::diamond);
    let (first, _) =
        adopt_stone(&db, &request(&rough, HostMaterial::BuiltIn(&host_material))).unwrap();
    let host_row = db
        .get_custom_materials()
        .unwrap()
        .into_iter()
        .find(|r| r.name == first)
        .unwrap();

    let mut second_request = request(&rough, HostMaterial::Custom(&host_row));
    second_request.rough_name = "Second";
    let (second, _) = adopt_stone(&db, &second_request).unwrap();
    assert_eq!(second, "Second - Round color");
    let copy = db
        .get_custom_materials()
        .unwrap()
        .into_iter()
        .find(|r| r.name == "Second - Round color")
        .unwrap();
    assert!((copy.refractive_index - host_row.refractive_index).abs() < 1e-6);
    assert_eq!(copy.specific_gravity, host_row.specific_gravity);
    assert_eq!(copy.crystal_system, host_row.crystal_system);
}

#[test]
fn adopting_refuses_a_bad_width_and_an_unusable_pose_and_writes_nothing() {
    let db = db();
    let rough = watermelon();
    let host = GemMaterial::diamond();
    let mut bad_width = request(&rough, HostMaterial::BuiltIn(&host));
    bad_width.stone_width_mm = 0.0;
    assert!(adopt_stone(&db, &bad_width).is_err());
    let mut bad_pose = request(&rough, HostMaterial::BuiltIn(&host));
    bad_pose.placement.pose.mm_per_unit = 0.0;
    assert!(adopt_stone(&db, &bad_pose).is_err());
    assert_eq!(
        db.get_custom_materials().unwrap(),
        [] as [pleochroma_vault::model::material::CustomMaterialRow; 0]
    );
    assert_eq!(
        db.all_material_zonings().unwrap(),
        [] as [pleochroma_vault::model::zoning::MaterialZoningRow; 0]
    );

    // A rough without a usable name still adopts, under the stem "Rough", and a design without a
    // title under the stem "design".
    let mut unnamed = request(&rough, HostMaterial::BuiltIn(&host));
    unnamed.rough_name = " ";
    unnamed.design_title = "";
    assert_eq!(
        adopt_stone(&db, &unnamed).unwrap().0,
        "Rough - design color"
    );
}

#[test]
fn two_designs_of_one_plan_get_two_materials() {
    let db = db();
    let rough = watermelon();
    let host = GemMaterial::by_name("Quartz").unwrap_or_else(GemMaterial::diamond);
    let mut oval = request(&rough, HostMaterial::BuiltIn(&host));
    oval.design_title = "Oval";
    let (first, _) = adopt_stone(&db, &request(&rough, HostMaterial::BuiltIn(&host))).unwrap();
    let (second, replaced) = adopt_stone(&db, &oval).unwrap();
    assert_ne!(first, second);
    assert!(
        !replaced,
        "the second design does not replace the first"
    );
    assert_eq!(db.get_custom_materials().unwrap().len(), 2);
}

#[test]
fn material_resolution_puts_the_stored_zones_back_on_the_custom_materials() {
    let db = db();
    let rough = watermelon();
    let host = GemMaterial::by_name("Quartz").unwrap_or_else(GemMaterial::diamond);
    let (name, _) = adopt_stone(&db, &request(&rough, HostMaterial::BuiltIn(&host))).unwrap();
    let adopted = load_material_zoning(&db, &name).unwrap().expect("zoning row");
    // A second, plain custom material in the same list.
    let mut plain_row = db.get_custom_materials().unwrap()[0].clone();
    plain_row.name = "Plain".to_string();
    plain_row.absorption_bands_json = None;
    db.save_custom_material(&pleochroma_vault::db::sqlite::CustomMaterialParams {
        name: &plain_row.name,
        refractive_index: plain_row.refractive_index,
        dispersion: plain_row.dispersion,
        birefringence: plain_row.birefringence,
        absorption_rgb: plain_row.absorption_rgb,
        crystal_system: plain_row.crystal_system.as_deref(),
        optical_character: plain_row.optical_character.as_deref(),
        biaxial_delta_beta_alpha: plain_row.biaxial_delta_beta_alpha,
        per_axis_dispersion_json: None,
        specific_gravity: plain_row.specific_gravity,
        color_recipe_json: None,
        dispersion_model_json: plain_row.dispersion_model_json.as_deref(),
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    })
    .unwrap();

    let rows = db.get_custom_materials().unwrap();
    let mut list: Vec<GemMaterial> = rows.iter().map(gem_material_from_row).collect();
    assert!(
        list.iter().all(|m| m.zoning.is_none()),
        "a plain row load has no zones"
    );
    assert_eq!(attach_zoning_reporting(&db, &mut list, 7.0).attached, 1);
    let zoned = list
        .iter()
        .find(|m| m.name == "Melon - Round color")
        .unwrap();
    assert_eq!(zoned.zoning.as_ref(), Some(&adopted.zoning));
    assert_eq!(zoned.absorption_unit, AbsorptionUnit::PerMm);
    let plain = list.iter().find(|m| m.name == "Plain").unwrap();
    assert!(plain.zoning.is_none());

    // Deleting the zones makes the material plain again.
    assert_eq!(db.delete_material_zoning("Melon - Round color").unwrap(), 1);
    let mut again: Vec<GemMaterial> = rows.iter().map(gem_material_from_row).collect();
    assert_eq!(attach_zoning_reporting(&db, &mut again, 7.0).attached, 0);
}

#[test]
fn a_relative_library_material_scales_with_the_stone_width() {
    let db = db();
    // Geometry for a 6 mm stone, stored relative to the stone.
    store_relative_zones(&db, "Library melon", &watermelon(), 6.0);
    let stored = load_material_zoning(&db, "Library melon").unwrap().unwrap();
    assert!(stored.relative_to_stone);

    let mut base = GemMaterial::diamond();
    base.name = "Library melon".to_string();
    let radius = |material: &GemMaterial| match &material.zoning.as_ref().unwrap().zones[0].shape {
        ZoneShape::CoaxialCylinder { r_out, .. } => *r_out,
        other => panic!("{other:?}"),
    };
    let at_six = with_stored_zoning(&db, base.clone(), 6.0);
    let at_twelve = with_stored_zoning(&db, base.clone(), 12.0);
    assert!((radius(&at_six) - 3.0).abs() < 1e-9);
    assert!((radius(&at_twelve) - 6.0).abs() < 1e-9);
    // An unset width means the default stone width (7 mm).
    let default_width = with_stored_zoning(&db, base, 0.0);
    assert!((radius(&default_width) - 3.5).abs() < 1e-9);
}

#[test]
fn a_damaged_zoning_row_leaves_the_material_plain() {
    let db = db();
    db.save_material_zoning(&pleochroma_vault::model::zoning::MaterialZoningRow {
        material_name: "Broken".to_string(),
        zoned_json: "[]".to_string(),
        relative_to_stone: false,
        version: ZONING_FORMAT_VERSION,
    })
    .unwrap();
    let mut material = GemMaterial::diamond();
    material.name = "Broken".to_string();
    assert!(with_stored_zoning(&db, material, 7.0).zoning.is_none());
    assert!(load_material_zoning(&db, "Broken").is_err());
    store_zones(&db, "Fine", &watermelon());
    assert!(load_material_zoning(&db, "Fine").unwrap().is_some());
}

#[test]
fn zones_are_applied_in_place_and_unusable_rows_are_reported() {
    let db = db();
    store_zones(&db, "Fine", &watermelon());
    db.save_material_zoning(&pleochroma_vault::model::zoning::MaterialZoningRow {
        material_name: "Broken".to_string(),
        zoned_json: "[]".to_string(),
        relative_to_stone: false,
        version: ZONING_FORMAT_VERSION,
    })
    .unwrap();

    let named = |name: &str| {
        let mut material = GemMaterial::diamond();
        material.name = name.to_string();
        material
    };
    let mut fine = named("Fine");
    assert!(apply_stored_zoning(&db, &mut fine, 7.0).unwrap());
    assert_eq!(fine.absorption_unit, AbsorptionUnit::PerMm);
    assert!(fine.zoning.is_some());

    let mut none = named("Nothing stored");
    assert!(!apply_stored_zoning(&db, &mut none, 7.0).unwrap());
    assert!(none.zoning.is_none());

    // A damaged row is an error and leaves the material exactly as it was.
    let mut broken = named("Broken");
    let before = broken.clone();
    let message = format!(
        "{:#}",
        apply_stored_zoning(&db, &mut broken, 7.0).unwrap_err()
    );
    assert!(message.contains("Broken"), "{message}");
    assert_eq!(broken.zoning, before.zoning);
    assert_eq!(broken.absorption_unit, before.absorption_unit);

    // The list version names the skipped material instead of only logging it.
    let mut list = vec![named("Fine"), named("Broken"), named("Plain")];
    let report = attach_zoning_reporting(&db, &mut list, 7.0);
    assert_eq!(report.attached, 1);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].0, "Broken");
    assert!(list[1].zoning.is_none());
}

// ---- render jobs -----------------------------------------------------------------------------

fn scene(material: GemMaterial) -> SceneState {
    SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 64,
        height: 48,
        yaw: 0.4,
        camera_roll: 0.0,
        camera_pan: [0.0, 0.0],
        stone_pose: [0.0, 0.0, 0.0],
        stone_shadow: false,
        tray_reflection: 0.0,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        estimator: pleochroma::optics::raytracer::Estimator::Branching,
        pitch: 0.3,
        distance: 3.0,
        light_yaw: 0.85,
        light_pitch: 0.95,
        exposure: 1.0,
        max_bounces: 4,
        lighting_preset: LightingPreset::Daylight,
        material,
        planes: StandardGemCuts::standard_round_brilliant(),
        girdle_frosted: false,
        backdrop: 0.0,
        environment: SceneEnvironment::Studio,
        surface_glare: 1.0,
        tools: Vec::new(),
        fluorescence: Fluorescence::default(),
        head_shadow_deg: 16.0,
        frosted_planes: Vec::new(),
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
    }
}

#[test]
fn a_queued_jobs_zones_are_saved_with_it_and_reattached_when_it_runs() {
    let db = db();
    let zoned_material = GemMaterial::diamond().with_zoning(watermelon());
    save_legacy_job_zoning(&db, 11, &zoned_material);

    // The job's scene comes back from its frozen text without zones (serde skips them) ...
    let mut thawed = scene(GemMaterial::diamond());
    assert!(thawed.material.zoning.is_none());
    // ... and gets them back.
    assert!(attach_job_zoning(&db, 11, &mut thawed).unwrap());
    assert_eq!(thawed.material.zoning, zoned_material.zoning);
    // A job without a row renders as it is.
    let mut other = scene(GemMaterial::diamond());
    assert!(!attach_job_zoning(&db, 12, &mut other).unwrap());
    assert!(other.material.zoning.is_none());

    // A row that cannot be read fails the job instead of rendering it without its zones.
    db.save_render_job_zoning(13, ZONING_FORMAT_VERSION, "not zones")
        .unwrap();
    let mut broken = scene(GemMaterial::diamond());
    let message = format!("{:#}", attach_job_zoning(&db, 13, &mut broken).unwrap_err());
    assert!(message.contains("render job 13"), "{message}");

    // Zones written by a newer build are refused too, not guessed at.
    db.save_render_job_zoning(
        14,
        ZONING_FORMAT_VERSION + 1,
        &encode_zoned(&watermelon()).unwrap(),
    )
    .unwrap();
    let mut newer = scene(GemMaterial::diamond());
    let message = format!("{:#}", attach_job_zoning(&db, 14, &mut newer).unwrap_err());
    assert!(message.contains("render job 14"), "{message}");
    assert!(newer.material.zoning.is_none());

    assert_eq!(delete_job_zoning(&db, 11).unwrap(), 1);
}

#[test]
fn pruning_drops_the_rows_of_deleted_owners_only() {
    let db = db();
    let plan = db.save_rough_plan("Plan", 1, "{}", "s", 1).unwrap();
    save_colour(&db, plan, &colour(watermelon()), &[]);
    save_colour(&db, plan + 100, &colour(watermelon()), &[]);
    save_legacy_job_zoning(&db, 77, &GemMaterial::diamond().with_zoning(watermelon()));
    assert_eq!(prune_orphans(&db).unwrap(), 2);
    assert!(load_rough_colour(&db, plan).unwrap().is_some());
    assert_eq!(load_rough_colour(&db, plan + 100).unwrap(), None);
}

mod stored_rows;
