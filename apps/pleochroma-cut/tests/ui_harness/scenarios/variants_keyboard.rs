//! Scenarios: the Variants list takes the keyboard, a long list is virtualised, and a window
//! that goes mid-gesture leaves nothing behind.
//!
//! The window offers no query for "has focus", so the focus is proved by what a key does: Tab
//! moves on, and the key under test is pressed after every Tab until the form, the menu or the
//! open it should cause happens.

mod questions;

use super::{
    Scenario,
    editor::{Card, template_design},
    existing_install, files,
    variants_late::stored_variants,
    vault_held_save,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    driving::stroke,
    reach,
};
use pleochroma_cut::{
    EditorModel, MainWindow, TrialsModel, VariantsModel,
    harness_effects::judges::variants::{
        Reopened, opened_problem, reopened_problem, virtualised_problem,
    },
    harness_support,
};
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// `EditorModel.inspector_tab` of the History tab.
const HISTORY_TAB: i32 = 4;
/// `VariantsModel.view` of the Variants view.
const VARIANTS_VIEW: i32 = 1;
/// `VariantsModel.view` of the Trials view.
const TRIALS_VIEW: i32 = 2;
/// Tab presses before a key route is given up on.
const MAX_TABS: usize = 120;
/// How long a save or an open may take.
const SETTLE: Duration = Duration::from_secs(30);
/// Variants saved for the keyboard routes.
const FEW: usize = 3;
/// Variants saved for the long list.
const MANY: usize = 30;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "variants_list_keyboard_routes",
            seed: existing_install,
            run: keyboard_routes,
        },
        Scenario {
            name: "variants_long_list_is_virtualised",
            seed: existing_install,
            run: long_list,
        },
        Scenario {
            name: "variants_keyboard_reaches_the_last_card",
            seed: existing_install,
            run: last_card,
        },
        Scenario {
            name: "variants_window_closed_mid_gesture",
            seed: existing_install,
            run: closed_mid_gesture,
        },
        Scenario {
            name: "a_handle_kept_after_its_window_saves_nothing",
            seed: existing_install,
            run: kept_handle_saves_nothing,
        },
        Scenario {
            name: "renaming_a_variant_keeps_the_card_and_its_keyboard",
            seed: existing_install,
            run: rename_keeps_the_card,
        },
        Scenario {
            name: "a_card_gets_its_picture_after_it_is_shown",
            seed: existing_install,
            run: pictures_come,
        },
        Scenario {
            name: "the_wired_delete_question",
            seed: existing_install,
            run: questions::wired_delete_question,
        },
        Scenario {
            name: "the_comparison_keeps_the_tier_selected",
            seed: existing_install,
            run: questions::comparison_keeps_the_tier,
        },
    ]
}

/// Once the window's state is let go, the Trials view's "Save as Variant" of the old model saves
/// nothing. Fails if a trial is still stored after the release.
fn kept_handle_saves_nothing(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_variants_view(ctx) {
        return;
    }
    // The Trials list is filled only while its view is on screen.
    ui.global::<VariantsModel>().set_view(TRIALS_VIEW);
    pump(400);
    ui.global::<TrialsModel>().invoke_keep_trial();
    let kept = wait_until(SETTLE, || {
        ui.global::<TrialsModel>().get_rows().row_count() == 1
    });
    let number = ui
        .global::<TrialsModel>()
        .get_rows()
        .row_data(0)
        .map(|row| row.number);
    let Some(number) = number.filter(|_| kept) else {
        ctx.expect(false, "variants-handle-trial", "no trial was kept");
        return;
    };
    ui.global::<TrialsModel>().invoke_select(number);
    pump(400);
    let before = stored_variants();
    harness_support::release_window_state();
    pump(300);
    ui.global::<TrialsModel>().invoke_save_as_variant();
    pump(600);
    ctx.expect(
        before.is_ok() && stored_variants() == before,
        "variants-handle-saved",
        format!(
            "the library held {before:?} variants, now {:?}",
            stored_variants()
        ),
    );
    drop(ui);
    if let Err(reason) = ctx.app.relaunch(ctx.profile, &ctx.seed) {
        ctx.expect(false, "variants-reopen", reason);
        return;
    }
    pump(1_000);
    ctx.check_health("a trial saved through a released window");
}

/// Renames the variant `id` in the library file, behind the view's back.
fn rename_in_library(id: i64, name: &str) -> bool {
    harness_support::database_path().to_str().is_some_and(|path| {
        pleochroma_vault::db::sqlite::Database::new(Some(path))
            .is_ok_and(|db| db.rename_variant(id, name).is_ok())
    })
}

