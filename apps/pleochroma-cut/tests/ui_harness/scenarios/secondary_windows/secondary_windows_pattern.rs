//! The Color Pattern window scenario: its views, gallery, layers, color forms and picker.

use super::{super::pattern_layers::layer_id, close_with_title_bar, wait_open};
use crate::support::{Ctx, SecondaryWindow, app::pump, driving, effects::Credit};
use color_pattern_picker::{pattern_convert, pattern_picker, press_swap_views, sweep_add_menu};
use pleochroma_cut::{harness_routes::control::Control, harness_support};
use pleochroma_cut_ui_units::keys;
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

mod color_pattern_picker;

/// Checks what `callbacks` of the window had to do; they count as driven only when it holds.
fn checked(
    ctx: &mut Ctx<'_>,
    callbacks: &[&str],
    held: bool,
    check: &str,
    detail: impl Into<String>,
) -> bool {
    let credits: Vec<Credit> = callbacks
        .iter()
        .map(|name| Credit::callback(&format!("ColorPatternModel.{name}")))
        .collect();
    ctx.expect(held, check, detail);
    for credit in credits {
        credit.judge(held);
    }
    held
}

/// The Color Pattern window opens on a seeded Watermelon pattern, sweeps clean at both sizes in
/// each view (Slice, Crystal, the swapped pair) and with each overlay up (the Start From gallery,
/// the Add and Layer menus, the color picker), takes edits and an undo, asks before discarding,
/// and closes.
pub(super) fn color_pattern_window(ctx: &mut Ctx<'_>) {
    use pleochroma_cut::ColorPatternModel;
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let opened = wait_open(SecondaryWindow::ColorPattern, true, 10);
    ctx.expect(
        opened,
        "pattern-opens",
        "the Color Pattern window did not open",
    );
    let Some(window) = harness_support::color_pattern_window().filter(|_| opened) else {
        return;
    };
    pump(300);
    let model = window.global::<ColorPatternModel>();
    ctx.sweep_secondary(SecondaryWindow::ColorPattern, "opening view");
    pattern_convert(ctx, &window);
    // The view switch: Slice, then Crystal; Stone needs an open design and falls back to Slice
    // without one, so only the two always-present views are asserted.
    for (view, label) in [(1, "Slice view"), (2, "Crystal view")] {
        model.invoke_view_changed(view);
        pump(400);
        checked(
            ctx,
            &["view_changed"],
            model.get_view() == view,
            "pattern-view-switch",
            format!(
                "view_changed({view}) left the stage on view {}",
                model.get_view()
            ),
        );
        ctx.sweep_secondary(SecondaryWindow::ColorPattern, label);
    }
    model.invoke_view_changed(1);
    pump(200);
    // The inset's expand button swaps the main picture with the inset one.
    let before = model.get_view();
    model.invoke_swap_views();
    pump(300);
    checked(
        ctx,
        &["swap_views"],
        before == 1 && model.get_view() == 2,
        "pattern-swap-views",
        "the direct swap did not move from Slice to Crystal",
    );
    ctx.sweep_secondary(SecondaryWindow::ColorPattern, "swapped views");
    model.invoke_view_changed(1);
    pump(200);
    press_swap_views(ctx, &window);
    pattern_gallery(ctx, &window);
    pattern_layers(ctx, &window);
    pattern_color_forms(ctx, &window);
    pattern_picker(ctx, &window);
    model.invoke_cancel();
    pump(200);
    checked(
        ctx,
        &["cancel"],
        model.get_confirm_discard(),
        "pattern-discard-asks",
        "Cancel with edits did not ask before discarding",
    );
    ctx.sweep_secondary(SecondaryWindow::ColorPattern, "discard bar");
    if press_pattern_button(ctx, "Keep Editing", "discard_declined", || {
        harness_support::is_window_open(SecondaryWindow::ColorPattern)
            && !model.get_confirm_discard()
    }) {
        model.invoke_cancel();
        pump(200);
        if ctx.expect(model.get_confirm_discard(), "pattern-asks-again", "Cancel did not reopen the discard question") {
            press_pattern_button(ctx, "Discard", "discard_confirmed", || {
                !harness_support::is_window_open(SecondaryWindow::ColorPattern)
            });
        }
    }
    redo_with_both_keys_and_forget_on_reopen(ctx);
    ctx.check_health("Color Pattern window");
}

