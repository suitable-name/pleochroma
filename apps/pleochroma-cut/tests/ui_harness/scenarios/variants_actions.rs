//! Scenarios: the names a saved variant gets, a comparison that does not wait for the picture,
//! the messages of an open that could not read everything, the page of a replaced design, how
//! often the list is read and the lock of every library action.

use super::{
    Scenario, dialogs, existing_install,
    variants_late::{
        idle, key_of, names, open_view, replace_design, save, submit_save, working_from,
    },
};
use crate::support::{
    Ctx,
    app::{drain_events, pump, wait_until},
};
use pleochroma_cut::{
    EditorModel, HistoryModel, MainWindow, SettingsModel, TemplateGalleryModel, VariantsModel,
    harness_support,
};
use pleochroma_cut_core::{StoneRenderEffects, native::CustomMaterialSnapshot};
use pleochroma_editor::variants::capture::{stored_design, stored_text};
use pleochroma_vault::{db::sqlite::Database, model::design_variant::NewVariant};
use slint::{ComponentHandle, Model};
use std::time::Duration;

mod name_offers;

/// `EditorModel.inspector_tab` of the History tab.
const HISTORY_TAB: i32 = 4;
/// `VariantsModel.view` of the Variants view.
const VARIANTS_VIEW: i32 = 1;
/// How long a library action may take.
const SETTLE: Duration = Duration::from_secs(30);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_trial_saved_before_the_view_was_shown_gets_a_free_name",
            seed: existing_install,
            run: name_offers::trial_saved_before_the_view_was_shown,
        },
        Scenario {
            name: "the_save_form_offers_a_free_name_once_the_list_is_read",
            seed: existing_install,
            run: name_offers::save_form_offers_a_free_name,
        },
        Scenario {
            name: "a_comparison_takes_no_lock_of_the_picture_on_the_click",
            seed: existing_install,
            run: comparison_takes_no_lock,
        },
        Scenario {
            name: "opening_a_damaged_variant_warns",
            seed: existing_install,
            run: opening_a_damaged_variant_warns,
        },
        Scenario {
            name: "the_page_of_a_replaced_design_ends_without_a_wait",
            seed: existing_install,
            run: replaced_design_ends_the_page,
        },
        Scenario {
            name: "an_edit_reads_no_list",
            seed: existing_install,
            run: an_edit_reads_no_list,
        },
        Scenario {
            name: "every_library_action_locks_the_buttons",
            seed: existing_install,
            run: every_action_locks_the_buttons,
        },
        Scenario {
            name: "an_effect_changed_just_before_belongs_to_the_design_that_is_replaced",
            seed: existing_install,
            run: waiting_effect_belongs_to_the_design_before,
        },
        Scenario {
            name: "a_saved_older_step_is_not_what_the_design_works_from",
            seed: existing_install,
            run: saved_older_step_keeps_the_mark,
        },
    ]
}

/// The design's effects, `None` while no design is open.
fn effects() -> Option<StoneRenderEffects> {
    harness_support::editor_design().map(|design| design.render_effects)
}

