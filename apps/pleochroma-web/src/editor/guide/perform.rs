//! Next on an unfinished step: carries out the step's recipe the way the learner would.
//!
//! Every part of a recipe goes through the control it stands for: the Tier form's Save, the
//! tier table's Solve and Delete, the Preform tab's Apply Yield Inputs, the concave form's
//! Save, the view tabs, the Optimize tab's Search, Tune and Paths views. So the edit is one
//! undo step like the learner's own, a refused entry is reported under its field by the
//! form's own parser, and the lesson's control locks do not matter: they stop the learner's
//! clicks, not the app. Nothing here judges success. The
//! step's goal is checked from state as ever (`guide::check_progress`), so the step completes
//! the usual way, and a recipe that did not get there leaves the step open with a button that
//! now says Skip Step.
//!
//! What a recipe turns into is `pleochroma_web_core::guide_perform::plan`, which is pure and
//! tested natively. A recipe with a [`Gap`](pleochroma_web_core::guide_perform::Gap) is refused
//! whole, with a toast that says why. A recipe that starts a solve has no result yet when it
//! returns; the runner's 300 ms tick waits up to six seconds for the goal, and a late result
//! still completes the step. The pick of a meet corner is the one other recipe that waits for a
//! frame: it arms pick mode and clicks the first corner ring the next frame puts up, as the
//! learner would. A New Design may first ask about unsaved changes; the rest of the
//! recipe waits for the answer and is dropped with a Cancel.

use super::{install_lesson_design, judge, raise, register_performer};
use crate::{
    AppModel, AppWindow, GuideModel, InspectorModel, ManipulateModel, OptimizeModel, RenderModel,
    ShortcutsModel, StoneModel, TierTableModel, UserGuideModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::{edit, inspector, optimize::OPTIMIZE_TAB, selection, table, unsaved::confirm_discard},
};
use pleochroma::cast::f64_to_f32;
use pleochroma_cut_core::{Design, design::TierRef};
use pleochroma_editor::{
    EditorSession,
    guide::{
        FacetAction, GuideStep, StepSeries, TierAction, TierEffect, TierEntry, TierGesture,
        concave_position, resolve_tier, tier_position,
    },
};
use pleochroma_web_core::{
    guide_perform::{Atom, Command, ConcaveForm, Stop, plan},
    rows::{row_id, with_followers},
};
use slint::{ComponentHandle, Model as _, SharedString, Timer, TimerMode};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    time::Duration,
};

/// What a refused recipe says before it names the reason.
const REFUSED: &str = "Next cannot do this step in the browser";

/// How often the pick recipe looks for the corner rings of the armed pick mode.
const PICK_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// How many polls the pick recipe waits for the rings before it turns pick mode off again.
const PICK_POLL_TICKS: u32 = 60;

thread_local! {
    /// The pick poll of the last pick recipe; a new pick replaces the old poll.
    static PICK_POLL: RefCell<Option<Timer>> = const { RefCell::new(None) };
}

/// Registers the executor behind Next. Call once from `guide::wire`.
pub(super) fn wire(ui: &AppWindow) {
    register_performer(ui, perform_step);
}

/// Next on `step`: `true` when its recipe ran (the goal is judged by the runner), `false` when
/// it could not, which turns the button into Skip Step.
fn perform_step(ctx: &Ctx, step: &GuideStep) -> bool {
    let Some(recipe) = step.perform.as_ref() else {
        return false;
    };
    let atoms = match plan(recipe) {
        Ok(atoms) => atoms,
        Err(gap) => {
            show_message(
                ctx,
                MessageKind::Info,
                &format!("{REFUSED}: {gap}. Use Skip Step to move on."),
            );
            return false;
        }
    };
    match run(ctx, atoms.into()) {
        Ok(()) => true,
        Err(refusal) => {
            report(ctx, &refusal);
            false
        }
    }
}

/// Tells the learner why a recipe stopped, unless the control that refused it already did.
fn report(ctx: &Ctx, stop: &Stop) {
    if let Stop::Say(message) = stop {
        show_message(ctx, MessageKind::Error, message);
    }
}

