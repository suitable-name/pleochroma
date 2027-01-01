//! Scenarios: the search box and the range filters wait for one pause, a remote library greys
//! out every change of a design, and the filter controls follow every write to the library.

use super::{Scenario, editor::show_edit_tab, existing_install, library::ensure_library_open};
use crate::support::{Ctx, app::pump, driving};
use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, RemoteWorkerModel, gui::harness_source_entry_id,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString};
use std::{fs, time::Duration};

mod search_after_import;

/// How long a load, an import or a delete is waited for.
const LIBRARY_BOUND: Duration = Duration::from_secs(30);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "typing_waits_for_one_pause",
            seed: existing_install,
            run: typing_waits_for_one_pause,
        },
        Scenario {
            name: "a_slider_drag_in_a_remote_library_asks_once",
            seed: existing_install,
            run: a_slider_drag_in_a_remote_library_asks_once,
        },
        Scenario {
            name: "a_remote_library_greys_out_the_header_in_the_window",
            seed: existing_install,
            run: a_remote_library_greys_out_the_header_in_the_window,
        },
        Scenario {
            name: "a_search_typed_during_the_load_does_not_keep_the_loading_line",
            seed: existing_install,
            run: a_search_typed_during_the_load_does_not_keep_the_loading_line,
        },
        Scenario {
            name: "an_import_offers_its_gear_at_once_and_a_delete_takes_it_back",
            seed: existing_install,
            run: an_import_offers_its_gear_at_once_and_a_delete_takes_it_back,
        },
        Scenario {
            name: "a_new_tag_shows_without_a_read_on_the_window_thread",
            seed: existing_install,
            run: a_new_tag_shows_without_a_read_on_the_window_thread,
        },
        Scenario {
            name: "a_chosen_gear_keeps_its_text_when_the_list_grows",
            seed: existing_install,
            run: a_chosen_gear_keeps_its_text_when_the_list_grows,
        },
        Scenario {
            name: "new_ranges_land_although_a_search_was_typed_meanwhile",
            seed: existing_install,
            run: new_ranges_land_although_a_search_was_typed_meanwhile,
        },
        Scenario {
            name: "a_held_start_up_load_leaves_a_remote_library_alone",
            seed: existing_install,
            run: a_held_start_up_load_leaves_a_remote_library_alone,
        },
        Scenario {
            name: "a_refresh_for_the_old_source_is_dropped",
            seed: existing_install,
            run: a_refresh_for_the_old_source_is_dropped,
        },
        Scenario {
            name: "ri_match_takes_the_current_material_after_the_first_import",
            seed: existing_install,
            run: ri_match_takes_the_current_material_after_the_first_import,
        },
        Scenario {
            name: "a_chosen_center_survives_a_refresh_and_switching_off_and_on",
            seed: existing_install,
            run: a_chosen_center_survives_a_refresh_and_switching_off_and_on,
        },
    ]
}

/// Expects the stored RI Match center and tolerance.
fn expect_ri_match(ctx: &mut Ctx<'_>, ui: &MainWindow, center: f32, tolerance: f32) {
    let library = ui.global::<LibraryModel>();
    let held = (
        library.get_ri_tolerance_center(),
        library.get_ri_tolerance_value(),
    );
    ctx.expect(
        (held.0 - center).abs() < 1e-6 && (held.1 - tolerance).abs() < 1e-6,
        "ri-match",
        format!("center and tolerance are {held:?}, not ({center}, {tolerance})"),
    );
}

/// RI Match turned on after the first import of an empty library starts at the index of that
/// design with the default tolerance.
fn ri_match_takes_the_current_material_after_the_first_import(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !gears_offered(ctx, &ui, &["All Gears"])
        || !import_on_gear(ctx, &ui, 96)
        || !gears_offered(ctx, &ui, &["All Gears", "96"])
    {
        return;
    }
    let filters = driving::press(ctx.app, Control::named("Filters"));
    pump(300);
    let drawn = ctx.app.main_view().has("Advanced Filters");
    let why = filters.as_ref().err().cloned();
    if let Ok(credit) = filters {
        credit.judge(drawn);
    }
    library.invoke_toggle_ri_match();
    pump(500);
    expect_ri_match(ctx, &ui, 1.72, 0.02);
    let said = ctx.app.main_view().has("Center 1.72 \u{b1} 0.02");
    ctx.expect(
        drawn && said,
        "ri-match",
        why.unwrap_or_else(|| "the panel does not say the center".to_owned()),
    );
    ctx.wait_for("the imported design matches", LIBRARY_BOUND, || {
        library.get_matched_count() == 1
    });
    ctx.press("Escape");
}

