//! Scenarios: the library list and the selected design while entries are edited.

use std::{cell::Cell, time::Duration};

use pleochroma_cut::{
    LibraryModel, MainWindow, PerformanceFilterRow, RemoteWorkerModel, harness_support,
};
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    files::save_as,
    library::{ensure_library_open, holds_keyboard},
    vault_held_save::select_saved_row,
};
use crate::support::{self, Ctx, app::pump, library_designs};

/// How long an edit may take to show.
const LANDS: Duration = Duration::from_secs(15);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_label_of_the_selected_design_leaves_its_picture_alone",
            seed: existing_install,
            run: a_label_of_the_selected_design_leaves_its_picture_alone,
        },
        Scenario {
            name: "an_old_answer_never_replaces_a_newer_list",
            seed: existing_install,
            run: an_old_answer_never_replaces_a_newer_list,
        },
        Scenario {
            name: "a_request_searches_what_the_panel_shows_when_it_runs",
            seed: existing_install,
            run: a_request_searches_what_the_panel_shows_when_it_runs,
        },
        Scenario {
            name: "selecting_a_design_does_not_cancel_a_search",
            seed: existing_install,
            run: selecting_a_design_does_not_cancel_a_search,
        },
        Scenario {
            name: "two_quick_searches_share_one_worker",
            seed: existing_install,
            run: two_quick_searches_share_one_worker,
        },
        Scenario {
            name: "a_refresh_after_a_write_ends_a_running_search",
            seed: existing_install,
            run: a_refresh_after_a_write_ends_a_running_search,
        },
        Scenario {
            name: "the_empty_list_says_why_it_is_empty",
            seed: existing_install,
            run: the_empty_list_says_why_it_is_empty,
        },
        Scenario {
            name: "a_refused_card_is_brought_up_to_date",
            seed: existing_install,
            run: a_refused_card_is_brought_up_to_date,
        },
        Scenario {
            name: "a_card_whose_design_is_gone_leaves_the_list",
            seed: existing_install,
            run: a_card_whose_design_is_gone_leaves_the_list,
        },
        Scenario {
            name: "a_marked_design_keeps_the_list_cursor",
            seed: existing_install,
            run: a_marked_design_keeps_the_list_cursor,
        },
    ]
}

/// The listed card of `title` and a second handle on the library, as another program holds it;
/// `None` records the finding.
fn card_and_other_program(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    title: &str,
) -> Option<(i32, bool, Database)> {
    let listed = ui
        .global::<LibraryModel>()
        .get_diagram_list()
        .iter()
        .find(|row| row.title.as_str() == title);
    let Some(row) = listed else {
        ctx.expect(false, "stale-card", "the searched design is not listed");
        return None;
    };
    let Ok(other) = Database::new(harness_support::database_path().to_str()) else {
        ctx.expect(false, "stale-library", "the library file does not open");
        return None;
    };
    Some((row.id, row.planner_excluded, other))
}

/// A card another program changed refuses once, is read again and takes the second try.
fn a_refused_card_is_brought_up_to_date(ctx: &mut Ctx<'_>) {
    let Some(Searched { ui, title, .. }) = searched_library(ctx) else {
        return;
    };
    let Some((id, excluded, other)) = card_and_other_program(ctx, &ui, &title) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    let renamed = "Renamed Elsewhere";
    ctx.expect(
        other.rename_diagram_entry(i64::from(id), renamed).is_ok(),
        "stale-rename",
        "the other program could not rename",
    );
    let mark = harness_support::message_mark();
    library.invoke_toggle_planner_excluded(id);
    ctx.wait_for("the list shows the new title", LANDS, || {
        titles(&ui).iter().any(|shown| shown == renamed)
    });
    ctx.expect_message(
        mark,
        "warning",
        "This design was changed elsewhere. The list shows it as it is now; try again.",
    );
    library.invoke_toggle_planner_excluded(id);
    ctx.wait_for("the second try stores the mark", LANDS, || {
        library
            .get_diagram_list()
            .iter()
            .any(|row| row.id == id && row.planner_excluded != excluded)
    });
    ctx.check_health("a stale card");
}

/// A card of a design another program deleted leaves the list and the selection.
fn a_card_whose_design_is_gone_leaves_the_list(ctx: &mut Ctx<'_>) {
    let Some(Searched { ui, title, .. }) = searched_library(ctx) else {
        return;
    };
    let Some((id, _, other)) = card_and_other_program(ctx, &ui, &title) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    library.invoke_select_diagram(id);
    if !ctx.wait_for("the design is selected", LANDS, || {
        library.get_current_detail().id == id
    }) {
        return;
    }
    ctx.expect(
        other.delete_diagram_entry(i64::from(id)).is_ok(),
        "stale-delete",
        "the other program could not delete",
    );
    let mark = harness_support::message_mark();
    library.invoke_toggle_planner_excluded(id);
    ctx.wait_for("the row leaves the list", LANDS, || {
        !library.get_diagram_list().iter().any(|row| row.id == id)
    });
    ctx.expect_message(mark, "warning", "This design is no longer in the library.");
    ctx.expect(
        library.get_selected_entry_id() == -1,
        "gone-selection",
        format!("{} is selected", library.get_selected_entry_id()),
    );
    ctx.check_health("a card of a deleted design");
}