/// Runs `atoms` in order. A New Design stands in front of everything after it: the unsaved
/// changes question may answer later, so the rest of the recipe continues from its answer.
fn run(ctx: &Ctx, mut atoms: VecDeque<Atom>) -> Result<(), Stop> {
    while let Some(atom) = atoms.pop_front() {
        if let Atom::NewDesign {
            template_index,
            spec,
        } = atom
        {
            let c = ctx.clone();
            confirm_discard(ctx, move || {
                install_lesson_design(&c, *spec, template_index);
                if let Err(stop) = run(&c, atoms) {
                    report(&c, &stop);
                }
            });
            return Ok(());
        }
        execute(ctx, &atom)?;
    }
    Ok(())
}

/// Carries out one atom.
fn execute(ctx: &Ctx, atom: &Atom) -> Result<(), Stop> {
    let ui = ctx
        .ui
        .upgrade()
        .ok_or_else(|| Stop::say("The window is gone."))?;
    with_design(ctx, |_| ())?;
    match atom {
        // `run` takes the New Design itself, before it gets here.
        Atom::NewDesign { .. } => Ok(()),
        Atom::Tier(entry) => save_tier(ctx, &ui, entry),
        Atom::TierAction(action) => run_tier_action(ctx, &ui, action),
        Atom::AddConcave(form) => save_concave(ctx, &ui, None, form),
        Atom::EditConcave { tier, change } => {
            let (at, form) = with_design(ctx, |design| ConcaveForm::edit(design, tier, change))??;
            save_concave(ctx, &ui, Some(at), &form)
        }
        Atom::Select(name) => select_row(ctx, name).map(|_| ()),
        Atom::Steps(series) => {
            generate_steps(ctx, &ui, series);
            Ok(())
        }
        Atom::ClearRelation(tier) => {
            let model = ui.global::<InspectorModel>();
            let index = flat_index(ctx, tier)?;
            load_flat_form(ctx, &model, index)?;
            model.invoke_remove_relation(
                i32::try_from(index).map_err(|_| Stop::say("The design has too many tiers."))?,
            );
            Ok(())
        }
        Atom::Mirror { tier, suffix } => {
            let row = select_row(ctx, tier)?;
            table::sync(ctx);
            ui.global::<TierTableModel>()
                .invoke_mirror_to_other_block(row, suffix.as_str().into());
            Ok(())
        }
        Atom::Note { tier, text } => {
            let model = ui.global::<InspectorModel>();
            load_flat_form(ctx, &model, flat_index(ctx, tier)?)?;
            model.set_note_text(text.as_str().into());
            model.invoke_apply_note();
            Ok(())
        }
        Atom::Cheater { tier, text } => {
            let model = ui.global::<InspectorModel>();
            load_flat_form(ctx, &model, flat_index(ctx, tier)?)?;
            model.set_cheater_text(text.as_str().into());
            model.invoke_apply_cheater();
            Ok(())
        }
        Atom::Material(name) => apply_material(&ui, name),
        Atom::Yield { girdle_diameter_mm } => {
            let model = ui.global::<InspectorModel>();
            model.set_girdle_diameter_mm(girdle_diameter_mm.to_string().into());
            model.invoke_apply_yield();
            Ok(())
        }
        Atom::ViewMode(mode) => {
            let tab = judge::tab_for_view_mode(*mode)
                .ok_or_else(|| Stop::say(format!("The browser has no view mode {mode}.")))?;
            show_tab(&ui, tab);
            if let Some(engine) = judge::engine_for_view_mode(*mode) {
                let render = ui.global::<RenderModel>();
                render.set_engine(engine);
                render.invoke_settings_edited();
            }
            Ok(())
        }
        Atom::InspectorTab(tab) => {
            let model = ui.global::<InspectorModel>();
            model.set_tab(*tab);
            model.set_collapsed(false);
            Ok(())
        }
        Atom::HistoryView(view) => {
            let model = ui.global::<InspectorModel>();
            model.set_tab(crate::editor::history::HISTORY_TAB);
            model.set_history_view(view.index());
            model.set_collapsed(false);
            Ok(())
        }
        Atom::OptimizeView(view) => {
            let inspector = ui.global::<InspectorModel>();
            if inspector.get_tab() != OPTIMIZE_TAB || inspector.get_collapsed() {
                inspector.set_tab(OPTIMIZE_TAB);
                inspector.set_collapsed(false);
            }
            ui.global::<OptimizeModel>()
                .invoke_view_picked(judge::optimize_view_index(*view));
            Ok(())
        }
        Atom::Command(command) => run_command(ctx, &ui, *command),
        Atom::PickMeetCorner(tier) => pick_meet_corner(ctx, &ui, tier),
    }
}