/// A center the cutter chose stays through a write to the library and through the switch, and
/// Reset Filters in an empty library offers the default tolerance.
fn a_chosen_center_survives_a_refresh_and_switching_off_and_on(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !gears_offered(ctx, &ui, &["All Gears"]) {
        return;
    }
    library.invoke_reset_filters();
    pump(500);
    let tolerance = library.get_ri_tolerance_value();
    ctx.expect(
        (tolerance - 0.02).abs() < 1e-6,
        "ri-match",
        format!("the tolerance of an empty library is {tolerance}"),
    );
    if !import_on_gear(ctx, &ui, 96) || !gears_offered(ctx, &ui, &["All Gears", "96"]) {
        return;
    }
    pump(500);
    library.invoke_toggle_ri_match();
    // What a move of the Center slider does.
    library.set_ri_tolerance_center(1.6);
    library.set_ri_center_chosen(true);
    library.invoke_filters_changed();
    pump(500);
    // The design is outside the chosen band, so the card is found with the filter off.
    library.invoke_toggle_ri_match();
    if !ctx.wait_for("the design is listed again", LIBRARY_BOUND, || {
        library.get_diagram_list().row_count() == 1
    }) {
        return;
    }
    let Some(row) = library.get_diagram_list().iter().next() else {
        ctx.expect(false, "ri-match", "the imported design is not listed");
        return;
    };
    library.invoke_add_tag_to_entry(row.id, "keep".into());
    if !tags_offered(ctx, &ui, &["keep"]) {
        return;
    }
    expect_ri_match(ctx, &ui, 1.6, 0.02);
    library.invoke_toggle_ri_match();
    pump(500);
    expect_ri_match(ctx, &ui, 1.6, 0.02);
}

/// Browses a library that does not answer, waits until its first search has failed and takes
/// down the message about the filter options that could not be loaded.
pub(super) fn browse_remote_library(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let mark = harness_support::message_mark();
    let registered = harness_support::browse_remote_library(&ui, "127.0.0.1:1");
    if !ctx.expect(registered, "remote-library", "no library source is registered") {
        return false;
    }
    let library = ui.global::<LibraryModel>();
    ctx.wait_for(
        "the first remote search has failed",
        Duration::from_secs(30),
        || {
            library.get_list_status().starts_with("Could not reach the remote library: ")
                && !library.get_searching()
        },
    ) && ctx.expect_message(
        mark,
        "error",
        "Could not reach the remote library: TLS error: ca.pem",
    )
}

/// Three keystrokes make one search, one pause after the last one. Fails when the search waits
/// for a second pause.
fn typing_waits_for_one_pause(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    pump(500);
    // The search that runs has to start the worker's thread for the refusal to see it.
    harness_support::retire_library_search_worker();
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread("library-search");
    for text in ["t", "tr", "tri"] {
        library.set_search_text(text.into());
        library.invoke_search_changed(text.into());
        pump(50);
    }
    ctx.expect(
        !fault.reached(),
        "one-pause",
        "the search ran while the typing went on",
    );
    pump(100);
    ctx.expect(
        fault.reached(),
        "one-pause",
        "no search 150 ms after the last keystroke",
    );
    ctx.expect_message(
        mark,
        "error",
        "Could not search the library: the worker thread could not be created",
    );
    library.set_search_text("".into());
    library.invoke_search_changed("".into());
    pump(500);
}

