//! Journeys: shared controls act on the design they show.
//!
//! The journeys of the Cutting Instructions place ([`cutting_table`]), the Design sheet in a small
//! window, the Ctrl/Shift-click and Space selection paths under a guide lock, and the Files title.

mod cutting_table;
mod files_place;

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design, tier_count},
    existing_install,
    controls::{lock_guide, unlock_guide},
    main_window::{pointer_click_modified, select_top_tab},
    design_helpers::{advanced_mode, click_tier_row, open_tier_form, text_field, type_into},
};
use crate::support::{Ctx, HarnessApp, app::pump, driving};
use pleochroma_cut::{
    AngleItem, ControlRules, EditorModel, PathBuilderModel, harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// How long a design may take to open from the library.
const OPEN_BOUND: Duration = Duration::from_secs(30);

/// Waits until the editor's design has solved and the cutting table's rows exist. A template
/// just created has no rows until its first solve lands, and the badge reads `edited` from them.
pub(super) fn wait_cutting_rows(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the design's cutting rows exist", OPEN_BOUND, || {
        !editor.get_solve_running() && editor.get_cutting_rows().row_count() > 0
    })
}

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut all = cutting_table::scenarios();
    all.extend([
        Scenario {
            name: "builder_pause_builds_once_after_the_typing",
            seed: existing_install,
            run: builder_pause_builds_once_after_the_typing,
        },
        Scenario {
            name: "builder_pause_rule_restarts_on_every_key",
            seed: existing_install,
            run: builder_pause_rule,
        },
        Scenario {
            name: "printed_chip_keeps_its_field_while_blanked",
            seed: existing_install,
            run: printed_chip_keeps_its_field_while_blanked,
        },
        Scenario {
            name: "design_sheet_fits_a_small_window",
            seed: existing_install,
            run: design_sheet_fits_a_small_window,
        },
        Scenario {
            name: "tier_alternate_selection_under_guide_lock_edits_nothing",
            seed: existing_install,
            run: alternate_selection_under_guide_lock,
        },
        Scenario {
            name: "files_title_names_the_open_design",
            seed: existing_install,
            run: files_title_names_the_open_design,
        },
        Scenario {
            name: "every_make_button_is_on_the_page",
            seed: existing_install,
            run: files_place::every_make_button_is_on_the_page,
        },
        Scenario {
            name: "a_dimmed_export_says_why_in_the_files_place",
            seed: existing_install,
            run: files_place::a_dimmed_export_says_why,
        },
    ]);
    all
}

/// Whether some label of the main window contains `needle` (case-insensitive).
fn window_mentions(app: &HarnessApp, needle: &str) -> bool {
    let needle = needle.to_lowercase();
    app.main_view()
        .labels()
        .iter()
        .any(|label| label.to_lowercase().contains(&needle))
}

/// The staged row of the long-list checks: `count` indices 901, 902, ... in one step.
pub(super) fn staged_row(count: i32) -> (AngleItem, String) {
    let numbers: Vec<String> = (901..901 + count).map(|n| n.to_string()).collect();
    let parts: Vec<&str> = numbers.iter().map(String::as_str).collect();
    let text = numbers.join(", ");
    let row = AngleItem {
        order_idx: 0,
        facet: "C1".into(),
        code: "C1".into(),
        angle: "42.00".into(),
        index_val: text.clone().into(),
        index_list: harness_support::cutting_rows::index_list(&parts),
        side: 1,
        ..Default::default()
    };
    (row, text)
}

/// The tier builder's angle field builds the stone once, after the pause, not after each key.
///
/// Real key events go into the field; the build count is `PathBuilderModel.builder_updates`. Fails when
/// the pause is a timer that a key does not restart.
fn builder_pause_builds_once_after_the_typing(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let path_builder = ui.global::<PathBuilderModel>();
    let menu = match driving::press(ctx.app, Control::named("More Ways to Add a Tier")) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "builder-opens", why);
            return;
        }
    };
    let item = match driving::press(ctx.app, Control::named("Add Culet Facets")) {
        Ok(credit) => credit,
        Err(why) => {
            menu.failed();
            ctx.expect(
                false,
                "builder-opens",
                format!("the Add Culet Facets menu item was not found: {why}"),
            );
            return;
        }
    };
    menu.verified();
    pump(400);
    let built = path_builder.get_builder_kind() == 1;
    item.judge(built);
    if !ctx.expect(
        built,
        "builder-opens",
        "Add Culet Facets did not open the builder",
    ) {
        return;
    }
    // The builder's fields are enabled once it has read the stone (status 1 opening, 4 updating).
    if !ctx.wait_for(
        "the builder stops reading the stone",
        Duration::from_secs(30),
        || !matches!(path_builder.get_builder_status(), 1 | 4),
    ) {
        return;
    }
    // The builder's own field, inside its popover: the Tier form has one with the same label.
    let field = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("TierBuilderPanel")
        .find_all()
        .iter()
        .flat_map(|panel| panel.query_descendants().find_all())
        .filter(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .filter(|e| {
            e.accessible_label()
                .is_some_and(|l| l == "Angle in Degrees")
        })
        .find(|e| e.size().height > 0.0);
    let Some(field) = field else {
        ctx.expect(
            false,
            "builder-angle-field",
            "the builder's angle field was not found",
        );
        return;
    };
    field.invoke_accessible_default_action();
    pump(100);
    let before = path_builder.get_builder_updates();
    driving::stroke(ui.window(), "5");
    driving::stroke(ui.window(), "6");
    ctx.expect(
        path_builder.get_builder_updates() == before,
        "no-build-per-key",
        "the stone was built while keys were still arriving",
    );
    ctx.wait_for(
        "the stone is built once the typing rested",
        OPEN_BOUND,
        || path_builder.get_builder_updates() > before,
    );
    pump(900);
    ctx.expect(
        path_builder.get_builder_updates() == before + 1,
        "one-build-after-the-pause",
        format!(
            "{} builds for two keys, expected 1",
            path_builder.get_builder_updates() - before
        ),
    );
}