/// A mark leaves the cursor on its design; an ignored design hands it to the next one. The
/// list stays one model.
fn a_marked_design_keeps_the_list_cursor(ctx: &mut Ctx<'_>) {
    let Some(Searched { ui, .. }) = searched_library(ctx) else {
        return;
    };
    ensure_library_open(ctx);
    let library = ui.global::<LibraryModel>();
    let model = library.get_diagram_list();
    let rows: Vec<_> = model.iter().collect();
    let list = ctx.app.main_view().by_label("Library Designs").into_iter().next();
    let (Some(list), Some(second), Some(third)) = (list, rows.get(1), rows.get(2)) else {
        ctx.expect(false, "cursor-list", "no list with three designs");
        return;
    };
    let mut reached = false;
    for _ in 0..200 {
        ctx.press("Tab");
        pump(0);
        if holds_keyboard(&ui, &list) {
            reached = true;
            break;
        }
    }
    if !ctx.expect(reached, "cursor-tab", "Tab never reaches the list") {
        return;
    }
    ctx.press("Down");
    ctx.press("Down");
    pump(300);
    ctx.expect(
        library.get_cursor_id() == second.id,
        "cursor-second",
        format!("the cursor is on {}", library.get_cursor_id()),
    );

    library.invoke_toggle_planner_excluded(second.id);
    ctx.wait_for("the planner mark shows", LANDS, || {
        library
            .get_diagram_list()
            .iter()
            .any(|row| row.id == second.id && row.planner_excluded != second.planner_excluded)
    });
    ctx.expect(
        library.get_cursor_id() == second.id,
        "cursor-kept",
        format!("the cursor is on {}", library.get_cursor_id()),
    );
    library.invoke_toggle_ignored(second.id);
    ctx.wait_for("the ignored design leaves the list", LANDS, || {
        !library.get_diagram_list().iter().any(|row| row.id == second.id)
    });
    ctx.expect(
        library.get_cursor_id() == third.id,
        "cursor-next",
        format!("the cursor is on {}", library.get_cursor_id()),
    );
    ctx.expect(
        library.get_diagram_list() == model,
        "cursor-model",
        "the list got another model",
    );
    ctx.check_health("marks under the list cursor");
}

/// Three searches while the first one is held leave one worker and the list of the last.
fn two_quick_searches_share_one_worker(ctx: &mut Ctx<'_>) {
    let Some(Searched { ui, title, found }) = searched_library(ctx) else {
        return;
    };
    let hold = harness_support::LIBRARY_SEARCHES.block();
    start_search_for(&ui, NO_MATCH);
    ctx.wait_for("the first search waits", LANDS, || hold.waiting() == 1);
    start_search_for(&ui, "zzzzzzzz");
    start_search_for(&ui, &title);
    let one = support::stays("one worker", Duration::from_millis(500), || {
        hold.waiting() == 1
    });
    ctx.expect(one.is_ok(), "one-worker", format!("{one:?}"));
    hold.release();
    ctx.wait_for("the last search shows", LANDS, || titles(&ui) == found);
    ctx.check_health("one worker");
}

/// A refresh of the list takes it over from a search that still waits.
fn a_refresh_after_a_write_ends_a_running_search(ctx: &mut Ctx<'_>) {
    let Some(Searched { ui, .. }) = searched_library(ctx) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    let rows = vec![PerformanceFilterRow {
        threshold_pct: 50.0,
        tilt_radius_deg: 45.0,
        ..PerformanceFilterRow::default()
    }];
    library.set_performance_filters(ModelRc::new(VecModel::from(rows)));
    let hold = harness_support::LIBRARY_SEARCHES.block();
    library.invoke_filters_changed();
    pump(200);
    ctx.wait_for("the slow search waits", LANDS, || hold.waiting() == 1);
    ctx.expect(
        library.get_searching(),
        "slow-search",
        "the list does not say that it searches",
    );
    library.invoke_reload();
    ctx.wait_for("the refresh ends the search", LANDS, || !library.get_searching());
    hold.release();
    pump(300);
    ctx.expect(
        !library.get_searching() && library.get_list_status().is_empty(),
        "search-ended",
        format!("the line says {:?}", library.get_list_status()),
    );
    ctx.check_health("a refresh during a search");
}

