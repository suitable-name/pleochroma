//! Main-window states of the click-through passes that set model properties and press openers.
//!
//! A control that only exists after another control was pressed (an edit form, a menu, a hint
//! bar) is not enumerated by the engine unless the state's `open` function has pressed the
//! opener, so each state here reaches the page the way a user would: model flags first, then the
//! opener button. Every property set below is an `in` / `in-out` property of the generated
//! global in `ui/models/*.slint`.

use super::{
    common,
    overlay_states::{
        Base, DENY_FILTERS, DENY_JOBS, DENY_TUNE_PAIR, DENY_VIDEO, NONE, Scope, State, deny,
        edit_tab, field,
        inspector, jobs_with_rows, list_of, open_with, parameters, parameters_stone_open,
        press_and_scroll, press_until, shows, slider, state, to_mark, wait_retarget_checked,
    },
};
use crate::support::{
    HarnessApp,
    app::pump,
    reach,
    smoke::{DenyMatch, DenyRule},
    waits::WORKER,
};
use pleochroma_cut::{
    EditorModel, LibraryModel, RemoteAvailabilityItem, RemoteWorkerModel, RenderJobsModel,
    RetargetModel, TiltVideoExportModel, TrialsModel, TuneModel, VariantsModel, WorkerItem,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

const DENY_RETARGET: &[DenyRule] = &[
    deny(
        DenyMatch::Contains,
        "compare",
        "opens the Compare window, which renders both designs on the GPU",
    ),
    deny(
        DenyMatch::Contains,
        "search",
        "long job: RetargetModel.search runs the Optimize search on a worker",
    ),
];
const DENY_STALE: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "recompute",
    "long job: starts a Deep Solve or an Optimize search",
)];
/// `DENY_REMOTE` plus the Library "Remote" pill. The configured states put the endpoint in the
/// model only (the settings store keeps none, so nothing can reach the network); the pill's
/// `switch_library_source` reads the settings store and would otherwise probe the coordinator,
/// so pressing it here can only ever answer "No coordinator is set up.".
const DENY_REMOTE_CONFIGURED: &[DenyRule] = &[
    deny(
        DenyMatch::Contains,
        "save",
        "network: saving an endpoint makes later renders connect",
    ),
    deny(DenyMatch::Contains, "test", "network"),
    deny(DenyMatch::Contains, "mirror", "network"),
    deny(DenyMatch::Contains, "switch", "network"),
    deny(
        DenyMatch::Exact,
        "remote",
        "network: browsing the remote library probes the coordinator",
    ),
];
const DENY_VARIANT_PICTURES: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "compare pictures",
    "opens the Compare window, which renders both variants on the GPU",
)];

const DENY_TRIALS: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "compare",
    "opens the Compare window, which renders the trial and the design on the GPU",
)];

/// Runs the states of this file (registered by `windows_more.rs`).
pub fn dialog_states() -> Vec<State> {
    let mut states = dialog_states_first();
    states.extend(dialog_states_rest());
    states
}

/// The first half of [`dialog_states`].
fn dialog_states_first() -> Vec<State> {
    vec![
        state(
            "Performance graph, video settings open",
            Base::Design,
            Scope::Component("PerformanceGraphDialog"),
            DENY_VIDEO,
            |a| {
                let width = Control::named("Video Width in Pixels").role(AccessibleRole::Spinbox);
                to_mark(a, width, |a| video_section(a, width))
            },
        ),
        state(
            "New Design dialog, empty design with custom gear",
            Base::Design,
            Scope::Component("NewDesignDialog"),
            NONE,
            |a| {
                to_mark(a, field("Teeth on the Custom Gear"), |a| {
                    edit_tab(a);
                    let editor = a.ui().global::<EditorModel>();
                    editor.set_new_template_index(0);
                    editor.set_new_gear_index(editor.get_gear_custom_index());
                    editor.set_new_dialog_open(true);
                    pump(250);
                    Ok(())
                })
            },
        ),
        state(
            "Retarget dialog, new material",
            Base::Design,
            Scope::Component("RetargetDialog"),
            DENY_RETARGET,
            |a| {
                to_mark(a, field("Custom Refractive Index n_D"), |a| retarget(a, false))
            },
        ),
        state(
            "Retarget dialog, valid proposal",
            Base::Design,
            Scope::Component("RetargetDialog"),
            DENY_RETARGET,
            |a| {
                let apply = Control::named("Apply").inside_component("RetargetDialog");
                to_mark(a, apply, retarget_valid)
            },
        ),
        state(
            "Retarget dialog, Optimize mode",
            Base::Design,
            Scope::Component("RetargetDialog"),
            DENY_RETARGET,
            |a| {
                let search = Control::named("Search for Better Angles");
                to_mark(a, search, |a| retarget(a, true))
            },
        ),
    ]
}

