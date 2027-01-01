//! Retarget for material: proposes new facet angles for another material and applies them,
//! together with the material, as one undoable edit.
//!
//! # Two algorithms
//!
//! A check or search belongs to the inputs it was asked for (`inputs`): typing in the RI
//! Override field drops the held proposal at once, and an answer or an Apply whose inputs
//! no longer match is refused.
//!
//! Shift mode builds the plan right here on the page (`build_shift_plan`, synchronous, no
//! solve) and shows its rows at once. The solve Worker then runs the desktop's own check on
//! the same plan (`SolveRequest::Retarget` in Shift mode), whatever is pinned: the answer
//! replaces the rows with the checked angles and carries the masts the check moved, and Apply
//! commits both together with `retarget::apply_with_anchors`, which validates the exact state
//! once more. Apply stays disabled until the check answers; a change the check refuses shows
//! its verdict and offers nothing to apply.
//!
//! Optimize mode runs the desktop's search from the Shift result (pinned facets turn about
//! their hinges) in the solve Worker as `SolveRequest::Retarget`, with the same progress and
//! cancel as the Optimize tab. Its best option comes back as rows, masts and verdict, the
//! same plain data as a checked Shift.
//!
//! # Compare and preview
//!
//! The dialog embeds the compare view (`crate::editor::compare`, `CompareModel.embedded-open`)
//! on the held proposal: the live design before and the candidate Apply would commit after.
//! Its Keep After runs this module's [`apply`] after the compare guard confirms the proposal
//! is still the one compared. There is no viewport ghost preview; a cancelled Optimize-mode
//! search keeps no partial result (see `editor::optimize`).

mod compare;
mod inputs;
mod view;

pub use compare::{RetargetGuard, RetargetSides, current_guard, request};

use crate::{
    AppWindow, RetargetModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        solve::is_solving,
    },
    editor::{edit::Dirty, inspector::finish, optimize},
    workers,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::MaterialSelection;
use pleochroma_editor::{
    baseline_view::Origin,
    material::design_material_options,
    material_lookup::StoneMaterial,
    retarget::{
        self, AnchorChange, CrownShift, RetargetProposal,
        view::{
            RetargetView, TargetForm, initial_target, plan_view, resolve_target,
            resolve_target_selection, target_display_name,
        },
    },
    trials::TrialOrigin,
};
use pleochroma_web_core::{
    solve::{RetargetModeData, RetargetParams, SolveRequest, SolveResponse, design_to_toml},
    solve_error::SolveError,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;

/// The proposal waiting for Apply, with the generation it was built against and the masts that
/// go with its angles (empty when no mast moved).
struct Held {
    proposal: RetargetProposal,
    anchors: Vec<AnchorChange>,
    generation: u64,
}

#[derive(Default)]
struct Runtime {
    /// Bumped by every rebuild, Cancel and Close; a search of an older epoch is ignored.
    epoch: u64,
    held: Option<Held>,
    /// A search is running in the Worker.
    searching: bool,
    /// What the held proposal or the running search was built from.
    inputs: Option<inputs::Inputs>,
}

thread_local! {
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::default());
}

/// Starts a new epoch, stopping a running search first.
fn next_epoch() -> u64 {
    let was_searching = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.epoch += 1;
        rt.held = None;
        rt.inputs = None;
        std::mem::take(&mut rt.searching)
    });
    if was_searching && let Ok(pool) = workers::pool() {
        // Terminating the Worker discards the search; the pool starts a fresh one.
        let _ = pool.solve().cancel();
    }
    RUNTIME.with(|rt| rt.borrow().epoch)
}

/// The dialog was asked to open: seeds the target from the design's own material and
/// builds the first (Shift) plan and starts its check.
fn open(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RetargetModel>();
    next_epoch();
    model.set_mode_index(0);
    model.set_crown_fraction(0.0);
    model.set_scale_crown_by_ratio(false);
    model.set_crown_follows_pavilion(true);
    model.set_is_busy(false);
    model.set_progress(-1.0);
    let seed_error = {
        let app = ctx.state.borrow();
        let Some(design_state) = app.design.as_ref() else {
            return;
        };
        let material = &design_state.session.design.material;
        let options = design_material_options(&app.custom_materials);
        let initial = initial_target(material, &options);
        model.set_target_material_index(initial.combo_index);
        model.set_target_ri_override_text(initial.ri_text.into());
        model.set_material_options(ModelRc::new(VecModel::from(
            options
                .into_iter()
                .map(SharedString::from)
                .collect::<Vec<_>>(),
        )));
        initial.error
    };
    model.set_is_open(true);
    if let Some(message) = seed_error {
        view::push_target_error(&model, &message);
        return;
    }
    rebuild(ctx);
}

