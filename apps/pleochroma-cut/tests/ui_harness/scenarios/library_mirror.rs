//! Scenarios: what the window shows after a mirror sync wrote designs into the library. The sync
//! itself is replaced by writes through a second handle and `harness_support::finish_mirror`.

use std::time::Duration;

use pleochroma_cut::{LibraryModel, MainWindow, RemoteWorkerModel, harness_support};
use pleochroma_vault::{
    db::sqlite::Database,
    local::LOCAL_SOURCE_ID,
    model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::{Scenario, existing_install};
use crate::support::{Ctx, app::pump};

/// How long the list and the detail of a row may take.
const LANDS: Duration = Duration::from_secs(60);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_finished_mirror_shows_its_designs_and_options",
            seed: existing_install,
            run: a_finished_mirror_shows_its_designs_and_options,
        },
        Scenario {
            name: "an_updated_design_can_be_edited_right_after_the_mirror",
            seed: existing_install,
            run: an_updated_design_can_be_edited_right_after_the_mirror,
        },
        Scenario {
            name: "a_remote_library_has_no_tag_filter",
            seed: existing_install,
            run: a_remote_library_has_no_tag_filter,
        },
        Scenario {
            name: "the_selected_library_pill_changes_nothing",
            seed: existing_install,
            run: the_selected_library_pill_changes_nothing,
        },
        Scenario {
            name: "reload_library_keeps_the_search_and_finds_new_designs",
            seed: existing_install,
            run: reload_library_keeps_the_search_and_finds_new_designs,
        },
    ]
}

/// A tag filter of the local library does not come along to a remote one.
fn a_remote_library_has_no_tag_filter(ctx: &mut Ctx<'_>) {
    let Some(ui) = launch_with_one_design(ctx) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    library.set_all_tags(ModelRc::new(VecModel::from(vec![SharedString::from("Mine")])));
    library.set_active_tag_filter_name("Mine".into());
    let registered = harness_support::browse_remote_library(&ui, "127.0.0.1:1");
    ctx.expect(registered, "remote-library", "no library source is registered");
    ctx.expect(
        library.get_all_tags().row_count() == 0 && library.get_active_tag_filter_name() == "",
        "remote-tags",
        format!("the filter reads {:?}", library.get_active_tag_filter_name()),
    );
    ctx.check_health("a remote library without tags");
}

fn the_selected_library_pill_changes_nothing(ctx: &mut Ctx<'_>) {
    let Some(ui) = launch_with_one_design(ctx) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    library.set_search_text("Seeded".into());
    library.invoke_search_changed("Seeded".into());
    pump(500);
    let epoch = library.get_source_epoch();
    let mark = harness_support::message_mark();
    ui.global::<RemoteWorkerModel>()
        .invoke_switch_library_source(-1);
    pump(500);
    ctx.expect(
        library.get_source_epoch() == epoch && library.get_search_text() == "Seeded",
        "shown-pill",
        format!("the search reads {:?}", library.get_search_text()),
    );
    let messages: Vec<String> = harness_support::messages_since(mark)
        .into_iter()
        .map(|message| message.text)
        .collect();
    ctx.expect(
        messages.is_empty(),
        "shown-pill-messages",
        format!("{messages:?}"),
    );
    ctx.check_health("the pick of the shown library");
}

fn reload_library_keeps_the_search_and_finds_new_designs(ctx: &mut Ctx<'_>) {
    let Some(ui) = launch_with_one_design(ctx) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    library.set_search_text("Mirrored".into());
    library.invoke_search_changed("Mirrored".into());
    if !ctx.wait_for("the search finds nothing yet", LANDS, || {
        library.get_diagram_list().row_count() == 0
    }) {
        return;
    }
    if let Err(error) = write_design("local://mirrored.asc", "Mirrored Design", "77") {
        ctx.expect(false, "reload-fixture", error);
        return;
    }
    library.invoke_reload();
    ctx.wait_for("the new design is listed", LANDS, || {
        listed(&ui, "Mirrored Design").is_some()
    });
    ctx.expect(
        library.get_search_text() == "Mirrored",
        "reload-search-kept",
        format!("the search reads {:?}", library.get_search_text()),
    );
    ctx.check_health("reload of the library");
}

