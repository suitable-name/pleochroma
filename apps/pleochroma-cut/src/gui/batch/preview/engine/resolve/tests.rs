//! The two views of one design resolve to one consistent revision.

use super::*;
use crate::gui::{
    batch::{
        frosting_scan::{RefusedInputs, checked_inputs},
        stored_materials::StoredMaterials,
        test_records::{
            design_file_text, library_with_recolored_glowing_design, store_design_file,
        },
    },
    library::local::test_gem::{SYNTHETIC_GEM_TIERS, encode_gem},
};
use pleochroma_cut_core::{material::MaterialSelection, native::CustomMaterialSnapshot};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{detail::FacetingDiagramDetail, file::AttachedFile, material_match::RiPresetCandidate},
};
use std::{
    collections::BTreeSet,
    sync::{Mutex, atomic::AtomicBool},
};

/// A library with one design that names no material, so its first resolution stores the
/// refractive-index pick and moves the revision stamp.
fn library_with_unnamed_design() -> (Mutex<Database>, i64) {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let text = design_file_text(MaterialSelection::none(), None, None);
    let entry_id = store_design_file(&db, "unnamed.psdd", text.into_bytes());
    (Mutex::new(db), entry_id)
}

fn with_ctx<T>(db: &Mutex<Database>, run: impl FnOnce(&BatchContext<'_>) -> T) -> T {
    let candidates = [RiPresetCandidate {
        name: "Quartz".to_string(),
        refractive_index: 1.545,
    }];
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        material_candidates: &candidates,
        ..BatchContext::for_tests(db, &angle_table_entries)
    };
    run(&ctx)
}

/// The job hands over every part of the resolved design at the batch's settings, and one
/// camera distance for both views.
#[test]
fn a_job_is_the_resolved_design_at_the_batchs_settings() {
    let (db, entry_id) = library_with_unnamed_design();
    with_ctx(&db, |ctx| {
        let resolved =
            resolve_design(ctx, entry_id, &AtomicBool::new(false)).expect("the design resolves");
        assert_eq!(resolved.distance.get(), None);
        let fitted = crate::bridge::preview_render::preview_distance(&resolved.planes);
        for _ in 0..2 {
            let job = resolved.job(ctx);
            assert!(std::ptr::eq(job.planes, resolved.planes.as_slice()));
            assert!(std::ptr::eq(job.tools, resolved.tools.as_slice()));
            assert!(std::ptr::eq(job.frosted, resolved.frosted.as_slice()));
            assert!(std::ptr::eq(job.effects, &raw const resolved.effects));
            assert!(std::ptr::eq(job.material, &raw const resolved.material));
            assert_eq!(job.girdle_frosted, resolved.girdle_frosted);
            assert_eq!(
                job.physics_color.is_some(),
                resolved.physics_color.is_some()
            );
            assert_eq!((job.size, job.spp), (8, 1));
            assert_eq!(job.max_bounces, PREVIEW_MAX_BOUNCES);
            assert_eq!(job.engine, ctx.engine);
            assert_eq!(job.optics, ctx.optics);
            assert_eq!(job.distance.to_bits(), fitted.to_bits());
            assert_eq!(
                resolved.distance.get().map(|distance| distance.to_bits()),
                Some(fitted.to_bits())
            );
        }
    });
}

/// Two lanes read the design at the same initial stamp; the first stores the material and moves
/// the stamp. The sibling is not dropped: it reads the design again and resolves at the same
/// revision as the first, so the pair is saved consistently.
#[test]
fn the_sibling_view_of_a_design_missing_a_material_resolves_to_the_same_revision() {
    let (db, entry_id) = library_with_unnamed_design();
    with_ctx(&db, |ctx| {
        let snapshot = read_record(ctx, entry_id).expect("the record reads");
        let first = resolve_design(ctx, entry_id, &AtomicBool::new(false)).expect("the first view resolves");
        let RecordRevision::Stamp(after_first, _) = first.revision else {
            panic!("the first view reports its stamp");
        };
        assert_ne!(
            after_first, snapshot.1,
            "the first view's material write moved the stamp"
        );
        let mut stale = Some(snapshot);
        let second = resolve_design_with(ctx, entry_id, &AtomicBool::new(false), || {
            stale.take().or_else(|| read_record(ctx, entry_id))
        })
        .expect("the sibling view is not dropped");
        assert_eq!(second.revision, first.revision);
        assert_eq!(second.material, first.material);
        assert_eq!(second.planes, first.planes);
    });
}

