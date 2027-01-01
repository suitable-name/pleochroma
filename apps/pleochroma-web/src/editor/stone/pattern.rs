//! The Stone tab's Color Pattern card: the zones of the stone's color and the typical ones of
//! its species.
//!
//! Mirrors the desktop Stone tab's Color Pattern card
//! (`apps/pleochroma-cut/ui/components/parameters_panel/stone_tab.slint`, with
//! `gui/editor/stone_pattern.rs` and its `typical.rs` in `apps/pleochroma-cut`): the capture
//! rules, the typical menu state and the "Lay Axis in Table Plane" edit are the shared rules in
//! `pleochroma_editor::color_pattern::stone`, and `pleochroma_web_core::stone_tab::pattern_card`
//! reads them for the open design, so the browser shows the same caption, hint, chips and
//! sentences as the desktop. The card is pushed into `PatternCardModel` by [`push`] from
//! `stone::push`, so every edit, Undo and a changed solve refreshes it.
//!
//! - **Edit...** opens the Color Pattern window on this stone (`editor::color_pattern::open`,
//!   `PatternTarget::Stone`) on the design's stored pattern, or on a lossless seed of its
//!   material (`seed_stone_pattern`).
//! - **Typical chip** builds the species' typical pattern on the stone's own color
//!   (`own_color`, `zone_variants`), matches its colors on the figures Worker
//!   (`SolveRequest::PatternColors`, `JobKey::PatternColors`) and applies the solved pattern as
//!   one undo step, a Watermelon's together with its Crystal Axis through the table
//!   (`typical_pattern_edit`). The chips are disabled while busy, an answer for a stone that
//!   changed meanwhile is refused, and a solve another request replaced releases the busy
//!   state.
//! - **Lay Axis in Table Plane** applies the shared `lay_axis_in_table_plane` rule through the
//!   Crystal Axis card's own edit (`stone::axis`), raising its preset lesson event.
//! - **Reset to Material Pattern** removes the design's pattern override as one undo step.
//!
//! Every store and reset is one history step (`commit_with`): the pattern is validated on the
//! stone's material at the stone's width before the edit, an unchanged selection applies no
//! edit, and a finished edit ends in `finish_no_tier`. The Color Pattern window's Done goes
//! the same way, after checking that the stone is still the one it opened on
//! ([`commit_on_source`]). Nothing here reads a clock of its own, a file or a thread, so it
//! runs the same on wasm32; the pure rules live in `pleochroma_web_core::stone_tab` and are
//! tested natively there.

use crate::{
    AppWindow, ColorPatternModel, PatternCardModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::{
        color_pattern::open,
        guide::raise,
        inspector::{PushCtx, finish_no_tier, refresh},
    },
    views::axis_overlay,
};
use pleochroma::{
    cast::f64_to_f32,
    geometry::meet_solver::SolvedTier,
    optics::materials::{
        AbsorptionUnit, GemMaterial,
        variants::{TensorRank, host_rank},
    },
    render_setup::measure_model_width,
};
use pleochroma_cut_core::{
    AxisPreset, Design, Edit,
    material::pattern::{
        ColorPattern, VARIANT_SEED_LCH, allowed_rank, typical_patterns, wants_axis_through_table,
    },
};
use pleochroma_editor::{
    color_pattern::{
        own_color,
        session::PatternTarget,
        stone::{
            MATERIAL_UNKNOWN_HINT, NO_STONE_HINT, NO_TYPICAL_ZONING_HINT,
            TYPICAL_COLORS_UNMATCHED_HINT, seed_stone_pattern, takes_two_colors,
        },
        zone_variants,
    },
    guide::viewing_events::geometry_preset_event,
    lch_color::face_up_path_mm,
    solve_policy::design_to_gpu_planes_from_solved,
};
use pleochroma_web_core::{
    design_color::stone_width_mm,
    host::Job,
    jobs::JobKey,
    solve::{SolveRequest, SolveResponse},
    stone_tab::{
        StoneSource, pattern_card, stale_typical_text, stone_material, stone_pattern_apply_edit,
        stone_source, stone_source_refusal, typical_pattern_edit,
    },
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};