fn generate_steps(ctx: &Ctx, ui: &AppWindow, series: &StepSeries) {
    table::sync(ctx);
    ui.global::<TierTableModel>().invoke_generate_steps(
        series.name.as_str().into(),
        series.start.as_str().into(),
        series.step.as_str().into(),
        series.count.to_string().into(),
        series.indices.as_str().into(),
        series.anchor.as_str().into(),
        series.linked,
    );
}

/// Reads the open design.
fn with_design<R>(ctx: &Ctx, read: impl FnOnce(&Design) -> R) -> Result<R, Stop> {
    with_session(ctx, |session| read(&session.design))
}

fn with_session<R>(ctx: &Ctx, read: impl FnOnce(&EditorSession) -> R) -> Result<R, Stop> {
    let app = ctx
        .state
        .try_borrow()
        .map_err(|_| Stop::say("The editor is busy for a moment."))?;
    let design = app
        .design
        .as_ref()
        .ok_or_else(|| Stop::say("Open a design first."))?;
    Ok(read(&design.session))
}

/// Resolve a row only when this atom runs. No app borrow may cross a Slint callback.
fn run_tier_action(ctx: &Ctx, ui: &AppWindow, action: &TierAction) -> Result<(), Stop> {
    // A queued nudge still targets the old row numbers. Let its own timer deliver it
    // and recheck the lesson before attempting either group edit.
    if matches!(
        action,
        TierAction::OffsetSelected { .. } | TierAction::DeleteSelected(_)
    ) && crate::editor::nudge::pending()
    {
        return Err(Stop::say(
            "An angle edit is pending. Try again once it finishes.",
        ));
    }
    let (gesture, before) = with_session(ctx, |session| {
        (action.resolve(session), session.current_generation())
    })?;
    let table = ui.global::<TierTableModel>();
    let model = ui.global::<InspectorModel>();
    let row = |index: usize| {
        i32::try_from(index).map_err(|_| Stop::say("The design has too many tiers."))
    };
    match gesture.map_err(Stop::Say)? {
        TierGesture::Add { tier, .. } => {
            // Enter the literal calculation, just as a learner can in the Position field.
            let TierAction::Facet {
                action: FacetAction::Add(text),
                ..
            } = action
            else {
                return Err(Stop::say("The facet position is missing."));
            };
            load_flat_form(ctx, &model, tier)?;
            model.set_new_facet_position(text.as_str().into());
            model.invoke_facet_add();
        }
        TierGesture::Remove { tier, position } => {
            load_flat_form(ctx, &model, tier)?;
            model.invoke_facet_remove(f64_to_f32(position));
        }
        TierGesture::Detach { tier, position } => {
            load_flat_form(ctx, &model, tier)?;
            model.invoke_facet_toggle_detach(f64_to_f32(position));
        }
        TierGesture::Rotate { tier, teeth } => {
            load_flat_form(ctx, &model, tier)?;
            model.set_rotate_by_text(teeth.abs().to_string().into());
            model.invoke_rotate(if teeth.is_sign_negative() { -1 } else { 1 });
        }
        TierGesture::Mirror(tier) => {
            load_flat_form(ctx, &model, tier)?;
            model.invoke_mirror();
        }
        TierGesture::Adopt(tier) => table.invoke_adopt(row(tier)?),
        TierGesture::SelectPair([a, b]) => {
            let (first, second) = (row(a)?, row(b)?);
            table.invoke_clear_multi();
            table.invoke_toggle_multi(first);
            // The second tick reports TIERS_MULTI_SELECTED after refreshing the table.
            table.invoke_toggle_multi(second);
            let selected = with_session(ctx, |session| {
                session.multi_selected == std::collections::BTreeSet::from([a, b])
            })?;
            if !selected {
                return Err(Stop::say("The two requested tiers could not be ticked."));
            }
            return Ok(());
        }
        TierGesture::Pin(tier) => return edit_tiers(ctx, action, edit::Dirty::one(tier)),
        TierGesture::OffsetSelected(_) => {
            let dirty = with_session(ctx, |session| {
                with_followers(&session.design, session.multi_selected.iter().copied())
            })?;
            return edit_tiers(ctx, action, edit::Dirty::Tiers(dirty));
        }
        TierGesture::DeleteSelected => return edit_tiers(ctx, action, edit::Dirty::All),
    }
    // A refused chip or Adopt already reported its error. Stop a sequence at this atom.
    if with_session(ctx, EditorSession::current_generation)? == before {
        return Err(Stop::Reported);
    }
    Ok(())
}

