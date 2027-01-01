//! Rows of the library's actions and of the actions that need a configured remote.

use super::{
    super::{
        Piece, Scenario,
        design_helpers::text_field,
        remote_tick_settings::offline_coordinator,
        still_export::{
            expect_small_pngs, press_start, small_still_cpu_seed, ticked_lightings, ticked_map_lighting,
        },
    },
    CAUSE, Row, STEP_BOUND, read_messages, run_row, saved_template, select_saved_row, step_pieces,
    toast_says,
};
use crate::support::{Ctx, app::pump, driving};
use pleochroma_cut::{
    BatchModel, DiagramDetailData, EditorModel, ExportModel, LibraryModel, MainWindow,
    RemoteWorkerModel, ViewportModel, harness_effects::judges::retries, harness_support,
};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model};
use std::{cell::Cell, fs, path::PathBuf, time::Duration};

/// How long an export is waited for.
const EXPORT_BOUND: Duration = Duration::from_secs(120);

/// A title no design has.
const NOWHERE: &str = "no design has this title";

/// The scenarios of this file.
pub(super) fn pieces() -> Vec<Piece> {
    let mut all = step_pieces(
        "a_refused_library_thread_fails_only_its_action",
        library_template,
        &[
            ("detail_load", detail_load),
            ("search", search),
            ("load", load),
            ("imports", imports),
            ("design_load", design_load),
            ("preview_count", preview_count),
            ("tilt_count", tilt_count),
            ("filtered_set", filtered_set),
            ("remote_request", remote_request),
            ("map_check", map_check),
            ("measurement", measurement),
        ],
    );
    for piece in &mut all {
        if matches!(piece.name.rsplit_once(':'), Some((_, "map_check" | "measurement"))) {
            piece.seed = small_still_cpu_seed;
        }
    }
    all.push(Piece::from(Scenario {
        name: "a_refused_remote_action_thread_fails_only_its_action",
        seed: offline_coordinator,
        run: a_refused_remote_action_thread_fails_only_its_action,
    }));
    all
}

/// The open design saved to the library. No row is clicked: the first load of a row's details
/// starts a worker that stays.
fn library_template(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    saved_template(ctx, "refused-library")
}

/// Copies of the saved design's `.asc` export, each under its own file name and title.
fn import_files(ctx: &mut Ctx<'_>, ui: &MainWindow, count: usize) -> Option<Vec<PathBuf>> {
    let first = ctx.scratch_file("refused-import/source.asc");
    fs::create_dir_all(first.parent()?).ok()?;
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(first.clone());
    ui.global::<EditorModel>().invoke_export_asc();
    if !ctx.wait_for("the file to import is written", EXPORT_BOUND, || {
        first.exists()
    }) {
        return None;
    }
    pump(500);
    let text = fs::read_to_string(&first).ok()?;
    (0..count)
        .map(|n| {
            let copy = first.with_file_name(format!("import-{n}.asc"));
            fs::write(&copy, format!("{text}H copy {n}\n")).ok()?;
            Some(copy)
        })
        .collect()
}

/// The search typed into the search box.
fn search(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let library = ui.global::<LibraryModel>();
    if let Err(why) = driving::focus_field(ctx.app, text_field("Search the Library")) {
        return ctx.expect(false, "search-box", why);
    }
    let row = Row {
        thread: "library-search",
        // The worker stays after its first search: without one, the search has to start it.
        start: &|| {
            harness_support::retire_library_search_worker();
            // A failed key leaves a wrong text, and the row then times out with its own finding.
            let _ = uiprobe::view::press(ui.window(), "Ctrl+A");
            driving::type_text(ui.window(), NOWHERE);
        },
        told: &|| {
            let status = library.get_list_status();
            retries::is_refusal(&status, "Could not search the library")
        },
        free: &|| !library.get_is_busy(),
        again: &|| {
            retries::nothing_found(
                &library.get_list_status(),
                library.get_diagram_list().row_count(),
                library.get_searching(),
            )
        },
    };
    run_row(ctx, &row)
}

