//! "Open in Editor" for the browser's Rough Planner: the first stone of a design row opens in
//! the editor with the piece of rough it comes from as the design's preform and its real width
//! as the stone's width. For rough with a known Crystal Axis, it also sets the stone's
//! orientation and the rule record it was planned under. The hand-off is one undo step.
//!
//! The shared rules live in `pleochroma_editor::rough_planner::hand_off`; this module is the
//! page's glue. It picks the stone from the layouts on screen and the cutter's own poses
//! ([`pick_stone`]), reads the design's placement and width from the planner's cached
//! measurements ([`design_info`]), then opens the stone's design through the library's Open
//! Design path (the unsaved-changes guard included). Once the design is on the bench it
//! applies the planned stone as one edit ([`staged_edit`]), shows [`opened_text`] and raises
//! [`ROUGH_STONE_OPENED`]. The planner hides, keeping its state; Library > Plan Rough...
//! brings it back.
//!
//! The design is read from the store and the replacement of the open design may be asked
//! about, so the open carries a [`Ticket`]: what it was asked for is checked again after the
//! read, after the question and before the design is replaced.
//!
//! The browser's plans carry no rough color, so no material edit is applied.

use super::{Planner, axis, results::ShownPlan, run, settle::settle_or_say, with_state};
use crate::{
    AppWindow, GuideModel, RoughPlanModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::{guide::raise, inspector::finish_size, unsaved::confirm_discard},
    library::{self, detail::OpenHooks},
    storage::library as store,
};
use pleochroma_cut_core::{
    Design,
    rough_plan::{
        RoughLayout, candidates::placement_of, measure::DesignMeasure,
        saved::staleness::DesignStatus,
    },
};
use pleochroma_editor::{
    guide::viewing_events::ROUGH_STONE_OPENED,
    rough_planner::hand_off::{
        DesignInfo, PickView, PickedStone, PlannedStone, StoneTarget, opened_text, outline_only_of,
        pick_stone, plan_record, planned_preform, resolve_target, rough_halfspaces,
        rough_orientation, staged_edit, stone_axis,
    },
};
use pleochroma_vault::model::solid_extents::SolidExtentsSource;
use pleochroma_web_core::library_view::open_candidate;
use slint::ComponentHandle;
use std::collections::{BTreeMap, BTreeSet};

/// Registers the `open-in-editor` callback. Called from `planner::wire`.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<RoughPlanModel>();
    let c = ctx.clone();
    model.on_open_in_editor(move |result, group| {
        let (Ok(result), Ok(group)) = (usize::try_from(result), usize::try_from(group)) else {
            return;
        };
        open_in_editor(&c, result, group);
    });
}

/// Shown when what the open was asked for is no longer what is on screen.
const STALE_MESSAGE: &str = "The planner or the editor changed while the stone was being \
                             opened, so nothing was opened. Open the stone again.";

/// What one Open in Editor was asked for.
struct Ticket {
    /// The number of the open: a newer one retires it.
    seq: u64,
    /// The result list and the last plan run.
    runs: (u64, u64),
    /// The result and design row asked for.
    row: (usize, usize),
    /// The stone as picked, with its layout, choices and rules.
    picked: PickedStone,
    /// The library entry's design and revision.
    revision: (String, f64),
    /// The open design and its edit generation.
    editor: (u64, Option<u64>),
}

impl Ticket {
    /// Whether no newer open was asked for.
    fn newest(&self) -> bool {
        with_state(|state| state.hand_off_seq == self.seq)
    }

    /// Whether everything the open was asked for is still as it was.
    fn holds(&self, ctx: &Ctx) -> bool {
        let editor = {
            let app = ctx.state.borrow();
            (app.design_epoch, app.generation())
        };
        let listed = library::listing().0.into_iter().any(|entry| {
            entry.item.id == self.picked.entry_id
                && (entry.design_id, entry.updated_ms) == self.revision
        });
        listed
            && editor == self.editor
            && with_state(|state| {
                !state.run.is_running()
                    && (state.plan_epoch, state.epoch) == self.runs
                    && pick(state, self.row.0, self.row.1).as_ref() == Some(&self.picked)
            })
    }

    /// Whether to go on: a retired open ends silently, a stale one says why.
    fn proceed(&self, ctx: &Ctx) -> bool {
        if !self.newest() {
            return false;
        }
        let holds = self.holds(ctx);
        if !holds {
            show_message(ctx, MessageKind::Error, STALE_MESSAGE);
        }
        holds
    }
}