/// What one stone edit did to the open design.
pub enum Commit {
    /// The design already holds that (no edit).
    Unchanged,
    /// The edit applied as one undo step.
    Applied,
    /// The stone is no longer the one the edit was prepared for.
    Stale(&'static str),
    /// The edit was refused with this sentence.
    Refused(String),
}

/// A typical pattern whose colors are being matched on the figures Worker: an answer applies
/// only while the stone it was built for is still open.
struct Pending {
    ticket: u64,
    expected: StoneSource,
}

/// What a typical chip hands to the Worker: the pattern with its unsolved colors, the light
/// path they are solved for and the stone it was built for.
struct TypicalJob {
    pattern: ColorPattern,
    path_mm: f64,
    expected: StoneSource,
}

thread_local! {
    /// The one typical-pattern solve in flight (a newer request supersedes it).
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
    /// Hands out the ticket of each request, so a late answer of a superseded one is dropped.
    static NEXT_TICKET: Cell<u64> = const { Cell::new(0) };
}

/// Shows the typical chips in the card, leaving the model alone when the labels are already
/// what it shows (so a refresh per edit does not rebuild the chips).
fn set_typical_chips(model: &PatternCardModel<'_>, labels: &[&'static str]) {
    let shown: Vec<String> = model
        .get_typical_chips()
        .iter()
        .map(|label| label.to_string())
        .collect();
    if shown.iter().map(String::as_str).eq(labels.iter().copied()) {
        return;
    }
    let chips: Vec<SharedString> = labels
        .iter()
        .map(|label| SharedString::from(*label))
        .collect();
    model.set_typical_chips(ModelRc::new(VecModel::from(chips)));
}

/// Blanks `PatternCardModel`: no design is loaded, and a typical solve in flight is forgotten.
pub(super) fn clear(ui: &AppWindow) {
    let model = ui.global::<PatternCardModel>();
    model.set_stone_pattern_enabled(false);
    model.set_stone_pattern_hint(SharedString::new());
    model.set_stone_pattern_overridden(false);
    model.set_layers_across_axis(false);
    model.set_axis_tilt(0.0);
    model.set_typical_species(SharedString::new());
    model.set_typical_chips(ModelRc::default());
    model.set_typical_index(-1);
    model.set_typical_busy(false);
    PENDING.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

/// One refresh of the Color Pattern card (`PatternCardModel`) from the shared `pattern_card`.
pub(super) fn push(pcx: &PushCtx<'_>) {
    let model = pcx.ui.global::<PatternCardModel>();
    let card = pattern_card(
        pcx.design,
        pcx.custom,
        &pcx.app.custom_records,
        stone_masts(pcx.design, pcx.solved).is_some(),
    );
    model.set_stone_pattern_enabled(card.enabled);
    model.set_stone_pattern_hint(card.hint.into());
    model.set_stone_pattern_overridden(card.overridden);
    model.set_layers_across_axis(card.layers_across_axis);
    model.set_axis_tilt(f64_to_f32(card.axis_tilt_deg));
    model.set_typical_species(card.typical.species.as_str().into());
    set_typical_chips(&model, &card.typical.labels);
    model.set_typical_index(card.typical.index);
    model.set_typical_busy(PENDING.with(|slot| slot.borrow().is_some()));
}

/// The masts of the stone on view: a design without tiers is its preform, which has none and
/// needs no solve.
const fn stone_masts<'a>(
    design: &Design,
    solved: Option<&'a [SolvedTier]>,
) -> Option<&'a [SolvedTier]> {
    if design.tiers.is_empty() {
        Some(&[])
    } else {
        solved
    }
}

