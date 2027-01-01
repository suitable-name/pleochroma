//! Scenarios: the design library on a seeded set of designs -- listing, search, filters,
//! selection with the viewer tabs, and click-everything with data.
//!
//! Every scenario starts with `ctx.relaunch_with_library(&library_designs())`, which seeds the
//! library database and relaunches the app; the click-everything pass launches the app on the
//! same designs in its `prepare` step, after every control that changed something.

mod click_pass;
mod held;
mod placeholder;
mod rest;
mod search;
mod size_line;
mod texts;

use super::{Piece, Scenario, dialogs, existing_install, main_window::select_top_tab};
use crate::support::{
    Ctx, ElementHandle, HarnessApp,
    app::{pump, wait_until},
    driving, library_designs,
};
use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, ParametersModel, PreferencesModel, SolidPreviewModel,
    ViewportModel, harness_routes::control::Control, harness_support,
};
use pleochroma_solid::raster::SolidStyle;
use slint::{
    ComponentHandle, Model, platform::PointerEventButton, private_unstable_api::re_exports::WindowInner,
};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// Number of rows the library list shows.
fn list_len(ui: &MainWindow) -> usize {
    ui.global::<LibraryModel>().get_diagram_list().row_count()
}

/// The titles of the listed designs, in list order.
fn list_titles(ui: &MainWindow) -> Vec<String> {
    let list = ui.global::<LibraryModel>().get_diagram_list();
    (0..list.row_count())
        .filter_map(|i| list.row_data(i))
        .map(|row| row.title.to_string())
        .collect()
}

/// Selects list row `index` by pressing its list item (labelled with the design title). A row
/// that cannot be pressed is a finding, and `select_diagram` is then driven. Returns the
/// design's id and title.
pub(super) fn select_row(ctx: &mut Ctx<'_>, index: usize) -> Option<(i32, String)> {
    // The folded library has no rows on screen.
    ensure_library_open(ctx);
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let row = library.get_diagram_list().row_data(index)?;
    let title = row.title.to_string();
    let item = Control::starting(&title).role(AccessibleRole::ListItem);
    let credit = ctx.press_or_drive(item, |app| {
        app.ui().global::<LibraryModel>().invoke_select_diagram(row.id);
    });
    pump(150);
    if let Some(credit) = credit {
        credit
            .drives("LibraryModel.select_diagram")
            .judge(library.get_requested_entry_id() == row.id);
    }
    Some((row.id, title))
}

/// Whether some label of the main window contains `needle` (case-insensitive).
fn window_mentions(app: &HarnessApp, needle: &str) -> bool {
    let needle = needle.to_lowercase();
    app.main_view()
        .labels()
        .iter()
        .any(|label| label.to_lowercase().contains(&needle))
}

/// Forces the layout pass the testing backend never runs by itself (its mock renderer draws
/// nothing, so a `ListView` or an `if` card that appeared after a model change is instantiated
/// only when something evaluates the layout): the window is resized by one pixel and back, which
/// invalidates and re-solves every layout, and the geometry of all controls is read.
///
/// The HEIGHT is nudged, never the width: a width change re-runs `sync_library_auto_collapse`
/// (`window_state.slint`), which folds the library back onto its rail inside the auto-collapse
/// band (1366 px is in it), and that would remove the list rows and the empty-state card.
fn nudge_layout(app: &HarnessApp) {
    let window = app.ui().window();
    let size = window.size().to_logical(window.scale_factor());
    window.set_size(slint::LogicalSize::new(size.width, size.height + 1.0));
    pump(30);
    window.set_size(size);
    pump(30);
    let _ = app.main_view().controls();
}

/// Opens the library list by its rail button when the window folded it onto its rail. At the
/// harness's 1366 px width the library folds (`library_wants_auto_collapse` in
/// `window_state.slint`, below about 1386 px without the guide), so the window shows
/// `CollapsedLibraryRail` instead of `DiagramListView` and no list row or "No designs found"
/// card exists to find.
fn open_library(app: &HarnessApp) -> Result<(), String> {
    let library = app.ui().global::<LibraryModel>();
    if !library.get_panel_collapsed() {
        return Ok(());
    }
    let credit = driving::press(app, Control::named("Show the Library List"))?;
    let open = !library.get_panel_collapsed();
    credit.judge(open);
    if !open {
        return Err("the library list stayed folded on its rail".to_owned());
    }
    nudge_layout(app);
    Ok(())
}

