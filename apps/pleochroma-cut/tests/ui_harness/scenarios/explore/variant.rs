//! Saves the staged path through the actual Advanced path-card menu.

use super::set_simple;
use crate::{
    scenarios::explore_levels::{open_staged, press_gallery_link, show_paths_inspector},
    support::{Ctx, HarnessApp, driving, reach},
};
use pleochroma_cut::{MainWindow, PathsModel, harness_routes::control::Control, harness_support};
use pleochroma_cut_core::Design;
use pleochroma_editor::variants::capture::stored_design;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use slint::{ComponentHandle, Model};
use std::time::Duration;

pub(super) fn a_path_menu_saves_a_variant_without_applying(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 1) else {
        return;
    };
    set_simple(ctx, false);
    if !show_paths_inspector(ctx, &ui) || !press_gallery_link(ctx, &ui) {
        return;
    }
    if let Err(why) = save_and_read(ctx.app, &ui) {
        ctx.expect(false, "path-menu-saves-variant", why);
    }
    ctx.check_health("the path menu saves its variant");
}

fn save_and_read(app: &HarnessApp, ui: &MainWindow) -> Result<(), String> {
    let open = harness_support::editor_design().ok_or("the editor has no design")?;
    let revision = harness_support::design_revision();
    let mut expected = open.clone();
    let pavilion = expected.tiers.iter_mut().find(|tier| tier.angle_deg < 0.0)
        .ok_or("the staged design has no pavilion tier")?;
    // The test fixture stages Path 1 at half a degree steeper than this template.
    pavilion.angle_deg -= 0.5;
    let card = ui.global::<PathsModel>().get_cards().row_data(0)
        .ok_or("the gallery lists no path")?;
    let title = card.title;
    if stored_variant(&title)?.is_some() {
        return Err("the staged path's variant already exists".to_owned());
    }
    let menu_label = format!("More actions for {title}");
    let menu = Control::named(&menu_label).inside_component("PathActions");
    let opened = driving::press(app, menu)?;
    let action_label = format!("Save as Variant {title}");
    let action = Control::named(&action_label).id("PathActions::save-variant-entry");
    let shown = reach("the path menu offers Save as Variant for this path", Duration::from_secs(5), || {
        harness_support::open_popup(ui.window()).is_some() && !action.find_all(&app.main_view()).is_empty()
    });
    opened.judge(shown.is_ok());
    shown?;
    let mark = harness_support::message_mark();
    let saved = driving::press(app, action)?;
    let sentence = format!("Saved \"{title}\" as a variant.");
    let finished = reach("the variant save lands", Duration::from_secs(30), || {
        harness_support::messages_since(mark).iter().any(|message| message.text == sentence)
    });
    let outcome = finished.and_then(|()| {
        let written = stored_variant(&title)?.ok_or("the variant was not written")?;
        let untouched = harness_support::design_revision() == revision
            && harness_support::editor_design().is_some_and(|design| design == open && design.tier_ids_eq(&open));
        if written == expected && written.tier_ids_eq(&expected) && untouched {
            Ok(())
        } else {
            Err("the stored design must be the path and the open editor must still be the original".to_owned())
        }
    });
    saved.judge(outcome.is_ok());
    outcome
}

fn stored_variant(name: &str) -> Result<Option<Design>, String> {
    let database = Connection::open_with_flags(harness_support::database_path(), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|why| why.to_string())?;
    let text: Option<String> = database.query_row(
        "SELECT design_text FROM design_variants WHERE name = ?1",
        [name],
        |row| row.get(0),
    ).optional().map_err(|why| why.to_string())?;
    text.map(|text| stored_design(&text).map(|(design, _)| design)).transpose()
}