/// A changed name is written into the card that is there: the list keeps its model, and the
/// card keeps the keyboard.
fn rename_keeps_the_card(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_variants_view(ctx)
        || !ctx.expect(
            save_variants(&ui, FEW),
            "variants-saved",
            "the variants were not saved",
        )
    {
        return;
    }
    let variants = ui.global::<VariantsModel>();
    let model = variants.get_rows();
    let Some(second) = model.row_data(1) else {
        ctx.expect(false, "variants-rename-focus", "the second variant is missing");
        return;
    };
    let Some(id) = second.key.parse::<i64>().ok().filter(|_| tab_to_card(ctx.app, &ui, &second.key)) else {
        ctx.expect(false, "variants-rename-focus", "Tab never reached the second card");
        return;
    };
    let renamed = rename_in_library(id, "Renamed");
    variants.invoke_refresh();
    let shown = wait_until(SETTLE, || {
        variants
            .get_rows()
            .iter()
            .any(|row| row.key == second.key && row.name == "Renamed")
    });
    pump(200);
    ctx.expect(
        renamed && shown && variants.get_rows() == model,
        "variants-rename-model",
        "the name did not arrive in the same list",
    );
    ctx.expect(
        focused_card(ctx.app).as_ref() == Some(&second.key),
        "variants-rename-keyboard",
        format!("the keyboard is on {:?}", focused_card(ctx.app)),
    );
    ctx.check_health("rename under a focused card");
}

fn pictures_come(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_variants_view(ctx)
        || !ctx.expect(
            save_variants(&ui, FEW),
            "variants-saved",
            "the variants were not saved",
        )
    {
        return;
    }
    let variants = ui.global::<VariantsModel>();
    let came = wait_until(SETTLE, || {
        variants
            .get_rows()
            .iter()
            .all(|row| row.has_picture && !row.picture_loading)
    });
    ctx.expect(came, "variants-pictures", "a picture never came");
    ctx.check_health("pictures of the shown cards");
}

/// A design, the History tab's Variants view on screen. `false` when no design came up.
fn open_variants_view(ctx: &mut Ctx<'_>) -> bool {
    if !template_design(ctx, Card::First) {
        return false;
    }
    let ui = ctx.app.ui();
    ui.global::<EditorModel>().set_inspector_tab(HISTORY_TAB);
    ui.global::<VariantsModel>().set_view(VARIANTS_VIEW);
    ui.global::<VariantsModel>().invoke_refresh();
    pump(300);
    true
}

/// Saves the design as `count` variants through the form; `true` when all of them are listed.
fn save_variants(ui: &MainWindow, count: usize) -> bool {
    let variants = ui.global::<VariantsModel>();
    for number in 0..count {
        variants.invoke_begin_save(-1);
        pump(50);
        variants.set_form_name(format!("Key {number}").into());
        variants.invoke_submit_form();
        let saved = wait_until(SETTLE, || {
            !variants.get_busy() && variants.get_rows().row_count() == number + 1
        });
        if !saved {
            return false;
        }
    }
    true
}

/// Whether a variant card has the keyboard focus: the card reports it as its selected list item
/// (`accessible-item-selected: row_keys.has-focus`), and no other control of the page is a
/// `VariantRowView`.
fn card_has_focus(app: &HarnessApp) -> bool {
    focused_card(app).is_some()
}

/// The saved key on the focused card, resolved from the card's accessible name and its row.
fn focused_card(app: &HarnessApp) -> Option<slint::SharedString> {
    let cards = app.main_view()
        .root
        .query_descendants()
        .match_inherits("VariantRowView")
        .match_accessible_role(AccessibleRole::ListItem)
        .find_all();
    let mut focused = cards.iter().filter(|card| card.accessible_item_selected() == Some(true));
    let label = focused.next()?.accessible_label()?;
    if focused.next().is_some() {
        return None;
    }
    let rows = app.ui().global::<VariantsModel>().get_rows();
    let mut matching = rows.iter().filter_map(|row| {
        let working = if row.opened_from { ", working from this one" } else { "" };
        (label == format!("{}{working}, {}", row.name, row.age)).then_some(row.key)
    });
    let key = matching.next()?;
    matching.next().is_none().then_some(key)
}

fn tab_to_card(app: &HarnessApp, ui: &MainWindow, key: &str) -> bool {
    for _ in 0..MAX_TABS {
        stroke(ui.window(), Key::Tab);
        if focused_card(app).as_deref() == Some(key) {
            return true;
        }
    }
    false
}