/// The dialog's displayed material list, exactly as the user sees it.
fn shown_options(model: &RetargetModel<'_>) -> Vec<String> {
    model
        .get_material_options()
        .iter()
        .map(Into::into)
        .collect()
}

/// Whether the dialog and the design still say what the held or running proposal was built
/// from.
fn stands(ctx: &Ctx) -> bool {
    let now = inputs::current(ctx);
    RUNTIME.with(|rt| {
        let rt = rt.borrow();
        now.is_some() && rt.inputs == now
    })
}

/// A key was typed in the RI Override field: what is held or being computed belongs to the
/// old index, so it goes at once. The new value is checked when the field is accepted or
/// left.
fn target_edited(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RetargetModel>();
    let was_searching = RUNTIME.with(|rt| rt.borrow().searching);
    next_epoch();
    crate::editor::compare::close_embedded(ctx);
    model.set_is_busy(false);
    model.set_progress(-1.0);
    model.set_can_apply(false);
    model.set_target_readout(SharedString::new());
    view::push_view(
        &model,
        &RetargetView {
            notes: vec!["Press Enter or leave the field to check the new index.".to_string()],
            ..RetargetView::default()
        },
    );
    if was_searching {
        // A solve that was queued behind the search has to run again.
        crate::app::solve::auto_solve(ctx);
    }
}

/// The target, mode or crown controls changed: rebuilds the proposal.
fn rebuild(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RetargetModel>();
    // Leaving the RI field reports a change too: an unchanged input keeps its checked result.
    let kept = RUNTIME.with(|rt| {
        let rt = rt.borrow();
        rt.searching || rt.held.is_some()
    });
    if kept && stands(ctx) {
        return;
    }
    let epoch = next_epoch();
    let asked = inputs::current(ctx);
    RUNTIME.with(|rt| rt.borrow_mut().inputs = asked);
    // A rebuild drops the held proposal: the embedded comparison closes until the new
    // proposal is ready.
    crate::editor::compare::close_embedded(ctx);
    model.set_is_busy(false);
    model.set_progress(-1.0);
    let crown = CrownShift {
        fraction: f64::from(model.get_crown_fraction()),
        scale_by_ratio: model.get_scale_crown_by_ratio(),
        follow_pavilion: model.get_crown_follows_pavilion(),
    };
    let combo_index = model.get_target_material_index();
    let ri_text = model.get_target_ri_override_text();
    let options = shown_options(&model);
    let mode_optimize = model.get_mode_index() == 1;

    let prepared = {
        let app = ctx.state.borrow();
        let Some(design_state) = app.design.as_ref() else {
            return;
        };
        let design = &design_state.session.design;
        let form = TargetForm {
            options: &options,
            combo_index,
            ri_override_text: ri_text.as_str(),
        };
        // An unparseable override, a stale list or a material the catalog cannot resolve is
        // reported, not silently resolved against the design's own material.
        resolve_target(design, &app.custom_materials, form).map(|(selection, target)| {
            (selection, target, design_state.session.current_generation())
        })
    };
    let (selection, target, generation) = match prepared {
        Ok(prepared) => prepared,
        Err(message) => {
            view::push_target_error(&model, &message);
            return;
        }
    };
    view::push_target_readout(&model, &selection, &target);
    if mode_optimize {
        start_search(
            ctx,
            epoch,
            generation,
            &selection,
            target,
            crown,
            RetargetModeData::Optimize,
        );
        return;
    }
    start_shift(ctx, &model, epoch, generation, &selection, target, crown);
}

/// Shift mode: builds the plan on the page, shows its rows at once and asks the Worker to
/// check it ([`start_search`]); Apply stays disabled until the answer arrives.
fn start_shift(
    ctx: &Ctx,
    model: &RetargetModel<'_>,
    epoch: u64,
    generation: u64,
    selection: &MaterialSelection,
    target: StoneMaterial,
    crown: CrownShift,
) {
    let planned = {
        let app = ctx.state.borrow();
        let Some(design_state) = app.design.as_ref() else {
            return;
        };
        let design = &design_state.session.design;
        retarget::build_shift_plan(design, &target, crown, &app.custom_materials)
            .map(|plan| plan_view(&plan).with_tier_names(design))
    };
    match planned {
        Ok(shown) => {
            view::push_view(model, &shown);
            model.set_can_apply(false);
            start_search(
                ctx,
                epoch,
                generation,
                selection,
                target,
                crown,
                RetargetModeData::Shift,
            );
        }
        Err(problem) => {
            // The sentence the Worker's Shift answer carries for an unusable source index.
            view::push_view(
                model,
                &RetargetView {
                    solve_error: problem.to_string(),
                    ..RetargetView::default()
                },
            );
            model.set_can_apply(false);
        }
    }
}