/// The typing pause restarts on every key and fires only for an idle, edited field.
///
/// The rule is `ControlRules.pause_idle` / `pause_fires`, which the field's timer calls: 12 ticks of
/// 50 ms fire it, a key sets the count back to zero. Fails when a key does not restart the pause.
fn builder_pause_rule(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let rules = ui.global::<ControlRules>();
    let mut idle = rules.invoke_pause_idle(0, true);
    for _ in 0..11 {
        idle = rules.invoke_pause_idle(idle, false);
    }
    ctx.expect(
        !rules.invoke_pause_fires(idle, true),
        "pause-not-yet",
        "fires before 600 ms of rest",
    );
    // A key just before the end: back to zero, so 11 more ticks still do not fire.
    idle = rules.invoke_pause_idle(idle, true);
    for _ in 0..11 {
        idle = rules.invoke_pause_idle(idle, false);
    }
    ctx.expect(
        !rules.invoke_pause_fires(idle, true),
        "key-restarts-the-pause",
        "a key did not restart the pause",
    );
    idle = rules.invoke_pause_idle(idle, false);
    ctx.expect(
        rules.invoke_pause_fires(idle, true),
        "pause-fires-after-rest",
        "does not fire after 600 ms of rest",
    );
    ctx.expect(
        !rules.invoke_pause_fires(idle, false),
        "clean-field-never-fires",
        "fires for a field with nothing typed",
    );
}

/// The Design settings sheet ends inside a small window.
///
/// Fails when the sheet is `min(content, 640 px)` whatever the window leaves under its row.
fn design_sheet_fits_a_small_window(ctx: &mut Ctx<'_>) {
    const HEIGHT: u16 = 560;
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    advanced_mode(ctx.app.ui());
    ctx.app.set_size(1366, u32::from(HEIGHT));
    pump(300);
    if !open_design_sheet(ctx) {
        return;
    }
    // The labelled scope covers the window; its scrolled body is the card.
    let body = ctx
        .app
        .main_view()
        .by_label("Design Sheet")
        .into_iter()
        .find(|e| e.size().height > 0.0)
        .and_then(|sheet| {
            sheet
                .query_descendants()
                .match_inherits("ScrollView")
                .find_first()
        });
    let Some(body) = body else {
        ctx.expect(
            false,
            "design-sheet-found",
            "the open Design Sheet has no scrolled body",
        );
        return;
    };
    let bottom = body.absolute_position().y + body.size().height;
    ctx.expect(
        bottom <= f32::from(HEIGHT),
        "design-sheet-ends-inside-the-window",
        format!("the sheet ends at {bottom} px in a {HEIGHT} px window"),
    );
    match driving::press(ctx.app, Control::named("Close Design Settings")) {
        Ok(credit) => credit.judge(!design_sheet_shown(ctx.app)),
        Err(why) => {
            ctx.expect(false, "design-sheet-closes", why);
        }
    }
}

/// Whether the Design sheet is on screen.
fn design_sheet_shown(app: &HarnessApp) -> bool {
    app.main_view()
        .by_label("Design Sheet")
        .iter()
        .any(|sheet| sheet.size().height > 0.0)
}

/// Presses the sheet's Edit button; `false` is a finding that no such button is there.
fn open_design_sheet(ctx: &mut Ctx<'_>) -> bool {
    match driving::press(ctx.app, Control::named("Edit Design Settings")) {
        Ok(credit) => {
            pump(300);
            credit.judge(design_sheet_shown(ctx.app));
            true
        }
        Err(why) => ctx.expect(false, "design-sheet-opens", why),
    }
}

/// Whether the printed field labelled `label` is mounted.
fn printed_field(app: &HarnessApp, label: &str) -> Option<uiprobe::ElementHandle> {
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
}