/// The load of the library itself, after the remote one was shown.
fn load(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let library = ui.global::<LibraryModel>();
    let remote = ui.global::<RemoteWorkerModel>();
    let load = Row {
        thread: "library-load",
        // The pick of the library that is shown loads nothing: leave it first.
        start: &|| {
            let _ = harness_support::browse_remote_library(ui, "127.0.0.1:1");
            remote.invoke_switch_library_source(-1);
        },
        told: &|| {
            let status = library.get_bootstrap_status();
            retries::is_refusal(&status, "The library could not be loaded")
                && toast_says(ui, "The library could not be loaded")
        },
        free: &|| !library.get_is_busy(),
        again: &|| {
            retries::library_loaded(
                &library.get_bootstrap_status(),
                library.get_diagram_list().row_count(),
            )
        },
    };
    run_row(ctx, &load)
}

/// The local total regardless of the list's temporary filter to the last import.
fn library_total() -> Option<usize> {
    let path = harness_support::database_path();
    Database::new(Some(path.to_str()?))
        .and_then(|db| db.get_total_count())
        .ok()
}

/// The plan, the import and the list refresh after it. Each start picks the next file.
fn imports(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let Some(files) = import_files(ctx, ui, 6) else {
        return ctx.expect(false, "import-files", "no files to import could be made");
    };
    let library = ui.global::<LibraryModel>();
    let next = Cell::new(0);
    let before = Cell::new(None);
    let prior_row = Cell::new(None);
    let start = || {
        before.set(library_total());
        prior_row.set(library.get_diagram_list().row_data(0).map(|row| row.id));
        let Some(file) = files.get(next.replace(next.get() + 1)) else {
            return;
        };
        harness_support::clear_picker_answers();
        harness_support::queue_picker_path(file.clone());
        library.invoke_pick_asc_file();
    };
    let idle = || !library.get_is_busy() && !library.get_import_running();
    let added = || before.get().is_some_and(|count| library_total() == Some(count + 1));
    let grown = || {
        idle()
            && !library.get_searching()
            && added()
            && library.get_diagram_list().iter().any(|row| {
                Some(row.id) != prior_row.get()
                    && library.get_recent_import_filter().iter().any(|id| id == row.id)
            })
    };
    for (thread, what) in [
        ("library-import-plan", "The files could not be checked"),
        ("library-import", "The import could not start"),
    ] {
        let row = Row {
            thread,
            start: &start,
            told: &|| toast_says(ui, what) && library.get_import_open(),
            free: &|| idle() && before.get().is_some_and(|count| library_total() == Some(count)),
            again: &grown,
        };
        if !run_row(ctx, &row) {
            return false;
        }
        pump(500);
    }
    let refresh = Row {
        thread: "library-refresh",
        start: &start,
        told: &|| {
            library
                .get_list_status()
                .contains("The library list could not be refreshed")
        },
        free: &|| idle() && added(),
        again: &grown,
    };
    let done = run_row(ctx, &refresh);
    harness_support::clear_picker_answers();
    done
}

/// The load of a row's details, after a click on it. It runs before every other click on a row:
/// the loader's worker thread starts with the first load and stays, so no later start of it can
/// be refused.
fn detail_load(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let library = ui.global::<LibraryModel>();
    library.invoke_filters_changed();
    if !ctx.wait_for("the library lists the saved design", STEP_BOUND, || {
        library.get_diagram_list().row_count() > 0
    }) {
        return false;
    }
    let Some(own) = library.get_diagram_list().row_data(0).map(|row| row.id) else {
        return ctx.expect(false, "detail-load-row", "the library lists no row");
    };
    let row = Row {
        thread: "library-detail",
        start: &|| library.invoke_select_diagram(own),
        told: &|| {
            let status = library.get_detail_status();
            status.contains("The design could not be loaded") && status.contains(CAUSE)
        },
        free: &|| {
            library.get_requested_entry_id() == -1
                && harness_support::take_window_thread_work().is_empty()
        },
        again: &|| library.get_selected_entry_id() == own,
    };
    let _ = harness_support::take_window_thread_work();
    run_row(ctx, &row)
}