/// Keeps `proposal` and the masts that go with it for Apply (when it is still this epoch's),
/// and points the dialog's embedded comparison at it: a held proposal opens the compare
/// view, none drops it. `ctx` must not hold a borrow of the state.
fn hold(
    ctx: &Ctx,
    model: &RetargetModel<'_>,
    epoch: u64,
    proposal: Option<RetargetProposal>,
    anchors: Vec<AnchorChange>,
    generation: u64,
) {
    let has = proposal.is_some();
    let updated = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        if rt.epoch == epoch {
            rt.held = proposal.map(|proposal| Held {
                proposal,
                anchors,
                generation,
            });
            true
        } else {
            false
        }
    });
    model.set_can_apply(has);
    if updated {
        if has {
            crate::editor::compare::open_retarget_embedded(ctx);
        } else {
            crate::editor::compare::close_embedded(ctx);
        }
    }
}

/// Sends the Retarget request to the Worker: the Optimize-mode search, or the Shift-mode check
/// of the plan the page built and already shows.
fn start_search(
    ctx: &Ctx,
    epoch: u64,
    generation: u64,
    selection: &MaterialSelection,
    target: StoneMaterial,
    crown: CrownShift,
    mode: RetargetModeData,
) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RetargetModel>();
    let checking = mode == RetargetModeData::Shift;
    if is_solving(ctx) {
        let note = if checking {
            "The design is still solving -- change any control to check the change when it has finished."
        } else {
            "The design is still solving -- change any control to start the search when it has finished."
        };
        view::push_view(
            &model,
            &RetargetView {
                notes: vec![note.to_string()],
                ..RetargetView::default()
            },
        );
        model.set_can_apply(false);
        return;
    }
    let (toml, custom) = {
        let app = ctx.state.borrow();
        let Some(design_state) = app.design.as_ref() else {
            return;
        };
        (
            design_to_toml(&design_state.session.design),
            app.custom_materials.clone(),
        )
    };
    let toml = match toml {
        Ok(toml) => toml,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            return;
        }
    };
    let pool = match workers::pool() {
        Ok(pool) => pool,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            return;
        }
    };
    let request = SolveRequest::Retarget {
        params: RetargetParams {
            target: selection.into(),
            crown_fraction: crown.fraction,
            scale_crown_by_ratio: crown.scale_by_ratio,
            crown_follows_pavilion: crown.follow_pavilion,
            mode,
            optimize: optimize::params_or_default(&ui),
        },
        custom_materials: custom,
    };
    RUNTIME.with(|rt| rt.borrow_mut().searching = true);
    model.set_is_busy(true);
    model.set_can_apply(false);
    model.set_progress_text(
        if checking {
            "Checking the change against the original meets..."
        } else {
            "Searching from the Shift result..."
        }
        .into(),
    );
    if !checking {
        // A new search replaces whatever rows an earlier plan or search left; the Shift plan
        // was just pushed and stays visible while the check runs.
        view::push_view(&model, &RetargetView::default());
    }
    let weak = ctx.ui.clone();
    let future = pool
        .solve()
        .solve_with_progress(toml, request, move |progress| {
            if RUNTIME.with(|rt| rt.borrow().epoch) != epoch {
                return;
            }
            if let Some(ui) = weak.upgrade() {
                let model = ui.global::<RetargetModel>();
                model.set_progress_text(progress.message.into());
                model.set_progress(progress.fraction.unwrap_or(-1.0));
            }
        });
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let result = future.await;
        finish_search(&ctx, epoch, generation, &target, crown, mode, result);
    });
}

