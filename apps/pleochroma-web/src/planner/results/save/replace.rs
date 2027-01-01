//! What becomes of a save after the name row: the plans of the name are read, a taken name is
//! asked about, and the store writes under the condition that they have not changed meanwhile.

use super::{
    super::{
        super::{Planner, push_history_flags, saved, snapshot::SaveTicket, with_state},
        announce,
    },
    Prepared,
};
use crate::{
    AppWindow, RoughPlanModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::guide::raise,
    platform::wall_seconds,
    storage::{
        library_record::StoreError,
        rough_plans::{self, SaveEnd, SaveOver},
    },
};
use pleochroma_cut_core::rough_plan::saved::{
    dto::RoughColourDto, format::parse_and_validate_plan, naming::format_unix_date,
};
use pleochroma_editor::{
    guide::viewing_events::ROUGH_PLAN_SAVED,
    rough_planner::{
        replace_question::{Replacement, replace_question},
        saved_texts::{banner_text, saved_message},
    },
};
use pleochroma_web_core::plan_names::{NamedPlan, Replaced, lost_sections, replaced_by};
use slint::ComponentHandle;

/// A save that waits for the store's plans of its name, or for the answer to the question.
pub(in crate::planner) struct PendingSave {
    /// The `.psrd` text to store.
    payload: String,
    /// How many layouts the text holds.
    count: usize,
    /// How many layouts the plan had.
    all_rows: usize,
    /// The creation time the text states, Unix seconds.
    created_at: i64,
    /// The name of the save.
    name: String,
    /// The color the save writes.
    color: Option<RoughColourDto>,
    /// The request, and the content it writes.
    ticket: SaveTicket,
    /// What the store compares with before it writes.
    over: SaveOver,
}

impl PendingSave {
    /// The save of `prepared` under `name`, not yet compared with the store.
    pub(super) fn new(
        prepared: Prepared,
        name: String,
        color: Option<RoughColourDto>,
        ticket: SaveTicket,
    ) -> Self {
        let Prepared {
            payload,
            count,
            all_rows,
            created_at,
        } = prepared;
        Self {
            payload,
            count,
            all_rows,
            created_at,
            name,
            color,
            ticket,
            over: SaveOver {
                named: Vec::new(),
                replace: None,
            },
        }
    }
}

/// Forgets the pending save and closes its question.
pub(in crate::planner) fn drop_pending(ui: &AppWindow, state: &mut Planner) {
    state.pending_save = None;
    ui.global::<RoughPlanModel>()
        .set_confirm_overwrite_open(false);
}

/// Reads the plans of the pending save's name; the answer counts only while that save is still
/// the pending one.
pub(super) fn ask(ctx: &Ctx) {
    let asked = with_state(|state| {
        let source = state.loaded.as_ref().map(|loaded| loaded.id);
        state
            .pending_save
            .as_ref()
            .map(|pending| (pending.name.clone(), pending.ticket.number(), source))
    });
    let Some((name, number, source)) = asked else {
        return;
    };
    let ctx = ctx.clone();
    rough_plans::plans_named(name, source, move |result| {
        let pending = with_state(|state| {
            state
                .pending_save
                .as_ref()
                .is_some_and(|pending| pending.ticket.number() == number)
        });
        if !pending {
            return;
        }
        let Some(ui) = ctx.ui.upgrade() else {
            return;
        };
        let model = ui.global::<RoughPlanModel>();
        // The cutter closed the name row: the save is off.
        if !model.get_save_name_open() {
            with_state(|state| drop_pending(&ui, state));
            return;
        }
        match result {
            Ok((named, old)) => answered(&ctx, &ui, named, source, old.as_deref()),
            Err(error) => {
                with_state(|state| drop_pending(&ui, state));
                model.set_error_text(error.user_text().into());
            }
        }
    });
}