/// At least `wanted` designs in the library (at most one more than there are is imported from
/// the open one).
fn designs_listed(ctx: &mut Ctx<'_>, ui: &MainWindow, wanted: usize) -> bool {
    let library = ui.global::<LibraryModel>();
    let Some(before) = library_total() else {
        return ctx.expect(false, "library-total", "the stored design count could not be read");
    };
    if before < wanted {
        let Some(file) = import_files(ctx, ui, 1).and_then(|files| files.into_iter().next()) else {
            return ctx.expect(false, "import-files", "no file to import could be made");
        };
        harness_support::clear_picker_answers();
        harness_support::queue_picker_path(file);
        library.invoke_pick_asc_file();
        let imported = ctx.wait_for("a second design is stored in the library", STEP_BOUND, || {
            library_total() == Some(before + 1)
                && !library.get_is_busy()
                && !library.get_import_running()
        });
        harness_support::clear_picker_answers();
        if !imported {
            return false;
        }
    }

    // The full library list returns on a real search; the post-import list can show only one row.
    library.set_search_text("".into());
    library.invoke_search_changed(library.get_search_text());
    ctx.wait_for("both designs are visible in the unfiltered library", STEP_BOUND, || {
        !library.get_searching()
            && library.get_recent_import_filter().row_count() == 0
            && library.get_diagram_list().row_count() >= wanted
    })
}

/// The read of a library design, after a click on a row and after Load Selected. The row
/// clicked is not the one the open design was saved to, which a click would not load again.
fn design_load(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let library = ui.global::<LibraryModel>();
    if !select_saved_row(ctx, ui) {
        return false;
    }
    let own = library.get_selected_entry_id();
    if !designs_listed(ctx, ui, 2) {
        return false;
    }
    let rows = library.get_diagram_list();
    let Some(other) = (0..rows.row_count())
        .filter_map(|index| rows.row_data(index))
        .find(|row| row.id != own)
    else {
        return ctx.expect(false, "design-load-row", "no second design to load");
    };
    let viewport = ui.global::<ViewportModel>();
    let before = harness_support::editor_design_dump();
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread("load-selected-read");
    library.invoke_select_diagram(other.id);
    if !ctx.wait_for("the refused click is on the line", STEP_BOUND, || {
        viewport.get_view_only_reason() == 3
    }) {
        return false;
    }
    ctx.expect(
        fault.reached()
            && harness_support::messages_since(mark).is_empty()
            && viewport
                .get_view_only_text()
                .starts_with("The design could not be opened"),
        "refused-click-on-the-line",
        "a refused load after a click is told on the picture's line only",
    );
    let editor = ui.global::<EditorModel>();
    let load = Row {
        thread: "load-selected-read",
        start: &|| editor.invoke_load_selected(),
        told: &|| {
            toast_says(ui, "The design could not be opened")
                && harness_support::editor_design_dump() == before
        },
        free: &|| true,
        again: &|| ui.get_toast_message().starts_with("Loaded '"),
    };
    run_row(ctx, &load)
}

fn preview_count(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let library = ui.global::<LibraryModel>();
    let batch = ui.global::<BatchModel>();
    let row = Row {
        thread: "preview-scan",
        start: &|| library.invoke_regenerate_all_previews(),
        told: &|| {
            let summary = batch.get_preview_summary();
            !batch.get_preview_confirming()
                && batch.get_preview_done()
                && retries::is_refusal(&summary, "The previews could not be counted: ")
        },
        free: &|| !batch.get_preview_batch_running() && !batch.get_preview_confirming(),
        // The question stands and its count has landed.
        again: &|| {
            batch.get_preview_confirming()
                && batch.get_preview_offer_missing_count() >= 0
                && !batch.get_preview_done()
        },
    };
    let done = run_row(ctx, &row);
    if !done {
        ctx.report.note(format!(
            "preview count: asking {}, running {}, done {}, to draw {}, summary {:?}, message {:?}",
            batch.get_preview_confirming(),
            batch.get_preview_batch_running(),
            batch.get_preview_done(),
            batch.get_preview_offer_missing_count(),
            batch.get_preview_summary(),
            ui.get_toast_message()
        ));
    }
    batch.set_preview_visible(false);
    done
}

/// The count of a tilt-curve regeneration: the refusal ends the counting in the question's
/// dialog, and the next try counts.
fn tilt_count(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let library = ui.global::<LibraryModel>();
    let batch = ui.global::<BatchModel>();
    let row = Row {
        thread: "tilt-scan",
        start: &|| library.invoke_regenerate_all_tilt_curves(),
        told: &|| {
            let summary = batch.get_tilt_summary();
            !batch.get_tilt_confirming()
                && batch.get_tilt_done()
                && summary.starts_with("The tilt curves could not be counted: ")
                && summary.contains(CAUSE)
        },
        free: &|| !batch.get_tilt_batch_running() && !batch.get_tilt_confirming(),
        again: &|| batch.get_tilt_confirming() && batch.get_tilt_offer_missing_count() >= 0,
    };
    let done = run_row(ctx, &row);
    batch.invoke_tilt_dismiss_offer();
    batch.invoke_tilt_close();
    done
}

