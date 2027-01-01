//! Exact production function, access form, and count for each threading exception.

use super::ThreadSite;

pub(super) const ON_A_WORKER: &[ThreadSite] = &[
    ThreadSite {
        path: "src/gui/batch/catalogue_material.rs",
        reason: "preview, tilt, and RI batch lanes",
        accesses: &[("fn lock(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/batch/mod.rs",
        reason: "the staleness scan thread",
        accesses: &[("fn read<", "shared.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/batch/preview/engine/resolve.rs",
        reason: "preview batch lanes",
        accesses: &[
            ("fn read_record(", "db.lock()", 1),
            ("fn captured_inputs(", "db.lock()", 1),
        ],
    },
    ThreadSite {
        path: "src/gui/batch/preview/engine/save.rs",
        reason: "preview batch lanes",
        accesses: &[("fn save_finished_design(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/batch/preview_cache.rs",
        reason: "the thumbnail decoder",
        accesses: &[("fn run_decoder(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/batch/ri_range/engine.rs",
        reason: "RI range batch lanes",
        accesses: &[
            ("fn resolve_entry(", "db.lock()", 2),
            ("fn store_range(", "db.lock()", 1),
        ],
    },
    ThreadSite {
        path: "src/gui/batch/ri_range/wiring.rs",
        reason: "the RI count and batch coordinators",
        accesses: &[("fn collect_designs(", "with_read_connection_for(", 1)],
    },
    ThreadSite {
        path: "src/gui/batch/skipped_designs.rs",
        reason: "preview, tilt, and RI batch lanes",
        accesses: &[("fn skip_geometry(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/batch/stored_materials.rs",
        reason: "batch workers",
        accesses: &[("fn read(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/batch/tilt/engine.rs",
        reason: "tilt batch lanes and the single-design worker",
        accesses: &[
            ("fn resolve_design(", "db.lock()", 2),
            ("fn note_unread_record(", "db.lock()", 1),
        ],
    },
    ThreadSite {
        path: "src/gui/batch/tilt/engine/save.rs",
        reason: "tilt batch lanes and the single-design worker",
        accesses: &[("fn save_curves_while(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/batch/tilt/engine/single.rs",
        reason: "the single-design tilt worker",
        accesses: &[("fn compute_saved_design(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/editor/cutting_mode/store.rs",
        reason: "the progress thread of cutting mode",
        accesses: &[
            ("fn load(", "db.lock()", 1),
            ("fn load_for_plan(", "db.lock()", 1),
            ("fn save(", "db.lock()", 1),
            ("fn clear(", "db.lock()", 1),
        ],
    },
    ThreadSite {
        path: "src/gui/editor/guide/build_design.rs",
        reason: "the thread that reads the guide target",
        accesses: &[("fn local_target(", "with_read_connection_for(", 1)],
    },
    ThreadSite {
        path: "src/gui/editor/native_io/autosave.rs",
        reason: "the autosave writer",
        accesses: &[("fn encode_autosave_design(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/editor/native_io/catalogue.rs",
        reason: "the native save writer",
        accesses: &[
            ("fn write(", "db.lock()", 2),
            ("fn prepare(", "db.lock()", 1),
        ],
    },
    ThreadSite {
        path: "src/gui/editor/native_io/save_helpers.rs",
        reason: "the save, export and autosave workers",
        accesses: &[
            ("fn source_stamp_for(", "db.lock()", 1),
            ("fn custom_material_snapshot_for_save(", "db.lock()", 1),
        ],
    },
    ThreadSite {
        path: "src/gui/editor/native_io/save_worker.rs",
        reason: "the save-preparation worker",
        accesses: &[("fn look_at_row(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/editor/ri_range/worker.rs",
        reason: "the editor RI range worker",
        accesses: &[("fn persist(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/library/detail/attachments.rs",
        reason: "attachment export workers",
        accesses: &[
            ("fn export_vault(", "db.lock()", 1),
            ("fn read_local_attachment(", "db.lock()", 1),
        ],
    },
    ThreadSite {
        path: "src/gui/library/detail/local_load.rs",
        reason: "the library detail loader",
        accesses: &[("fn run(", "with_read_db(", 1)],
    },
    ThreadSite {
        path: "src/gui/library/diagram_list.rs",
        reason: "the library-load thread",
        accesses: &[(
            "fn load_filter_options_and_initial_list(",
            "with_read_db(",
            1,
        )],
    },
    ThreadSite {
        path: "src/gui/library/diagram_list/filtered_set.rs",
        reason: "the filtered-set worker",
        accesses: &[("fn resolve_filtered_set_async(", "with_read_db(", 1)],
    },
    ThreadSite {
        path: "src/gui/library/local/export.rs",
        reason: "the library export reader",
        accesses: &[("fn read_full_record_then<", "with_read_db(", 1)],
    },
    ThreadSite {
        path: "src/gui/library/local/export_write.rs",
        reason: "the export check and write workers",
        accesses: &[("fn check_database(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/library/local/import/pipeline.rs",
        reason: "the import thread",
        accesses: &[("fn save_imported_design(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/library/local/import/plan.rs",
        reason: "the import planning thread",
        accesses: &[
            ("fn held_by_library(", "db.lock()", 1),
            ("fn family_of(", "db.lock()", 1),
            ("fn vault_identity(", "db.lock()", 1),
        ],
    },
    ThreadSite {
        path: "src/gui/library/read_access.rs",
        reason: "library workers through their read helper",
        accesses: &[("fn with_read_db<", "with_read_connection_for(", 1)],
    },
    ThreadSite {
        path: "src/gui/library/search/dispatch.rs",
        reason: "the library-search worker",
        accesses: &[("fn handle(", "with_read_db(", 1)],
    },
    ThreadSite {
        path: "src/gui/library/search/fetch.rs",
        reason: "the library-refresh worker",
        accesses: &[("fn fetch_list_and_choices(", "with_read_db(", 1)],
    },
    ThreadSite {
        path: "src/gui/optics/crystal_optics.rs",
        reason: "the sheet export and cutting mode workers",
        accesses: &[("fn stored_default_orientation_of(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/rough_plan/axis/material.rs",
        reason: "the material lookup, planner and stone workers",
        accesses: &[("fn resolve(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/rough_plan/counts.rs",
        reason: "the planner count worker",
        accesses: &[("fn read_counted_ids(", "with_read_connection_for(", 1)],
    },
    ThreadSite {
        path: "src/gui/rough_plan/exclusions/jobs.rs",
        reason: "the excluded-designs worker",
        accesses: &[
            ("fn read_excluded(", "with_read_connection_for(", 1),
            ("fn write_marks(", "db.lock()", 1),
        ],
    },
    ThreadSite {
        path: "src/gui/rough_plan/format.rs",
        reason: "the plan worker",
        accesses: &[("fn load_titles(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/rough_plan/inputs.rs",
        reason: "the planner material choices worker",
        accesses: &[("fn material_choices(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/rough_plan/run/mod.rs",
        reason: "the plan worker",
        accesses: &[("fn resolve_through(", "with_read_connection_for(", 1)],
    },
    ThreadSite {
        path: "src/gui/rough_plan/run/results/design_data.rs",
        reason: "the results worker",
        accesses: &[("fn load_design_data(", "with_read_connection_for(", 1)],
    },
    ThreadSite {
        path: "src/gui/rough_plan/run/scan.rs",
        reason: "the planner measuring workers",
        accesses: &[
            ("fn measure_entry(", "db.lock()", 1),
            ("fn save_measurement(", "db.lock()", 1),
            (
                "fn load_extents_and_hulls_through(",
                "with_read_connection_for(",
                1,
            ),
        ],
    },
    ThreadSite {
        path: "src/gui/rough_plan/saved/library_view.rs",
        reason: "the saved-plan open and import worker",
        accesses: &[
            ("fn titles_of(", "self.0.lock()", 1),
            ("fn extents_of(", "self.0.lock()", 1),
            ("fn ids_titled(", "self.0.lock()", 1),
            ("fn stamp(", "self.0.lock()", 1),
        ],
    },
    ThreadSite {
        path: "src/gui/rough_plan/saved/mod.rs",
        reason: "the saved-plan worker",
        accesses: &[("fn read_library<", "with_read_connection_for(", 1)],
    },
    ThreadSite {
        path: "src/gui/rough_plan/saved/open.rs",
        reason: "the saved-plan open and import worker",
        accesses: &[("fn prepare_open(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/rough_plan/saved/save.rs",
        reason: "the saved-plan preparation and commit worker",
        accesses: &[
            ("fn commit(", "db.lock()", 1),
            ("fn claim_save(", "db.lock()", 1),
        ],
    },
    ThreadSite {
        path: "src/gui/rough_plan/saved/store.rs",
        reason: "the saved-plan list, rename and delete worker",
        accesses: &[("fn with_db<", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/rough_plan/saved/transfer.rs",
        reason: "the saved-plan import worker",
        accesses: &[("fn store_text(", "db.lock()", 2)],
    },
    ThreadSite {
        path: "src/gui/rough_plan/zoning_hooks.rs",
        reason: "the hand-off worker",
        accesses: &[("fn run(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/rough_plan/view/mesh_library.rs",
        reason: "the scene, thumbnail and hand-off workers",
        accesses: &[
            ("fn drop_stale_meshes(", "db.lock()", 1),
            ("fn drop_if_changed(", "db.lock()", 1),
            ("fn load_design(", "db.lock()", 1),
        ],
    },
    ThreadSite {
        path: "src/gui/render_jobs/controller/ownership.rs",
        reason: "the render worker, or after the event loop on close",
        accesses: &[
            ("fn store_closing_state(", "db.lock()", 1),
            ("fn record_frame(", "db.lock()", 1),
            ("fn finish(", "db.lock()", 1),
        ],
    },
    ThreadSite {
        path: "src/gui/vault_desk.rs",
        reason: "the reader and writer threads of the desk",
        accesses: &[
            ("fn read<T>(&self", "with_read_connection_for(", 1),
            ("fn with_handle<", "db.lock()", 1),
        ],
    },
];

pub(super) const BEFORE_THE_FIRST_FRAME: &[ThreadSite] = &[
    ThreadSite {
        path: "src/gui/editor/trials/default_axis.rs",
        reason: "the initial trials catalogue",
        accesses: &[("fn new(", "db.lock()", 1)],
    },
    ThreadSite {
        path: "src/gui/main_window/state.rs",
        reason: "the custom materials at startup",
        accesses: &[("fn apply_custom_materials(", "db.lock()", 1)],
    },
];