/// Pin needs a fresh solve, Offset must finish before the next atom, and Delete must
/// never retry on a different group. Use the synchronous, non-cascading editor actions.
fn edit_tiers(ctx: &Ctx, action: &TierAction, dirty: edit::Dirty) -> Result<(), Stop> {
    {
        let mut app = ctx
            .state
            .try_borrow_mut()
            .map_err(|_| Stop::say("The editor is busy for a moment."))?;
        let design = app
            .design
            .as_mut()
            .ok_or_else(|| Stop::say("Open a design first."))?;
        let effect = action.apply(&mut design.session).map_err(Stop::Say)?;
        if effect == TierEffect::Deleted {
            app.selected_tier = None;
        }
    }
    edit::finish_edit(ctx, dirty);
    Ok(())
}

/// Shows view tab `tab` the way a click on it does.
fn show_tab(ui: &AppWindow, tab: i32) {
    let app_model = ui.global::<AppModel>();
    if app_model.get_view_tab() != tab {
        app_model.set_view_tab(tab);
        app_model.invoke_view_tab_changed(tab);
    }
}

/// The table row of the tier called `name` (a flat tier, else a concave one).
fn row_of(ctx: &Ctx, name: &str) -> Result<i32, Stop> {
    with_design(ctx, |design| {
        tier_position(design, name)
            .and_then(|at| row_id(TierRef::Flat(at), design.tiers.len()))
            .or_else(|| {
                concave_position(design, name)
                    .and_then(|at| row_id(TierRef::Concave(at), design.tiers.len()))
            })
    })?
    .ok_or_else(|| Stop::say(format!("There is no tier called '{}'.", name.trim())))
}

/// Picks the row called `name` in the tier table and returns its row id.
fn select_row(ctx: &Ctx, name: &str) -> Result<i32, Stop> {
    let row = row_of(ctx, name)?;
    selection::select(ctx, row);
    Ok(row)
}

/// The position in `design.tiers` of the flat tier called `name`.
fn flat_index(ctx: &Ctx, name: &str) -> Result<usize, Stop> {
    with_design(ctx, |design| tier_position(design, name))?
        .ok_or_else(|| Stop::say(format!("There is no flat tier called '{}'.", name.trim())))
}

/// The row id of the selected tier (flat, else concave).
fn selected_row(ctx: &Ctx) -> Result<i32, Stop> {
    let app = ctx
        .state
        .try_borrow()
        .map_err(|_| Stop::say("The editor is busy for a moment."))?;
    let design = app
        .design
        .as_ref()
        .ok_or_else(|| Stop::say("Open a design first."))?;
    let flat = design.session.design.tiers.len();
    let target = app
        .selected_tier
        .map(TierRef::Flat)
        .or_else(|| design.session.selected_concave.map(TierRef::Concave));
    target
        .and_then(|tier| row_id(tier, flat))
        .ok_or_else(|| Stop::say("Pick a tier in the table first."))
}

