//! The once-per-session library scan for designs whose previews are missing or stale (see
//! `gui::batch::preview`).

use crate::{
    MainWindow,
    gui::{
        batch::{
            ScanDb,
            frosting_scan::{Unread, read_or_say},
            regenerate_all::{Counted, OfferScope, count_scope},
            stored_materials::StoredMaterials,
        },
        thread_start::{refusal_sentence, start_or_tell},
    },
};
use pleochroma::optics::raytracer::surface::FacetingMachine;
use pleochroma_vault::db::sqlite::Database;
use slint::Weak;
use std::{collections::HashSet, sync::Mutex};
#[cfg(test)]
use std::sync::PoisonError;

/// The pictures a scan compares the stored ones with.
#[derive(Debug, Clone, Copy)]
pub(super) struct WantedPictures {
    size: u32,
    spp: u32,
    engine: pleochroma::renderer::engine::EngineSpec,
    machine: FacetingMachine,
}

impl WantedPictures {
    /// The pictures `settings` asks for.
    pub(super) fn of(settings: &crate::settings::model::AppSettings) -> Self {
        Self {
            size: settings.preview_size,
            spp: settings.preview_spp,
            engine: super::wiring::thumbnail_engine(settings),
            machine: settings.faceting_machine.to_machine(),
        }
    }
}

/// The Path-Traced scan of a test's library.
#[cfg(test)]
pub(super) fn scan_missing_preview_ids(
    db: &Mutex<Database>,
    preview_size: u32,
    preview_spp: u32,
) -> Vec<i64> {
    scan_missing_preview_ids_for_engine(
        db,
        preview_size,
        preview_spp,
        pleochroma::renderer::engine::EngineSpec::default(),
    )
}

/// The text a scan compares a design with when the library does not know the overrides of its
/// own file yet: no stored fingerprint is this text, so the design is listed.
const UNKNOWN_OVERRIDE_FINGERPRINT: &str = "design-override-unknown";

/// [`scan_missing_preview_ids_with`] behind the shared lock, for tests whose database is a
/// temp file or `:memory:`.
#[cfg(test)]
fn scan_missing_preview_ids_for_engine(
    db: &Mutex<Database>,
    preview_size: u32,
    preview_spp: u32,
    engine: pleochroma::renderer::engine::EngineSpec,
) -> Vec<i64> {
    let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
    let wanted = WantedPictures {
        size: preview_size,
        spp: preview_spp,
        engine,
        machine: FacetingMachine::DEFAULT,
    };
    scan_missing_preview_ids_with(&guard, &wanted).expect("the library reads")
}