/// Presses Tab until a card has the focus, then presses `key` once on it, and does that for up
/// to [`MAX_TABS`] tabs until `reached` holds. The key is never pressed on anything but a card,
/// so no unrelated button is ever activated. `true` when `reached` held.
fn tab_until(
    app: &HarnessApp,
    ui: &MainWindow,
    key: Key,
    mut reached: impl FnMut() -> bool,
) -> bool {
    for _ in 0..MAX_TABS {
        stroke(ui.window(), Key::Tab);
        if !card_has_focus(app) {
            continue;
        }
        stroke(ui.window(), key);
        if reached() {
            return true;
        }
        // Opening a variant loads it on a worker; wait for that answer before the next Tab.
        let variants = ui.global::<VariantsModel>();
        if variants.get_busy() {
            if !wait_until(SETTLE, || !variants.get_busy()) {
                return false;
            }
            if reached() {
                return true;
            }
        }
    }
    false
}

/// Rename, Note, Delete, the menu and Open are all reachable from a
/// card with the keyboard alone: F2 opens the rename form, Delete the question, Space the menu
/// (arrows move in it, Enter chooses, Escape closes) and Enter opens the variant.
fn keyboard_routes(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_variants_view(ctx) {
        return;
    }
    if !ctx.expect(
        save_variants(&ui, FEW),
        "variants-saved",
        "the variants were not saved",
    ) {
        return;
    }
    let variants = ui.global::<VariantsModel>();

    let renamed = tab_until(ctx.app, &ui, Key::F2, || variants.get_form_mode() == 2);
    ctx.expect(
        renamed,
        "variants-key-f2",
        "Tab and F2 never opened the rename form",
    );
    variants.invoke_cancel_form();
    pump(100);

    let asked = tab_until(ctx.app, &ui, Key::Delete, || variants.get_form_mode() == 4);
    ctx.expect(
        asked,
        "variants-key-delete",
        "Tab and Delete never asked before deleting",
    );
    variants.invoke_cancel_form();
    pump(100);

    // Space opens the menu of the card: Down moves to "Note", Enter chooses it.
    let menu = tab_until(ctx.app, &ui, Key::Space, || {
        !variants.get_menu_entry().key.is_empty()
    });
    ctx.expect(
        menu,
        "variants-key-space",
        "Tab and Space never opened a card's menu",
    );
    if menu {
        stroke(ui.window(), Key::DownArrow);
        stroke(ui.window(), Key::Return);
        ctx.expect(
            variants.get_form_mode() == 3,
            "variants-menu-arrows",
            "Down and Enter in the menu did not choose \"Note\"",
        );
        variants.invoke_cancel_form();
        pump(100);
    }

    questions::rename_by_screen_reader(ctx, &ui, &variants);
    enter_opens_the_shown_variant(ctx, &ui, &variants);
    wait_until(SETTLE, || !variants.get_busy());
    ctx.check_health("variants list used with the keyboard");
}

/// How many variant cards the list has built.
fn cards_built(app: &HarnessApp) -> usize {
    app.main_view()
        .root
        .query_descendants()
        .match_inherits("VariantRowView")
        .find_all()
        .len()
}

/// Enter on a focused card opens the variant that card shows.
/// The card that is already the working-from one is skipped.
fn enter_opens_the_shown_variant(ctx: &mut Ctx<'_>, ui: &MainWindow, variants: &VariantsModel<'_>) {
    let working = || {
        variants
            .get_rows()
            .iter()
            .find(|row| row.opened_from)
            .map(|row| row.key)
    };
    let rows = variants.get_rows().row_count();
    if !ctx.expect(rows == FEW, "variants-key-enter", format!("the model shows {rows} rows")) {
        return;
    }
    for _ in 0..MAX_TABS {
        stroke(ui.window(), Key::Tab);
        let Some(focused) = focused_card(ctx.app) else {
            continue;
        };
        if working().as_ref() == Some(&focused) {
            continue;
        }
        let wanted = Some(focused);
        let before = working();
        stroke(ui.window(), Key::Return);
        let reached = reach("the opened variant is the working one", SETTLE, || {
            working() != before && !variants.get_busy()
        });
        let now = working();
        let problem = opened_problem(before.as_deref(), wanted.as_deref(), now.as_deref())
            .or_else(|| reached.err());
        if let Some(problem) = problem {
            ctx.expect(
                false,
                "variants-key-enter",
                format!(
                    "{problem}: busy {}, toast {:?} ({})",
                    variants.get_busy(),
                    ui.get_toast_message(),
                    ui.get_toast_type()
                ),
            );
        }
        return;
    }
    ctx.expect(
        false,
        "variants-key-enter",
        "Tab never reached the card of another variant",
    );
}

