//! Scenario: search, the filter panel and the empty state of the library list.

use super::{ensure_library_open, list_len, list_titles, nudge_layout};
use crate::support::{
    Ctx, HarnessApp,
    app::{DEFAULT_SIZE, pump, wait_until},
    driving,
    effects::Credit,
    library_designs, seed_catalog, seed_library,
};
use pleochroma_cut::{
    LibraryModel, MainWindow,
    harness_effects::judges::library::{list_problem, own_titles},
    harness_routes::control::Control,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel, platform::Key};
use std::time::Duration;

/// A window height at which the whole filter panel lies on screen, so each of its controls can
/// be pressed.
const PANEL_HEIGHT: u32 = 1800;

/// A word that occurs in exactly one of the titles (case-insensitive), with the index of that
/// title; the full first title when no word is unique.
fn unique_fragment(titles: &[String]) -> Option<(usize, String)> {
    for (index, title) in titles.iter().enumerate() {
        let others = titles
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .map(|(_, t)| t.to_lowercase())
            .collect::<Vec<_>>();
        let word = title
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 3)
            .find(|w| {
                let lower = w.to_lowercase();
                others.iter().all(|o| !o.contains(&lower))
            });
        if let Some(word) = word {
            return Some((index, word.to_owned()));
        }
    }
    titles.first().map(|t| (0, t.clone()))
}

/// Gives the window the height `height` and lets it lay out.
fn set_height(app: &HarnessApp, height: u32) {
    app.set_size(DEFAULT_SIZE.0, height);
    pump(100);
}

/// Search by a title fragment, clear it, open the filter panel, toggle a filter, force the empty
/// state with an impossible refractive-index range and reset. Proves the list follows each.
pub(super) fn library_search_and_filters(ctx: &mut Ctx<'_>) {
    let designs = library_designs();
    let Some((catalog, own)) = designs.split_last() else {
        ctx.expect(false, "library-titles", "there is no design to put in the library");
        return;
    };
    if !ctx.relaunch_seeded("library with a catalog design", |profile| {
        seed_library(profile, own)?;
        seed_catalog(profile, std::slice::from_ref(catalog))
    }) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let total = designs.len();
    // The first load is dropped when another search raised the sequence meanwhile.
    if !wait_until(Duration::from_secs(10), || list_len(&ui) == total) {
        library.invoke_filters_changed();
        if !ctx.wait_for(
            "the seeded designs are listed",
            Duration::from_secs(10),
            || list_len(&ui) == total,
        ) {
            return;
        }
    }
    let rows = library.get_diagram_list();
    let mut catalog_rows = rows.iter().filter(|row| !row.is_local);
    let Some(catalog_row) = catalog_rows.next().filter(|_| catalog_rows.next().is_none()) else {
        ctx.expect(false, "library-seeded-rows", format!("expected one catalogue row, {}", list_state(&library)));
        return;
    };
    let Some(owned_row) = rows.iter().find(|row| row.is_local) else {
        ctx.expect(false, "library-seeded-rows", format!("expected an owned row, {}", list_state(&library)));
        return;
    };
    let seeded_ids = list_ids(&library);
    if !ctx.expect(seeded_ids.len() == total && seeded_ids.windows(2).all(|pair| pair[0].0 != pair[1].0),
        "library-seeded-rows", format!("expected {total} unique seeds, {}", list_state(&library))) {
        return;
    }
    let Some((_, fragment)) = unique_fragment(&list_titles(&ui)) else {
        ctx.expect(false, "library-titles", "the library list has no titles");
        return;
    };

    library.set_search_text(fragment.as_str().into());
    library.invoke_search_changed(fragment.as_str().into());
    let narrowed = ctx.wait_for(
        &format!("search {fragment:?} narrows the list to one design"),
        Duration::from_secs(8),
        || list_len(&ui) == 1,
    );
    Credit::callback("LibraryModel.search_changed").judge(narrowed);
    ctx.check_health("library search");
    ctx.sweep_main_at_sizes("library search: one result");
    let credit = ctx.press_or_drive(Control::named("Clear the Search"), |app| {
        let library = app.ui().global::<LibraryModel>();
        library.set_search_text("".into());
        library.invoke_search_changed("".into());
    });
    let restored = ctx.wait_for(
        "clearing the search shows every design again",
        Duration::from_secs(8),
        || list_len(&ui) == total,
    );
    if let Some(credit) = credit {
        credit.judge(restored);
    }

    open_filters(ctx);
    toggle_my_designs(ctx, &ui, catalog_row.title.as_str());
    force_empty_state(ctx, &ui, total);
    let credit = ctx.press_or_drive(Control::named("Close the Filters"), |app| {
        driving::stroke(app.ui().window(), Key::Escape);
    });
    if let Some(credit) = credit {
        let gone = !ctx.app.main_view().has("Advanced Filters");
        credit.judge(gone);
    }
    clear_only_the_temporary_filter(ctx, &ui, &seeded_ids, owned_row.id, catalog_row.id);
    ctx.check_health("library filters");
}