fn press_pattern_button(
    ctx: &mut Ctx<'_>,
    label: &str,
    callback: &str,
    seen: impl FnOnce() -> bool,
) -> bool {
    let button = Control::named(label)
        .role(AccessibleRole::Button)
        .in_window(SecondaryWindow::ColorPattern);
    match driving::press(ctx.app, button) {
        Ok(credit) => {
            pump(200);
            let held = ctx.expect(seen(), "pattern-button", format!("{label} did not take effect"));
            credit.drives(&format!("ColorPatternModel.{callback}")).judge(held);
            held
        }
        Err(why) => ctx.expect(false, "pattern-button", why),
    }
}

/// Both redo chords change the real session, and a drag mark does not survive the window.
fn redo_with_both_keys_and_forget_on_reopen(ctx: &mut Ctx<'_>) {
    use pleochroma_cut::{ColorPatternModel, PatternUi};
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let opened = wait_open(SecondaryWindow::ColorPattern, true, 10);
    ctx.expect(opened, "pattern-reopens", "the Color Pattern window did not open again");
    let Some(window) = harness_support::color_pattern_window().filter(|_| opened) else {
        return;
    };
    pump(300);
    let model = window.global::<ColorPatternModel>();
    let unedited = pattern_names(&model).len();
    model.invoke_add_zone(1);
    pump(200);
    let edited = pattern_names(&model);
    checked(
        ctx,
        &["add_zone"],
        edited.len() == unedited + 1,
        "pattern-reopened-add",
        "add_zone did not add a layer to the reopened window",
    );
    // With Shift the letter arrives as a capital, as a keyboard sends it.
    for chord in ["Ctrl+Shift+Z", "Ctrl+Y"] {
        keys(&window, "Ctrl+Z");
        pump(200);
        ctx.expect(model.get_can_redo(), "pattern-key-undo", "Ctrl+Z did not undo");
        keys(&window, chord);
        pump(200);
        ctx.expect(
            !model.get_can_redo() && pattern_names(&model) == edited,
            "pattern-key-redo",
            format!("{chord} did not bring the edit back"),
        );
    }
    drain_undo(ctx, &model);
    model.set_drag_id(layer_id(&model, 0));
    window.global::<PatternUi>().set_drag_from(1);
    window.global::<PatternUi>().set_drag_target(1);
    close_with_title_bar(window.window());
    harness_support::open_color_pattern_window(&ui);
    let again = wait_open(SecondaryWindow::ColorPattern, true, 10);
    let state = window.global::<PatternUi>();
    ctx.expect(
        again
            && model.get_drag_id() == -1
            && state.get_drag_from() == -1
            && state.get_drag_target() == -1,
        "pattern-old-drag-gone",
        "the drag mark of the closed editor shows in the new one",
    );
    close_with_title_bar(window.window());
}