/// [`open_library`]; a list that does not open is a finding, and the model then opens it.
pub(super) fn ensure_library_open(ctx: &mut Ctx<'_>) {
    if let Err(why) = open_library(ctx.app) {
        ctx.expect(false, "library-folded", why);
        ctx.app.ui().global::<LibraryModel>().set_panel_collapsed(false);
        pump(100);
        nudge_layout(ctx.app);
    }
}

/// How many pieces the library click-everything pass is cut into: each piece presses its share
/// of the controls (see `Piece::part`).
const CLICK_PARTS: usize = 3;

/// The pieces of this file.
pub fn pieces() -> Vec<Piece> {
    let mut all: Vec<Piece> = vec![
        Scenario {
            name: "library_lists_seeded_designs",
            seed: existing_install,
            run: library_lists_seeded_designs,
        }
        .into(),
        Scenario {
            name: "library_search_and_filters",
            seed: existing_install,
            run: search::library_search_and_filters,
        }
        .into(),
        Scenario {
            name: "library_select_shows_detail",
            seed: existing_install,
            run: library_select_shows_detail,
        }
        .into(),
        Scenario {
            name: "the_library_list_has_a_role_and_moves_to_its_ends",
            seed: existing_install,
            run: the_library_list_has_a_role_and_moves_to_its_ends,
        }
        .into(),
        Scenario {
            name: "library_click_opens_design",
            seed: existing_install,
            run: library_click_opens_design,
        }
        .into(),
        Scenario {
            name: "only_the_last_selected_row_opens",
            seed: existing_install,
            run: rest::only_the_last_selected_row_opens,
        }
        .into(),
        Scenario {
            name: "the_line_follows_the_end_of_a_run_and_an_undo",
            seed: existing_install,
            run: held::the_line_follows_the_end_of_a_run_and_an_undo,
        }
        .into(),
        Scenario {
            name: "the_held_row_follows_a_real_run",
            seed: existing_install,
            run: held::the_held_row_follows_a_real_run,
        }
        .into(),
        Scenario {
            name: "a_click_that_waits_for_a_solve_opens_when_it_ends",
            seed: existing_install,
            run: held::a_click_that_waits_for_a_solve_opens_when_it_ends,
        }
        .into(),
        Scenario {
            name: "the_library_header_counts_in_the_window",
            seed: existing_install,
            run: texts::the_library_header_counts_in_the_window,
        }
        .into(),
        Scenario {
            name: "the_filter_banner_counts_in_words_in_the_window",
            seed: existing_install,
            run: texts::the_filter_banner_counts_in_words_in_the_window,
        }
        .into(),
        Scenario {
            name: "a_library_design_shows_its_own_width",
            seed: existing_install,
            run: size_line::a_library_design_shows_its_own_width,
        }
        .into(),
        Scenario {
            name: "library_stone_follows_high_contrast",
            seed: existing_install,
            run: library_stone_follows_high_contrast,
        }
        .into(),
    ];
    for index in 0..CLICK_PARTS {
        all.push(
            Piece::new(
                format!(
                    "library_click_everything_with_data:{}of{CLICK_PARTS}",
                    index + 1
                ),
                existing_install,
                click_pass::library_click_everything_with_data,
            )
            .part(index, CLICK_PARTS),
        );
    }
    all
}