/// Every entry id whose cached preview is missing, read from `db`, which the caller has in hand.
///
/// A design counts as missing when either view (front or top) is absent, or when its picture was
/// rendered with other parameters than the `wanted` ones (size and samples feed
/// the fingerprint). The check is one blob-free `LEFT JOIN` query
/// (`Database::entry_ids_missing_previews_with`); reading the cached PNGs per row instead took
/// seconds and hundreds of MB over the catalogue. Intended to run off the UI thread (see
/// [`spawn_missing_preview_scan`]); this function spawns no thread.
///
/// The fingerprint is built from the row's persisted material state (name, stone size and
/// source: `FingerprintMaterial::from_state`), never from a design file, which the scan does
/// not open. A design whose file names a material or a size therefore counts as missing until
/// a batch has resolved it and persisted that state (`gui::batch::catalogue_material`).
fn scan_missing_preview_ids_with(
    db: &Database,
    wanted: &WantedPictures,
) -> Result<Vec<i64>, Unread> {
    let WantedPictures {
        size: preview_size,
        spp: preview_spp,
        engine,
        machine,
    } = *wanted;
    // A frosted design's picture is stored under a fingerprint naming its frosting, which the
    // vault's scan cannot see per row: `frosting_scan` judges each design by its own.
    // A patterned material's picture names its zones too: read once for every row.
    let mut unread = Unread::default();
    let materials = unread.take(StoredMaterials::read_from(db).map_err(|e| format!("{e:#}")));

    // Designs the Ray-Traced renderer refuses (`engine::ray::refuses`) are not listed: a batch
    // could not draw them. They return when the renderer or the material changes.
    let mut refused = HashSet::new();
    if engine.is_ray() {
        for name in materials.names_with_physics_color() {
            refused.extend(unread.take(db.entry_ids_previewed_in(name).map_err(|e| {
                format!("the designs previewed in '{name}' could not be read: {e:#}")
            })));
        }
    }

    // ... and a design's stored surface finish and abraded edge (the vault's side tables),
    // with the faceting machine the scratches are drawn for.
    let mut ids = crate::gui::batch::frosting_scan::outdated_ids_with_effects(
        db,
        &materials,
        unread,
        Some(&machine),
        |state, frosting, design_axis, effects, design_override| {
            // A design whose overrides the library does not know yet (an old row) has no key
            // its picture could carry: it is listed until a render has settled the row.
            let Some(design_override) = design_override else {
                return UNKNOWN_OVERRIDE_FINGERPRINT.to_owned();
            };
            crate::bridge::preview_render::cache_fingerprint(
                if engine.is_ray() {
                    crate::bridge::preview_render::CacheKind::RayPreview {
                        size: preview_size,
                        taps: engine.ray.sanitized().aa_taps,
                        fire: engine.ray.fire,
                        max_bounces: super::engine::PREVIEW_MAX_BOUNCES,
                    }
                } else {
                    crate::bridge::preview_render::CacheKind::Preview {
                        size: preview_size,
                        spp: preview_spp,
                        max_bounces: super::engine::PREVIEW_MAX_BOUNCES,
                    }
                },
                crate::bridge::preview_render::FingerprintMaterial::from_state(state)
                    .with_frosting(frosting)
                    .with_axis(design_axis)
                    .with_optics(materials.stamp(state.name.as_deref()))
                    .with_effects(effects)
                    .with_design_override(design_override),
            )
        },
        |db, fingerprint| db.entry_ids_missing_previews_with(fingerprint),
    )?;
    ids.retain(|id| !refused.contains(id));
    Ok(ids)
}

/// Shows what a scan came to: the designs to `on_result`, or why it listed none. Never both.
fn land_scan(
    ui: &MainWindow,
    found: Result<Counted, Unread>,
    generation: Option<u64>,
    on_result: impl FnOnce(&MainWindow, Counted),
) {
    match found {
        Ok(counted) => on_result(ui, counted),
        Err(unread) => {
            super::wiring::show_scan_error(ui, &unread.summary_line("previews"), generation);
        }
    }
}

/// Lists `scope` and runs the scan on a thread of its own, and hands what it counted to
/// `on_result` on the window thread.
/// Used by the start-up offer, the count of a regeneration and the new count after a quality
/// change.
pub(super) fn spawn_missing_preview_scan(
    ui_weak: Weak<MainWindow>,
    db: std::sync::Arc<Mutex<Database>>,
    wanted: WantedPictures,
    scope: OfferScope,
    // The scope generation of a regenerate dialog's count (`None`: the startup scan), so an error
    // of a scan a newer dialog overtook is not shown (`wiring::show_scan_error`).
    generation: Option<u64>,
    on_result: impl FnOnce(&MainWindow, Counted) + Send + 'static,
) {
    // Only the startup scan (`generation == None`) is observed; the token begins here, where the
    // scan is spawned, and ends when its result is delivered.
    #[cfg(feature = "ui-harness")]
    let pending = generation
        .is_none()
        .then(crate::harness_support::begin_startup_preview_scan);
    // The thread reads a file-backed library through its own read-only connection and takes
    // no strong reference to the window's shared handle (see `ScanDb`): a scan still running
    // when its window is let go must not keep the library open.
    let scan_db = ScanDb::of(&db);
    drop(db);
    #[cfg(feature = "ui-harness")]
    let pending_refused = pending.clone();
    let refused = move |ui: &MainWindow, error: &std::io::Error| {
        let line = refusal_sentence("The previews could not be counted", error);
        super::wiring::show_scan_error(ui, &line, generation);
        #[cfg(feature = "ui-harness")]
        if let Some(pending) = pending_refused {
            pending.store(false, std::sync::atomic::Ordering::Release);
        }
    };
    start_or_tell("preview-scan", &ui_weak.clone(), refused, move || {
        // A scan that could not read everything lists nothing: the batch's summary line says why
        // instead of an empty list that looks like "all previews are current".
        let found = read_or_say(&scan_db, |db| {
            count_scope(db, &scope, |db| scan_missing_preview_ids_with(db, &wanted))
        });
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            land_scan(&ui, found, generation, on_result);
            #[cfg(feature = "ui-harness")]
            if let Some(pending) = pending {
                pending.store(false, std::sync::atomic::Ordering::Release);
            }
        });
    });
}

