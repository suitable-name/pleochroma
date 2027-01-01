//! Export and Import of the Saved Plans tab: a plan as a downloaded `.psrd` file, and a picked
//! file as a new plan under a name no other plan has.

use super::{
    PLAN_GONE_MESSAGE, plan_id, refresh_list, running, show_error, start_open,
};
use crate::{
    AppWindow, RoughPlanModel,
    app::Ctx,
    editor::guide::raise,
    io::picker::pick_bytes,
    planner::{results, run, settle::settle_or_say, snapshot::Intent},
    platform::out,
    storage::rough_plans,
};
use pleochroma_cut_core::rough_plan::saved::{
    dto::MAX_PAYLOAD_BYTES,
    format::parse_and_validate_plan,
    naming::{EXPORT_EXTENSION, export_file_name},
};
use pleochroma_editor::{
    guide::viewing_events::ROUGH_PLAN_EXPORTED, rough_planner::saved_texts::PLAN_RUNNING_MESSAGE,
};
use slint::ComponentHandle;

/// The MIME type an exported plan downloads as.
const EXPORT_MIME: &str = "text/plain";
/// The file filter of the Import picker.
const IMPORT_FILTER_LABEL: &str = "Pleochroma rough plan (*.psrd)";

/// `RoughPlanModel.export_saved`: downloads the stored `.psrd` text of plan `id` unchanged,
/// so a rough color section stays in the file. Says where it went and raises
/// [`ROUGH_PLAN_EXPORTED`].
pub(super) fn export_saved(ctx: &Ctx, id: i32) {
    let Some(id) = plan_id(id) else {
        return;
    };
    let c = ctx.clone();
    rough_plans::get_plan(id, move |result| {
        let Some(ui) = c.ui.upgrade() else {
            return;
        };
        match result {
            Ok(Some(text)) => export_text(&c, &ui, &text),
            Ok(None) => {
                show_error(&ui, PLAN_GONE_MESSAGE);
                refresh_list(&c);
            }
            Err(error) => show_error(&ui, &error.user_text()),
        }
    });
}

/// Downloads the stored `.psrd` `text` under the name the plan carries.
fn export_text(ctx: &Ctx, ui: &AppWindow, text: &str) {
    let plan = match parse_and_validate_plan(text) {
        Ok(plan) => plan,
        Err(error) => {
            show_error(ui, &format!("The saved plan cannot be exported: {error}"));
            return;
        }
    };
    let file_name = export_file_name(&plan.name);
    match out::download(&file_name, EXPORT_MIME, text.as_bytes()) {
        Ok(()) => {
            ui.global::<RoughPlanModel>().set_error_text("".into());
            results::announce(ctx, &format!("Exported the plan to {file_name}."));
            raise(ctx, ROUGH_PLAN_EXPORTED);
        }
        Err(error) => show_error(ui, &error),
    }
}

/// `RoughPlanModel.import_saved`: picks a `.psrd` file, validates it with the shared loader
/// and adds it to the store as a new plan, which is then opened.
pub(super) fn import_saved(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if running() || ui.global::<RoughPlanModel>().get_running() {
        show_error(&ui, PLAN_RUNNING_MESSAGE);
        return;
    }
    if !settle_or_say(ctx) {
        return;
    }
    let c = ctx.clone();
    pick_bytes(
        ctx,
        IMPORT_FILTER_LABEL,
        &[EXPORT_EXTENSION],
        move |picked| {
            let Some((file, bytes)) = picked else {
                return;
            };
            import_bytes(&c, &file, bytes);
        },
    );
}

/// Checks the picked file `file` and stores it as a new plan, after asking whether to
/// replace results that were not saved.
fn import_bytes(ctx: &Ctx, file: &str, bytes: Vec<u8>) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if bytes.len() > MAX_PAYLOAD_BYTES {
        show_error(&ui, &format!("{file} is too large to be a rough plan."));
        return;
    }
    let Ok(text) = String::from_utf8(bytes) else {
        show_error(
            &ui,
            &format!("{file} is not a usable rough plan: the file is not UTF-8 text."),
        );
        return;
    };
    if let Err(error) = parse_and_validate_plan(&text) {
        show_error(&ui, &format!("{file} is not a usable rough plan: {error}"));
        return;
    }
    run::guard_unsaved_results(ctx, move |ctx| {
        let Some(ui) = ctx.ui.upgrade() else {
            return;
        };
        let approved = Intent::capture(&ui);
        let c = ctx.clone();
        rough_plans::import_plan(text, move |result| match result {
            Ok(id) => {
                refresh_list(&c);
                start_open(&c, id, approved);
            }
            Err(error) => {
                if let Some(ui) = c.ui.upgrade() {
                    show_error(&ui, &error.user_text());
                }
            }
        });
    });
}