/// The second half of [`dialog_states`].
fn dialog_states_rest() -> Vec<State> {
    vec![
        state(
            "Edit as Text, edited",
            Base::Design,
            Scope::Component("RawTextDialog"),
            NONE,
            |a| {
                let revert = Control::named("Revert").inside_component("RawTextDialog");
                to_mark(a, revert, |a| raw_text_edited(a, 0))
            },
        ),
        state(
            "Edit as Text, discard question",
            Base::Design,
            Scope::Component("RawTextDialog"),
            NONE,
            |a| {
                let discard = Control::named("Discard Edits");
                to_mark(a, discard, |a| raw_text_edited(a, 1))
            },
        ),
        state(
            "Edit as Text, compare menu",
            Base::Design,
            Scope::Component("RawTextDialog"),
            NONE,
            |a| {
                let saved = Control::named("Saved File on Disk");
                to_mark(a, saved, |a| raw_text_edited(a, 2))
            },
        ),
        state(
            "Edit as Text, comparison shown",
            Base::Design,
            Scope::Component("RawTextDialog"),
            NONE,
            |a| {
                let back = Control::named("Back to the Text");
                to_mark(a, back, |a| raw_text_edited(a, 3))
            },
        ),
        state(
            "Remote coordinator, configured",
            Base::Startup,
            Scope::Component("RemoteWorkerDialog"),
            DENY_REMOTE_CONFIGURED,
            |a| {
                let edit = Control::named("Edit this remote coordinator");
                to_mark(a, edit, |a| remote_configured(a, false))
            },
        ),
        state(
            "Remote coordinator, edit form",
            Base::Startup,
            Scope::Component("RemoteWorkerDialog"),
            DENY_REMOTE_CONFIGURED,
            |a| {
                to_mark(a, field("Certificate Folder"), |a| remote_configured(a, true))
            },
        ),
        state(
            "Render jobs, every row button",
            Base::Design,
            Scope::Component("RenderJobsPanel"),
            DENY_JOBS,
            |a| to_mark(a, Control::named("Pause Queue"), jobs_all_buttons),
        ),
        state(
            "Render jobs, script export with jobs",
            Base::Design,
            Scope::Component("RenderJobsPanel"),
            DENY_JOBS,
            |a| {
                let choose = Control::named("Choose Folder and Export");
                to_mark(a, choose, jobs_script_export)
            },
        ),
        state(
            "Render jobs chip",
            Base::Design,
            Scope::Window,
            DENY_JOBS,
            |a| {
                to_mark(a, Control::named("1 job"), |a| {
                    edit_tab(a);
                    let jobs = a.ui().global::<RenderJobsModel>();
                    jobs.set_chip_visible(true);
                    jobs.set_chip_text("1 job".into());
                    jobs.set_chip_progress(0.4);
                    pump(250);
                    Ok(())
                })
            },
        ),
    ]
}

/// Library states: a search typed in and an id filter active.
pub fn library_states() -> Vec<State> {
    vec![
        state(
            "Library with a search and a filter bar",
            Base::Library,
            Scope::Window,
            DENY_FILTERS,
            |a| to_mark(a, Control::named("Clear the Filter"), search_and_filter_bar),
        ),
    ]
}

/// Panels of the editor over a design with variants saved (real saves, so the row keys are real).
pub fn panel_states() -> Vec<State> {
    let mut states = panel_states_first();
    states.extend(panel_states_rest());
    states
}