/// Puts a finished search on screen.
fn finish_search(
    ctx: &Ctx,
    epoch: u64,
    generation: u64,
    target: &StoneMaterial,
    crown: CrownShift,
    mode: RetargetModeData,
    result: Result<SolveResponse, SolveError>,
) {
    if RUNTIME.with(|rt| rt.borrow().epoch) != epoch {
        return;
    }
    RUNTIME.with(|rt| rt.borrow_mut().searching = false);
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RetargetModel>();
    model.set_is_busy(false);
    model.set_progress(-1.0);
    // An answer for other inputs than the dialog now shows is not offered.
    if !stands(ctx) {
        view::push_view(
            &model,
            &RetargetView {
                notes: vec![
                    "The target or the design changed while it was being checked -- change any control to check again."
                        .to_string(),
                ],
                ..RetargetView::default()
            },
        );
        model.set_can_apply(false);
        return;
    }
    match result {
        Ok(SolveResponse::Retargeted(data)) => {
            let anchors = data.to_anchors();
            let (rows, proposal, solve_error) = match data.to_proposal(target.clone()) {
                None => (Vec::new(), None, data.solve_error),
                Some(proposal) => match checked_rows(ctx, target, crown, mode, &proposal) {
                    Ok(rows) => (rows, Some(proposal), data.solve_error),
                    Err(problem) => (Vec::new(), None, problem),
                },
            };
            // The check's verdict heads the notes of a change it accepted.
            let mut notes = data.notes;
            if proposal.is_some() && !data.validity_headline.is_empty() {
                notes.insert(0, data.validity_headline);
            }
            view::push_view(
                &model,
                &RetargetView {
                    rows,
                    notes,
                    solve_error,
                },
            );
            hold(ctx, &model, epoch, proposal, anchors, generation);
        }
        Ok(SolveResponse::InvalidDesign { message }) => {
            show_message(
                ctx,
                MessageKind::Error,
                &format!("The solve worker could not read the design: {message}"),
            );
        }
        Ok(_) => {}
        Err(SolveError::Superseded) => {
            view::push_view(
                &model,
                &RetargetView {
                    notes: vec![
                        "The design changed while the search was running -- change any control to search again."
                            .to_string(),
                    ],
                    ..RetargetView::default()
                },
            );
        }
        Err(error) => show_message(
            ctx,
            MessageKind::Error,
            &format!("Retarget search failed: {error}"),
        ),
    }
}

/// The table of a checked answer: every tier the Shift plan lists, at the angles `proposal`
/// commits, so each tier a note names has a row, as in the desktop's dialog.
fn checked_rows(
    ctx: &Ctx,
    target: &StoneMaterial,
    crown: CrownShift,
    mode: RetargetModeData,
    proposal: &RetargetProposal,
) -> Result<Vec<retarget::view::RetargetRowView>, String> {
    let app = ctx.state.borrow();
    let Some(design_state) = app.design.as_ref() else {
        return Ok(Vec::new());
    };
    let design = &design_state.session.design;
    let angles: Vec<(usize, f64)> = proposal
        .rows
        .iter()
        .map(|row| (row.tier_index, row.new_angle))
        .collect();
    let plan = retarget::build_shift_plan(design, target, crown, &app.custom_materials)
        .map_err(|problem| problem.to_string())?;
    let shown = if mode == RetargetModeData::Shift {
        plan.with_delivered_angles(design, &angles)
    } else {
        plan.with_angles(design, &angles)
    };
    Ok(plan_view(&shown).with_tier_names(design).rows)
}

/// Cancel search.
fn cancel_search(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RetargetModel>();
    next_epoch();
    crate::editor::compare::close_embedded(ctx);
    model.set_is_busy(false);
    model.set_progress(-1.0);
    model.set_can_apply(false);
    view::push_view(
        &model,
        &RetargetView {
            notes: vec!["Optimize cancelled.".to_string()],
            ..RetargetView::default()
        },
    );
    // A solve that was queued behind the search has to run again.
    crate::app::solve::auto_solve(ctx);
}

/// Close: drops the proposal, the embedded comparison and any running search.
fn close(ctx: &Ctx) {
    next_epoch();
    crate::editor::compare::close_embedded(ctx);
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<RetargetModel>();
        model.set_is_open(false);
        model.set_is_busy(false);
    }
}