/// A design deleted after its record was read is read again, found gone and dropped without a
/// sentence on the summary line.
#[test]
fn a_deleted_design_leaves_no_storage_fault_on_the_summary() {
    let (db, entry_id) = library_with_unnamed_design();
    with_ctx(&db, |ctx| {
        let mut first = read_record(ctx, entry_id);
        db.lock()
            .expect("the database lock is never poisoned in a test")
            .delete_diagram_entry(entry_id)
            .expect("the design deletes");
        let resolved = resolve_design_with(ctx, entry_id, &AtomicBool::new(false), || {
            first.take().or_else(|| read_record(ctx, entry_id))
        });
        assert!(resolved.is_none());
        assert_eq!(ctx.unread_input.get(), None);
    });
}

/// The batch draws a saved design of a zoned library material with its zones, and the key it
/// stores the picture under follows them.
#[test]
fn a_saved_design_on_a_zoned_material_gets_a_zoned_thumbnail() {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    db.save_custom_material(&pleochroma_vault::db::sqlite::CustomMaterialParams {
        name: "Zoned Custom",
        refractive_index: 1.76,
        dispersion: 0.018,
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
    let zones = crate::gui::batch::test_zoning::zoned_diamond()
        .zoning
        .expect("the fixture is zoned");
    crate::gui::rough_colour::test_store::store_zones(&db, "Zoned Custom", &zones);
    let selection = MaterialSelection {
        name: Some("Zoned Custom".to_string()),
        ..MaterialSelection::none()
    };
    let snapshot = CustomMaterialSnapshot::new(1.74, 0.02, 0.0, None, "Cubic", "Isotropic");
    let text = design_file_text(selection, Some(9.0), Some(&snapshot));
    let entry_id = store_design_file(&db, "zoned.psdd", text.into_bytes());
    let db = Mutex::new(db);

    let materials = StoredMaterials::read(&db).expect("the library reads");
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        materials: &materials,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    let resolved = resolve_design(&ctx, entry_id, &AtomicBool::new(false)).expect("the design resolves");
    assert!(resolved.material.zoning.is_some());
    let RecordRevision::Stamp(_, digest) = resolved.revision else {
        panic!("the view reports its stamp");
    };
    let checked = || {
        let guard = db
            .lock()
            .expect("the database lock is never poisoned in a test");
        checked_inputs(
            &guard,
            entry_id,
            Some("Zoned Custom"),
            Some(digest),
            &ctx.machine,
        )
    };
    assert!(checked().is_ok());
    crate::gui::rough_colour::test_store::store_zone_row(
        &db.lock()
            .expect("the database lock is never poisoned in a test"),
        "Zoned Custom",
        &zones,
        true,
    );
    assert!(matches!(checked(), Err(RefusedInputs::Changed(_))));
}

/// The batch decides about physics color data as the viewport does, by the
/// material it draws: Path-Traced gets the data, Ray-Traced refuses, also for a design that
/// states a body color of its own. Fails when a body color override hides the data (the stone
/// would then be drawn Ray-Traced without it).
#[test]
fn a_recolored_glowing_material_is_traced_with_its_data_and_refused_by_ray_traced() {
    let (db, entry_id) = library_with_recolored_glowing_design();
    let materials = crate::gui::batch::stored_materials::StoredMaterials::read(&db)
        .expect("the custom materials load");
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let traced = BatchContext {
        materials: &materials,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    let resolved = resolve_design(&traced, entry_id, &AtomicBool::new(false)).expect("Path-Traced draws it");
    assert!(resolved.physics_color.is_some());
    let ray = BatchContext {
        materials: &materials,
        engine: pleochroma::renderer::engine::EngineSpec {
            engine: pleochroma::renderer::engine::RenderEngine::RayTraced,
            ..pleochroma::renderer::engine::EngineSpec::default()
        },
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    assert!(resolve_design(&ray, entry_id, &AtomicBool::new(false)).is_none());
    // Control: Ray-Traced takes a material without color data.
    let plain = MaterialSelection {
        name: Some("Quartz".to_string()),
        ..MaterialSelection::none()
    };
    let text = design_file_text(plain, Some(9.0), None);
    let plain_id = store_design_file(
        &db.lock().expect("the database lock is not poisoned"),
        "plain.psdd",
        text.into_bytes(),
    );
    assert!(resolve_design(&ray, plain_id, &AtomicBool::new(false)).is_some());
}

/// A pair rendered before the design was frosted is refused at the save. A pair rendered after it
/// is stored.
#[test]
fn a_picture_rendered_before_the_frosting_changed_is_not_stored_under_the_new_frosting() {
    use super::super::{accumulator::FinishedViews, save::save_finished_design};
    use pleochroma_vault::model::frosting::StoredTierFrosting;
    let (db, entry_id) = library_with_unnamed_design();
    with_ctx(&db, |ctx| {
        let rendered = resolve_design(ctx, entry_id, &AtomicBool::new(false)).expect("the design resolves");
        db.lock()
            .expect("the database lock is never poisoned in a test")
            .set_diagram_frosting(entry_id, &[StoredTierFrosting::whole(2)])
            .expect("the frosting stores");
        let pair = |revision| FinishedViews {
            front: Some(vec![1]),
            top: Some(vec![2]),
            revision,
        };
        assert!(
            !save_finished_design(ctx, entry_id, &pair(rendered.revision)),
            "the unfrosted picture is refused"
        );
        let again = resolve_design(ctx, entry_id, &AtomicBool::new(false)).expect("the frosted design resolves");
        assert!(
            save_finished_design(ctx, entry_id, &pair(again.revision)),
            "a picture rendered with the current inputs is stored"
        );
    });
}

/// A frosting that lands between the record read and the digest moves the stamp, so the record is
/// read again and the picture is frosted.
#[test]
fn a_frosting_change_between_the_record_and_the_digest_never_stores_the_old_picture() {
    use super::super::{accumulator::FinishedViews, save::save_finished_design};
    use pleochroma_vault::model::frosting::StoredTierFrosting;
    // A schedule file takes the stored frosting; a saved design file states its own.
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let gem = encode_gem(SYNTHETIC_GEM_TIERS, 96, "Synthetic");
    let entry_id = store_design_file(&db, "schedule.gem", gem);
    let db = Mutex::new(db);
    with_ctx(&db, |ctx| {
        let mut reads = 0;
        let resolved = resolve_design_with(ctx, entry_id, &AtomicBool::new(false), || {
            reads += 1;
            let read = read_record(ctx, entry_id);
            if reads == 1 {
                db.lock()
                    .expect("the database lock is never poisoned in a test")
                    .set_diagram_frosting(entry_id, &[StoredTierFrosting::whole(2)])
                    .expect("the frosting stores");
            }
            read
        })
        .expect("the design resolves");
        assert_eq!(reads, 2);
        assert_ne!(resolved.frosted, [] as [u32; 0]);
        let fresh = resolve_design(ctx, entry_id, &AtomicBool::new(false)).expect("it resolves");
        assert_eq!(resolved.frosted, fresh.frosted);
        assert!(save_finished_design(
            ctx,
            entry_id,
            &FinishedViews {
                front: Some(vec![1]),
                top: Some(vec![2]),
                revision: resolved.revision,
            }
        ));
    });
}

/// Of the stored inputs a picture is rendered with, only the frosting moves the revision stamp;
/// the digest sees each of them.
#[test]
fn the_other_side_inputs_leave_the_stamp_alone() {
    use crate::gui::batch::{
        frosting_scan::render_inputs_digest_with, stored_materials::stored_stamp,
    };
    use pleochroma_vault::model::{
        frosting::StoredTierFrosting,
        preview::PreviewAxis,
        surface_finish::{StoredEdgeAbrasion, StoredSurfaceFinish},
    };
    let (db, entry_id) = library_with_unnamed_design();
    with_ctx(&db, |ctx| {
        resolve_design(ctx, entry_id, &AtomicBool::new(false)).expect("the design resolves");
    });
    let db = db.lock().expect("the database lock is never poisoned in a test");
    let read = || {
        (
            db.entry_updated_at(entry_id).expect("the stamp reads"),
            render_inputs_digest_with(
                &db,
                entry_id,
                stored_stamp(&db, Some("Quartz"))
                    .expect("the stamp of the material reads")
                    .as_deref(),
                &pleochroma::optics::raytracer::surface::FacetingMachine::DEFAULT,
            )
            .expect("the inputs read"),
        )
    };
    let axis = || {
        db.set_preview_axis(
            entry_id,
            Some(PreviewAxis {
                tilt_deg: 30.0,
                azimuth_deg: 120.0,
                second_deg: None,
            }),
        )
        .expect("the axis stores");
    };
    let finish = || {
        db.set_diagram_surface_finish(
            entry_id,
            &StoredSurfaceFinish {
                tiers: vec![],
                edge: Some(StoredEdgeAbrasion {
                    width: 0.2,
                    alpha: 0.5,
                    halo_rq_nm: 100.0,
                }),
            },
        )
        .expect("the finish stores");
    };
    let inclusions = || {
        db.set_diagram_inclusion_effects(entry_id, Some("silk"))
            .expect("the choice stores");
    };
    let frosting = || {
        db.set_diagram_frosting(entry_id, &[StoredTierFrosting::whole(2)])
            .expect("the frosting stores");
    };
    let rows: [(&str, &dyn Fn(), bool); 4] = [
        ("axis", &axis, false),
        ("finish", &finish, false),
        ("inclusions", &inclusions, false),
        ("frosting", &frosting, true),
    ];
    for (label, write, moves_stamp) in rows {
        let before = read();
        write();
        let after = read();
        assert_ne!(before.1, after.1, "{label}");
        assert_eq!(before.0 != after.0, moves_stamp, "{label}");
    }
}

/// A design that really changed (reimported with other geometry) is never given a half of the old
/// pair: the stale read is refused after the retries, and a retry that reads the new record reports
/// the new revision, which the accumulator merges as conflicting with the first view's.
#[test]
fn a_reimport_between_the_views_is_rejected_not_mixed() {
    let (db, entry_id) = library_with_unnamed_design();
    with_ctx(&db, |ctx| {
        let snapshot = read_record(ctx, entry_id).expect("the record reads");
        let first = resolve_design(ctx, entry_id, &AtomicBool::new(false)).expect("the first view resolves");
        // The same id reimported.
        db.lock()
            .expect("the database lock is never poisoned in a test")
            .save_diagram_detail(
                &FacetingDiagramDetail {
                    // The index is what a design without a material is picked by.
                    refractive_index: Some("1.54".to_owned()),
                    attached_files: vec![AttachedFile {
                        name: "unnamed.psdd".to_string(),
                        url: String::new(),
                        content: design_file_text(MaterialSelection::none(), Some(8.0), None)
                            .into_bytes(),
                    }],
                    ..FacetingDiagramDetail::default()
                },
                entry_id,
            )
            .expect("the reimport saves");
        // A read that keeps returning the superseded record never resolves.
        let mut reads = 0;
        let stale = resolve_design_with(ctx, entry_id, &AtomicBool::new(false), || {
            reads += 1;
            Some(snapshot.clone())
        });
        assert!(stale.is_none(), "a superseded record is refused");
        assert_eq!(reads, MOVED_RETRIES + 1, "the retries are bounded");
        // Reading afresh resolves the new record, at a revision that differs from the first.
        let second = resolve_design(ctx, entry_id, &AtomicBool::new(false)).expect("the new record resolves");
        assert_ne!(second.revision, first.revision);
    });
}