/// The open design's pattern editor starting pattern: its stored override, or a lossless seed
/// of the material it traces (`seed_stone_pattern`).
fn start_pattern(
    design: &Design,
    custom: &[GemMaterial],
    solved: Option<&[SolvedTier]>,
) -> Result<ColorPattern, String> {
    if let Some(pattern) = &design.material.color_pattern_override {
        return Ok(pattern.clone());
    }
    let material =
        stone_material(design, custom).ok_or_else(|| MATERIAL_UNKNOWN_HINT.to_owned())?;
    let width = stone_width_mm(design);
    let model_width =
        if material.absorption_unit == AbsorptionUnit::ModelUnit && material.zoning.is_none() {
            let solved = solved.ok_or_else(|| NO_STONE_HINT.to_owned())?;
            let planes = design_to_gpu_planes_from_solved(design, solved);
            measure_model_width(&planes)
        } else {
            None
        };
    seed_stone_pattern(&material, width, model_width)
}

/// Edit...: open the Color Pattern window on the open design's stone (`PatternTarget::Stone`).
fn open_editor(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if ui.global::<ColorPatternModel>().get_open() {
        return;
    }
    let start = {
        let app = ctx.state.borrow();
        let Some(design_state) = app.design.as_ref() else {
            return;
        };
        let design = &design_state.session.design;
        let custom = &app.custom_materials;
        let solved = stone_masts(design, app.current_solved());
        let card = pattern_card(design, custom, &app.custom_records, solved.is_some());
        if card.enabled {
            start_pattern(design, custom, solved)
        } else {
            Err(card.hint.to_owned())
        }
    };
    let start = match start {
        Ok(pattern) => pattern,
        Err(message) => {
            show_message(ctx, MessageKind::Warning, &message);
            return;
        }
    };
    // A typical solve in flight shares the figures lane's PatternColors job, which the window's
    // own color solve supersedes: forget the card's pending answer so it cannot stay busy.
    PENDING.with(|slot| {
        *slot.borrow_mut() = None;
    });
    ui.global::<PatternCardModel>().set_typical_busy(false);
    open(ctx, PatternTarget::Stone, start);
}

/// Applies the edit `edit_of` builds for the open design as one history step, when the stone
/// is still `expected` (`None`: whatever is open). `None` when no design is open.
fn commit_with(
    ctx: &Ctx,
    expected: Option<&StoneSource>,
    edit_of: impl FnOnce(&Design, &[GemMaterial]) -> Result<Option<Edit>, String>,
) -> Option<Commit> {
    let mut borrowed = ctx.state.borrow_mut();
    let app = &mut *borrowed;
    let custom = &app.custom_materials;
    let epoch = app.design_epoch;
    let design_state = app.design.as_mut()?;
    let session = &mut design_state.session;
    if let Some(expected) = expected {
        let now = stone_source(&session.design, custom, epoch);
        if let Some(refusal) = stone_source_refusal(expected, now.as_ref()) {
            return Some(Commit::Stale(refusal));
        }
    }
    let edit = match edit_of(&session.design, custom) {
        Ok(Some(edit)) => edit,
        Ok(None) => return Some(Commit::Unchanged),
        Err(message) => return Some(Commit::Refused(message)),
    };
    Some(match session.apply(edit) {
        Ok(_) => Commit::Applied,
        Err(error) => Commit::Refused(error.to_string()),
    })
}

/// The edit that puts `pattern` on the stone, or removes its override for `None`, validated on
/// the stone's material at the stone's width.
fn pattern_edit(
    design: &Design,
    custom: &[GemMaterial],
    pattern: Option<ColorPattern>,
) -> Result<Option<Edit>, String> {
    let material =
        stone_material(design, custom).ok_or_else(|| MATERIAL_UNKNOWN_HINT.to_owned())?;
    stone_pattern_apply_edit(design, &material, pattern, stone_width_mm(design))
}

/// The Color Pattern window's Done: puts `pattern` on the stone the window opened on
/// (`expected`).
pub fn commit_on_source(ctx: &Ctx, expected: &StoneSource, pattern: ColorPattern) -> Commit {
    commit_with(ctx, Some(expected), |design, custom| {
        pattern_edit(design, custom, Some(pattern))
    })
    .unwrap_or_else(|| Commit::Refused("The design is no longer open.".to_owned()))
}