/// Apply: the angle retarget and the target material as one undo step, so no tier is left
/// reading against the old material. Records the design before the apply as a trial. Also
/// runs the embedded comparison's Keep After (after its stale guard).
pub fn apply(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RetargetModel>();
    let Some(held) = RUNTIME.with(|rt| rt.borrow_mut().held.take()) else {
        return;
    };
    // The dialog's embedded comparison ends with the apply, whether it commits or refuses.
    crate::editor::compare::close_embedded(ctx);
    let combo_index = model.get_target_material_index();
    let ri_text = model.get_target_ri_override_text();
    let options = shown_options(&model);
    if refuses_changed_target(ctx, held.generation) {
        return;
    }
    let outcome = {
        let mut app = ctx.state.borrow_mut();
        let custom = app.custom_materials.clone();
        let before_masts = app.current_solved().map(<[SolvedTier]>::to_vec);
        let Some(design_state) = app.design.as_mut() else {
            return;
        };
        if design_state.session.current_generation() == held.generation {
            let before = design_state.session.design.clone();
            let design = &design_state.session.design;
            let form = TargetForm {
                options: &options,
                combo_index,
                ri_override_text: ri_text.as_str(),
            };
            // The stored selection comes from the list the user saw; a list that changed
            // since refuses Apply instead of storing another material.
            let selection = match resolve_target_selection(design, &custom, form) {
                Ok(selection) => selection,
                Err(message) => {
                    show_message(ctx, MessageKind::Error, &message);
                    return;
                }
            };
            let name = target_display_name(&selection);
            let material_change = (selection != design.material).then_some(selection);
            // Angles and masts together, validated once more against the design as it is now.
            let angle_edit =
                match retarget::apply_with_anchors(design, &held.proposal, &held.anchors) {
                    Ok(edit) => edit,
                    Err(error) => {
                        show_message(ctx, MessageKind::Error, &error.to_string());
                        return;
                    }
                };
            let edit = retarget::retarget_edit(
                &design_state.session.design,
                angle_edit,
                material_change.as_ref(),
            );
            // The tiers whose angle changes: none when the Shift has nothing to move (a
            // material with a smaller critical angle), and Apply then changes the material only.
            let moved = held
                .proposal
                .rows
                .iter()
                .filter(|row| row.new_angle.to_bits() != row.old_angle.to_bits())
                .count();
            design_state
                .session
                .apply(edit)
                .map(|_| (moved, name, before, before_masts))
                .map_err(Some)
        } else {
            Err(None)
        }
    };
    match outcome {
        Ok((applied, name, before, before_masts)) => {
            record_before_retarget(ctx, before, before_masts);
            next_epoch();
            model.set_is_open(false);
            // The applied design is the new Baseline, so hand-tuning starts from the result.
            crate::editor::baseline::install(ctx, Origin::Retarget);
            finish(ctx, Dirty::All);
            let text = if applied == 0 {
                format!("Changed the material to {name}. No angle had to move.")
            } else {
                format!("Retargeted {applied} tier(s) for {name}.")
            };
            show_message(ctx, MessageKind::Success, &text);
        }
        Err(None) => show_message(
            ctx,
            MessageKind::Error,
            "The design changed since this retarget proposal was built -- open Retarget for material again.",
        ),
        Err(Some(e)) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// Refuses, with its message, an Apply whose dialog no longer names what the proposal of
/// this design was checked for. A design that moved on since `generation` is Apply's own
/// refusal.
fn refuses_changed_target(ctx: &Ctx, generation: u64) -> bool {
    let same_design = ctx.state.borrow().generation() == Some(generation);
    let refused = same_design && !stands(ctx);
    if refused {
        show_message(
            ctx,
            MessageKind::Error,
            "The target changed since this retarget proposal was checked -- press Enter in the RI field or pick the material again.",
        );
    }
    refused
}

/// Records `design`, the design before a Retarget apply, with its masts as a trial; its
/// figures are not known, so "Re-score Trials" scores them.
fn record_before_retarget(
    ctx: &Ctx,
    design: pleochroma_cut_core::Design,
    solved: Option<Vec<SolvedTier>>,
) {
    let _ = crate::editor::trials::record_design(
        ctx,
        design,
        solved,
        TrialOrigin::BeforeRetarget,
        None,
    );
    crate::editor::trials::own_edit_recorded(ctx);
}

/// Registers the dialog's callbacks.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<RetargetModel>();
    let c = ctx.clone();
    model.on_open(move || {
        if crate::editor::settle_typed(&c) {
            open(&c);
        }
    });
    let c = ctx.clone();
    model.on_close(move || close(&c));
    let c = ctx.clone();
    model.on_proposal_changed(move || rebuild(&c));
    let c = ctx.clone();
    model.on_target_edited(move || target_edited(&c));
    let c = ctx.clone();
    model.on_cancel_optimize(move || cancel_search(&c));
    let c = ctx.clone();
    model.on_apply(move || {
        if crate::editor::settle_typed(&c) {
            apply(&c);
        }
    });
}