/// A drag of a range slider sends one request to a remote library, after the pause. Fails when
/// each move asks.
fn a_slider_drag_in_a_remote_library_asks_once(ctx: &mut Ctx<'_>) {
    if !browse_remote_library(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let fault = harness_support::refuse_next_thread("library-request");
    let asked = library.get_local_search_request();
    for value in [1.2, 1.3, 1.4, 1.5, 1.6] {
        library.set_ri_filter_min(value);
        library.invoke_filters_changed();
        pump(50);
    }
    ctx.expect(
        !fault.reached(),
        "one-request",
        "a request went out while the slider moved",
    );
    pump(150);
    ctx.expect(
        fault.reached(),
        "one-request",
        "no request after the slider rested",
    );
    // Five moves and the one search.
    let taken = library.get_local_search_request() - asked;
    ctx.expect(
        taken == 6,
        "one-request",
        format!("{taken} request numbers were taken"),
    );
    pump(300);
    ui.global::<RemoteWorkerModel>()
        .invoke_switch_library_source(-1);
    pump(300);
}

/// The header greys out every change of a design while a remote library is browsed.
fn a_remote_library_greys_out_the_header_in_the_window(ctx: &mut Ctx<'_>) {
    if !browse_remote_library(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let mut detail = library.get_current_detail();
    detail.id = 5;
    detail.title = "Remote Design".into();
    detail.is_local = true;
    library.set_current_detail(detail);
    pump(300);
    // A window this low starts with the header on one line, which has no pencils.
    let expanded = driving::press(ctx.app, Control::named("Design Header"));
    pump(300);
    match expanded {
        Ok(credit) => credit.judge(ctx.app.main_view().has("Rename This Design")),
        Err(why) => {
            ctx.expect(false, "remote-header", why);
        }
    }
    let enabled = |ctx: &Ctx<'_>, label: &str| {
        ctx.app
            .main_view()
            .by_label(label)
            .into_iter()
            .next()
            .and_then(|element| element.accessible_enabled())
    };
    for label in ["Rename This Design", "Correct the Shape"] {
        let state = enabled(ctx, label);
        ctx.expect(state == Some(false), "remote-header", format!("{label}: {state:?}"));
    }
    let more = ctx
        .app
        .main_view()
        .by_label("More Actions")
        .into_iter()
        .next();
    let Some(more) = more else {
        ctx.expect(false, "remote-header", "no More Actions button");
        return;
    };
    more.mock_single_click(slint::platform::PointerEventButton::Left);
    pump(300);
    for label in ["Edit Metadata", "Delete This Design"] {
        let state = enabled(ctx, label);
        ctx.expect(state == Some(false), "remote-header", format!("{label}: {state:?}"));
    }
    ctx.press("Escape");
    ui.global::<RemoteWorkerModel>()
        .invoke_switch_library_source(-1);
    pump(300);
}

/// A search typed while the start-up load is held owns the list; the load still says that it has
/// ended, and the notice about a damaged value follows it.
fn a_search_typed_during_the_load_does_not_keep_the_loading_line(ctx: &mut Ctx<'_>) {
    let designs = crate::support::library_designs();
    if !ctx.relaunch_with_library(&designs) {
        return;
    }
    let damaged = rusqlite::Connection::open(harness_support::database_path()).and_then(|library| {
        library.execute(
            "UPDATE diagram_details SET volume = 'damaged' \
             WHERE entry_id = (SELECT MIN(id) FROM diagram_entries)",
            [],
        )
    });
    if !ctx.expect(damaged.is_ok(), "loading-line", format!("no value damaged: {damaged:?}")) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    // The pick of the library that is shown loads nothing: leave it first.
    if !browse_remote_library(ctx) {
        return;
    }
    let hold = harness_support::LIBRARY_LOADS.hold_next();
    ui.global::<RemoteWorkerModel>()
        .invoke_switch_library_source(-1);
    if !ctx.wait_for("the start-up load is held", LIBRARY_BOUND, || {
        hold.parked() == 1
    }) {
        return;
    }
    library.set_search_text("a".into());
    library.invoke_search_changed("a".into());
    pump(500);
    hold.release();
    ctx.wait_for("the held load arrives", LIBRARY_BOUND, || {
        hold.kept().len() == 1
    });
    pump(300);
    let line = library.get_bootstrap_status();
    ctx.expect(
        line.starts_with("Library loaded: ") && line.contains(" design"),
        "loading-line",
        format!("the start-up line is {line:?}"),
    );
    let header = library.get_status_message();
    let notice = library.get_range_notice();
    ctx.expect(
        !notice.is_empty() && header.ends_with(notice.as_str()),
        "loading-line",
        format!("the header is {header:?}, the notice {notice:?}"),
    );
}

fn listed(model: &ModelRc<SharedString>) -> Vec<String> {
    model.iter().map(|text| text.to_string()).collect()
}

/// Waits until the Gear drop-down offers exactly `wanted`.
fn gears_offered(ctx: &mut Ctx<'_>, ui: &MainWindow, wanted: &[&str]) -> bool {
    let library = ui.global::<LibraryModel>();
    let offered = ctx.wait_for("the Gear drop-down follows the library", LIBRARY_BOUND, || {
        listed(&library.get_gear_options()) == wanted
    });
    // The drop-down clamps its index one pass later.
    pump(300);
    offered
}

/// Imports a small design cut on `gear` through the picker and waits for the list.
fn import_on_gear(ctx: &mut Ctx<'_>, ui: &MainWindow, gear: u32) -> bool {
    let library = ui.global::<LibraryModel>();
    let before = library.get_total_count();
    pick_on_gear(ctx, ui, gear)
        && ctx.wait_for("the design is imported", LIBRARY_BOUND, || {
            library.get_total_count() > before && !library.get_import_running()
        })
}

/// Writes a small design cut on `gear` and picks it for import.
fn pick_on_gear(ctx: &mut Ctx<'_>, ui: &MainWindow, gear: u32) -> bool {
    let file = ctx.scratch_file(&format!("filter-choices/gear-{gear}.asc"));
    // A closed stone with four-fold symmetry: pavilion, girdle and table.
    let (b, c, d) = (gear / 4 * 3, gear / 2, gear / 4);
    let text = format!(
        "GemCad 5.0\ng {gear} 0.0\ny 4 y\nI 1.72\nH Gear {gear}\n\
         a -41.000000 0.64991234 {gear} n 1 {b} {c} {d}\n\
         a -90.000000 1.0 {gear} n G {b} {c} {d}\n\
         a 0.000000 0.3 {gear} n T\n"
    );
    let written = file
        .parent()
        .map(fs::create_dir_all)
        .and_then(Result::ok)
        .and_then(|()| fs::write(&file, text).ok());
    if !ctx.expect(written.is_some(), "filter-choices", "no file to import") {
        return false;
    }
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(file);
    ui.global::<LibraryModel>().invoke_pick_asc_file();
    true
}

/// A search typed while the refresh after an import is held owns the list; the new ranges and
/// gears still arrive.
fn new_ranges_land_although_a_search_was_typed_meanwhile(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !gears_offered(ctx, &ui, &["All Gears"]) {
        return;
    }
    let before = library.get_facets_bounds_max();
    let hold = harness_support::LIBRARY_REFRESHES.hold_next();
    if !pick_on_gear(ctx, &ui, 96)
        || !ctx.wait_for("the refresh is held", LIBRARY_BOUND, || hold.parked() == 1)
    {
        return;
    }
    library.set_search_text("zzz".into());
    library.invoke_search_changed("zzz".into());
    pump(500);
    hold.release();
    ctx.wait_for("the held refresh arrives", LIBRARY_BOUND, || hold.kept().len() == 1);
    pump(300);
    let kept = hold.kept();
    ctx.expect(
        kept == [false],
        "filter-choices",
        format!("the refresh was kept: {kept:?}"),
    );
    let gears = listed(&library.get_gear_options());
    ctx.expect(
        gears == ["All Gears", "96"],
        "filter-choices",
        format!("the gears are {gears:?}"),
    );
    let bound = library.get_facets_bounds_max();
    ctx.expect(
        (bound - before).abs() > f32::EPSILON,
        "filter-choices",
        format!("the facet bound stayed at {bound}"),
    );
    let rows = library.get_diagram_list().row_count();
    ctx.expect(
        rows == 0,
        "filter-choices",
        format!("{rows} designs are listed for the typed text"),
    );
}

/// A start-up load that lands after a remote library is on screen writes nothing: not the
/// source's name, the drop-downs or the lines.
fn a_held_start_up_load_leaves_a_remote_library_alone(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let remote = ui.global::<RemoteWorkerModel>();
    // The pick of the library that is shown loads nothing: leave it first.
    if !browse_remote_library(ctx) {
        return;
    }
    let hold = harness_support::LIBRARY_LOADS.hold_next();
    remote.invoke_switch_library_source(-1);
    if !ctx.wait_for("the start-up load is held", LIBRARY_BOUND, || {
        hold.parked() == 1
    }) || !browse_remote_library(ctx)
    {
        return;
    }
    let shown = || {
        (
            remote.get_library_source_label(),
            listed(&library.get_shape_options()),
            listed(&library.get_gear_options()),
            library.get_bootstrap_status(),
            library.get_list_status(),
        )
    };
    let before = shown();
    hold.release();
    ctx.wait_for("the held load arrives", LIBRARY_BOUND, || {
        hold.kept().len() == 1
    });
    pump(300);
    let kept = hold.kept();
    ctx.expect(
        kept == [false],
        "filter-choices",
        format!("the load was kept: {kept:?}"),
    );
    let after = shown();
    ctx.expect(
        after == before,
        "filter-choices",
        format!("the remote library was {before:?} and is {after:?}"),
    );
    remote.invoke_switch_library_source(-1);
    pump(300);
}

/// A refresh that was asked before the library was switched is dropped without a message.
fn a_refresh_for_the_old_source_is_dropped(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !gears_offered(ctx, &ui, &["All Gears"]) {
        return;
    }
    let hold = harness_support::LIBRARY_REFRESHES.hold_next();
    if !pick_on_gear(ctx, &ui, 96)
        || !ctx.wait_for("the refresh is held", LIBRARY_BOUND, || hold.parked() == 1)
    {
        return;
    }
    if !browse_remote_library(ctx) {
        return;
    }
    pump(500);
    hold.release();
    ctx.wait_for("the held refresh arrives", LIBRARY_BOUND, || hold.kept().len() == 1);
    let kept = hold.kept();
    ctx.expect(
        kept == [false],
        "filter-choices",
        format!("the refresh was kept: {kept:?}"),
    );
    let line = library.get_list_status();
    ctx.expect(
        !line.contains("could not be refreshed"),
        "filter-choices",
        format!("the list line is {line:?}"),
    );
    ui.global::<RemoteWorkerModel>()
        .invoke_switch_library_source(-1);
    pump(300);
}

/// Deletes the listed design cut on `gear` and confirms the question.
fn delete_on_gear(ctx: &mut Ctx<'_>, ui: &MainWindow, gear: &str) -> bool {
    let library = ui.global::<LibraryModel>();
    let row = library
        .get_diagram_list()
        .iter()
        .find(|row| row.gear == gear);
    let Some(row) = row else {
        return ctx.expect(false, "filter-choices", format!("no listed design on gear {gear}"));
    };
    let editor = ui.global::<EditorModel>();
    library.invoke_delete_entry(row.id, row.title);
    if !ctx.wait_for("the delete is asked", LIBRARY_BOUND, || {
        editor.get_write_confirm_open()
    }) {
        return false;
    }
    editor.invoke_write_confirm_accept();
    true
}

/// The wired import and delete bring the Gear drop-down up to date, and a chosen gear that is
/// gone is taken back with a message.
fn an_import_offers_its_gear_at_once_and_a_delete_takes_it_back(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !gears_offered(ctx, &ui, &["All Gears"])
        || !import_on_gear(ctx, &ui, 96)
        || !gears_offered(ctx, &ui, &["All Gears", "96"])
    {
        return;
    }
    library.set_selected_gear_index(1);
    library.invoke_filter_gear_changed();
    pump(500);
    let mark = harness_support::message_mark();
    if !delete_on_gear(ctx, &ui, "96") || !gears_offered(ctx, &ui, &["All Gears"]) {
        return;
    }
    let index = library.get_selected_gear_index();
    ctx.expect(
        index == 0,
        "filter-choices",
        format!("gear index {index} after the delete"),
    );
    ctx.expect_message(
        mark,
        "info",
        "No design has the gear 96 any more. The Gear filter is off again.",
    );
}

/// Waits until the tag chips are exactly `wanted`.
fn tags_offered(ctx: &mut Ctx<'_>, ui: &MainWindow, wanted: &[&str]) -> bool {
    let library = ui.global::<LibraryModel>();
    let offered = ctx.wait_for("the tag chips follow the library", LIBRARY_BOUND, || {
        listed(&library.get_all_tags()) == wanted
    });
    pump(300);
    offered
}

/// Waits until the listed card of design `id` shows exactly the tags `wanted`.
fn card_tagged(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32, wanted: &[&str]) -> bool {
    let library = ui.global::<LibraryModel>();
    let shown = ctx.wait_for("the card follows its tags", LIBRARY_BOUND, || {
        library
            .get_diagram_list()
            .iter()
            .any(|row| row.id == id && listed(&row.tags) == wanted)
    });
    pump(300);
    shown
}

/// The card and filter chips follow tag changes without a library read on the window thread.
/// The filter chip goes away when the last design carrying the tag loses it.
fn a_new_tag_shows_without_a_read_on_the_window_thread(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !gears_offered(ctx, &ui, &["All Gears"])
        || !import_on_gear(ctx, &ui, 96)
        || !gears_offered(ctx, &ui, &["All Gears", "96"])
    {
        return;
    }
    pump(500);
    let row = library
        .get_diagram_list()
        .iter()
        .find(|row| row.gear == "96");
    let Some(row) = row else {
        ctx.expect(false, "filter-choices", "the imported design is not listed");
        return;
    };
    let _ = harness_support::take_window_thread_work();
    library.invoke_add_tag_to_entry(row.id, "keep".into());
    if !tags_offered(ctx, &ui, &["keep"]) || !card_tagged(ctx, &ui, row.id, &["keep"]) {
        return;
    }
    library.invoke_remove_tag_from_entry(row.id, "keep".into());
    card_tagged(ctx, &ui, row.id, &[]);
    tags_offered(ctx, &ui, &[]);
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        !work.contains(&"a library read"),
        "filter-choices",
        format!("the window thread did {work:?}"),
    );
}