/// The seeded designs (see `library_designs`). Proves the list shows exactly
/// those, by title, with matching counts, and sweeps clean.
fn library_lists_seeded_designs(ctx: &mut Ctx<'_>) {
    let designs = library_designs();
    if !ctx.relaunch_with_library(&designs) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let titles = list_titles(&ui);
    let seeded = designs.len();
    ctx.expect(
        titles.len() == seeded,
        "library-row-count",
        format!(
            "{} row(s) listed for {seeded} seeded design(s)",
            titles.len()
        ),
    );
    for design in &designs {
        let wanted = design.title.to_lowercase();
        let listed = titles.iter().any(|t| t.to_lowercase().contains(&wanted));
        ctx.expect(
            listed,
            "library-title",
            format!(
                "the design {:?} is not in the list {titles:?}",
                design.title
            ),
        );
    }
    ctx.expect(
        usize::try_from(library.get_total_count()).is_ok_and(|n| n == seeded)
            && usize::try_from(library.get_matched_count()).is_ok_and(|n| n == seeded),
        "library-counts",
        format!(
            "total_count={}, matched_count={}",
            library.get_total_count(),
            library.get_matched_count()
        ),
    );
    ensure_library_open(ctx);
    // The ListView instantiates its rows when its viewport is laid out, a pass after the model
    // changed: give it real pumps before concluding nothing is drawn.
    let app = &*ctx.app;
    nudge_layout(app);
    let drawn = wait_until(Duration::from_secs(10), || {
        app.main_view()
            .elements()
            .into_iter()
            .any(|e| e.accessible_role() == Some(AccessibleRole::ListItem))
    });
    ctx.expect(
        drawn,
        "library-rows-visible",
        "no list item is drawn although the model holds rows",
    );
    ctx.check_health("library listed");
    ctx.sweep_main_at_sizes("library with seeded designs");
}

/// Selects designs and visits the three viewer tabs. Proves the selection id, the detail title,
/// the cutting instructions and the title drawn on screen follow the selected design.
fn library_select_shows_detail(ctx: &mut Ctx<'_>) {
    let designs = library_designs();
    if !ctx.relaunch_with_library(&designs) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let Some((id, title)) = select_row(ctx, 0) else {
        ctx.expect(false, "library-select", "the library list is empty");
        return;
    };
    let needle = title.to_lowercase();
    ctx.wait_for(
        "the detail follows the selection",
        Duration::from_secs(8),
        || {
            library.get_selected_entry_id() == id
                && library
                    .get_current_detail()
                    .title
                    .to_lowercase()
                    .contains(&needle)
        },
    );
    let title_drawn = window_mentions(ctx.app, &title);
    ctx.expect(
        title_drawn,
        "detail-title-drawn",
        format!("no label of the 3D tab mentions {title:?}"),
    );
    ctx.check_health("design selected");
    ctx.sweep_main_at_sizes("library design selected: 3D tab");

    select_top_tab(ctx, 1);
    ctx.wait_for("cutting instructions load", Duration::from_secs(8), || {
        library.get_current_angles().row_count() > 0
    });
    ctx.check_health("Cutting Instructions tab");
    ctx.sweep_main_at_sizes("library design selected: Cutting Instructions tab");

    select_top_tab(ctx, 2);
    pump(300);
    let files = library.get_current_files();
    match files.row_data(0) {
        Some(file) => {
            let drawn = window_mentions(ctx.app, &file.name);
            ctx.expect(
                drawn,
                "files-listed",
                format!("the file {:?} is in the model but not drawn", file.name),
            );
        }
        None => {
            ctx.expect(false, "files-listed", "the selected design lists no files");
        }
    }
    ctx.check_health("Files tab");
    ctx.sweep_main_at_sizes("library design selected: Files tab");

    // A second selection replaces the detail.
    select_top_tab(ctx, 0);
    let Some((second_id, second_title)) = select_row(ctx, 1) else {
        ctx.expect(false, "library-select", "the library has no second row");
        return;
    };
    let second = second_title.to_lowercase();
    ctx.wait_for(
        "the detail switches to the second design",
        Duration::from_secs(8),
        || {
            library.get_selected_entry_id() == second_id
                && library
                    .get_current_detail()
                    .title
                    .to_lowercase()
                    .contains(&second)
        },
    );
    ctx.check_health("second design selected");
    placeholder::check(ctx, &ui);
}

/// Whether the item that holds the keyboard is the element itself: same place.
pub(super) fn holds_keyboard(ui: &MainWindow, element: &ElementHandle) -> bool {
    let focused = WindowInner::from_pub(ui.window())
        .focus_item
        .borrow()
        .upgrade();
    let Some(item) = focused else {
        return false;
    };
    let origin = item.map_to_window(item.geometry().origin);
    let at = element.absolute_position();
    (origin.x - at.x).abs() < 0.5 && (origin.y - at.y).abs() < 0.5
}