/// `RoughPlanModel.open-in-editor`: opens the first stone of design row `group` of result
/// `result` in the editor as the planned stone, applying its piece of rough, width and crystal
/// axis as one edit.
fn open_in_editor(ctx: &Ctx, result: usize, group: usize) {
    // A lesson step that locks file work locks this open too, not only the dimmed controls.
    let locked = ctx
        .ui
        .upgrade()
        .is_some_and(|ui| !ui.global::<GuideModel>().invoke_allows_file_ops());
    if locked || with_state(|state| state.run.is_running()) || !settle_or_say(ctx) {
        return;
    }
    let seq = with_state(|state| {
        state.hand_off_seq = state.hand_off_seq.wrapping_add(1);
        state.hand_off_seq
    });
    let Some(picked) = with_state(|state| pick(state, result, group)) else {
        show_message(ctx, MessageKind::Info, "This design has no stone to open.");
        return;
    };
    let Some(entry) = library::listing()
        .0
        .into_iter()
        .find(|entry| entry.item.id == picked.entry_id)
    else {
        show_message(
            ctx,
            MessageKind::Error,
            "The design is no longer in the library.",
        );
        return;
    };
    let replaced = with_state(|state| {
        state.shown.as_ref().is_some_and(|plan| {
            plan.revisions
                .get(&picked.entry_id)
                .is_some_and(|(design_id, updated_ms)| {
                    *design_id != entry.design_id || *updated_ms != entry.updated_ms
                })
        })
    });
    if replaced {
        show_message(
            ctx,
            MessageKind::Error,
            "This design changed in the library since it was planned. Plan again.",
        );
        return;
    }
    let Some(info) = with_state(|state| state.measures.current(&entry).and_then(design_info))
    else {
        show_message(
            ctx,
            MessageKind::Error,
            "This design could not be read from the library, so its stone cannot be opened.",
        );
        return;
    };
    let editor = {
        let app = ctx.state.borrow();
        (app.design_epoch, app.generation())
    };
    let ticket = Ticket {
        seq,
        runs: with_state(|state| (state.plan_epoch, state.epoch)),
        row: (result, group),
        picked: picked.clone(),
        revision: (entry.design_id.clone(), entry.updated_ms),
        editor,
    };
    let Some(stone) = planned_stone(ctx, &resolve_target(picked, info)) else {
        return;
    };
    open_entry(ctx, ticket, stone);
}

/// The planned stone of `target`: its piece of rough from the plan's rough model, its real
/// width and, for a rough with a known Crystal Axis, the stone's true orientation and the rule
/// record it was planned under. `None`, after saying why, when the plan's rough has no usable
/// shape.
fn planned_stone(ctx: &Ctx, target: &StoneTarget) -> Option<PlannedStone> {
    let material_name =
        with_state(|state| state.shown.as_ref().map(|plan| plan.material_name.clone()))?;
    let material = run::material_of(ctx, &material_name);
    let halfspaces = with_state(|state| {
        state
            .shown
            .as_ref()
            .map(|plan| rough_halfspaces(&plan.model))
    });
    let halfspaces = match halfspaces {
        Some(Ok(halfspaces)) => halfspaces,
        Some(Err(message)) => {
            show_message(ctx, MessageKind::Error, &message);
            return None;
        }
        None => return None,
    };
    let (preform, orientation, axis_plan) = with_state(|state| {
        let plan = state.shown.as_ref()?;
        let outline_only = outline_only_of(Some(&plan.model));
        let preform = planned_preform(&halfspaces, target, outline_only);
        let rough = rough_orientation(Some(&plan.model), material.as_ref());
        let orientation = stone_axis(rough.as_ref(), target);
        // The rule record goes with the axis: a stone that arrives without one has no rule.
        let axis_plan = orientation
            .as_ref()
            .zip(material.as_ref())
            .and_then(|(_, material)| plan_record(rough.as_ref(), material, target));
        Some((preform, orientation, axis_plan))
    })?;
    if preform.is_none() {
        show_message(
            ctx,
            MessageKind::Warning,
            "The planned piece of this stone is not a closed solid; the design opens without it.",
        );
    }
    Some(PlannedStone {
        entry_id: target.picked.entry_id,
        title: target.picked.title.clone(),
        preform,
        girdle_mm: target.girdle_mm(),
        orientation,
        axis_plan,
        result_number: usize::try_from(target.picked.layout_index)
            .map_or(1, |index| index.saturating_add(1)),
        stone_number: target.picked.stone_index.saturating_add(1),
    })
}

/// Reads the library entry's design file and opens it through [`start_open`].
fn open_entry(ctx: &Ctx, ticket: Ticket, stone: PlannedStone) {
    let design_id = ticket.revision.0.clone();
    let c = ctx.clone();
    crate::platform::spawn_local(async move {
        let found = store::get_design(&design_id).await;
        match found {
            // A retired open ends silently, whatever the store answered.
            _ if !ticket.newest() => {}
            // A design that is gone says so: more use than "something changed".
            Ok(None) => show_message(
                &c,
                MessageKind::Error,
                "The design is no longer in the library.",
            ),
            _ if !ticket.proceed(&c) => {}
            // The store may hold a newer revision than the listing does.
            Ok(Some(record)) if record.entry.updated_ms != ticket.revision.1 => {
                show_message(&c, MessageKind::Error, STALE_MESSAGE);
            }
            Ok(Some(record)) => match open_candidate(&record.files) {
                Some(file) => start_open(
                    &c,
                    ticket,
                    file.name.clone(),
                    file.content.clone(),
                    record.entry.item.url.clone(),
                    stone,
                ),
                None => show_message(
                    &c,
                    MessageKind::Error,
                    "This entry holds no design file to open.",
                ),
            },
            Err(error) => show_message(&c, MessageKind::Error, &error.user_text()),
        }
    });
}