/// A fresh library says that it is empty; a remote library that has not answered says that it
/// is searched.
fn the_empty_list_says_why_it_is_empty(ctx: &mut Ctx<'_>) {
    // The folded library shows no card.
    ensure_library_open(ctx);
    let ui = ctx.app.ui().clone_strong();
    let view = ctx.app.main_view();
    ctx.wait_for("the library says that it is empty", LANDS, || view.has("The library is empty"));
    let registered = harness_support::browse_remote_library(&ui, "127.0.0.1:1");
    ctx.expect(registered, "remote-library", "no library source is registered");
    // The answer cannot land before the event loop runs.
    let searching = view.has("Searching...");
    ctx.expect(searching, "searching", "the list does not say that it searches");
    ui.global::<RemoteWorkerModel>()
        .invoke_switch_library_source(-1);
    ctx.wait_for("the local library says that it is empty", LANDS, || {
        view.has("The library is empty")
    });
    ctx.check_health("an empty list");
}

/// A text no seeded design holds.
const NO_MATCH: &str = "qqqqqqqq";

/// The titles the list shows.
fn titles(ui: &MainWindow) -> Vec<String> {
    ui.global::<LibraryModel>()
        .get_diagram_list()
        .iter()
        .map(|row| row.title.to_string())
        .collect()
}

/// Types `text` into the search box.
fn enter_search(ui: &MainWindow, text: &str) {
    let library = ui.global::<LibraryModel>();
    library.set_search_text(text.into());
    library.invoke_search_changed(text.into());
}

/// Types `text` and lets the pause end, so its search has started.
fn start_search_for(ui: &MainWindow, text: &str) {
    enter_search(ui, text);
    pump(200);
}

/// A library of seeded designs.
struct Searched {
    ui: MainWindow,
    /// The first title of the list.
    title: String,
    /// What a search for that title lists.
    found: Vec<String>,
}

/// Seeds the library, searches its first title and clears the search again; `None` records
/// the finding.
fn searched_library(ctx: &mut Ctx<'_>) -> Option<Searched> {
    if !ctx.relaunch_with_library(&library_designs()) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    if !ctx.wait_for("the library is listed", LANDS, || titles(&ui).len() >= 2) {
        return None;
    }
    pump(500);
    let all = titles(&ui);
    let title = all.first()?.clone();
    start_search_for(&ui, &title);
    if !ctx.wait_for("the search for a title lands", LANDS, || {
        let shown = titles(&ui);
        !shown.is_empty() && shown.len() < all.len() && shown.iter().all(|t| t.contains(&title))
    }) {
        return None;
    }
    let found = titles(&ui);
    start_search_for(&ui, "");
    if !ctx.wait_for("the cleared search lists everything", LANDS, || {
        titles(&ui) == all
    }) {
        return None;
    }
    Some(Searched { ui, title, found })
}

/// The older search is let go together with the newer one; only the newer answer shows.
fn an_old_answer_never_replaces_a_newer_list(ctx: &mut Ctx<'_>) {
    let Some(Searched { ui, title, found }) = searched_library(ctx) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    let hold = harness_support::LIBRARY_SEARCHES.block();
    start_search_for(&ui, NO_MATCH);
    ctx.wait_for("the first search waits", LANDS, || hold.waiting() == 1);
    start_search_for(&ui, &title);
    // One worker: the second search waits in the queue behind the first, not at the gate.
    ctx.expect(
        hold.waiting() == 1,
        "one-worker",
        format!("{} searches wait", hold.waiting()),
    );
    hold.release();
    ctx.wait_for("the newer answer shows", LANDS, || titles(&ui) == found);
    let kept = support::stays("the older answer stays out", Duration::from_millis(500), || {
        titles(&ui) == found
    });
    ctx.expect(kept.is_ok(), "old-answer", format!("{kept:?}"));
    ctx.expect(
        library.get_list_status().is_empty()
            && usize::try_from(library.get_matched_count()) == Ok(found.len()),
        "old-answer-line",
        format!(
            "the line says {:?}, {} match",
            library.get_list_status(),
            library.get_matched_count()
        ),
    );
    ctx.check_health("an old answer");
}

/// Only the end of the pause starts a search, once, with the text of that moment.
fn a_request_searches_what_the_panel_shows_when_it_runs(ctx: &mut Ctx<'_>) {
    let Some(Searched { ui, title, found }) = searched_library(ctx) else {
        return;
    };
    let hold = harness_support::LIBRARY_SEARCHES.block();
    enter_search(&ui, NO_MATCH);
    pump(50);
    start_search_for(&ui, &title);
    ctx.wait_for("the search waits", LANDS, || hold.waiting() == 1);
    let one = support::stays("one search only", Duration::from_millis(500), || {
        hold.waiting() == 1
    });
    ctx.expect(one.is_ok(), "one-search", format!("{one:?}"));
    hold.release();
    ctx.wait_for("the last text is searched", LANDS, || titles(&ui) == found);
    ctx.check_health("one pause, one search");
}