/// The effects the newest stored variant keeps.
fn newest_variant_effects() -> Option<StoneRenderEffects> {
    let library = rusqlite::Connection::open_with_flags(
        harness_support::database_path(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok()?;
    let text: String = library
        .query_row(
            "SELECT design_text FROM design_variants ORDER BY variant_id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .ok()?;
    Some(stored_design(&text).ok()?.0.render_effects)
}

/// A Stone tab effect waits 350 ms before it is written to the design. Open and Save as Variant,
/// pressed within that time, apply it first: it is a step of the design before the variant, and
/// the saved variant holds it. Fails if either action reads or replaces the design while the
/// effect still waits (it lands on the opened variant, or the saved one lacks it).
fn waiting_effect_belongs_to_the_design_before(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let ready = open_view(ctx) && save(&ui, "Base");
    let Some(key) = key_of(&ui, "Base").filter(|_| ready) else {
        ctx.expect(false, "variants-effect-setup", "Base was not saved");
        return;
    };
    let base = effects();
    let variants = ui.global::<VariantsModel>();

    ui.global::<SettingsModel>()
        .invoke_stone_inclusion_edited(0.5);
    variants.invoke_open_variant(key);
    pump(500);
    ctx.expect(
        idle(&ui) && effects() == base,
        "variants-effect-open",
        "the effect of the design before landed on the opened variant",
    );
    let editor = ui.global::<EditorModel>();
    editor.invoke_undo();
    pump(300);
    let hazed = effects();
    editor.invoke_undo();
    pump(300);
    ctx.expect(
        hazed != base && effects() == base,
        "variants-effect-steps",
        "two undos do not lead back over the effect to the design before it",
    );

    ui.global::<SettingsModel>()
        .invoke_stone_inclusion_edited(0.5);
    variants.invoke_begin_save(-1);
    variants.invoke_submit_form();
    pump(500);
    let saved = idle(&ui);
    let held = effects();
    ctx.expect(
        saved && held != base && newest_variant_effects() == held,
        "variants-effect-save",
        "the saved variant lacks the effect changed just before",
    );
    ctx.check_health("an effect waiting when a variant is opened or saved");
}

/// Saving an older history step leaves "Working From" where it was, so the next save is made
/// from the variant the open design came from. Fails if every save moves the mark.
fn saved_older_step_keeps_the_mark(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let ready = open_view(ctx) && save(&ui, "Now");
    if !ctx.expect(ready, "variants-older-setup", "Now was not saved") {
        return;
    }
    // Two different tiers, so the two edits stay two history steps. The second is the lower
    // girdle: the girdle is at 90 degrees already, so a nudge up leaves it as it is.
    let first = dialogs::nudge_first_tier(&ui);
    let before = harness_support::editor_design_dump();
    ui.global::<EditorModel>().invoke_nudge_angle(2, 0.5);
    let second = before.is_some()
        && wait_until(SETTLE, || harness_support::editor_design_dump() != before);
    if !ctx.expect(
        first && second,
        "variants-older-edits",
        "the design was not edited twice",
    ) {
        return;
    }
    let variants = ui.global::<VariantsModel>();
    variants.invoke_begin_save(1);
    pump(50);
    variants.set_form_name("Old Step".into());
    variants.invoke_submit_form();
    let listed =
        idle(&ui) && wait_until(SETTLE, || names(&ui).iter().any(|name| name == "Old Step"));
    ctx.expect(
        listed && working_from(&ui).as_deref() == Some("Now"),
        "variants-older-mark",
        format!("after the older step the mark is on {:?}", working_from(&ui)),
    );
    let saved = save(&ui, "Next");
    let parent = variants
        .get_rows()
        .iter()
        .find(|row| row.name == "Next")
        .map(|row| row.parent.to_string());
    ctx.expect(
        saved && parent.as_deref() == Some("from: Now"),
        "variants-older-parent",
        format!("Next reads {parent:?}"),
    );
    ctx.check_health("an older step saved as a variant");
}

/// Chooses a template in the New Design dialog, so that [`replace_design`] can run.
fn choose_another_template(ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    editor.set_new_template_index(1);
    editor.set_new_dialog_open(true);
    pump(200);
    ui.global::<TemplateGalleryModel>()
        .invoke_template_chosen(1);
    pump(100);
}

fn replaced_design_ends_the_page(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let ready = open_view(ctx) && save(&ui, "Kept");
    let Some(key) = key_of(&ui, "Kept").filter(|_| ready) else {
        ctx.expect(false, "variants-moved-setup", "no variant was saved");
        return;
    };
    let variants = ui.global::<VariantsModel>();
    variants.invoke_begin_rename(key);
    pump(100);
    choose_another_template(&ui);
    replace_design(&ui);
    // No time passes: the editor tells the view in the next turn of the event loop.
    drain_events();
    ctx.expect(
        variants.get_form_mode() == 0 && names(&ui).is_empty(),
        "variants-moved-at-once",
        format!(
            "form {}, rows {:?}",
            variants.get_form_mode(),
            names(&ui)
        ),
    );
    ctx.check_health("page of a replaced design");
}

fn an_edit_reads_no_list(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let ready = open_view(ctx) && save(&ui, "Kept");
    if !ctx.expect(ready, "variants-moved-setup", "no variant was saved") {
        return;
    }
    pump(500);
    let before = harness_support::variants::listings();
    let nudged = (0..10).all(|_| dialogs::nudge_first_tier(&ui));
    ui.global::<EditorModel>().invoke_solve();
    pump(1_000);
    let edited = harness_support::variants::listings();
    ctx.expect(
        nudged && edited == before,
        "variants-moved-edit",
        format!("{before} listings before the edits, {edited} after"),
    );
    choose_another_template(&ui);
    replace_design(&ui);
    pump(1_000);
    let replaced = harness_support::variants::listings();
    ctx.expect(
        replaced == edited + 1,
        "variants-moved-replace",
        format!("{edited} listings before the new design, {replaced} after"),
    );
    ctx.check_health("listings after edits and a new design");
}

/// `busy` directly after the click that `start` makes and after its answer.
fn locks(ctx: &mut Ctx<'_>, ui: &MainWindow, action: &str, start: impl FnOnce()) {
    start();
    let locked = ui.global::<VariantsModel>().get_busy();
    let freed = idle(ui);
    pump(200);
    ctx.expect(
        locked && freed,
        "variants-busy",
        format!("{action}: busy {locked} after the click, freed {freed}"),
    );
}

fn every_action_locks_the_buttons(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_view(ctx) {
        return;
    }
    let variants = ui.global::<VariantsModel>();
    locks(ctx, &ui, "save", || submit_save(&ui, "Base"));
    if !ctx.expect(
        dialogs::nudge_first_tier(&ui) && save(&ui, "Other"),
        "variants-busy-setup",
        "no second variant",
    ) {
        return;
    }
    let (Some(base), Some(other)) = (key_of(&ui, "Base"), key_of(&ui, "Other")) else {
        ctx.expect(false, "variants-busy-setup", "the variants are not listed");
        return;
    };
    locks(ctx, &ui, "rename", || {
        variants.invoke_begin_rename(base.clone());
        variants.set_form_name("Renamed".into());
        variants.invoke_submit_form();
    });
    locks(ctx, &ui, "note", || {
        variants.invoke_begin_note(base.clone());
        variants.set_form_note("Crown 37".into());
        variants.invoke_submit_form();
    });
    locks(ctx, &ui, "open", || variants.invoke_open_variant(base.clone()));
    variants.set_compare_first(0);
    variants.set_compare_second(1);
    locks(ctx, &ui, "compare text", || variants.invoke_compare_text());
    variants.invoke_close_diff();
    pump(100);
    locks(ctx, &ui, "compare pictures", || {
        variants.invoke_compare_pictures();
    });
    locks(ctx, &ui, "delete", || {
        variants.invoke_begin_delete(other.clone());
        variants.invoke_submit_form();
    });
    ctx.check_health("every library action locks the page");
}

/// Adds a variant from the named source, or from the newest variant when no source is named.
fn add_variant(source: Option<&str>, name: &str, change: impl FnOnce(&str) -> Option<String>) -> bool {
    let path = harness_support::database_path();
    let Ok(library) = rusqlite::Connection::open_with_flags(
        &path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ) else {
        return false;
    };
    let newest: Result<(String, String), _> = library.query_row(
        "SELECT design_uuid, design_text FROM design_variants WHERE (?1 IS NULL OR name = ?1)
         ORDER BY variant_id DESC LIMIT 1",
        [source],
        |row| Ok((row.get(0)?, row.get(1)?)),
    );
    let (Ok((uuid, text)), Some(path)) = (newest, path.to_str()) else {
        return false;
    };
    let Some(text) = change(&text) else {
        return false;
    };
    Database::new(Some(path)).is_ok_and(|db| {
        db.save_variant(
            &uuid,
            &NewVariant {
                name,
                parent_variant_id: None,
                note: None,
                design_text: &text,
                thumbnail_png: None,
                created_at: 1,
            },
        )
        .is_ok()
    })
}

/// Adds a variant `name` whose material `material` the library does not hold, with the
/// birefringence `birefringence` (-0.9 is data this build cannot use).
pub(super) fn add_foreign_variant(name: &str, material: &str, birefringence: f64) -> bool {
    add_foreign_variant_from(None, name, material, birefringence)
}

fn add_foreign_variant_from(source: Option<&str>, name: &str, material: &str, birefringence: f64) -> bool {
    add_variant(source, name, |text| {
        let (mut design, _) = stored_design(text).ok()?;
        design.material.name = Some(material.to_owned());
        design.material.refractive_index_override = None;
        let data = CustomMaterialSnapshot::new(
            1.5,
            0.017,
            birefringence,
            None,
            "Trigonal",
            "UniaxialNegative",
        );
        stored_text(&design, Some(&data)).ok()
    })
}

/// How many variants of the name `name` the library holds.
fn comparison_takes_no_lock(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let ready = open_view(ctx) && save(&ui, "Base") && dialogs::nudge_first_tier(&ui);
    if !ctx.expect(ready, "variants-lock-setup", "no variant was saved") {
        return;
    }
    let variants = ui.global::<VariantsModel>();
    variants.set_compare_first(0);
    variants.set_compare_second(1);
    let Some(hold) = harness_support::variants::hold_render_context(Duration::from_secs(10)) else {
        ctx.expect(false, "variants-lock-hold", "the render context was not held");
        return;
    };
    variants.invoke_compare_text();
    let locked = hold.still_held();
    let busy = variants.get_busy();
    let open = variants.get_diff_open();
    drop(hold);
    ctx.expect(
        locked && busy && open,
        "variants-lock-click",
        format!("held {locked}, busy {busy}, page {open}"),
    );
    let compared = idle(&ui)
        && wait_until(SETTLE, || {
            !variants.get_diff_busy() && variants.get_diff_rows().row_count() > 0
        });
    ctx.expect(compared, "variants-lock-rows", "the comparison has no rows");
    ctx.check_health("comparison under a held render context");
}

fn variant_text(name: &str) -> Option<String> {
    let library = rusqlite::Connection::open_with_flags(
        harness_support::database_path(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ).ok()?;
    library.query_row(
        "SELECT design_text FROM design_variants WHERE name = ?1",
        [name],
        |row| row.get(0),
    ).ok()
}

fn odd_open_is_refused(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let Some(key) = key_of(ui, "Odd") else {
        ctx.expect(false, "variants-warns-listed", "Odd is not listed");
        return;
    };
    let sentence = "The design cannot be put back exactly as this variant was saved.";
    let history = ui.global::<HistoryModel>();
    if !ctx.wait_for("the authored edit is the current History step", SETTLE, || {
        history.get_current_position() > 0 && history.get_rows().iter().any(|row| row.current)
    }) {
        return;
    }
    let position = history.get_current_position();
    let steps = history.get_step_count();
    let original = harness_support::editor_design_dump();
    let revision = harness_support::design_revision();
    let working = working_from(ui);
    let stored = variant_text("Odd");
    let mark = harness_support::message_mark();
    ui.global::<VariantsModel>().invoke_open_variant(key);
    let answered = ctx.expect_message(mark, "warning", sentence);
    let settled = idle(ui);
    let messages = harness_support::messages_since(mark);
    ctx.expect(
        answered && settled && messages.iter().filter(|message| {
            message.window == "MainWindow" && message.kind == "warning" && message.text == sentence
        }).count() == 1
            && original.is_some() && harness_support::editor_design_dump() == original
            && revision.is_some() && harness_support::design_revision() == revision
            && history.get_current_position() == position && history.get_step_count() == steps
            && working_from(ui) == working
            && stored.as_ref().is_some_and(|text| text.contains("Future Silk"))
            && variant_text("Odd") == stored,
        "variants-odd-refused",
        "the exact warning, original authoring/revision or preserved Future Silk data was lost",
    );
}

fn broken_opens_with_its_material_warning(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let Some((key, expected)) = key_of(ui, "Broken").zip(
        variant_text("Broken").and_then(|text| stored_design(&text).ok()).map(|(design, _)| design)
    ) else {
        ctx.expect(false, "variants-warns-listed", "the stored Broken variant is missing");
        return;
    };
    let original = harness_support::editor_design_dump();
    let mark = harness_support::message_mark();
    ui.global::<VariantsModel>().invoke_open_variant(key);
    let heard = ctx.wait_for("Broken opens with its own material warning", SETTLE, || {
        harness_support::messages_since(mark).iter().any(|message| {
            message.kind == "warning" && message.text.starts_with("Opened \"Broken\".")
                && message.text.contains("'Shared Material' could not be restored (")
        })
    });
    if heard {
        ctx.expect_message(mark, "warning", "Opened \"Broken\".");
    }
    let arrived = idle(ui) && harness_support::editor_design().is_some_and(|shown| {
        shown.tiers == expected.tiers && shown.tier_ids == expected.tier_ids
            && shown.material.name.as_deref() == Some("Shared Material (from design file)")
    });
    if ctx.expect(
        arrived && working_from(ui).as_deref() == Some("Broken"),
        "variants-broken-open",
        "the saved tiers and embedded material identity were not restored with the Broken branch",
    ) {
        ui.global::<EditorModel>().invoke_undo();
        ctx.expect(
            original.is_some() && harness_support::editor_design_dump() == original,
            "variants-broken-undo",
            "one Undo did not restore the authored design before opening Broken",
        );
    }
}

fn opening_a_damaged_variant_warns(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let ready = open_view(ctx)
        && save(&ui, "Base")
        && add_variant(Some("Base"), "Odd", |text| {
            Some(format!(
                "{text}\n[render_effects.inclusions]\npreset = \"Future Silk\"\ndensity = 0.5\n"
            ))
        })
        && add_foreign_variant_from(Some("Base"), "Broken", "Shared Material", -0.9)
        && dialogs::nudge_first_tier(&ui);
    if !ctx.expect(ready, "variants-warns-setup", "the variants were not stored") {
        return;
    }
    let variants = ui.global::<VariantsModel>();
    variants.invoke_refresh();
    let listed = wait_until(SETTLE, || names(&ui).iter().any(|name| name == "Broken"));
    ctx.expect(listed, "variants-warns-list", "the variants are not listed");
    odd_open_is_refused(ctx, &ui);

    let choices = variants.get_choices();
    let odd = (0..choices.row_count())
        .find(|&index| choices.row_data(index).is_some_and(|text| text == "Odd"))
        .and_then(|index| i32::try_from(index).ok());
    let Some(odd) = odd else {
        ctx.expect(false, "variants-warns-choice", "Odd cannot be compared");
        return;
    };
    let mark = harness_support::message_mark();
    variants.set_compare_first(0);
    variants.set_compare_second(odd);
    variants.invoke_compare_text();
    let mut warning = None;
    let said = idle(&ui)
        && wait_until(SETTLE, || {
            warning = harness_support::messages_since(mark)
                .into_iter()
                .map(|message| message.text)
                .find(|text| text.starts_with("\"Odd\": ") && text.contains("Future Silk"));
            variants.get_diff_open() && warning.is_some()
        });
    ctx.expect(
        said,
        "variants-warns-compare",
        "the comparison did not open with a warning about \"Odd\"",
    );
    if let Some(text) = warning {
        ctx.expect_message(mark, "warning", &text);
    }
    variants.invoke_close_diff();
    pump(100);
    ui.global::<EditorModel>().set_inspector_tab(HISTORY_TAB);
    variants.set_view(VARIANTS_VIEW);
    broken_opens_with_its_material_warning(ctx, &ui);
    ctx.check_health("damaged variants");
}