/// The collecting of the filtered set for a regeneration: the refusal is said, the list line
/// is empty again, and the next try asks to confirm.
fn filtered_set(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let library = ui.global::<LibraryModel>();
    let batch = ui.global::<BatchModel>();
    // An earlier row's question must not pass for this one's.
    batch.set_preview_visible(false);
    batch.set_preview_confirming(false);
    let row = Row {
        thread: "library-filtered-set",
        start: &|| library.invoke_regenerate_previews_for_filtered_set(),
        told: &|| toast_says(ui, "The filtered designs could not be collected"),
        free: &|| library.get_filtered_set_status().is_empty(),
        again: &|| batch.get_preview_confirming(),
    };
    let done = run_row(ctx, &row);
    batch.set_preview_visible(false);
    batch.set_preview_confirming(false);
    done
}

/// The list search of a remote library: the request's own thread.
fn remote_request(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let library = ui.global::<LibraryModel>();
    let row = Row {
        thread: "library-request",
        start: &|| harness_support::search_remote_library(ui, "127.0.0.1:1"),
        told: &|| {
            let status = library.get_list_status();
            retries::holds_refusal(&status, "Remote search failed")
        },
        free: &|| !library.get_searching(),
        // Nothing listens at that address: the search fails for that reason.
        again: &|| {
            !library.get_searching() && retries::failed_by_itself(&library.get_list_status())
        },
    };
    run_row(ctx, &row)
}

/// The look at the HDR map files of an export: the dialog is free again after the refusal.
fn map_check(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let Some(setup) = ticked_map_lighting(ctx, ui, "refused-map-check") else {
        return false;
    };
    let export = ui.global::<ExportModel>();
    let row = Row {
        thread: "export-map-check",
        start: &|| press_start(ui),
        told: &|| {
            export
                .get_status_message()
                .starts_with("The HDR maps could not be checked")
        },
        free: &|| export.get_preparing() == 0 && !export.get_is_exporting(),
        again: &|| {
            !export.get_is_exporting()
                && export.get_status_message().starts_with("Exported 2 files to ")
        },
    };
    let done = run_row(ctx, &row);
    ctx.expect(
        !done || setup.folder.is_dir(),
        "export-folder-kept",
        "the export folder is gone",
    );
    harness_support::clear_picker_answers();
    done && expect_small_pngs(ctx, &setup.folder, 2)
}

/// The measurement of the stone for an export: the dialog is free again after the refusal.
fn measurement(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let Some(folder) = ticked_lightings(ctx, ui, "refused-measure", &["Presentation"]) else {
        return false;
    };
    let export = ui.global::<ExportModel>();
    let row = Row {
        thread: "export-measure",
        start: &|| press_start(ui),
        told: &|| {
            export
                .get_status_message()
                .starts_with("The stone could not be measured")
        },
        free: &|| export.get_preparing() == 0 && !export.get_is_exporting(),
        again: &|| {
            !export.get_is_exporting()
                && export.get_status_message().starts_with("Exported 2 files to ")
        },
    };
    let done = run_row(ctx, &row);
    harness_support::clear_picker_answers();
    done && expect_small_pngs(ctx, &folder, 2)
}