/// The first half of [`panel_states`].
fn panel_states_first() -> Vec<State> {
    vec![
        state(
            "Inspector: History variants, two saved",
            Base::Edited,
            Scope::Component("EditorInspector"),
            DENY_VARIANT_PICTURES,
            |a| {
                let compare = Control::named("Compare Text");
                to_mark(a, compare, |a| variants_saved(a, 0))
            },
        ),
        state(
            "Inspector: History variants, save form",
            Base::Edited,
            Scope::Component("EditorInspector"),
            DENY_VARIANT_PICTURES,
            |a| to_mark(a, field("Variant Name"), |a| variants_saved(a, 1)),
        ),
        state(
            "Inspector: History variants, note form",
            Base::Edited,
            Scope::Component("EditorInspector"),
            DENY_VARIANT_PICTURES,
            |a| to_mark(a, field("Variant Note"), |a| variants_saved(a, 2)),
        ),
        state(
            "Inspector: History variants, text comparison",
            Base::Edited,
            Scope::Component("EditorInspector"),
            DENY_VARIANT_PICTURES,
            |a| {
                let back = Control::named("Back to Variants");
                to_mark(a, back, |a| variants_saved(a, 3))
            },
        ),
        state(
            "Inspector: History trials, two kept",
            Base::Edited,
            Scope::Component("EditorInspector"),
            DENY_TRIALS,
            |a| to_mark(a, Control::named("Compare to Current"), trials_kept),
        ),
        state(
            "Inspector: Optimize, Tune",
            Base::Design,
            Scope::Component("EditorInspector"),
            DENY_TUNE_PAIR,
            |a| {
                to_mark(a, field("Tune Angle"), |a| {
                    inspector(a, 2)?;
                    a.ui().global::<TuneModel>().set_active(true);
                    // The mini sweep runs on workers; a pause lets its first result in.
                    pump(600);
                    Ok(())
                })
            },
        ),
        state(
            "Design place, out-of-date results",
            Base::Design,
            Scope::Window,
            DENY_STALE,
            |a| {
                // The strip shows the mark, which opens the details with "Recompute".
                let marker = Control::named("Out-of-Date Deep Solve or Optimize Result");
                to_mark(a, marker, |a| {
                    edit_tab(a);
                    let editor = a.ui().global::<EditorModel>();
                    editor.set_deep_solve_stale(true);
                    editor.set_optimize_stale(true);
                    pump(250);
                    Ok(())
                })
            },
        ),
    ]
}

/// The second half of [`panel_states`].
fn panel_states_rest() -> Vec<State> {
    vec![
        state(
            "Parameters: Stone, crystal axis override",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                let tilt = slider("Crystal Axis Tilt in Degrees");
                to_mark(a, tilt, |a| {
                    // An isotropic stone has no override.
                    common::design_with_axis(a.ui(), "sapphire")?;
                    a.ui()
                        .global::<pleochroma_cut::SettingsModel>()
                        .set_c_axis_override_enabled(true);
                    // The Crystal Axis card is folded until opened.
                    parameters_stone_open(a)
                })
            },
        ),
        state(
            "Parameters: Render and Output, remote configured",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                let only = Control::named("Remote Only").inside_component("ParametersPanel");
                to_mark(a, only, |a| {
                    a.ui()
                        .global::<RemoteWorkerModel>()
                        .set_availability(RemoteAvailabilityItem {
                            configured: true,
                            reachable_render_capable: true,
                        });
                    parameters(a, 2);
                    // The Compute card starts folded.
                    press_until(a, Control::named("Compute"), "the Compute card is open", || {
                        shows(a, only)
                    })
                })
            },
        ),
        state(
            "Parameters: Lighting, environment map loaded",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                to_mark(a, Control::named("Turns with the Camera"), |a| {
                    // Clear, the Map Rotation slider and the Turns with the Camera switch show
                    // only while a map is loaded; the flag is Rust-owned, set directly.
                    let settings = a.ui().global::<pleochroma_cut::SettingsModel>();
                    settings.set_env_map_loaded(true);
                    settings.set_env_map_yaw_deg(120.0);
                    parameters(a, 1);
                    Ok(())
                })
            },
        ),
    ]
}

// ---------------------------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------------------------