#[cfg(test)]
mod bands_tests;

#[cfg(test)]
mod override_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bridge::preview_render::{CacheKind, FingerprintMaterial, cache_fingerprint},
        gui::batch::{
            preview::engine::{
                BatchContext, PREVIEW_MAX_BOUNCES, preview_fingerprint, resolve_design,
            },
            stored_materials::StoredMaterials,
            test_records::{
                ASC_TEXT, design_file_text, library_with_recolored_glowing_design, save_glow_ruby,
                store_design_file, store_recolored_glowing_design, store_titled_design_file,
            },
        },
    };
    use pleochroma::{optics::materials::GemMaterial, render_setup};
    use pleochroma_vault::model::{detail::FacetingDiagramDetail, file::AttachedFile};
    use pleochroma_cut_core::material::MaterialSelection;
    use pleochroma_vault::model::preview::{PreviewMaterialSource, PreviewMaterialState};
    use std::{collections::BTreeSet, sync::atomic::AtomicBool};

    const SIZE: u32 = 160;
    const SPP: u32 = 4;

    /// A design whose file names Sapphire at a 9 mm girdle width.
    fn sapphire_design(db: &Mutex<Database>) -> i64 {
        let selection = MaterialSelection {
            name: Some("Sapphire".to_string()),
            ..MaterialSelection::none()
        };
        let text = design_file_text(selection, Some(9.0), None);
        let guard = db.lock().expect("the database lock is not poisoned");
        store_design_file(&guard, "sapphire.psdd", text.into_bytes())
    }

    #[test]
    fn a_design_that_cannot_be_rebuilt_is_not_offered_again_until_its_file_changes() {
        let broken_library = || {
            let db = Database::new(Some(":memory:")).expect("in-memory database opens");
            let id = store_titled_design_file(
                &db,
                "Broken",
                "broken.asc",
                b"not a schedule".to_vec(),
            );
            (Mutex::new(db), id)
        };
        let (db, entry_id) = broken_library();
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext::for_tests(&db, &angle_table_entries);
        assert!(resolve_design(&ctx, entry_id, &AtomicBool::new(false)).is_none());
        assert_eq!(scan_missing_preview_ids(&db, SIZE, SPP), Vec::<i64>::new());

        {
            let guard = db.lock().expect("the database lock is not poisoned");
            let detail = FacetingDiagramDetail {
                refractive_index: Some("1.54".to_string()),
                attached_files: vec![AttachedFile {
                    name: "broken.asc".to_string(),
                    url: String::new(),
                    content: ASC_TEXT.as_bytes().to_vec(),
                }],
                ..FacetingDiagramDetail::default()
            };
            guard
                .save_diagram_detail(&detail, entry_id)
                .expect("the new file saves");
            guard
                .delete_preview_images(entry_id)
                .expect("the preview row goes");
        }
        assert_eq!(scan_missing_preview_ids(&db, SIZE, SPP), vec![entry_id]);

        let (db, entry_id) = broken_library();
        {
            let guard = db.lock().expect("the database lock is not poisoned");
            let stamp = guard.entry_updated_at(entry_id).expect("the stamp reads");
            let marked = guard
                .mark_preview_fingerprint(
                    entry_id,
                    "unusable-geometry;tracer=another-build",
                    stamp,
                )
                .expect("the mark is written");
            drop(guard);
            assert!(marked);
        }
        assert_eq!(scan_missing_preview_ids(&db, SIZE, SPP), vec![entry_id]);
    }

    #[test]
    fn a_failed_scan_is_told_and_a_good_one_lands() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            let got = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let sink = std::rc::Rc::clone(&got);
            let listed = Counted {
                all: vec![3, 9],
                missing: vec![9],
            };
            land_scan(&ui, Ok(listed), None, move |_, counted| {
                *sink.borrow_mut() = counted.all;
            });
            assert_eq!(*got.borrow(), [3, 9]);
            assert_eq!(ui.get_toast_message().as_str(), "");

            land_scan(
                &ui,
                Err(Unread::of("the frosting could not be read")),
                None,
                |_, _| panic!("nothing was listed"),
            );
            assert_eq!(
                ui.get_toast_message().as_str(),
                "The library scan for previews could not read everything and listed nothing: \
                 the frosting could not be read."
            );
        });
    }

    /// Stores a front/top pair for `entry_id` under `fingerprint`, at the entry's current stamp.
    fn store_pair(db: &Mutex<Database>, entry_id: i64, fingerprint: &str) -> bool {
        let guard = db.lock().expect("the database lock is not poisoned");
        let updated_at = guard.entry_updated_at(entry_id).expect("the stamp reads");
        guard
            .save_preview_images(
                entry_id,
                Some(b"front".as_slice()),
                Some(b"top".as_slice()),
                1,
                fingerprint,
                updated_at,
            )
            .expect("the images save")
    }

    /// What a finished batch's save settles before it keys a picture: the overrides hash of the
    /// design's own file, stored in the library row (a test design is stored without extras, so
    /// its row is unknown until then).
    pub(super) fn settled_override(db: &Mutex<Database>, entry_id: i64) -> u64 {
        db.lock()
            .expect("the database lock is not poisoned")
            .ensure_material_override_hash(entry_id)
            .expect("the overrides settle")
    }

    /// A design whose file names a material and a girdle width is resolved in them, its previews
    /// are stored under a fingerprint that names them, and the scan then finds it current. A
    /// fingerprint that names only the material's name reads as stale.
    #[test]
    fn a_design_files_material_and_size_are_part_of_the_stored_fingerprint() {
        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        let entry_id = sapphire_design(&db);
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            preview_size: SIZE,
            preview_spp: SPP,
            ..BatchContext::for_tests(&db, &angle_table_entries)
        };

        let resolved = resolve_design(&ctx, entry_id, &AtomicBool::new(false)).expect("the design resolves");
        assert_eq!(
            resolved.material,
            render_setup::material_for_stone(
                GemMaterial::by_name("Sapphire").expect("a built-in"),
                9.0,
                &resolved.planes
            ),
            "drawn in the file's own material at the file's own size"
        );
        let state = db
            .lock()
            .expect("the database lock is not poisoned")
            .get_preview_material_state(entry_id)
            .expect("the state reads");
        assert_eq!(
            state,
            PreviewMaterialState {
                name: Some("Sapphire".to_string()),
                girdle_mm: Some(9.0),
                source: PreviewMaterialSource::DesignFile,
            }
        );
        assert_eq!(scan_missing_preview_ids(&db, SIZE, SPP), vec![entry_id]);

        // Stored the way a finished batch stores them (which settles the overrides of the
        // design's own file first): current.
        let design_override = settled_override(&db, entry_id);
        assert!(store_pair(
            &db,
            entry_id,
            &preview_fingerprint(
                &ctx,
                &state,
                &crate::gui::batch::frosting_scan::RenderInputs::default(),
                design_override,
            )
        ));
        assert_eq!(scan_missing_preview_ids(&db, SIZE, SPP), Vec::<i64>::new());

        // Stored with the name alone in the fingerprint, so the scan lists it again.
        let legacy = cache_fingerprint(
            CacheKind::Preview {
                size: SIZE,
                spp: SPP,
                max_bounces: PREVIEW_MAX_BOUNCES,
            },
            FingerprintMaterial::picked(Some("Sapphire")),
        );
        assert!(store_pair(&db, entry_id, &legacy));
        assert_eq!(scan_missing_preview_ids(&db, SIZE, SPP), vec![entry_id]);
    }

    #[test]
    fn a_design_ray_traced_cannot_draw_is_not_offered_again() {
        let ray = pleochroma::renderer::engine::EngineSpec {
            engine: pleochroma::renderer::engine::RenderEngine::RayTraced,
            ..Default::default()
        };
        let (db, id) = library_with_recolored_glowing_design();
        let materials = StoredMaterials::read(&db).expect("the library reads");
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            materials: &materials,
            engine: ray,
            ..BatchContext::for_tests(&db, &angle_table_entries)
        };
        let scan = |engine| scan_missing_preview_ids_for_engine(&db, SIZE, SPP, engine);
        assert_eq!(scan(ray), [id], "the material was never resolved");
        assert!(resolve_design(&ctx, id, &AtomicBool::new(false)).is_none());
        assert_eq!(scan(ray), [] as [i64; 0]);
        assert_eq!(scan(pleochroma::renderer::engine::EngineSpec::default()), [id]);
        save_glow_ruby(&db.lock().expect("the database lock is not poisoned"), None);
        assert_eq!(scan(ray), [id], "without the data Ray-Traced draws it");

        let directory = tempfile::tempdir().expect("a temporary folder");
        let path = directory.path().join("vault.sqlite");
        let file = Database::new(Some(path.to_str().expect("a UTF-8 path"))).expect("opens");
        store_recolored_glowing_design(&file);
        let second = rusqlite::Connection::open(&path).expect("a second connection opens");
        pleochroma_vault::db::sqlite::register_sql_functions(&second).expect("the functions");
        second
            .execute_batch(
                "ALTER TABLE diagram_previews RENAME COLUMN preview_material_source TO gone;",
            )
            .expect("the column is renamed");
        let wanted = WantedPictures {
            size: SIZE,
            spp: SPP,
            engine: ray,
            machine: FacetingMachine::DEFAULT,
        };
        let error = scan_missing_preview_ids_with(&file, &wanted)
            .expect_err("a failed read lists nothing");
        let line = error.summary_line("previews");
        assert!(
            line.contains("the designs previewed in 'Glow Ruby' could not be read"),
            "{line}"
        );
    }

    /// The drawing, the key and the scan take the faceting machine they are given.
    #[test]
    fn a_picture_is_stored_under_the_machine_it_was_drawn_with() {
        use crate::gui::batch::frosting_scan::RenderInputs;
        use pleochroma_vault::model::surface_finish::{
            StoredSurfaceFinish, StoredSurfaceGrade, StoredTierSurface,
        };
        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        let entry_id = sapphire_design(&db);
        let finish = StoredSurfaceFinish {
            tiers: vec![StoredTierSurface {
                tier: 0,
                grade: StoredSurfaceGrade {
                    surface: Some("Commercial".to_string()),
                    ..Default::default()
                },
                facets: Vec::new(),
            }],
            edge: None,
        };
        db.lock()
            .expect("the database lock is not poisoned")
            .set_diagram_surface_finish(entry_id, &finish)
            .expect("the finish stores");
        let turned = FacetingMachine {
            arm_offset_deg: 12.0,
            ..FacetingMachine::DEFAULT
        };
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            preview_size: SIZE,
            preview_spp: SPP,
            machine: turned,
            ..BatchContext::for_tests(&db, &angle_table_entries)
        };
        resolve_design(&ctx, entry_id, &AtomicBool::new(false)).expect("the design resolves");
        let design_override = settled_override(&db, entry_id);
        let (state, inputs) = {
            let guard = db.lock().expect("the database lock is not poisoned");
            let state = guard
                .get_preview_material_state(entry_id)
                .expect("the state reads");
            let inputs = RenderInputs::read(&guard, entry_id, Some("Sapphire"), &ctx.machine)
                .expect("the inputs read");
            drop(guard);
            (state, inputs)
        };
        let key = preview_fingerprint(&ctx, &state, &inputs, design_override);
        assert!(store_pair(&db, entry_id, &key));

        let scan = |machine| {
            let wanted = WantedPictures {
                size: SIZE,
                spp: SPP,
                engine: pleochroma::renderer::engine::EngineSpec::default(),
                machine,
            };
            let guard = db.lock().expect("the database lock is not poisoned");
            scan_missing_preview_ids_with(&guard, &wanted).expect("the library reads")
        };
        assert_eq!(scan(turned), Vec::<i64>::new());
        assert_eq!(scan(FacetingMachine::DEFAULT), vec![entry_id]);
    }

    /// The Ray-Traced and draft pictures are stored under their own fingerprints: the scan of the
    /// ray engine finds a design current only under its ray fingerprint, and a draft is not one.
    #[test]
    fn ray_pictures_are_stored_under_their_own_fingerprints() {
        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        let entry_id = sapphire_design(&db);
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            preview_size: SIZE,
            preview_spp: SPP,
            ..BatchContext::for_tests(&db, &angle_table_entries)
        };
        resolve_design(&ctx, entry_id, &AtomicBool::new(false)).expect("the design resolves");
        let state = db
            .lock()
            .expect("the database lock is not poisoned")
            .get_preview_material_state(entry_id)
            .expect("the state reads");
        settled_override(&db, entry_id);
        let store = |fingerprint: &str| store_pair(&db, entry_id, fingerprint);

        let ray = pleochroma::renderer::engine::EngineSpec {
            engine: pleochroma::renderer::engine::RenderEngine::RayTraced,
            ..Default::default()
        };
        assert_eq!(
            scan_missing_preview_ids_for_engine(&db, SIZE, SPP, ray),
            vec![entry_id]
        );
        let ray_key = |max_bounces| {
            cache_fingerprint(
                CacheKind::RayPreview {
                    size: SIZE,
                    taps: 8,
                    fire: true,
                    max_bounces,
                },
                FingerprintMaterial::from_state(&state),
            )
        };
        assert!(store(&ray_key(PREVIEW_MAX_BOUNCES)));
        assert_eq!(
            scan_missing_preview_ids_for_engine(&db, SIZE, SPP, ray),
            [] as [i64; 0]
        );
        assert!(store(&ray_key(PREVIEW_MAX_BOUNCES - 1)));
        assert_eq!(
            scan_missing_preview_ids_for_engine(&db, SIZE, SPP, ray),
            vec![entry_id],
            "a picture of another bounce cap is not current"
        );
        assert_eq!(scan_missing_preview_ids(&db, SIZE, SPP), vec![entry_id]);
        let draft = cache_fingerprint(
            CacheKind::RayDraft {
                size: SIZE,
                taps: 8,
                fire: true,
                max_bounces: PREVIEW_MAX_BOUNCES,
            },
            FingerprintMaterial::from_state(&state),
        );
        assert!(store(&draft));
        assert_eq!(
            scan_missing_preview_ids_for_engine(&db, SIZE, SPP, ray),
            vec![entry_id]
        );
    }
}