/// Reset to Material Pattern: removes the design's pattern override as one undo step.
fn reset_pattern(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if ui.global::<ColorPatternModel>().get_open() {
        return;
    }
    match commit_with(ctx, None, |design, custom| {
        pattern_edit(design, custom, None)
    }) {
        Some(Commit::Applied) => finish_no_tier(ctx),
        Some(Commit::Refused(message)) => {
            show_message(ctx, MessageKind::Error, &message);
            refresh(ctx);
        }
        Some(Commit::Unchanged | Commit::Stale(_)) | None => {}
    }
}

/// The typical `index` pattern of the stone's species, built on the stone's own color without
/// the pattern it has (`own_color`, `zone_variants`), with its still-unsolved colors.
fn prepare_typical(
    design: &Design,
    custom: &[GemMaterial],
    solved: Option<&[SolvedTier]>,
    epoch: u64,
    index: usize,
) -> Result<TypicalJob, String> {
    let material =
        stone_material(design, custom).ok_or_else(|| MATERIAL_UNKNOWN_HINT.to_owned())?;
    let entry = typical_patterns(&material.name)
        .get(index)
        .copied()
        .ok_or_else(|| NO_TYPICAL_ZONING_HINT.to_owned())?;
    let solved = solved.ok_or_else(|| NO_STONE_HINT.to_owned())?;
    let width = stone_width_mm(design);
    let rank = allowed_rank(&material, takes_two_colors(&material));
    let saved = super::saved_variants();
    let variants = zone_variants(&material, rank, &saved);
    // The stone's own material: the design's selection resolved with the pattern dropped.
    let mut dropped = design.clone();
    dropped.material = design.material.clone().with_color_pattern(None);
    let own_material = stone_material(&dropped, custom).unwrap_or_else(|| material.clone());
    let model_width = if own_material.absorption_unit == AbsorptionUnit::ModelUnit
        && own_material.zoning.is_none()
    {
        let planes = design_to_gpu_planes_from_solved(design, solved);
        measure_model_width(&planes)
    } else {
        None
    };
    let seed_lch = match seed_stone_pattern(&own_material, width, model_width) {
        Ok(seed) => seed.base_lch(),
        Err(error) if host_rank(&own_material) == TensorRank::Isotropic => return Err(error),
        Err(_) => VARIANT_SEED_LCH,
    };
    let own = own_color(
        &own_material,
        design.material.color_variant_override.as_ref(),
        &variants,
        seed_lch,
        width,
    );
    let expected = stone_source(design, custom, epoch)
        .ok_or_else(|| MATERIAL_UNKNOWN_HINT.to_owned())?;
    Ok(TypicalJob {
        pattern: entry.for_stone_on(&own, &variants),
        path_mm: face_up_path_mm(Some(width)),
        expected,
    })
}

/// A typical chip `index` was clicked: build the typical pattern for the open stone and match
/// its colors on the figures Worker.
fn apply_typical(ctx: &Ctx, index: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    // The chips are disabled then, and the callback refuses the same.
    if ui.global::<ColorPatternModel>().get_open()
        || ui.global::<PatternCardModel>().get_typical_busy()
    {
        return;
    }
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    let prepared = {
        let app = ctx.state.borrow();
        let Some(design_state) = app.design.as_ref() else {
            return;
        };
        let design = &design_state.session.design;
        let custom = &app.custom_materials;
        let solved = stone_masts(design, app.current_solved());
        let card = pattern_card(design, custom, &app.custom_records, solved.is_some());
        if card.enabled {
            prepare_typical(
                design,
                custom,
                solved,
                app.design_epoch,
                index,
            )
        } else {
            Err(card.hint.to_owned())
        }
    };
    match prepared {
        Ok(job) => start_typical(ctx, job),
        Err(message) => show_message(ctx, MessageKind::Warning, &message),
    }
}

/// Remembers `job`'s stone, marks the chips busy and requests its color solve.
fn start_typical(ctx: &Ctx, job: TypicalJob) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let ticket = NEXT_TICKET.with(|cell| {
        let ticket = cell.get() + 1;
        cell.set(ticket);
        ticket
    });
    PENDING.with(|slot| {
        *slot.borrow_mut() = Some(Pending {
            ticket,
            expected: job.expected,
        });
    });
    ui.global::<PatternCardModel>().set_typical_busy(true);
    submit(ctx, ticket, job.pattern, job.path_mm);
}