/// A long list keeps every row in its model but builds only the cards the `ListView` shows.
fn long_list(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_variants_view(ctx) {
        return;
    }
    if !ctx.expect(
        save_variants(&ui, MANY),
        "variants-saved",
        "the variants were not saved",
    ) {
        return;
    }
    let rows = ui.global::<VariantsModel>().get_rows().row_count();
    ctx.expect(
        rows == MANY,
        "variants-rows",
        format!("the model holds {rows} rows, not {MANY}"),
    );
    let problem = virtualised_problem(cards_built(ctx.app), MANY);
    ctx.expect(
        problem.is_none(),
        "variants-virtualised",
        problem.unwrap_or_default(),
    );
    ctx.check_health("long variants list");
}

/// Variants of one name for the keyboard walk to the last card.
const DUPLICATES: usize = 12;

/// Whether `card` lies wholly inside both the variants list and the window.
fn on_screen(app: &HarnessApp, card: &uiprobe::ElementHandle) -> bool {
    let lists = app
        .main_view()
        .root
        .query_descendants()
        .match_accessible_role(AccessibleRole::List)
        .find_all();
    let Some(list) = lists
        .iter()
        .find(|list| list.accessible_label().as_deref() == Some("Variants"))
    else {
        return false;
    };
    let window = app.ui().window();
    let height = window.size().to_logical(window.scale_factor()).height;
    let (top, bottom) = (
        card.absolute_position().y,
        card.absolute_position().y + card.size().height,
    );
    let list_top = list.absolute_position().y;
    top >= list_top - 0.5
        && bottom <= list_top + list.size().height + 0.5
        && top >= 0.0
        && bottom <= height
}

/// With twelve variants of one name, Tab alone walks to the last card, which
/// is told apart by its own note, and that card is on screen; no card of another note stands in
/// for it, and Enter opens exactly it. Fails without the scroll on focus: the list only builds
/// the cards it shows, so Tab leaves it after the fourth and the last note is never focused.
fn last_card(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_variants_view(ctx) {
        return;
    }
    let variants = ui.global::<VariantsModel>();
    for number in 0..DUPLICATES {
        variants.invoke_begin_save(-1);
        pump(50);
        variants.set_form_name("Trial".into());
        variants.set_form_note(format!("token {number} end").into());
        variants.invoke_submit_form();
        let saved = wait_until(SETTLE, || {
            !variants.get_busy() && variants.get_rows().row_count() == number + 1
        });
        if !ctx.expect(saved, "variants-saved", "a variant was not saved") {
            return;
        }
    }
    // The oldest is listed last; "token 1 end" is not a part of "token 11 end".
    let wanted = "token 0 end";
    let mut found = None;
    let mut seen = Vec::new();
    for _ in 0..MAX_TABS {
        stroke(ui.window(), Key::Tab);
        let focused = ctx
            .app
            .main_view()
            .root
            .query_descendants()
            .match_inherits("VariantRowView")
            .match_accessible_role(AccessibleRole::ListItem)
            .find_all()
            .into_iter()
            .find(|card| card.accessible_item_selected() == Some(true));
        let Some(card) = focused else {
            continue;
        };
        let description = card
            .accessible_description()
            .unwrap_or_default()
            .to_string();
        if description.starts_with(wanted) {
            found = Some(card);
            break;
        }
        seen.push(description);
    }
    let Some(card) = found else {
        ctx.expect(
            false,
            "variants-keyboard-last",
            format!("Tab never reached the last card; focused: {seen:?}"),
        );
        return;
    };
    let shown = on_screen(ctx.app, &card);
    ctx.expect(
        shown,
        "variants-keyboard-reveal",
        "the focused last card is not inside the list on screen",
    );
    ctx.expect(
        !variants
            .get_rows()
            .iter()
            .any(|row| row.opened_from && row.note == wanted),
        "variants-keyboard-before",
        "the last card was already the branch",
    );
    stroke(ui.window(), Key::Return);
    let opened = wait_until(SETTLE, || {
        !variants.get_busy()
            && variants
                .get_rows()
                .iter()
                .any(|row| row.opened_from && row.note == wanted)
    });
    ctx.expect(
        opened,
        "variants-keyboard-identity",
        "Enter did not open the card with the last note",
    );
    ctx.check_health("keyboard walk to the last variant");
}