fn open_filters(ctx: &mut Ctx<'_>) {
    let pressed = driving::press(ctx.app, Control::named("Filters"));
    let panel_drawn = ctx.app.main_view().has("Advanced Filters");
    let missing = pressed.as_ref().err().cloned();
    let opened = ctx.expect(
        missing.is_none() && panel_drawn,
        "filter-panel",
        missing.unwrap_or_else(|| {
            "the Filters button did not open the Advanced Filters panel".to_owned()
        }),
    );
    if let Ok(credit) = pressed {
        credit.judge(opened);
    }
    ctx.sweep_main_at_sizes("library filter panel open");
}

fn list_ids(library: &LibraryModel<'_>) -> Vec<(i32, bool)> {
    let mut rows: Vec<_> = library.get_diagram_list().iter().map(|row| (row.id, row.is_local)).collect();
    rows.sort_unstable();
    rows
}

fn list_state(library: &LibraryModel<'_>) -> String {
    let rows: Vec<_> = library.get_diagram_list().iter()
        .map(|row| (row.id, row.is_local, row.title)).collect();
    let filtered_ids: Vec<_> = library.get_recent_import_filter().iter().collect();
    format!("rows {rows:?}, matched {}, search {:?}, searching {}, local only {}, temporary IDs {filtered_ids:?}, RI {:?}, status {:?}",
        library.get_matched_count(), library.get_search_text(), library.get_searching(),
        library.get_local_only_filter(), (library.get_ri_filter_min(), library.get_ri_filter_max()),
        library.get_list_status())
}

/// A temporary ID filter hides the one locally owned design matched by the search.
fn clear_only_the_temporary_filter(
    ctx: &mut Ctx<'_>, ui: &MainWindow, seeded_ids: &[(i32, bool)], owned_id: i32, catalog_id: i32,
) {
    let library = ui.global::<LibraryModel>();
    let bound = Duration::from_secs(8);
    library.set_search_text("".into());
    library.set_recent_import_filter(ModelRc::new(VecModel::default()));
    library.set_id_filter_label("".into());
    library.invoke_reset_filters();
    let restored = wait_until(bound, || !library.get_searching() && !library.get_local_only_filter()
        && library.get_search_text().is_empty() && library.get_recent_import_filter().row_count() == 0
        && library.get_id_filter_label().is_empty()
        && usize::try_from(library.get_matched_count()) == Ok(seeded_ids.len())
        && list_ids(&library) == seeded_ids);
    if !ctx.expect(restored, "library-clear-filter-setup", format!("reset should reopen {seeded_ids:?}; {}", list_state(&library))) {
        return;
    }
    let Some(own) = library.get_diagram_list().iter().find(|row| row.id == owned_id && row.is_local) else {
        ctx.expect(false, "library-clear-filter-setup", format!("owned design {owned_id} is missing; {}", list_state(&library)));
        return;
    };
    library.set_local_only_filter(true);
    library.set_search_text(own.title.clone());
    library.invoke_search_changed(own.title.clone());
    let wanted = || {
        let list = library.get_diagram_list();
        !library.get_searching() && list.row_count() == 1
            && list.row_data(0).is_some_and(|row| row.id == own.id)
    };
    if !ctx.wait_for("the search and My Designs Only identify the owned design", bound, wanted) {
        return;
    }

    let request = library.get_local_search_request();
    library.set_recent_import_filter(ModelRc::new(VecModel::from(vec![catalog_id])));
    library.set_id_filter_label("The catalogue design only".into());
    // Reload reads the ID restriction the same way a library refresh after Planner or import does.
    library.invoke_reload();
    let hidden = wait_until(bound, || {
        library.get_local_search_request() > request && !library.get_searching()
            && library.get_recent_import_filter().row_count() == 1
            && library.get_recent_import_filter().row_data(0) == Some(catalog_id)
            && library.get_search_text() == own.title && library.get_local_only_filter()
            && library.get_matched_count() == 0 && library.get_diagram_list().row_count() == 0
    });
    Credit::callback("LibraryModel.reload").judge(hidden);
    if !ctx.expect(hidden, "library-clear-filter-setup", format!("the temporary IDs should hide the owned design; {}", list_state(&library))) {
        return;
    }
    ensure_library_open(ctx);
    let control = Control::named("Clear the Filter").inside_component("DiagramListView");
    match driving::press(ctx.app, control) {
        Ok(credit) => credit.judge(ctx.wait_for("Clear removes only the temporary filter", bound, || {
            wanted()
                && library.get_recent_import_filter().row_count() == 0
                && library.get_id_filter_label().is_empty()
                && library.get_search_text() == own.title
                && library.get_local_only_filter()
        })),
        Err(why) => { ctx.expect(false, "library-clear-filter", why); }
    }
}