/// Keeps the selected gear through an import's temporary view and takes it back after deletion.
fn a_chosen_gear_keeps_its_text_when_the_list_grows(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !gears_offered(ctx, &ui, &["All Gears"])
        || !import_on_gear(ctx, &ui, 96)
        || !gears_offered(ctx, &ui, &["All Gears", "96"])
    {
        return;
    }
    let mut gear_96 = None;
    if !ctx.wait_for("the first imported design is listed and opens", LIBRARY_BOUND, || {
        gear_96 = library.get_diagram_list().iter().find(|row| row.gear == "96");
        gear_96.as_ref().is_some_and(|row| {
            library.get_selected_entry_id() == row.id
                && harness_source_entry_id() == Some(i64::from(row.id))
        })
    }) {
        return;
    }
    let Some(gear_96) = gear_96 else {
        ctx.expect(false, "filter-choices", "the first import left no row on gear 96");
        return;
    };
    library.set_selected_gear_index(1);
    library.invoke_filter_gear_changed();
    if !ctx.wait_for("gear 96 is the only result before import", LIBRARY_BOUND, || {
        !library.get_searching() && only_gear(&library, "96")
    }) || !import_on_gear(ctx, &ui, 80) || !gears_offered(ctx, &ui, &["All Gears", "80", "96"]) {
        return;
    }
    let index = library.get_selected_gear_index();
    ctx.expect(index == 2, "filter-choices", format!("gear index {index}"));
    let mut imported = Vec::new();
    if !ctx.wait_for("the temporary import and gear 96 match no rows", LIBRARY_BOUND, || {
        imported = library.get_recent_import_filter().iter().collect();
        matches!(imported.as_slice(), [new] if *new != gear_96.id)
            && !library.get_searching()
            && library.get_matched_count() == 0
            && library.get_diagram_list().row_count() == 0
    }) {
        return;
    }
    let [gear_80] = imported.as_slice() else {
        ctx.expect(false, "temporary-import-filter", format!("import IDs: {imported:?}"));
        return;
    };
    if !search_after_import::search_after_import(ctx, &ui) {
        return;
    }
    let mark = harness_support::message_mark();
    if !delete_on_gear(ctx, &ui, "96") || !gears_offered(ctx, &ui, &["All Gears", "80"]) {
        return;
    }
    let index = library.get_selected_gear_index();
    ctx.expect(index == 0, "filter-choices", format!("gear index {index} after the delete"));
    ctx.wait_for("only the newly imported gear 80 row remains", LIBRARY_BOUND, || {
        !library.get_searching() && only_gear(&library, "80")
            && library.get_diagram_list().row_data(0).is_some_and(|row| row.id == *gear_80)
    });
    ctx.expect_message(mark, "info", "No design has the gear 96 any more. The Gear filter is off again.");
}

fn only_gear(library: &LibraryModel<'_>, gear: &str) -> bool {
    let rows = library.get_diagram_list();
    library.get_matched_count() == 1
        && rows.row_count() == 1
        && rows.row_data(0).is_some_and(|row| row.gear == gear)
}