/// The store named the plans called as the pending save: a free name is stored at once, a taken
/// one is asked about. `old` is the text of the plan the save would replace.
fn answered(
    ctx: &Ctx,
    ui: &AppWindow,
    named: Vec<NamedPlan>,
    source: Option<u32>,
    old: Option<&str>,
) {
    let free = with_state(|state| {
        let pending = state.pending_save.as_mut()?;
        let replaced = replaced_by(&named, &pending.name, source);
        pending.over = SaveOver {
            named,
            replace: replaced.as_ref().map(|replaced| replaced.id),
        };
        let Some(replaced) = replaced else {
            return Some(true);
        };
        let detail = question(pending, &replaced, source, old);
        let model = ui.global::<RoughPlanModel>();
        model.set_confirm_overwrite_name(pending.name.as_str().into());
        model.set_confirm_overwrite_detail(detail.into());
        model.set_confirm_overwrite_open(true);
        Some(false)
    });
    if free == Some(true) {
        store(ctx);
    }
}

/// The question about replacing `replaced`. A text that no longer reads as a plan names no
/// loss.
fn question(
    pending: &PendingSave,
    replaced: &Replaced,
    source: Option<u32>,
    old: Option<&str>,
) -> String {
    let from_source = source == Some(replaced.id);
    let (loses_color, loses_choices) = old
        .and_then(|text| parse_and_validate_plan(text).ok())
        .map_or_default(|old| {
            lost_sections(&old, pending.color.as_ref(), from_source)
        });
    let date = format_unix_date(wall_seconds(replaced.created_at));
    replace_question(&Replacement {
        name: &pending.name,
        date: &date,
        namesakes: replaced.namesakes,
        saved: pending.count,
        left_out: if from_source {
            pending.all_rows.saturating_sub(pending.count)
        } else {
            0
        },
        loses_color,
        loses_choices,
    })
}

/// Writes the pending save: the question and the name row close first.
pub(super) fn store(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Some(pending) = with_state(|state| state.pending_save.take()) else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    model.set_confirm_overwrite_open(false);
    model.set_error_text("".into());
    model.set_save_name_open(false);
    let ctx = ctx.clone();
    let (text, over) = (pending.payload.clone(), pending.over.clone());
    rough_plans::save_plan(text, over, move |result| stored(&ctx, pending, result));
}

/// The store answered the write of `pending`.
fn stored(ctx: &Ctx, pending: PendingSave, result: Result<SaveEnd, StoreError>) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    // A form opened or submitted since belongs to a newer request: it is left alone.
    let current = with_state(|state| state.is_current_save(&pending.ticket));
    let reopen = current && !model.get_save_name_open();
    match result {
        Ok(SaveEnd::Stored(id)) => {
            let PendingSave {
                count,
                all_rows,
                created_at,
                name,
                ticket,
                ..
            } = pending;
            // Only the content this request wrote counts as saved, and only when it wrote
            // every layout.
            if count == all_rows {
                with_state(|state| state.saved_whole(ticket));
            }
            follow_replaced(&ui, id, created_at);
            push_history_flags(&ui);
            announce(ctx, &saved_message(count, &name));
            raise(ctx, ROUGH_PLAN_SAVED);
            saved::refresh_list(ctx);
        }
        Ok(SaveEnd::NamesChanged) if reopen => {
            model.set_save_name(pending.name.as_str().into());
            model.set_save_name_open(true);
            with_state(|state| state.pending_save = Some(pending));
            ask(ctx);
        }
        Ok(SaveEnd::NamesChanged) => show_message(
            ctx,
            MessageKind::Error,
            &format!(
                "\"{}\" was not saved: the saved plans of that name changed meanwhile.",
                pending.name
            ),
        ),
        Err(error) if reopen => {
            model.set_error_text(error.user_text().into());
            model.set_save_name(pending.name.as_str().into());
            model.set_save_name_open(true);
        }
        Err(error) => show_message(
            ctx,
            MessageKind::Error,
            &format!("\"{}\" was not saved: {}", pending.name, error.user_text()),
        ),
    }
}

/// The banner names the opened plan by its date: a save over it gives it the new one.
fn follow_replaced(ui: &AppWindow, id: u32, created_at: i64) {
    let model = ui.global::<RoughPlanModel>();
    let banner = with_state(|state| {
        let loaded = state.loaded.as_mut().filter(|loaded| loaded.id == id)?;
        loaded.created_at = created_at;
        Some(banner_text(&loaded.name, wall_seconds(loaded.created_at)))
    });
    if let Some(text) = banner
        && !model.get_loaded_banner().is_empty()
    {
        model.set_loaded_banner(text.into());
    }
}