/// "My Designs Only" on and off: the list holds the own designs, then every design again.
fn toggle_my_designs(ctx: &mut Ctx<'_>, ui: &MainWindow, catalog_title: &str) {
    let all = list_titles(ui);
    let own = match own_titles(&all, catalog_title) {
        Ok(own) => own,
        Err(why) => {
            ctx.expect(false, "filter-my-designs", why);
            return;
        }
    };
    let library = ui.global::<LibraryModel>();
    set_height(ctx.app, PANEL_HEIGHT);
    for (on, wanted) in [(true, &own), (false, &all)] {
        let credit = ctx.press_or_drive(Control::named("My Designs Only"), |app| {
            let library = app.ui().global::<LibraryModel>();
            library.set_local_only_filter(on);
            library.invoke_filters_changed();
        });
        let problem = if wait_until(Duration::from_secs(8), || {
            list_problem(&list_titles(ui), wanted).is_none()
        }) {
            None
        } else {
            list_problem(&list_titles(ui), wanted)
        };
        let matched = library.get_matched_count();
        let counted = usize::try_from(matched).is_ok_and(|count| count == wanted.len());
        let pressed = library.get_local_only_filter() == on;
        if let Some(credit) = credit {
            credit
                .drives("LibraryModel.filters_changed")
                .judge(problem.is_none() && counted && pressed);
        }
        if let Some(why) = problem {
            ctx.expect(false, "filter-my-designs", why);
        }
        ctx.expect(
            counted,
            "filter-my-designs",
            format!("matched_count is {matched}, expected {}", wanted.len()),
        );
        ctx.expect(
            pressed,
            "filter-my-designs",
            format!("My Designs Only is {}, expected {on}", !on),
        );
    }
    set_height(ctx.app, DEFAULT_SIZE.1);
}

/// A refractive-index range no design has: the list must empty and say so; Reset Filters must
/// bring every design back.
fn force_empty_state(ctx: &mut Ctx<'_>, ui: &MainWindow, total: usize) {
    let library = ui.global::<LibraryModel>();
    library.set_ri_filter_min(2.99);
    library.invoke_filters_changed();
    let emptied = ctx.wait_for(
        "an impossible RI range empties the list",
        Duration::from_secs(8),
        || list_len(ui) == 0,
    );
    Credit::callback("LibraryModel.filters_changed").judge(emptied);
    // The empty-state card is instantiated by the pump after the model changed, and only while
    // the library list is not folded onto its rail.
    ensure_library_open(ctx);
    let app = &*ctx.app;
    nudge_layout(app);
    let message = wait_until(Duration::from_secs(10), || {
        app.main_view().has("No designs found")
    });
    ctx.expect(
        message,
        "library-empty-state",
        "the list is empty but no \"No designs found\" message is shown",
    );
    ctx.sweep_main_at_sizes("library empty state");
    set_height(ctx.app, PANEL_HEIGHT);
    let credit = ctx.press_or_drive(Control::named("Reset Filters"), |app| {
        let library = app.ui().global::<LibraryModel>();
        library.set_ri_filter_min(library.get_ri_bounds_min());
        library.invoke_filters_changed();
    });
    let restored = ctx.wait_for(
        "Reset Filters shows every design again",
        Duration::from_secs(8),
        || list_len(ui) == total,
    );
    if let Some(credit) = credit {
        credit.drives("LibraryModel.filters_changed").judge(restored);
    }
    set_height(ctx.app, DEFAULT_SIZE.1);
}