/// Submits `pattern`'s unsolved colors as the figures lane's `JobKey::PatternColors` and calls
/// [`finish`] with the solved pattern, or `None` when the pool is unavailable or the solve
/// failed. A job another request replaced (the Color Pattern window's colors share its lane) or
/// canceled only releases its own busy state.
fn submit(ctx: &Ctx, ticket: u64, pattern: ColorPattern, path_mm: f64) {
    let Ok(pool) = crate::workers::pool() else {
        finish(ctx, ticket, None);
        return;
    };
    let Ok(future) = pool.submit_job(Job {
        key: JobKey::PatternColors,
        design_toml: String::new(),
        request: SolveRequest::PatternColors { pattern, path_mm },
        progress: None,
    }) else {
        finish(ctx, ticket, None);
        return;
    };
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let solved = match future.await {
            Ok(SolveResponse::PatternColors(Some(solved))) => Some(solved),
            Err(error) if error.is_requested() => {
                let _ = settle(&ctx, ticket);
                return;
            }
            _ => None,
        };
        finish(&ctx, ticket, solved);
    });
}

/// Ends the request `ticket` if it is still the pending one: releases the busy state and
/// returns the stone it was built for. `None` for a request a newer one replaced, which stays
/// busy and reports for itself.
fn settle(ctx: &Ctx, ticket: u64) -> Option<StoneSource> {
    let expected = PENDING.with(|slot| {
        slot.borrow_mut()
            .take_if(|pending| pending.ticket == ticket)
            .map(|pending| pending.expected)
    })?;
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<PatternCardModel>().set_typical_busy(false);
    }
    Some(expected)
}

/// The colors of a typical pattern were matched (`None`: they could not be): applies the
/// solved pattern to the stone it was built for, a Watermelon's together with its Crystal Axis
/// through the table, as one undo step, and releases the busy state.
fn finish(ctx: &Ctx, ticket: u64, solved: Option<ColorPattern>) {
    let Some(expected) = settle(ctx, ticket) else {
        return;
    };
    let open_epoch = {
        let app = ctx.state.borrow();
        app.design.as_ref().map(|_| app.design_epoch)
    };
    // A design that was left takes no answer and says nothing about it.
    let Some(stale) = stale_typical_text(expected.epoch, open_epoch) else {
        return;
    };
    let Some(pattern) = solved else {
        show_message(ctx, MessageKind::Warning, TYPICAL_COLORS_UNMATCHED_HINT);
        return;
    };
    let through_table = wants_axis_through_table(&pattern);
    let committed = commit_with(ctx, Some(&expected), |design, custom| {
        typical_pattern_edit(design, custom, pattern)
    });
    match committed {
        Some(Commit::Applied) => {
            finish_no_tier(ctx);
            if through_table {
                raise(ctx, geometry_preset_event(AxisPreset::ThroughTheTable));
                axis_overlay::show_for_session(ctx);
            }
        }
        Some(Commit::Unchanged) => {}
        Some(Commit::Stale(_)) | None => {
            show_message(ctx, MessageKind::Warning, stale);
        }
        Some(Commit::Refused(message)) => {
            show_message(ctx, MessageKind::Error, &message);
            refresh(ctx);
        }
    }
}

/// Registers the Color Pattern card's callbacks (`PatternCardModel`).
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<PatternCardModel>();
    let c = ctx.clone();
    model.on_pattern_edit(move || {
        if crate::editor::settle_typed(&c) {
            open_editor(&c);
        }
    });
    let c = ctx.clone();
    model.on_pattern_reset(move || {
        if crate::editor::settle_typed(&c) {
            reset_pattern(&c);
        }
    });
    let c = ctx.clone();
    model.on_typical_chosen(move |index| {
        if crate::editor::settle_typed(&c) {
            apply_typical(&c, index);
        }
    });
    let c = ctx.clone();
    model.on_lay_axis_chosen(move || super::axis::lay_axis_in_table_plane(&c));
}