/// The color controls of the Color Pattern window on a sapphire host: the From variant
/// dropdown turns a picked color into a variant of the material (and says where it comes
/// from), and "Custom color" turns it back. The callbacks of the model that no scenario
/// drives are listed one by one in `coverage_allow.rs`.
fn pattern_color_forms(ctx: &mut Ctx<'_>, window: &pleochroma_cut::ColorPatternWindow) {
    use pleochroma_cut::ColorPatternModel;
    let model = window.global::<ColorPatternModel>();
    model.invoke_select_layer(layer_id(&model, 0));
    pump(200);
    checked(
        ctx,
        &["select_layer"],
        model.get_selected_row() == 0,
        "pattern-forms-select",
        "select_layer of the first row did not select it",
    );
    let count = slint::Model::row_count(&model.get_variant_labels());
    ctx.expect(
        count > 1,
        "pattern-variants-offered",
        "the Color Pattern window of a sapphire offers no color variant besides Custom color",
    );
    if count < 2 {
        return;
    }
    // The last variant: the zone takes the variant's colors and says where they come from.
    let last = i32::try_from(count).unwrap_or(2) - 1;
    model.invoke_variant_picked(last);
    pump(300);
    checked(
        ctx,
        &["variant_picked"],
        model.get_variant_index() == last && !model.get_variant_caption().is_empty(),
        "pattern-variant-picked",
        format!("the From variant entry {last} was not the zone's variant afterwards"),
    );
    ctx.sweep_secondary(SecondaryWindow::ColorPattern, "From variant");
    // Custom color turns the variant back into picked colors.
    model.invoke_variant_picked(0);
    pump(300);
    checked(
        ctx,
        &["variant_picked"],
        model.get_variant_index() == 0 && model.get_variant_caption().is_empty(),
        "pattern-variant-custom",
        "Custom color did not turn the variant back into picked colors",
    );
    // Every variant of the sapphire turns into picked colors, whether or not its row form carries
    // bands. A variant with a narrow energy band keeps its color and gets bands solved for it; a
    // colorless one takes the host's two-color form.
    for index in 1..count {
        let index = i32::try_from(index).unwrap_or(0);
        model.invoke_variant_picked(index);
        pump(150);
        model.invoke_variant_picked(0);
        pump(150);
        checked(
            ctx,
            &["variant_picked"],
            model.get_variant_index() == 0,
            "pattern-variant-each",
            format!(
                "Custom color on variant {index} left the zone on variant {}",
                model.get_variant_index()
            ),
        );
    }
}

/// The names of the layer list, top layer first.
fn pattern_names(model: &pleochroma_cut::ColorPatternModel<'_>) -> Vec<String> {
    model
        .get_zone_rows()
        .iter()
        .map(|row| row.name.to_string())
        .collect()
}

/// The "Start From" gallery: it opens over the window, offers the typical zoning of the sapphire
/// and the templates. It takes a preset name, deletes the saved preset again and closes on a
/// pick.
/// It ends with a typical pattern in place, so the layer pass has layers to work on.
fn pattern_gallery(ctx: &mut Ctx<'_>, window: &pleochroma_cut::ColorPatternWindow) {
    use pleochroma_cut::ColorPatternModel;
    let model = window.global::<ColorPatternModel>();
    model.invoke_open_gallery();
    pump(400);
    checked(
        ctx,
        &["open_gallery"],
        model.get_gallery_open(),
        "pattern-gallery-opens",
        "open_gallery did not open the gallery",
    );
    // The harness material is a sapphire: its typical patterns are offered in their own section.
    ctx.expect(
        slint::Model::row_count(&model.get_typical_tiles()) == 3
            && !model.get_typical_section().is_empty(),
        "pattern-typical-offered",
        "the gallery did not offer the three typical sapphire patterns",
    );
    ctx.expect(
        slint::Model::row_count(&model.get_template_tiles()) > 0,
        "pattern-templates-offered",
        "the gallery offered no template",
    );
    ctx.sweep_secondary(SecondaryWindow::ColorPattern, "Start From gallery");
    // The name field of "Save Current" suggests a name and goes away on cancel.
    model.invoke_save_preset();
    pump(200);
    checked(
        ctx,
        &["save_preset"],
        model.get_preset_naming() && !model.get_preset_name().is_empty(),
        "pattern-preset-naming",
        "Save Current did not open the name field with a suggested name",
    );
    ctx.sweep_secondary(SecondaryWindow::ColorPattern, "gallery preset name");
    // An empty name is refused; editing the field takes the refusal back.
    model.invoke_preset_name_committed("".into());
    ctx.wait_for(
        "an empty preset name is refused",
        std::time::Duration::from_secs(10),
        || !model.get_preset_name_problem().is_empty(),
    );
    model.invoke_preset_name_edited();
    pump(100);
    checked(
        ctx,
        &["preset_name_edited"],
        model.get_preset_name_problem().is_empty(),
        "pattern-preset-edited",
        "editing the name left the refusal up",
    );
    model.invoke_preset_name_cancelled();
    pump(200);
    checked(
        ctx,
        &["preset_name_cancelled"],
        !model.get_preset_naming(),
        "pattern-preset-cancelled",
        "the name field stayed open after it was cancelled",
    );
    pattern_gallery_picks(ctx, window);
}