/// Writes the design at `url` through a handle of its own, as a sync does. Returns its id.
fn write_design(url: &str, title: &str, gear: &str) -> Result<i64, String> {
    let db = Database::new(harness_support::database_path().to_str())
        .map_err(|error| format!("{error:#}"))?;
    let entry = FacetingDiagramEntry {
        title: title.to_owned(),
        url: url.to_owned(),
        design_id: String::new(),
    };
    let detail = FacetingDiagramDetail {
        index_gear: Some(gear.to_owned()),
        ..FacetingDiagramDetail::default()
    };
    db.save_design(&entry, &detail, LOCAL_SOURCE_ID)
        .map_err(|error| format!("{error:#}"))
}

/// The id of the listed design with the title `title`.
fn listed(ui: &MainWindow, title: &str) -> Option<i32> {
    ui.global::<LibraryModel>()
        .get_diagram_list()
        .iter()
        .find(|row| row.title == title)
        .map(|row| row.id)
}

/// Starts the app over a library that holds "Seeded Design" and waits until it is listed.
fn launch_with_one_design(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let launched = ctx.relaunch_seeded("one design", |_| {
        write_design("local://seeded.asc", "Seeded Design", "96").map(|_| ())
    });
    if !launched {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    ctx.wait_for("the seeded design is listed", LANDS, || {
        listed(&ui, "Seeded Design").is_some()
    })
    .then_some(ui)
}

fn a_finished_mirror_shows_its_designs_and_options(ctx: &mut Ctx<'_>) {
    let Some(ui) = launch_with_one_design(ctx) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    library.set_search_text("Mirrored".into());
    library.invoke_search_changed("Mirrored".into());
    if !ctx.wait_for("the search finds nothing yet", LANDS, || {
        library.get_diagram_list().row_count() == 0
    }) {
        return;
    }
    let id = match write_design("local://mirrored.asc", "Mirrored Design", "77") {
        Ok(id) => id,
        Err(error) => {
            ctx.expect(false, "mirror-fixture", error);
            return;
        }
    };
    let ended = harness_support::finish_mirror(&ui, &[id], &[]);
    if !ctx.expect(ended, "mirror-end", "no library is registered") {
        return;
    }
    ctx.wait_for("the mirrored design is shown", LANDS, || {
        listed(&ui, "Mirrored Design").is_some()
            && library.get_gear_options().iter().any(|gear| gear == "77")
            && library.get_bootstrap_status() == "Library loaded: 2 designs."
    });
    ctx.expect(
        library.get_search_text() == "Mirrored",
        "mirror-search-kept",
        format!("the search reads {:?}", library.get_search_text()),
    );
    ctx.check_health("list after a mirror sync");
}

fn an_updated_design_can_be_edited_right_after_the_mirror(ctx: &mut Ctx<'_>) {
    let Some(ui) = launch_with_one_design(ctx) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    let Some(row) = listed(&ui, "Seeded Design") else {
        return;
    };
    library.invoke_select_diagram(row);
    if !ctx.wait_for("the design is shown", LANDS, || {
        library.get_selected_entry_id() == row
    }) {
        return;
    }
    let id = match write_design("local://seeded.asc", "Renamed Design", "96") {
        Ok(id) => id,
        Err(error) => {
            ctx.expect(false, "mirror-fixture", error);
            return;
        }
    };
    let ended = harness_support::finish_mirror(&ui, &[], &[id]);
    if !ctx.expect(ended, "mirror-end", "no library is registered") {
        return;
    }
    if !ctx.wait_for("the card and its detail are the new ones", LANDS, || {
        listed(&ui, "Renamed Design").is_some()
            && library.get_current_detail().title == "Renamed Design"
    }) {
        return;
    }
    let mark = harness_support::message_mark();
    library.invoke_toggle_ignored(row);
    // An ignored design leaves the list; a refused card stays.
    ctx.wait_for("the mark is stored", LANDS, || {
        listed(&ui, "Renamed Design").is_none()
    });
    let errors: Vec<String> = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| message.kind == "error")
        .map(|message| message.text)
        .collect();
    ctx.expect(
        errors.is_empty(),
        "mirror-card-accepted",
        format!("{errors:?}"),
    );
    ctx.check_health("mark after a mirror sync");
}