/// A palette command, through the control that does it.
fn run_command(ctx: &Ctx, ui: &AppWindow, command: Command) -> Result<(), Stop> {
    let table_model = ui.global::<TierTableModel>();
    match command {
        Command::Solve => table_model.invoke_solve(),
        Command::Undo => ui.global::<AppModel>().invoke_undo(),
        Command::Duplicate => {
            let row = selected_row(ctx)?;
            table::sync(ctx);
            edit::duplicate_tier(ctx, row);
        }
        Command::Delete => {
            selected_row(ctx)?;
            table::sync(ctx);
            table_model.invoke_delete_selected();
        }
        Command::MoveUp | Command::MoveDown => {
            let row = selected_row(ctx)?;
            table::sync(ctx);
            edit::move_tier(ctx, row, if command == Command::MoveUp { -1 } else { 1 });
        }
        Command::AdoptAll => table_model.invoke_adopt_all(),
        Command::Snapshot => crate::editor::baseline::set_from_design_now(ctx),
        Command::Compare => crate::editor::baseline::open_compare(ctx),
        Command::Snap => {
            show_tab(ui, judge::SOLID_TAB);
            let manip = ui.global::<ManipulateModel>();
            manip.set_snap_off(!manip.get_snap_off());
            manip.invoke_snap_toggled();
        }
        Command::Slice => {
            show_tab(ui, judge::SOLID_TAB);
            let manip = ui.global::<ManipulateModel>();
            if !manip.get_slice_mode() {
                manip.set_slice_mode(true);
                manip.invoke_slice_toggled();
            }
        }
        // `ShortcutsModel`'s `changed open` raises `shortcuts_opened`, as the menu and `?` do.
        Command::Shortcuts => ui.global::<ShortcutsModel>().set_open(true),
        // `UserGuideModel`'s `changed open` raises `help_opened`, as the menu does.
        Command::Manual | Command::HelpContext => ui.global::<UserGuideModel>().set_open(true),
    }
    // A plain view toggle has nothing to wait for: say what it did, as its control would.
    if let Some(name) = command.reported_event() {
        raise(ctx, name);
    }
    Ok(())
}

/// Makes the Tier form describe the flat tier at `index`: picks its row, lets the inspector
/// load it, and settles a draft that stood in the way.
fn load_flat_form(ctx: &Ctx, model: &InspectorModel<'_>, index: usize) -> Result<(), Stop> {
    let row = i32::try_from(index).map_err(|_| Stop::say("The design has too many tiers."))?;
    selection::select(ctx, row);
    inspector::refresh(ctx);
    if model.get_show_dirty_warning() {
        // The pending row is the one just picked: Discard Draft loads it.
        model.invoke_discard_draft();
    }
    if model.get_loaded_tier_index() != row {
        model.set_loaded_tier_index(row);
    }
    Ok(())
}

/// Opens the Tier form blank for a new tier at the end of the table ("+ Add Tier").
fn blank_flat_form(model: &InspectorModel<'_>) -> Result<(), Stop> {
    if model.get_concave_mode()
        && model.get_concave_dirty()
        && model.get_loaded_concave_index() != -1
    {
        return Err(Stop::say(
            "Save or discard the concave tier you are editing first.",
        ));
    }
    if model.get_form_dirty() && model.get_loaded_tier_index() != -1 {
        model.set_pending_load_index(-1);
        model.invoke_discard_draft();
    }
    model.invoke_new_tier();
    if model.get_concave_mode() || model.get_loaded_tier_index() != -1 {
        return Err(Stop::say("The Tier form could not be opened blank."));
    }
    Ok(())
}