/// Load Selected in a remote library: the thread that reads the design.
fn remote_open(ctx: &mut Ctx<'_>, ui: &MainWindow, at: &str) -> bool {
    const TLS_CERTIFICATE: &str = "Could not reach the remote library: TLS error: ca.pem: ";
    let browse_mark = harness_support::message_mark();
    let registered = harness_support::browse_remote_library(ui, at);
    if !ctx.expect(
        registered,
        "remote-open-library",
        "no library source is registered",
    ) {
        return false;
    }
    let library = ui.global::<LibraryModel>();
    if !ctx.wait_for("the remote library did not answer", STEP_BOUND, || {
        library.get_list_status().starts_with("Could not reach the remote library: ")
            && !library.get_searching()
    }) {
        return false;
    }
    let browse_failure = library.get_list_status();
    if !ctx.expect(
        browse_failure.as_str().strip_prefix(TLS_CERTIFICATE).is_some_and(|why| !why.is_empty())
            && !browse_failure.contains(CAUSE),
        "remote-open-certificate",
        format!("the independent browse did not report the fixture's TLS certificate failure: {browse_failure:?}"),
    ) {
        return false;
    }
    // The options request also reports the failure as a toast. The list prints the same text.
    if !remote_certificate_toast(ctx, browse_mark, &browse_failure) {
        return false;
    }
    // The load toast closes the same diagnostic with a full stop.
    let load_failure = if browse_failure.ends_with(['.', '!', '?']) {
        browse_failure.to_string()
    } else {
        format!("{browse_failure}.")
    };

    // No design can be chosen in a library that does not answer: one is shown by hand.
    library.set_requested_entry_id(7);
    library.set_selected_entry_id(7);
    library.set_current_detail(DiagramDetailData {
        id: 7,
        url: "https://example.test/7".into(),
        ..DiagramDetailData::default()
    });
    library.set_detail_revision("aa".into());
    let editor = ui.global::<EditorModel>();
    let mark = harness_support::message_mark();
    let open = Row {
        thread: "remote-design-open",
        start: &|| editor.invoke_load_selected(),
        told: &|| {
            toast_says(ui, "The design could not be opened")
                && ui
                    .get_toast_message()
                    .starts_with("The design could not be opened")
        },
        free: &|| true,
        again: &|| harness_support::messages_since(mark).iter().any(|message| {
            message.window == "MainWindow" && message.kind == "error" && message.text == load_failure
        }),
    };
    run_row(ctx, &open) && remote_certificate_toast(ctx, mark, &load_failure)
}

fn remote_certificate_toast(ctx: &mut Ctx<'_>, mark: usize, sentence: &str) -> bool {
    let owned = harness_support::messages_since(mark).iter().any(|message| {
        message.window == "MainWindow" && message.kind == "error" && message.text == sentence
    });
    ctx.expect(owned, "remote-certificate-toast-owner", format!("MainWindow did not issue {sentence:?}"))
        && super::expect_exact_message(ctx, mark, "error", sentence)
}

/// With a remote that cannot be reached, each action on it says why its thread did not start;
/// the next try runs and ends with the connection's own failure.
fn a_refused_remote_action_thread_fails_only_its_action(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let remote = ui.global::<RemoteWorkerModel>();
    let library = ui.global::<LibraryModel>();
    let export = ui.global::<ExportModel>();
    let failed_normally = |what: &str| {
        let message = ui.get_toast_message();
        ui.get_toast_visible() && message.contains(what) && !message.contains(CAUSE)
    };
    let connection = Row {
        thread: "remote-connection-test",
        start: &|| {
            remote.invoke_test_worker_connection(
                "127.0.0.1:1".into(),
                "harness-offline-certs".into(),
            );
        },
        told: &|| remote.get_connection_test().text.contains(CAUSE),
        free: &|| !remote.get_connection_test().running,
        again: &|| {
            let test = remote.get_connection_test();
            !test.running && test.is_error && retries::failed_by_itself(&test.text)
        },
    };
    let probe = Row {
        thread: "export-remote-probe",
        start: &|| export.invoke_check_remote_availability(),
        told: &|| export.get_remote_unavailable_reason().contains(CAUSE),
        free: &|| !export.get_is_exporting(),
        again: &|| retries::failed_by_itself(&export.get_remote_unavailable_reason()),
    };
    let mirror = Row {
        thread: "mirror-sync",
        start: &|| remote.invoke_start_mirror_sync(),
        told: &|| toast_says(&ui, "Mirror failed"),
        free: &|| !remote.get_mirror_in_progress(),
        again: &|| failed_normally("Mirror") && !remote.get_mirror_in_progress(),
    };
    let switch = Row {
        thread: "library-probe",
        start: &|| remote.invoke_switch_library_source(0),
        told: &|| toast_says(&ui, "Could not switch library"),
        free: &|| !library.get_source_probe_busy(),
        again: &|| failed_normally("Could not switch library"),
    };
    let mut all = true;
    let mark = harness_support::message_mark();
    for row in [connection, probe, mirror, switch] {
        all &= run_row(ctx, &row);
    }
    all &= remote_open(ctx, &ui, "127.0.0.1:1");
    if all {
        // The next tries end with the failure of the connection itself.
        read_messages(ctx, mark, |text| {
            text.starts_with("Mirror failed") || text.starts_with("Could not switch library")
        });
        ctx.check_health("refused remote actions");
    }
}