/// The library with a search typed in and an import filter holding its rows. The filter bar
/// shows while the filter holds ids; the list itself exists only once the library is unfolded.
fn search_and_filter_bar(a: &HarnessApp) -> Result<(), String> {
    let library = a.ui().global::<LibraryModel>();
    let ids: Vec<i32> = library
        .get_diagram_list()
        .iter()
        .map(|row| row.id)
        .collect();
    common::require(!ids.is_empty(), "the library lists no design")?;
    library.set_recent_import_filter(list_of(ids));
    library.set_search_text("quartz".into());
    library.set_id_filter_label("Showing a harness filter.".into());
    super::states_reach::library_list_open(a)?;
    pump(400);
    Ok(())
}

/// The tilt dialog with the "Export Tilt Video" section expanded on the Custom resolution (Width
/// and Height boxes), the values chips and, with a remote configured, the Compute and Transfer
/// rows. The reach states cover the scrolled sections but configure no remote.
fn video_section(a: &HarnessApp, width: Control<'_>) -> Result<(), String> {
    edit_tab(a);
    let remote = a.ui().global::<RemoteWorkerModel>();
    remote.set_availability(RemoteAvailabilityItem {
        configured: true,
        reachable_render_capable: true,
    });
    let video = a.ui().global::<TiltVideoExportModel>();
    video.set_resolution_preset(video.invoke_custom_resolution_index());
    video.set_show_values(true);
    video.set_transfer_index(1);
    video.set_compute_target_index(2);
    a.ui()
        .global::<pleochroma_cut::TiltModel>()
        .invoke_toggle_dialog();
    pump(300);
    // The dialog is at most 720 px tall: the header of the section starts below its clip.
    let header = Control::named("Export Tilt Video");
    crate::support::driving::scroll_to(a, "PerformanceGraphDialog", header)?;
    press_and_scroll(a, header, "PerformanceGraphDialog", width)
}

/// The Retarget dialog with a proposal (a target index of refraction typed in) and the validity
/// check finished; `optimize` switches to the Optimize mode with the crown fraction free.
fn retarget(a: &HarnessApp, optimize: bool) -> Result<(), String> {
    edit_tab(a);
    let model = a.ui().global::<RetargetModel>();
    model.invoke_open();
    model.set_target_ri_override_text("2.4".into());
    model.set_crown_follows_pavilion(false);
    if optimize {
        model.set_mode_index(1);
    }
    model.invoke_proposal_changed();
    reach("the proposal has its rows", WORKER, || {
        model.get_rows().row_count() > 0
    })?;
    wait_retarget_checked(a)
}

/// The Retarget dialog on the proposal `open` builds: the design's own material as the target
/// (`target_ri_override_text` is not read), which moves no mast and is pinned as valid by
/// `a_same_material_retarget_is_valid_and_changes_no_mast`. A real index change on this template
/// (a shallow-pavilion quartz design) is refused as invalid (3), which leaves Apply dimmed. The
/// check starts after `open`'s 120 ms debounce, so the wait is for the dialog's `can_apply`.
fn retarget_valid(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    let model = a.ui().global::<RetargetModel>();
    model.invoke_open();
    pump(250);
    // The dialog's own `can_apply`: a proposal (rows, not
    // busy) whose check is finished and came out valid (2). "Invalid" (3) and "could not be
    // checked" (4) dim Apply too: an unchecked change has no candidate stone, and the engine's
    // gate refuses it.
    reach("Apply is enabled", Duration::from_secs(20), || {
        model.get_rows().row_count() > 0
            && !model.get_is_busy()
            && model.get_mode_index() == 0
            && !matches!(model.get_validity_state(), 0 | 1 | 3 | 4)
    })
    .map_err(|why| {
        format!(
            "{why}: {} row(s), validity {}, busy {}",
            model.get_rows().row_count(),
            model.get_validity_state(),
            model.get_is_busy()
        )
    })?;
    pump(300);
    Ok(())
}