/// The Tier form: "+ Add Tier" or the picked row, then Add Tier or Save Tier with the fields
/// `entry` describes.
fn save_tier(ctx: &Ctx, ui: &AppWindow, entry: &TierEntry) -> Result<(), Stop> {
    let save = with_design(ctx, |design| resolve_tier(design, entry))?.map_err(Stop::Say)?;
    let model = ui.global::<InspectorModel>();
    match usize::try_from(save.index) {
        Ok(index) => load_flat_form(ctx, &model, index)?,
        Err(_) => blank_flat_form(&model)?,
    }
    model.set_form_error(SharedString::new());
    model.set_tier_angle(save.angle.into());
    model.set_tier_constraint_kind(save.constraint_kind);
    model.set_tier_constraint_text(save.constraint_text.into());
    model.set_tier_name(save.name.into());
    model.set_tier_indices(save.indices.into());
    model.invoke_save_tier();
    if model.get_form_error().is_empty() {
        Ok(())
    } else {
        Err(Stop::Reported)
    }
}

/// Save the resolved draft on the row it came from, or add it on a blank form.
fn save_concave(
    ctx: &Ctx,
    ui: &AppWindow,
    existing: Option<usize>,
    form: &ConcaveForm,
) -> Result<(), Stop> {
    let model = ui.global::<InspectorModel>();
    let ensure_ready = || {
        ConcaveForm::ensure_ready(
            model.get_concave_mode(),
            model.get_concave_dirty(),
            model.get_concave_show_dirty_warning(),
        )
    };
    ensure_ready()?;
    match existing {
        Some(at) => open_concave_on(ctx, &model, at)?,
        None => open_concave_blank(&model)?,
    }
    ensure_ready()?;
    let fields = &form.fields;
    model.set_concave_error(SharedString::new());
    model.set_c_name(fields.name.as_str().into());
    model.set_c_angle(fields.angle_deg.as_str().into());
    model.set_c_indices(fields.indices.as_str().into());
    model.set_c_instructions(fields.instructions.as_str().into());
    model.set_c_tool(form.tool_index);
    model.set_c_theta(fields.tool_azimuth_deg.as_str().into());
    model.set_c_x(fields.x.as_str().into());
    model.set_c_y(fields.y.as_str().into());
    model.set_c_z(fields.z.as_str().into());
    model.set_c_diameter(fields.diameter_ratio.as_str().into());
    model.set_c_tool_angle(fields.tool_angle_deg.as_str().into());
    model.set_c_reciprocating(fields.reciprocating);
    model.invoke_save_concave();
    if model.get_concave_error().is_empty() {
        Ok(())
    } else {
        Err(Stop::Reported)
    }
}

/// Opens the concave form at a concave index, without the flat table offset.
fn open_concave_on(ctx: &Ctx, model: &InspectorModel<'_>, at: usize) -> Result<(), Stop> {
    inspector::concave::open(ctx, Some(at));
    let wanted = i32::try_from(at).map_err(|_| Stop::say("The design has too many tiers."))?;
    if model.get_concave_mode() && model.get_loaded_concave_index() == wanted {
        Ok(())
    } else {
        Err(Stop::say(
            "The concave form could not be opened on that tier.",
        ))
    }
}

/// Opens the concave form on a blank draft ("+ Add Concave Tier").
fn open_concave_blank(model: &InspectorModel<'_>) -> Result<(), Stop> {
    model.invoke_new_concave();
    if model.get_concave_mode() && model.get_loaded_concave_index() == -1 {
        Ok(())
    } else {
        Err(Stop::say("The concave form could not be opened blank."))
    }
}

/// Stone tab: pick `name` in the Material list; the pick applies at once.
fn apply_material(ui: &AppWindow, name: &str) -> Result<(), Stop> {
    let model = ui.global::<StoneModel>();
    let options = model.get_material_options();
    let wanted = name.trim();
    let index = (0..options.row_count())
        .find(|&at| {
            options
                .row_data(at)
                .is_some_and(|option| option.trim().eq_ignore_ascii_case(wanted))
        })
        .and_then(|at| i32::try_from(at).ok())
        .ok_or_else(|| Stop::say(format!("'{wanted}' is not in the Material list.")))?;
    model.invoke_material_picked(index);
    Ok(())
}