/// Saves two presets, removes the first one and proves the second tile survived the delete.
fn pattern_preset_round(ctx: &mut Ctx<'_>, window: &pleochroma_cut::ColorPatternWindow) {
    use crate::scenarios::{pattern_gallery::save_named_preset, pattern_presets::has_tile};
    use pleochroma_cut::ColorPatternModel;

    let name = "Harness Preset";
    let kept = "Harness Kept";
    let model = window.global::<ColorPatternModel>();
    if !save_named_preset(ctx, window, name) || !save_named_preset(ctx, window, kept) {
        return;
    }
    let Some(tile) = model.get_preset_tiles().iter().find(|tile| tile.label == name) else {
        ctx.expect(false, "pattern-preset-tile", "the first saved tile is gone after the second save");
        return;
    };
    if !ctx.expect(tile.key == name, "pattern-preset-key", "the tile has another stored name") {
        return;
    }
    model.invoke_preset_delete(tile.key);
    let asked = ctx.wait_for("the stored preset's delete question is ready", std::time::Duration::from_secs(15), || {
        !model.get_preset_busy() && model.get_preset_delete_allowed()
            && model.get_preset_delete_prompt().contains(name)
            && has_tile(&model, name, name)
    });
    checked(ctx, &["preset_delete"], asked, "pattern-preset-delete-asks", "preset_delete asked nothing");
    if !asked {
        return;
    }
    let mark = harness_support::message_mark();
    model.invoke_preset_delete_confirmed();
    let deleted = ctx.wait_for("only the chosen preset is removed", std::time::Duration::from_secs(15), || {
        !model.get_preset_busy() && model.get_preset_delete_prompt().is_empty()
            && !has_tile(&model, name, name) && has_tile(&model, kept, kept)
            && harness_support::messages_since(mark).iter().any(|message| {
                message.kind == "info" && message.text == "Deleted the preset 'Harness Preset'."
            })
    });
    checked(
        ctx,
        &["preset_delete_confirmed"],
        deleted,
        "pattern-preset-deleted",
        "the confirmed delete did not remove the first preset and keep the second",
    );
}