/// The Edit as Text dialog with one extra line typed in. `step`: 0 the edited page, 1 with the
/// discard question, 2 with the Compare With... menu open, 3 with a comparison showing.
fn raw_text_edited(a: &HarnessApp, step: u8) -> Result<(), String> {
    use pleochroma_cut::RawTextModel;
    edit_tab(a);
    // The comparison of step 3 needs a saved file.
    if step == 3 {
        common::save_design(a.ui(), "harness_text_compare.psdd")?;
    }
    let raw = a.ui().global::<RawTextModel>();
    raw.invoke_open();
    reach("the text is shown", Duration::from_secs(8), || {
        !raw.get_busy() && !raw.get_text().is_empty()
    })
    .map_err(|why| format!("{why}: {}", raw.get_load_error()))?;
    // A substantive line: a trailing line break alone is the same lines under `same_lines`, so
    // the text would not differ and the dialog would have nothing to lose.
    let edited = format!("{}\nthis line was typed by the harness\n", raw.get_text());
    raw.set_text(edited.as_str().into());
    raw.invoke_text_edited(edited.as_str().into());
    reach(
        "the edit marks the text as different",
        Duration::from_secs(5),
        || raw.get_text_differs(),
    )?;
    pump(200);
    match step {
        1 => raw.set_confirm_discard(true),
        2 => open_with(a, Control::named("Compare With..."), "Saved File on Disk")?,
        3 => compare_with_saved_file(a)?,
        _ => {}
    }
    pump(250);
    Ok(())
}

/// The comparison of the typed text with the saved file, waited for until it shows its rows.
fn compare_with_saved_file(a: &HarnessApp) -> Result<(), String> {
    use pleochroma_cut::RawTextModel;
    let raw = a.ui().global::<RawTextModel>();
    open_with(a, Control::named("Compare With..."), "Saved File on Disk")?;
    press_until(
        a,
        Control::named("Saved File on Disk"),
        "the comparison shows its rows",
        || raw.get_compare_open() && !raw.get_compare_busy() && raw.get_diff_rows().row_count() > 0,
    )
}

/// The Remote coordinator dialog with an endpoint saved in the model (no network is touched:
/// only the Test, Save, Mirror and Switch buttons would, and they are denied); `edit` presses the
/// pencil so the form (name, address, certificates, enrollment, transfer) is showing.
fn remote_configured(a: &HarnessApp, edit: bool) -> Result<(), String> {
    let remote = a.ui().global::<RemoteWorkerModel>();
    remote.invoke_open_dialog();
    pump(150);
    remote.set_endpoint(WorkerItem {
        name: "Harness coordinator".into(),
        address: "127.0.0.1:9".into(),
        cert_dir: "".into(),
        transfer_mode_index: 0,
        cadence_ms: 500,
        preview_scale_index: 3,
        preview_scale_percent: 50,
        export_transfer_index: 0,
    });
    remote.set_endpoint_name("Harness coordinator".into());
    remote.set_configured(true);
    remote.set_availability(RemoteAvailabilityItem {
        configured: true,
        reachable_render_capable: true,
    });
    pump(250);
    if edit {
        // Browse... opens a folder dialog: answer it with a cancel.
        harness_support::queue_picker_cancel();
        harness_support::queue_picker_cancel();
        press_until(
            a,
            Control::named("Edit this remote coordinator"),
            "the edit form is open",
            || shows(a, field("Certificate Folder")),
        )?;
        pump(250);
    }
    Ok(())
}

/// The row buttons come from separate paused, cancelled and actively rendering stills.
fn jobs_all_buttons(app: &HarnessApp) -> Result<(), String> {
    crate::scenarios::render_queue::use_cpu_for_queue_fixture(app.ui());
    harness_support::let_render_jobs_go();
    jobs_with_rows(app)?;
    let jobs = app.ui().global::<RenderJobsModel>();
    let rows = jobs.get_rows();
    let first = rows.row_data(0).ok_or("no first queued still")?.id;
    let second = rows.row_data(1).ok_or("no second queued still")?.id;
    let job = |id| jobs.get_rows().iter().find(|row| row.id == id);
    jobs.invoke_pause_job(first);
    reach("the first still offers Resume", WORKER, || {
        job(first).is_some_and(|row| row.state_word == "paused" && row.primary_action == 2)
    })?;
    jobs.invoke_cancel_job(second);
    reach("the second still offers Restart", WORKER, || {
        job(second).is_some_and(|row| row.state_word == "cancelled" && row.primary_action == 4)
    })?;

    jobs.invoke_add_still_jobs(16, 16, 4096, 0, 0, 4);
    let third = || jobs.get_rows().iter().find(|row| row.id != first && row.id != second);
    reach("the small third still waits in the restored queue", WORKER, || {
        jobs.get_rows().row_count() == 3
            && third().is_some_and(|row| row.state_word == "queued")
            && jobs.get_can_start_queue()
    })?;
    let id = third().ok_or("the queued third still disappeared")?.id;
    let hold = harness_support::hold_render_jobs();
    let start = Control::named("Start Queue").inside_component("RenderJobsPanel");
    let started = press_until(app, start, "the third still is held after real progress", || {
        jobs.get_queue_running() && jobs.get_job_running()
            && job(id).is_some_and(|row| {
                row.state_word == "running" && row.show_cancel && row.progress > 0.0 && row.progress < 1.0
            })
    });
    if let Err(why) = started {
        jobs.invoke_pause_queue();
        drop(hold);
        reach("the setup render stops", WORKER, || !jobs.get_job_running() && !jobs.get_queue_running())?;
        return Err(why);
    }
    // A real Pause or Cancel ends the hold on the worker. Shutdown does the same on restore.
    hold.for_scenario();
    Ok(())
}