/// Picks the stone of design row `group` of result `result` from the shown plan: the layouts
/// with the cutter's re-fits and turns laid over them, the cutter's pose choices and the loaded
/// plan's name.
fn pick(state: &Planner, result: usize, group: usize) -> Option<PickedStone> {
    let plan = state.shown.as_ref()?;
    let layouts: Vec<RoughLayout> = (0..plan.layouts.len())
        .map(|index| axis::layout_for_edit(state, index))
        .collect::<Option<Vec<_>>>()?;
    let (local_ids, rescaled) = local_designs(plan);
    // The browser has no Rough Color wizard, so no stored pose choices apply.
    let wizard = BTreeMap::new();
    pick_stone(
        &PickView {
            layouts: &layouts,
            titles: &plan.titles,
            plan_overrides: &plan.overrides,
            overrides: &state.history.overrides,
            wizard: &wizard,
            plan_name: state.loaded.as_ref().map(|loaded| loaded.name.as_str()),
            local_ids: &local_ids,
            rescaled: &rescaled,
        },
        result,
        group,
    )
}

/// The local library entries the shown layouts' stones point at and the designs they are
/// rescaled for.
///
/// The layouts name designs by the plan's own ids: a design matched by title or changed since
/// the plan was made is rescaled to the width the plan recorded, and a deleted design stays
/// unlinked.
fn local_designs(plan: &ShownPlan) -> (BTreeMap<i64, i64>, BTreeSet<i64>) {
    let mut local_ids = BTreeMap::new();
    let mut rescaled = BTreeSet::new();
    for stone in plan.layouts.iter().flat_map(|layout| &layout.stones) {
        let id = stone.entry_id;
        match plan.statuses.get(&id) {
            Some(DesignStatus::Deleted) => {}
            Some(DesignStatus::MatchedByTitle { resolved_entry_id }) => {
                local_ids.insert(id, *resolved_entry_id);
                rescaled.insert(id);
            }
            Some(DesignStatus::Changed) => {
                local_ids.insert(id, id);
                rescaled.insert(id);
            }
            Some(DesignStatus::Unchanged) | None => {
                local_ids.insert(id, id);
            }
        }
    }
    (local_ids, rescaled)
}

/// The placement and the width of a design from its cached planner measurement: `None` for a
/// design without a closed facet solid, without a usable hull or without a finite positive
/// caliper width.
fn design_info(measure: &DesignMeasure) -> Option<DesignInfo> {
    let stored = measure.stored;
    if stored.source != SolidExtentsSource::DesignFile {
        return None;
    }
    let extents = stored.extents?;
    let placement = placement_of(measure.hull.as_ref()?)?;
    let width_units = extents.width_caliper.min(extents.length_caliper);
    (width_units.is_finite() && width_units > 0.0).then_some(DesignInfo {
        placement,
        width_units,
    })
}

/// Passes the unsaved-changes guard, then opens the design through the library's Open Design
/// path; once it is installed the planned stone is applied.
fn start_open(
    ctx: &Ctx,
    ticket: Ticket,
    name: String,
    bytes: Vec<u8>,
    entry_url: String,
    stone: PlannedStone,
) {
    let c = ctx.clone();
    confirm_discard(ctx, move || {
        if !ticket.proceed(&c) {
            return;
        }
        let (check, tried) = (c.clone(), stone.clone());
        let accept = move |design: &Design| {
            if !ticket.newest() || !ticket.holds(&check) {
                return Err(STALE_MESSAGE.to_string());
            }
            staged_edit(design, &tried)
                .map(|_| ())
                .map_err(|error| error.to_string())
        };
        let hooks = OpenHooks {
            accept: Some(Box::new(accept)),
            after: Some(Box::new(move |ctx| apply_stone(ctx, &stone))),
        };
        library::detail::open_stored(&c, &name, &bytes, &entry_url, hooks);
    });
}

/// Applies the planned stone to the open design as one edit (an `Edit::Batch` when there is
/// more than one edit, so Undo once takes the piece, width and axis back together), refreshes
/// the editor, says what was applied, hides the planner and raises [`ROUGH_STONE_OPENED`].
fn apply_stone(ctx: &Ctx, stone: &PlannedStone) {
    let result = {
        let mut app = ctx.state.borrow_mut();
        if let Some(design_state) = app.design.as_mut() {
            staged_edit(&design_state.session.design, stone)
                .and_then(|edit| {
                    edit.map_or(Ok(()), |edit| design_state.session.apply(edit).map(|_| ()))
                })
                .map_err(|error| error.to_string())
        } else {
            Err(
                "The design is not open in the editor, so the planned stone was not applied."
                    .to_string(),
            )
        }
    };
    match result {
        Ok(()) => {
            finish_size(ctx);
            show_message(ctx, MessageKind::Success, &opened_text(stone, None));
            crate::planner::hide(ctx);
            raise(ctx, ROUGH_STONE_OPENED);
        }
        Err(message) => show_message(ctx, MessageKind::Error, &message),
    }
}