/// A printed chip keeps its field mounted while its value is blanked, so the blur commit can
/// run.
///
/// Fails when a blanked value unmounts the field before its commit. (The Escape reset of an
/// empty chip is not claimed here: every Escape also closes the sheet, which drops the chip's
/// state whatever the reset did, so no journey can tell the two apart.)
fn printed_chip_keeps_its_field_while_blanked(ctx: &mut Ctx<'_>) {
    const FIELD: &str = "Printed Length over Width";
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    advanced_mode(&ui);
    if !open_design_sheet(ctx) {
        return;
    }
    // The printed proportions sit below the fold of the sheet's 640 px height: scroll its body
    // to the end so the chips are on screen.
    let sheet = ctx
        .app
        .main_view()
        .by_label("Design Sheet")
        .into_iter()
        .find(|e| e.size().height > 0.0);
    if let Some(area) = sheet.and_then(|sheet| {
        sheet
            .query_descendants()
            .match_inherits("ScrollView")
            .find_first()
    }) {
        area.scroll(0.0, -4000.0);
        pump(300);
    }
    let chip = "Printed L/W";
    let credit = match driving::press(ctx.app, Control::named(chip)) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(
                false,
                "chip-opens",
                format!("the printed L/W chip was not found: {why}"),
            );
            None
        }
    };
    let shown = printed_field(ctx.app, FIELD).is_some();
    ctx.expect(shown, "chip-field-shows", "pressing the chip showed no field");
    if let Some(credit) = credit {
        credit.judge(shown);
    }
    // A value, then blanked: the field stays until its commit.
    type_into(ctx, text_field(FIELD), "0.7");
    type_into(ctx, text_field(FIELD), "");
    ctx.expect(
        printed_field(ctx.app, FIELD).is_some(),
        "blanked-chip-keeps-its-field",
        "the field unmounted when its value was blanked, before its commit",
    );
    // Leaving the blank field applies it and switches the chip off.
    if let Err(finding) = uiprobe::view::press(ctx.app.ui().window(), "Tab") {
        ctx.expect(false, "tab-away", finding.detail);
    }
    pump(300);
    ctx.expect(
        printed_field(ctx.app, FIELD).is_none(),
        "blanked-chip-closes",
        "the blank field stayed after it was left",
    );
}

/// Ctrl-click, Shift-click and Space select under a guide lock like an ordinary click does,
/// and change nothing in the design; the keys that edit stay locked.
fn alternate_selection_under_guide_lock(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    // `open_tier_form` gives the inspector most of the tall window; the virtualized tier list
    // then shows only its first rows, so give the table room for the rows this journey selects.
    editor.set_inspector_height(600.0);
    pump(300);
    if !ctx.expect(
        tier_count(&ui) >= 4,
        "four-tiers",
        "the template has fewer than four tiers",
    ) {
        return;
    }
    lock_guide(&ui);
    pump(200);
    let signature = harness_support::editor_design_dump();
    if !ctx.expect(signature.is_some(), "four-tiers", "no design is open") {
        return;
    }
    let count = tier_count(&ui);
    ctx.expect(
        click_tier_row(ctx.app, 1),
        "row-click",
        "tier row 1 was not found",
    );
    let row = |n: usize| {
        let prefix = format!("Tier {n},");
        ctx.app.main_view().elements().into_iter().find(|e| {
            e.accessible_role() == Some(AccessibleRole::ListItem)
                && e.accessible_label()
                    .is_some_and(|label| label.starts_with(&prefix))
        })
    };
    let (Some(third), Some(fourth)) = (row(3), row(4)) else {
        ctx.expect(false, "rows-found", "tier rows 3 and 4 were not found");
        return;
    };
    pointer_click_modified(ctx.app, &third, &[Key::Control]);
    let after_ctrl = editor.get_multi_selected_count();
    ctx.expect(
        after_ctrl >= 1,
        "ctrl-click-selects",
        format!("{after_ctrl} rows ticked after Ctrl-click"),
    );
    pointer_click_modified(ctx.app, &fourth, &[Key::Shift]);
    let after_shift = editor.get_multi_selected_count();
    ctx.expect(
        after_shift >= 2,
        "shift-click-selects",
        format!("{after_shift} rows ticked after Shift-click"),
    );
    driving::stroke(ui.window(), Key::Space);
    ctx.expect(
        editor.get_multi_selected_count() != after_shift,
        "space-ticks-the-cursor-row",
        "Space did not toggle the cursor row",
    );
    driving::stroke(ui.window(), Key::Delete);
    pump(200);
    ctx.expect(
        tier_count(&ui) == count && harness_support::editor_design_dump() == signature,
        "selection-paths-edit-nothing",
        "a selection path or Delete changed the design under the lock",
    );
    unlock_guide(&ui);
}

/// The Files tab says its cards were made from the open design, by its name.
///
/// Fails when the title names no design while the cards above it belong to the library
/// selection.
fn files_title_names_the_open_design(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let label = ctx
        .app
        .ui()
        .global::<EditorModel>()
        .get_design_label()
        .to_string();
    select_top_tab(ctx, 2);
    pump(300);
    ctx.expect(
        window_mentions(ctx.app, &format!("MADE FROM THE OPEN DESIGN: {label}")),
        "files-title-names-the-design",
        format!("no Files title naming the open design {label:?}"),
    );
}