/// Pick in View for the tier called `tier`, then the first corner it may be cut to.
///
/// Picks the row, arms pick mode on it and polls for the corner rings the next frame puts up,
/// clicking the first ring the tier may be cut to. A pick mode that did not arm stops the recipe
/// with its reason already on screen. The poll belongs to the pick session and the lesson step
/// it started in ([`PickOwner`]) and ends without touching anything once either is gone.
fn pick_meet_corner(ctx: &Ctx, ui: &AppWindow, tier: &str) -> Result<(), Stop> {
    select_row(ctx, tier)?;
    let model = ui.global::<ManipulateModel>();
    // A mode the learner armed for another tier is not the one this step asks for.
    let selected = ctx.state.borrow().selected_tier;
    if model.get_pick_mode() && crate::views::pick_session().map(|(_, armed)| armed) != selected {
        model.set_pick_mode(false);
        model.invoke_pick_toggled();
    }
    if !model.get_pick_mode() {
        model.set_pick_mode(true);
        model.invoke_pick_toggled();
    }
    if !model.get_pick_mode() {
        return Err(Stop::Reported);
    }
    let window = ui.as_weak();
    let owner = pick_owner(ui);
    PICK_POLL.with(|slot| {
        let poll_timer = Timer::default();
        let ticks = Cell::new(0_u32);
        poll_timer.start(TimerMode::Repeated, PICK_POLL_INTERVAL, move || {
            let now = ticks.get().saturating_add(1);
            ticks.set(now);
            pick_tick(&window, &owner, now);
        });
        *slot.borrow_mut() = Some(poll_timer);
    });
    Ok(())
}

/// What a pick poll belongs to: the pick session it armed and the lesson step that asked.
#[derive(PartialEq)]
struct PickOwner {
    session: Option<(u64, usize)>,
    lesson: SharedString,
    step: i32,
    open: bool,
}

/// The pick session and lesson step as they are now.
fn pick_owner(ui: &AppWindow) -> PickOwner {
    let guide = ui.global::<GuideModel>();
    PickOwner {
        session: crate::views::pick_session(),
        lesson: guide.get_guide_id(),
        step: guide.get_step_index(),
        open: guide.get_open(),
    }
}

/// One tick of the pick poll: clicks the first corner ring pick mode has put up, or, after
/// [`PICK_POLL_TICKS`] ticks with no ring, turns pick mode off again. Ends at once when the
/// session or the step is no longer `owner`'s.
fn pick_tick(window: &slint::Weak<AppWindow>, owner: &PickOwner, ticks: u32) {
    let Some(ui) = window.upgrade() else {
        stop_pick_poll();
        return;
    };
    let model = ui.global::<ManipulateModel>();
    if !model.get_pick_mode() || pick_owner(&ui) != *owner {
        stop_pick_poll();
        return;
    }
    if let Some((x, y)) = first_pick_ring(&model) {
        stop_pick_poll();
        model.invoke_pick_click(x, y);
        return;
    }
    if ticks >= PICK_POLL_TICKS {
        model.set_pick_mode(false);
        model.invoke_pick_toggled();
        stop_pick_poll();
    }
}

/// The first ring in `ManipulateModel.pick-rings` that is a corner the armed tier can be cut
/// to (`kind` 0), at its view coordinates.
fn first_pick_ring(model: &ManipulateModel<'_>) -> Option<(f32, f32)> {
    let rings = model.get_pick_rings();
    (0..rings.row_count()).find_map(|at| {
        rings
            .row_data(at)
            .filter(|ring| ring.kind == 0)
            .map(|ring| (ring.x, ring.y))
    })
}

/// Stops the pick poll, if one is running.
fn stop_pick_poll() {
    PICK_POLL.with(|slot| {
        if let Some(timer) = slot.borrow_mut().take() {
            timer.stop();
        }
    });
}