/// A design selected while a search waits leaves the search wanted.
fn selecting_a_design_does_not_cancel_a_search(ctx: &mut Ctx<'_>) {
    let Some(Searched { ui, title, found }) = searched_library(ctx) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    let Some(row) = library
        .get_diagram_list()
        .iter()
        .find(|row| row.title.as_str() == title)
    else {
        ctx.expect(false, "select-row", "the searched design is not listed");
        return;
    };
    let hold = harness_support::LIBRARY_SEARCHES.block();
    start_search_for(&ui, &title);
    ctx.wait_for("the search waits", LANDS, || hold.waiting() == 1);
    library.invoke_select_diagram(row.id);
    pump(300);
    hold.release();
    ctx.wait_for("the search lands", LANDS, || titles(&ui) == found);
    ctx.expect(
        library.get_requested_entry_id() == row.id,
        "select-kept",
        format!("{} is requested", library.get_requested_entry_id()),
    );
    ctx.check_health("a selection during a search");
}

/// A saved design, selected, with its picture; `None` records the finding.
fn pictured_design(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    save_as(ctx, &format!("labelled.{DESIGN_EXTENSION}"))?;
    let ui = ctx.app.ui().clone_strong();
    if !select_saved_row(ctx, &ui) {
        return None;
    }
    let library = ui.global::<LibraryModel>();
    if !ctx.wait_for("the picture of the design is there", LANDS, || {
        library.get_detail_geometry_ready()
    }) {
        return None;
    }
    pump(500);
    Some(ui)
}

/// A tag, a planner mark, a new title and a new shape of the selected design start no detail
/// load: the picture stays, the selection stays, and the header shows the new values.
fn a_label_of_the_selected_design_leaves_its_picture_alone(ctx: &mut Ctx<'_>) {
    let Some(ui) = pictured_design(ctx) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    let id = library.get_current_detail().id;
    let Some(row) = library.get_diagram_list().iter().find(|row| row.id == id) else {
        ctx.expect(false, "label-row", "the selected design is not listed");
        return;
    };
    let shape = library
        .get_shape_picker_options()
        .iter()
        .find(|option| *option != library.get_current_detail().shape);
    let Some(shape) = shape else {
        ctx.expect(false, "label-shape", "the shape picker offers no other shape");
        return;
    };
    let request = library.get_detail_request();
    let files = library.get_current_files();
    let mark = harness_support::message_mark();
    // Looked at in every turn of the waits: the picture and the selection never go away.
    let kept = Cell::new(true);
    let watch = || {
        if !library.get_detail_geometry_ready() || library.get_selected_entry_id() != id {
            kept.set(false);
        }
    };
    let listed = || library.get_diagram_list().iter().find(|row| row.id == id);

    library.invoke_add_tag_to_entry(id, "A".into());
    ctx.wait_for("the tag shows", LANDS, || {
        watch();
        listed().is_some_and(|now| now.tags.iter().any(|tag| tag == "A"))
    });
    library.invoke_toggle_planner_excluded(id);
    ctx.wait_for("the planner mark shows", LANDS, || {
        watch();
        listed().is_some_and(|now| now.planner_excluded != row.planner_excluded)
    });
    library.invoke_rename_diagram(id, "Labelled".into());
    ctx.wait_for("the new title shows", LANDS, || {
        watch();
        listed().is_some_and(|now| now.title == "Labelled")
    });
    library.invoke_set_shape(shape.clone());
    ctx.wait_for("the new shape shows", LANDS, || {
        watch();
        library.get_current_detail().shape == shape
    });
    // Refused if the revision of the pane was not brought along.
    library.invoke_rename_diagram(id, "Labelled Again".into());
    ctx.wait_for("the second title shows", LANDS, || {
        watch();
        listed().is_some_and(|now| now.title == "Labelled Again")
    });
    pump(500);

    ctx.expect(
        library.get_detail_request() == request && library.get_current_files() == files,
        "label-no-reload",
        "an edit loaded the design again",
    );
    ctx.expect(
        kept.get(),
        "label-picture",
        "the picture or the selection went away",
    );
    let detail = library.get_current_detail();
    ctx.expect(
        detail.title == "Labelled Again" && detail.shape == shape,
        "label-header",
        format!("the header shows {:?} and {:?}", detail.title, detail.shape),
    );
    let messages: Vec<String> = harness_support::messages_since(mark)
        .into_iter()
        .map(|message| message.text)
        .collect();
    ctx.expect(
        messages.is_empty(),
        "label-messages",
        format!("{messages:?}"),
    );
    ctx.check_health("labels of the selected design");
}