/// The script-export page of the jobs panel with jobs to export; the folder dialog is answered
/// with a folder of the profile's working directory.
fn jobs_script_export(a: &HarnessApp) -> Result<(), String> {
    jobs_with_rows(a)?;
    let jobs = a.ui().global::<RenderJobsModel>();
    jobs.set_script_open(true);
    jobs.set_script_job_count(2);
    let dir = std::env::current_dir()
        .map_err(|error| format!("cannot find the working directory: {error}"))?
        .join("harness_script_exports");
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot make {}: {error}", dir.display()))?;
    harness_support::queue_picker_path(dir.clone());
    harness_support::queue_picker_path(dir);
    pump(250);
    Ok(())
}

/// The History tab on the Trials page with two trials kept (a small edit between them) and the
/// first one selected, so the buttons under the table are enabled.
fn trials_kept(a: &HarnessApp) -> Result<(), String> {
    inspector(a, 4)?;
    a.ui().global::<VariantsModel>().set_view(2);
    pump(300);
    let trials = a.ui().global::<TrialsModel>();
    for wanted in 1..=2_usize {
        trials.invoke_keep_trial();
        reach(
            &format!("trial {wanted} is kept"),
            Duration::from_secs(10),
            || trials.get_rows().row_count() >= wanted,
        )?;
        pump(250);
        if wanted == 1 {
            common::require(
                super::super::dialogs::nudge_first_tier(a.ui()),
                "tier 0 could not be edited",
            )?;
            pump(300);
        }
    }
    let first = trials.get_rows().row_data(0).ok_or("no trial was kept")?;
    trials.invoke_select(first.number);
    pump(300);
    Ok(())
}

/// The History tab on the variants page with variants saved through the form (real saves: two
/// for steps 0 and 3, one for the form steps).
/// `step`: 0 the list, 1 the save form open, 2 the note form of the newest variant, 3 the text
/// comparison of the newest against the older one.
pub(super) fn variants_saved(a: &HarnessApp, step: u8) -> Result<(), String> {
    inspector(a, 4)?;
    let variants = a.ui().global::<VariantsModel>();
    variants.set_view(1);
    pump(300);
    // A save takes about two seconds, so only the steps that show two variants save two.
    let saves = if matches!(step, 0 | 3) { 2 } else { 1 };
    for (index, name) in ["Harness A", "Harness B"]
        .into_iter()
        .take(saves)
        .enumerate()
    {
        variants.invoke_begin_save(-1);
        pump(150);
        variants.set_form_name(name.into());
        variants.invoke_submit_form();
        let wanted = index + 1;
        reach(
            &format!("variant {wanted} is saved"),
            Duration::from_secs(10),
            || variants.get_rows().row_count() >= wanted,
        )?;
        pump(250);
    }
    match step {
        1 => variants.invoke_begin_save(-1),
        2 => {
            let row = variants.get_rows().row_data(0).ok_or("no variant was saved")?;
            variants.invoke_begin_note(row.key);
        }
        3 => {
            variants.invoke_compare_text();
            reach(
                "the comparison of the variants is open",
                Duration::from_secs(10),
                || variants.get_diff_open() && !variants.get_diff_busy(),
            )?;
        }
        _ => {}
    }
    pump(300);
    Ok(())
}