/// The second half of the gallery pass: a saved preset's tile and its delete, then a pick from
/// each section and a close without a pick.
fn pattern_gallery_picks(ctx: &mut Ctx<'_>, window: &pleochroma_cut::ColorPatternWindow) {
    use pleochroma_cut::ColorPatternModel;
    let model = window.global::<ColorPatternModel>();
    pattern_preset_round(ctx, window);
    // Picking a tile closes the gallery and is one undo step. The
    // history is emptied first, so `can_undo` after the pick is the pick's own step, and the
    // one undo below must empty it again.
    drain_undo(ctx, &model);
    model.invoke_template_picked(0);
    pump(300);
    checked(
        ctx,
        &["template_picked"],
        !model.get_gallery_open() && model.get_can_undo(),
        "pattern-template-picked",
        "a template pick did not close the gallery and offer Undo",
    );
    model.invoke_undo();
    pump(200);
    checked(
        ctx,
        &["undo"],
        !model.get_can_undo(),
        "pattern-template-one-step",
        "a template pick took more than one undo step",
    );
    model.invoke_open_gallery();
    pump(200);
    ctx.expect(
        slint::Model::row_count(&model.get_preset_tiles()) > 0,
        "pattern-preset-offered",
        "the gallery offered no saved preset tile",
    );
    model.invoke_preset_picked(0);
    pump(300);
    checked(
        ctx,
        &["preset_picked"],
        !model.get_gallery_open(),
        "pattern-preset-picked",
        "a preset pick did not close the gallery",
    );
    model.invoke_open_gallery();
    pump(200);
    model.invoke_typical_picked(0);
    pump(300);
    checked(
        ctx,
        &["typical_picked"],
        !model.get_gallery_open() && model.get_can_undo(),
        "pattern-typical-edits",
        "a typical pattern pick did not close the gallery and offer Undo",
    );
    // Close without a pick, too.
    model.invoke_open_gallery();
    pump(200);
    model.invoke_close_gallery();
    pump(200);
    checked(
        ctx,
        &["close_gallery"],
        !model.get_gallery_open(),
        "pattern-gallery-closes",
        "close_gallery left the gallery open",
    );
}

/// Undoes every step of the window's history (bounded), so the next `can_undo` is a delta.
pub(in crate::scenarios) fn drain_undo(
    ctx: &mut Ctx<'_>,
    model: &pleochroma_cut::ColorPatternModel<'_>,
) {
    for _ in 0..64 {
        if !model.get_can_undo() {
            break;
        }
        model.invoke_undo();
        pump(100);
    }
    ctx.expect(
        !model.get_can_undo(),
        "pattern-undo-drains",
        "the history did not empty in 64 steps",
    );
}

/// The layer list: select, hide, add (from the Add menu), rename, duplicate, move, reorder and
/// delete, with the Add menu and a card's menu opened by clicking their buttons.
fn pattern_layers(ctx: &mut Ctx<'_>, window: &pleochroma_cut::ColorPatternWindow) {
    use pleochroma_cut::ColorPatternModel;
    let model = window.global::<ColorPatternModel>();
    let rows = |model: &pleochroma_cut::ColorPatternModel<'_>| {
        slint::Model::row_count(&model.get_zone_rows())
    };
    ctx.expect(
        rows(&model) >= 3,
        "pattern-layers-listed",
        "a typical pattern did not give at least two layers and the base",
    );
    if rows(&model) < 3 {
        return;
    }
    model.invoke_select_layer(layer_id(&model, 1));
    pump(200);
    checked(
        ctx,
        &["select_layer"],
        model.get_selected_row() == 1,
        "pattern-select-row",
        "select_layer of the second row did not select it",
    );
    // The eye hides a layer for this session only: no undo step.
    let undo = model.get_can_undo();
    model.invoke_toggle_layer(layer_id(&model, 0));
    pump(200);
    checked(
        ctx,
        &["toggle_layer"],
        model
            .get_zone_rows()
            .row_data(0)
            .is_some_and(|row| row.hidden)
            && model.get_can_undo() == undo,
        "pattern-hide-layer",
        "toggle_layer did not hide the top layer without an undo step",
    );
    ctx.sweep_secondary(SecondaryWindow::ColorPattern, "hidden layer");
    model.invoke_toggle_layer(layer_id(&model, 0));
    pump(200);
    checked(
        ctx,
        &["toggle_layer"],
        model
            .get_zone_rows()
            .row_data(0)
            .is_some_and(|row| !row.hidden),
        "pattern-show-layer",
        "a second toggle_layer did not show the top layer again",
    );
    // Free two shaped-layer slots first, so the Add menu, Add Zone and Duplicate all apply.
    while rows(&model) > 2 {
        model.invoke_delete_layer(layer_id(&model, 0));
        pump(200);
    }
    pattern_layer_rename(ctx, &model);
    pattern_add_from_menu(ctx, window);
    let count = rows(&model);
    model.invoke_add_zone(1);
    pump(200);
    checked(
        ctx,
        &["add_zone"],
        rows(&model) == count + 1,
        "pattern-add-zone",
        "invoke_add_zone did not add a layer",
    );
    let count = rows(&model);
    model.invoke_duplicate_layer(layer_id(&model, 0));
    pump(200);
    checked(
        ctx,
        &["duplicate_layer"],
        rows(&model) == count + 1,
        "pattern-duplicate",
        "duplicate_layer did not add a layer",
    );
    pattern_layer_moves(ctx, window);
}