/// A save waits for the library and its form is open when the window's state is let go. Nothing
/// is left set, the save still reaches the library, and the window that replaces it starts
/// without a busy mark or a form and lists what is stored.
fn closed_mid_gesture(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_variants_view(ctx) {
        return;
    }
    // The design gets its library row, by which the fresh window opens it again.
    if files::save_as(ctx, "gesture.psdd").is_none() {
        return;
    }
    if !ctx.expect(
        save_variants(&ui, 1),
        "variants-saved",
        "the variant was not saved",
    ) {
        return;
    }
    let Some(window) = close_during_a_save(ctx, ui) else {
        return;
    };
    if !ctx.restart("window closed during a save", || Ok(())) {
        return;
    }
    // Until the restart closed it the old window was still there and could show its answer, so
    // only what arrives from here on counts.
    let mark = harness_support::message_mark();
    pump(1_000);
    // The save was still in flight when the window went: its waiting future holds the window and
    // the state only weakly, so the old window is gone and its answer ran nothing.
    ctx.expect(
        window.upgrade().is_none(),
        "variants-job-holds-no-window",
        "the old main window is still alive: a job's continuation held it strongly",
    );
    judge_the_window_opened_again(ctx, mark);
    ctx.check_health("window reopened after a gesture was cut off");
}

/// Lets the window's state go while a save waits for the held library, then lets the library go
/// and waits for the save to land. `None` with a finding.
fn close_during_a_save(ctx: &mut Ctx<'_>, ui: MainWindow) -> Option<slint::Weak<MainWindow>> {
    let Some(hold) = harness_support::hold_design_library(Duration::from_secs(20)) else {
        ctx.expect(false, "variants-hold", "the design library could not be held");
        return None;
    };
    let variants = ui.global::<VariantsModel>();
    variants.invoke_begin_save(-1);
    pump(50);
    variants.set_form_name("Mid-gesture".into());
    variants.invoke_submit_form();
    if !ctx.expect(
        variants.get_busy() && variants.get_form_mode() == 1,
        "variants-save-out",
        format!(
            "the save is not out with its form open: busy {}, form {}",
            variants.get_busy(),
            variants.get_form_mode()
        ),
    ) {
        return None;
    }
    // A Slint global is a strong handle into the window it came from: it must not stay in a
    // local across `drop(ui)` and the restart, or the old window outlives its state.
    drop(variants);
    let window = ui.as_weak();
    harness_support::release_window_state();
    pump(600);
    let holders = harness_support::live_holders();
    ctx.expect(
        holders.is_empty(),
        "variants-release-holders",
        format!("a released window still has holders: {holders:?}"),
    );
    if !ctx.expect(
        hold.still_held(),
        "variants-save-held",
        "the hold ran out before the window went: the save was not in flight",
    ) {
        return None;
    }
    drop(hold);
    // The save finishes now, after its window's state is gone.
    if !ctx.wait_for("the save reaches the library", SETTLE, || {
        stored_variants() == Ok(2)
    }) {
        return None;
    }
    drop(ui);
    Some(window)
}

/// Opens the saved design in the restarted app and judges what its Variants view shows.
/// `mark` is the message mark taken once the app was started again.
fn judge_the_window_opened_again(ctx: &mut Ctx<'_>, mark: usize) {
    let ui = ctx.app.ui().clone_strong();
    let fresh = ui.global::<VariantsModel>();
    let (busy, form_mode) = (fresh.get_busy(), fresh.get_form_mode());
    if !vault_held_save::select_saved_row(ctx, &ui) {
        return;
    }
    let editor = ui.global::<EditorModel>();
    editor.invoke_load_selected();
    if !ctx.wait_for("the saved design opens", SETTLE, || editor.get_has_design()) {
        return;
    }
    editor.set_inspector_tab(HISTORY_TAB);
    fresh.set_view(VARIANTS_VIEW);
    fresh.invoke_refresh();
    if !ctx.wait_for("the variants of the opened design are listed", SETTLE, || {
        fresh.get_loaded()
    }) {
        return;
    }
    let names: Vec<String> = fresh
        .get_rows()
        .iter()
        .map(|row| row.name.to_string())
        .collect();
    let texts: Vec<String> = harness_support::messages_since(mark)
        .into_iter()
        .map(|message| message.text)
        .collect();
    let seen = Reopened {
        busy: busy || fresh.get_busy(),
        form_mode: if form_mode == 0 {
            fresh.get_form_mode()
        } else {
            form_mode
        },
        names: &names,
        texts: &texts,
    };
    let problem = reopened_problem(&seen, &["Mid-gesture", "Key 0"]);
    ctx.expect(
        problem.is_none(),
        "variants-reopen-clean",
        problem.unwrap_or_default(),
    );
}