/// The list of the real library: Tab reaches it, End and Home go to its ends, and the arrows go
/// on from the card that was clicked.
fn the_library_list_has_a_role_and_moves_to_its_ends(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    ensure_library_open(ctx);
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let rows: Vec<_> = library.get_diagram_list().iter().collect();
    let list = ctx.app.main_view().by_label("Library Designs").into_iter().next();
    let (Some(list), Some(fourth), Some(bottom)) = (list, rows.get(3), rows.last()) else {
        ctx.expect(false, "library-list", "no list with the role and four designs");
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
    if !ctx.expect(reached, "library-list-tab", "Tab never reaches the list") {
        return;
    }
    ctx.press("End");
    pump(300);
    let at_end = library.get_cursor_id();
    let built = window_mentions(ctx.app, &bottom.title);
    ctx.expect(
        at_end == bottom.id && built,
        "library-list-end",
        format!("End: cursor {at_end}, last card built {built}"),
    );
    ctx.press("Home");
    pump(300);
    let at_home = library.get_cursor_id();
    ctx.expect(
        rows.first().is_some_and(|row| row.id == at_home),
        "library-list-home",
        format!("Home: cursor {at_home}"),
    );
    if select_row_by_click(ctx.app, 2).is_none() {
        ctx.expect(false, "library-select", "the third card could not be clicked");
        return;
    }
    ctx.press("Down");
    pump(300);
    let after = library.get_cursor_id();
    ctx.expect(
        after == fourth.id,
        "library-list-down",
        format!("Down after a click on the third card: cursor {after}"),
    );
}

/// Clicks the card of list row `index` with the pointer.
fn select_row_by_click(app: &HarnessApp, index: usize) -> Option<()> {
    let row = app.ui().global::<LibraryModel>().get_diagram_list().row_data(index)?;
    let card = app.main_view().elements().into_iter().find(|element| {
        element.accessible_role() == Some(AccessibleRole::ListItem)
            && element
                .accessible_label()
                .is_some_and(|label| label.starts_with(row.title.as_str()))
    })?;
    card.mock_single_click(PointerEventButton::Left);
    pump(150);
    Some(())
}

/// A click on a library row opens the design for editing by itself once the selection has rested,
/// without moving the place or the side panel's open tab. With unsaved changes in the open design
/// the next click is held back: the row is shown view-only (`view_only_reason` 1), the editor
/// keeps its design, and "Back to <name>" (`edit_view_entered`) hands the picture back.
fn library_click_opens_design(ctx: &mut Ctx<'_>) {
    const OPEN_BOUND: Duration = Duration::from_secs(30);
    let designs = library_designs();
    if !ctx.relaunch_with_library(&designs) {
        return;
    }
    ensure_library_open(ctx);
    let ui = ctx.app.ui().clone_strong();
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    let panel = ui.global::<ParametersModel>();
    // The Lighting tab is the one open: a click on a row keeps it.
    panel.invoke_show_panel(2);
    pump(200);
    let Some((first_id, _)) = select_row(ctx, 0) else {
        ctx.expect(false, "library-select", "the library list is empty");
        return;
    };
    if !ctx.wait_for("the clicked design opens in the editor", OPEN_BOUND, || {
        viewport.get_view_owner() == 1 && editor.get_tiers().row_count() > 0
    }) {
        return;
    }
    ctx.expect(
        ui.get_active_tab() == 0 && panel.get_panel_tab() == 2,
        "click-keeps-place-and-tab",
        format!(
            "a click on a row moved the place to {} or the side panel to tab {} (expected 0 and 2)",
            ui.get_active_tab(),
            panel.get_panel_tab()
        ),
    );
    ctx.expect(
        ui.global::<LibraryModel>().get_selected_entry_id() == first_id
            && viewport.get_view_only_reason() == 0,
        "click-opens-clean",
        "the opened design is not the clicked row's, or a hold-back reason is still set",
    );
    ctx.check_health("library click opened the design");
    ctx.sweep_main_at_sizes("library click opened the design");

    // An unsaved change holds the next click back.
    if !ctx.expect(
        dialogs::nudge_first_tier(&ui),
        "edit-design",
        "nudging tier 0 did not change the design (setup of the scenario failed)",
    ) {
        return;
    }
    let edited = harness_support::editor_design_dump();
    if !ctx.expect(edited.is_some(), "edit-design", "no design is open") {
        return;
    }
    if select_row(ctx, 1).is_none() {
        ctx.expect(false, "library-select", "the library has no second row");
        return;
    }
    ctx.wait_for(
        "the second click is held back as view-only (reason 1)",
        Duration::from_secs(10),
        || viewport.get_view_only_reason() == 1,
    );
    ctx.expect(
        harness_support::editor_design_dump() == edited,
        "click-keeps-unsaved-design",
        "the editor's design changed although it had unsaved changes",
    );
    ctx.check_health("library click held back");
    ctx.sweep_main_at_sizes("library click held back: view-only line");

    // "Back to <name>" hands the picture back without loading anything.
    ui.invoke_edit_view_entered();
    let back_reached = ctx.wait_for(
        "Back to the open design shows the editor's design again",
        Duration::from_secs(10),
        || viewport.get_view_owner() == 1 && viewport.get_view_only_reason() == 0,
    );
    if !back_reached {
        // Names the cause of a timeout: a refresh that is still on its way (solve running), a
        // library row that took the picture again (owner 2), or a Back that found nothing to
        // hand back (owner 1 with the reason still set).
        ctx.report.note(format!(
            "library: Back did not restore the picture: view_owner {}, view_only_reason {}, \
             selected entry {}, has_design {}, solve_running {}, deep_solve_running {}, \
             optimize_running {}",
            viewport.get_view_owner(),
            viewport.get_view_only_reason(),
            ui.global::<LibraryModel>().get_selected_entry_id(),
            editor.get_has_design(),
            editor.get_solve_running(),
            editor.get_deep_solve_running(),
            editor.get_optimize_running(),
        ));
    }
    ctx.expect(
        harness_support::editor_design_dump() == edited,
        "back-keeps-design",
        "Back to the design changed the editor's design",
    );
    ctx.check_health("library click, back to the design");
}

/// Whether the Solid picture holds a pixel of exactly `ink`.
fn solid_picture_holds(ui: &MainWindow, ink: [u8; 3]) -> bool {
    ui.global::<SolidPreviewModel>()
        .get_image()
        .to_rgba8()
        .is_some_and(|picture| {
            picture
                .as_slice()
                .iter()
                .any(|pixel| [pixel.r, pixel.g, pixel.b] == ink)
        })
}

/// Switches High Contrast the way the Preferences do.
fn set_high_contrast(ui: &MainWindow, on: bool) {
    let preferences = ui.global::<PreferencesModel>();
    preferences.set_high_contrast(on);
    preferences.invoke_high_contrast_changed(on);
}

/// A library row shown view-only follows the High Contrast setting at once, both ways. No design
/// is planned for it, so the palette cannot come with a plan. The marker line shows which palette
/// is drawn: its color is in no other part of the picture.
fn library_stone_follows_high_contrast(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    ensure_library_open(ctx);
    let ui = ctx.app.ui().clone_strong();
    let viewport = ui.global::<ViewportModel>();
    let selected = select_row(ctx, 0).is_some();
    let opened = selected
        && ctx.wait_for(
            "the clicked design opens in the editor",
            Duration::from_secs(30),
            || viewport.get_view_owner() == 1,
        );
    // An unsaved change keeps the next row view-only.
    if !opened || !dialogs::nudge_first_tier(&ui) || select_row(ctx, 1).is_none() {
        ctx.expect(false, "library-view-only", "no row could be held view-only");
        return;
    }
    let normal = SolidStyle::viewport().marker_color;
    let high = SolidStyle::high_contrast().marker_color;
    ctx.wait_for(
        "the held row is drawn in the normal palette",
        Duration::from_secs(20),
        || viewport.get_view_owner() == 2 && solid_picture_holds(&ui, normal),
    );
    for (on, wanted, other) in [(true, high, normal), (false, normal, high)] {
        set_high_contrast(&ui, on);
        ctx.wait_for(
            &format!("the held row is drawn with High Contrast {on}"),
            Duration::from_secs(20),
            || solid_picture_holds(&ui, wanted) && !solid_picture_holds(&ui, other),
        );
        ctx.expect(
            viewport.get_view_owner() == 2,
            "library-stone-stays",
            "the switch took the library stone out of the picture",
        );
    }
    ctx.check_health("library stone in both palettes");
}