/// Renames the top layer through the field's route, then opens and cancels the field.
fn pattern_layer_rename(ctx: &mut Ctx<'_>, model: &pleochroma_cut::ColorPatternModel<'_>) {
    let Some(id) = model.get_zone_rows().row_data(0).map(|row| row.id) else {
        return;
    };
    model.invoke_start_rename(id);
    pump(200);
    checked(
        ctx,
        &["start_rename"],
        model.get_rename_id() == id,
        "pattern-rename-starts",
        "start_rename did not open the name field",
    );
    model.set_rename_text("Harness Rim".into());
    model.invoke_commit_rename();
    pump(200);
    let top_is_rim = || {
        pattern_names(model)
            .first()
            .is_some_and(|name| name == "Harness Rim")
    };
    checked(
        ctx,
        &["commit_rename"],
        top_is_rim(),
        "pattern-rename",
        "commit_rename did not rename the top layer",
    );
    model.invoke_start_rename(id);
    pump(200);
    model.invoke_cancel_rename();
    pump(200);
    checked(
        ctx,
        &["cancel_rename"],
        model.get_rename_id() == -1 && top_is_rim(),
        "pattern-rename-cancel",
        "cancel_rename left the field open or changed the name",
    );
}

/// Adds a layer from the Add menu: click "Add", look at the menu, click its first shape.
fn pattern_add_from_menu(ctx: &mut Ctx<'_>, window: &pleochroma_cut::ColorPatternWindow) {
    let model = window.global::<pleochroma_cut::ColorPatternModel>();
    let before = slint::Model::row_count(&model.get_zone_rows());
    if !model.get_can_add_zone() {
        ctx.expect(
            !model.get_add_zone_hint().is_empty(),
            "pattern-add-hint",
            "a full pattern gave no reason why Add is off",
        );
        return;
    }
    let add = Control::named("Add").in_window(SecondaryWindow::ColorPattern);
    let menu = match driving::press(ctx.app, add) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(
                false,
                "pattern-add-button",
                format!("the Add button was not found: {why}"),
            );
            None
        }
    };
    let shown = sweep_add_menu(ctx, window);
    let shape = model
        .get_shape_options()
        .row_data(0)
        .map_or_default(|shape| shape.to_string());
    // The Advanced shape row carries the same names as radio buttons, ahead of the
    // menu in document order: take the menu entry, which is a button.
    let entry = Control::named(&shape)
        .role(AccessibleRole::Button)
        .inside_labelled("Add a Layer")
        .in_window(SecondaryWindow::ColorPattern);
    let picked = driving::pointer_press(ctx.app, entry);
    pump(300);
    if let Some(credit) = menu {
        credit.judge(shown && picked.is_ok());
    }
    let after = slint::Model::row_count(&model.get_zone_rows());
    let added = after == before + 1 && model.get_selected_row() == 0;
    let refused = match picked {
        Ok(credit) => {
            credit.judge(added);
            String::new()
        }
        Err(why) => why,
    };
    ctx.expect(
        refused.is_empty() && added,
        "pattern-add-menu",
        format!("the Add menu's '{shape}' did not add a selected top layer {refused}"),
    );
}

fn move_layer_up_from_menu(ctx: &mut Ctx<'_>, model: &pleochroma_cut::ColorPatternModel<'_>) {
    let Some(row) = model.get_zone_rows().row_data(1) else {
        ctx.expect(false, "pattern-move-up", "the second layer is missing");
        return;
    };
    let card = format!("{}: {}", row.title, row.name);
    let menu = Control::named("Layer menu").inside_labelled(&card)
        .in_window(SecondaryWindow::ColorPattern);
    let menu_credit = match driving::press(ctx.app, menu) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "pattern-move-up-menu", why);
            return;
        }
    };
    let move_up = Control::named("Move Up").inside_labelled("Layer Menu")
        .in_window(SecondaryWindow::ColorPattern);
    match driving::pointer_press(ctx.app, move_up) {
        Ok(credit) => {
            pump(200);
            let moved = ctx.expect(
                layer_id(model, 0) == row.id && model.get_selected_row() == 0,
                "pattern-move-up",
                format!("Move Up did not put selected layer {} first", row.id),
            );
            menu_credit.judge(moved);
            credit.drives("ColorPatternModel.move_layer").judge(moved);
        }
        Err(why) => {
            menu_credit.judge(false);
            ctx.expect(false, "pattern-move-up", why);
        }
    }
}

/// The second half of the layer pass: the card menu's Move Down, then move, reorder and delete
/// through the model callbacks.
fn pattern_layer_moves(ctx: &mut Ctx<'_>, window: &pleochroma_cut::ColorPatternWindow) {
    use pleochroma_cut::ColorPatternModel;
    let model = window.global::<ColorPatternModel>();
    let rows = |model: &pleochroma_cut::ColorPatternModel<'_>| {
        slint::Model::row_count(&model.get_zone_rows())
    };
    let names = pattern_names(&model);
    let menu_button = Control::named("Layer menu").in_window(SecondaryWindow::ColorPattern);
    let menu = match driving::press(ctx.app, menu_button) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(
                false,
                "pattern-card-menu",
                format!("a card's Layer menu button was not found: {why}"),
            );
            None
        }
    };
    ctx.sweep_secondary(SecondaryWindow::ColorPattern, "Layer menu");
    let entry = Control::named("Move Down").in_window(SecondaryWindow::ColorPattern);
    let picked = driving::press(ctx.app, entry);
    pump(300);
    // The menu button did its part when the menu offers the entry.
    if let Some(credit) = menu {
        credit.judge(picked.is_ok());
    }
    let moved = pattern_names(&model).get(1) == names.first();
    let refused = match picked {
        Ok(credit) => {
            credit.judge(moved);
            String::new()
        }
        Err(why) => why,
    };
    ctx.expect(
        refused.is_empty() && moved,
        "pattern-move-menu",
        format!(
            "the Layer menu's Move Down did not move the top layer below the second one {refused}"
        ),
    );
    let names = pattern_names(&model);
    move_layer_up_from_menu(ctx, &model);
    checked(
        ctx,
        &["move_layer"],
        pattern_names(&model).first() == names.get(1),
        "pattern-move-up",
        "move_layer did not move the second layer to the top",
    );
    let names = pattern_names(&model);
    model.invoke_reorder_layer(layer_id(&model, 0), 1);
    pump(200);
    checked(
        ctx,
        &["reorder_layer"],
        pattern_names(&model).get(1) == names.first(),
        "pattern-reorder",
        "reorder_layer did not drop the top layer on the second row",
    );
    // The base can neither be moved nor deleted.
    let base_rows = rows(&model);
    model.invoke_delete_layer(layer_id(&model, base_rows.saturating_sub(1)));
    pump(200);
    ctx.expect(
        rows(&model) == base_rows,
        "pattern-base-stays",
        "delete_layer removed the base layer",
    );
    model.invoke_delete_layer(layer_id(&model, 0));
    pump(200);
    checked(
        ctx,
        &["delete_layer"],
        rows(&model) == base_rows - 1,
        "pattern-delete",
        "delete_layer did not remove the top layer",
    );
    ctx.sweep_secondary(SecondaryWindow::ColorPattern, "layers edited");
}
