//! [`refresh`]: brings the shown Solid/Diagram frame up to date with the app --
//! see the parent module's doc comment for the replan/reproject/overlay choice. A change of
//! the high-contrast palette (`Theme.high-contrast`) is a replan: every plan path plans the
//! frame in the palette the page shows (`pleochroma_web_core::solid_refresh::plan_for_theme`).
//!
//! While a preview candidate is on the stone (`ViewsState::candidate`, set by
//! `super::show_candidate`), [`update`] plans the candidate path instead of the open design:
//! `plan_job` with `ReplanBasis::Current { masts }`, no selected tier, no cut steps, at the live
//! camera, and shows it by the same `present::show_frame` path. A Design Paths preview
//! candidate raises `PATHS_PREVIEWED` on its first shown frame; a Trials row preview raises no
//! lesson event. The solve cache and the manipulation tools stay the open design's.

use super::{
    VIEWS, cut_slider,
    manip::{self, ProvisionalPlan},
    present,
    state::{Seen, ViewsState, view_mode_for_tab},
};
use crate::{
    AppModel, AppWindow, ManipulateModel, SolidModel, SurfaceModel, Theme,
    app::{
        Ctx, coalesce_now,
        state::{DesignState, SolveState, WebApp},
    },
    editor::guide::raise,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    guide::solving_events::PATHS_PREVIEWED,
    solve_policy::{SolveCostEstimate, should_solve_synchronously_for},
};
use pleochroma_solid::preview::{
    CameraPose, RenderedFrame, ViewMode, panel_kind_from_index,
    view::{
        RasterLimits, ReplanBasis, ReplanInputs, SOLID_MIN_ASPECT, diagram_raster_size,
        facets_of_tiers, plan_job, plans_without_solver, raster_size_for_view, replan_basis,
        with_min_aspect,
    },
};
use pleochroma_web_core::{cut_slider::CutSlider, interface_scale, solid_refresh::plan_for_theme};
use slint::ComponentHandle;
use std::{rc::Rc, sync::Arc};

/// The raster caps: the render view's own (`crate::render::viewport`), applied
/// uniformly so the raster keeps the view's aspect. The device-ratio cap comes through
/// `interface_scale::raster_ratio`.
const LIMITS: RasterLimits = RasterLimits {
    max_device_pixel_ratio: interface_scale::MAX_DEVICE_PIXEL_RATIO,
    min_edge: crate::render::viewport::MIN_RENDER_DIM,
    max_edge: crate::render::viewport::MAX_RENDER_DIM,
};

/// The Diagram's raster caps: larger than [`LIMITS`], because the diagram's facet labels
/// are laid out from the facets' size in raster pixels.
const DIAGRAM_LIMITS: RasterLimits = RasterLimits {
    max_edge: 1600,
    ..LIMITS
};

/// The narrowest Diagram raster with all three panels, in pixels. A narrower view draws
/// the same raster and shows it scaled down, instead of a small raster on which the labels
/// of neighbouring facets pile up.
const DIAGRAM_MIN_WIDTH: u32 = 1200;

/// The narrowest Diagram raster with ONE enlarged panel. That panel has the whole raster to
/// itself, so this width keeps its labels apart and readable when shown nearly 1:1 in a
/// small window. The Diagram tab opens on the Crown panel in a view narrower than 800
/// logical pixels (`small-view-width` in `ui/views/diagram.slint`).
const DIAGRAM_MIN_WIDTH_ENLARGED: u32 = 720;

/// The raster size for a view of `width x height` logical pixels in `view_mode`, with the
/// Diagram's panel enlarged or not (`enlarged`), and `raster_ratio` the raster pixels per
/// logical pixel (`interface_scale::raster_ratio`: the interface scale times the clamped
/// device ratio).
///
/// `None` for a view that has no finite size yet.
fn raster_size(
    view_mode: ViewMode,
    enlarged: bool,
    width: f32,
    height: f32,
    raster_ratio: f32,
) -> Option<(u32, u32)> {
    // The preview helpers multiply by a device ratio clamped to 1.0..=max; scaling the
    // logical size here instead keeps a scale below 100 % (a ratio under 1) and a large
    // interface scale (a ratio above the device cap) exact, with the raster caps applied to
    // the physical pixels.
    let (width, height) = (width * raster_ratio, height * raster_ratio);
    if view_mode.is_diagram() {
        diagram_raster_size(
            width,
            height,
            1.0,
            DIAGRAM_LIMITS,
            if enlarged {
                DIAGRAM_MIN_WIDTH_ENLARGED
            } else {
                DIAGRAM_MIN_WIDTH
            },
        )
    } else {
        raster_size_for_view(width, height, 1.0, LIMITS)
            .map(|size| with_min_aspect(size, SOLID_MIN_ASPECT, LIMITS.min_edge))
    }
}

/// The display scale factor of a raster of `raster` pixels shown in a view `view` logical pixels
/// wide: the raster pixels per logical pixel. The Solid raster is the view times the raster
/// ratio; the Diagram raster is drawn wider than a narrow view and shown scaled down, so its
/// text grows with it and stays as large on the page as in a wide view. A view without a width
/// yet counts as `1`.
fn display_scale(raster: (u32, u32), view: (f32, f32)) -> f32 {
    if view.0 > 0.0 && view.0.is_finite() {
        raster.0 as f32 / view.0
    } else {
        1.0
    }
}

/// What [`refresh`] must do once every borrow is released.
#[derive(Clone, Copy)]
enum After {
    /// Nothing.
    Nothing,
    /// One more refresh on the next event-loop turn (a highlight the frame owes).
    FollowUp,
    /// Ask the app for a solve of the current design.
    RequestSolve,
    /// A Design Paths preview candidate's first frame was shown (`PATHS_PREVIEWED`).
    PathsPreviewed,
}

/// Brings the Solid/Diagram view up to date with the app (on the Render tab only the Show
/// Surface Finish marks and the Crystal Axis overlay are refreshed; the marks have a solid
/// frame planned for them while they are switched on).
pub fn refresh(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    // Observe replacements even while both facet views are hidden or waiting for their first frame.
    let epoch = ctx.state.try_borrow().ok().map(|app| app.design_epoch);
    if let Some(epoch) = epoch {
        VIEWS.with(|cell| cell.borrow_mut().observe_design(epoch, Some(&ui)));
    }
    // The Crystal Axis overlay follows the design, the settings, the link switch, the camera and
    // the frames; the poll (100 ms) also refreshes it when nothing else changed.
    super::axis_overlay::refresh(ctx);
    // An armed pick mode cannot outlive an edit of the design, another selection, the Cut
    // slider or leaving the Solid view; a provisional slice ends on an edit of the design or
    // another selection. This runs on every refresh, the Render tab included, so switching to
    // it ends an armed pick mode.
    manip::expire(ctx);
    let Some(view_mode) = view_mode_for_tab(ui.global::<AppModel>().get_view_tab()) else {
        // The Render tab shows no solid frame: its Show Surface Finish marks follow the solve
        // cache and the render camera directly, and clear while the cache is stale.
        let after = plan_for_marks(&ui, ctx);
        follow_up(ctx, after);
        super::surface_overlay::refresh(&ui, ctx);
        return;
    };
    let after = {
        let app = ctx.state.borrow();
        VIEWS.with(|cell| {
            let mut views = cell.borrow_mut();
            update(&ui, &app, &mut views, view_mode)
        })
    };
    follow_up(ctx, after);
    // What the frame that just landed made true for a running lesson (the provisional slice
    // reaching the stone), now that no borrow is held.
    for event in VIEWS.with(|cell| cell.borrow_mut().manip.take_due_events()) {
        raise(ctx, event);
    }
}

/// The marks of the Render tab stand on the solve cache, which only a solid frame fills: while
/// they are switched on and the cache is not of the design as it is now, plans that frame,
/// at the render view's size where the Solid view was never on screen.
fn plan_for_marks(ui: &AppWindow, ctx: &Ctx) -> After {
    if !ui.global::<SurfaceModel>().get_show_overlay() {
        return After::Nothing;
    }
    let Ok(app) = ctx.state.try_borrow() else {
        return After::Nothing;
    };
    let Some(generation) = app.generation() else {
        return After::Nothing;
    };
    VIEWS.with(|cell| {
        let mut views = cell.borrow_mut();
        let current = views.cache.is_some()
            && views.cache_generation == generation
            && views.frame_generation == generation;
        if current || views.candidate.is_some() {
            return After::Nothing;
        }
        if views.view_size.0 <= 0.0 || views.view_size.1 <= 0.0 {
            views.view_size = app.render_view_size;
        }
        update(ui, &app, &mut views, ViewMode::Solid)
    })
}

/// Does what an [`update`] left to do once its borrows are gone.
fn follow_up(ctx: &Ctx, after: After) {
    match after {
        After::Nothing => {}
        After::FollowUp => super::request_refresh(ctx),
        After::RequestSolve => {
            crate::app::view_solve::solve_for_view(ctx);
        }
        After::PathsPreviewed => raise(ctx, PATHS_PREVIEWED),
    }
}

/// `(solved, failed)` generations of `solve`.
const fn solve_key(solve: &SolveState) -> (Option<u64>, Option<u64>) {
    match solve {
        SolveState::NotSolved => (None, None),
        SolveState::Solved { generation, .. } => (Some(*generation), None),
        SolveState::Failed { generation, .. } => (None, Some(*generation)),
    }
}

/// The app state a frame would reflect right now.
fn seen_now(
    ui: &AppWindow,
    app: &WebApp,
    design: &DesignState,
    views: &ViewsState,
    slider: CutSlider,
    view_mode: ViewMode,
) -> Option<Seen> {
    let model = ui.global::<SolidModel>();
    let tier_count = design.session.design.tiers.len();
    let percent = app.preferences.ui_scale_percent;
    let ui_ratio = if percent == 0 {
        1.0
    } else {
        f32::from(percent) / 100.0
    };
    let raster_ratio = interface_scale::raster_ratio(ui.window().scale_factor(), ui_ratio);
    let size = raster_size(
        view_mode,
        model.get_enlarged_panel() >= 0,
        views.view_size.0,
        views.view_size.1,
        raster_ratio,
    )?;
    Some(Seen {
        generation: design.session.current_generation(),
        solve: solve_key(app.drawn_solve()),
        selected_tier: app.selected_tier.filter(|&t| t < tier_count),
        multi_selected: design.session.multi_selected.clone(),
        custom_materials: app.custom_materials.len(),
        tint_preform: model.get_tint_preform(),
        tier_cutoff: slider.tier_cutoff(),
        // Cutting Mode's step picture, else the Cut slider's: the stone after its first
        // `cut_steps` steps in cutting order (`Some(0)` the rough, `None` the finished stone).
        cut_steps: views.cut_steps.or_else(|| slider.cut_steps()),
        enlarged_panel: panel_kind_from_index(model.get_enlarged_panel()),
        view_mode,
        camera: CameraPose {
            roll: 0.0,
            yaw: app.view.yaw,
            pitch: app.view.pitch,
            distance: app.view.distance,
            pan: [0.0, 0.0],
        },
        size,
        high_contrast: ui.global::<Theme>().get_high_contrast(),
    })
}

/// [`refresh`]'s body, under the `WebApp` and views borrows.
fn update(ui: &AppWindow, app: &WebApp, views: &mut ViewsState, view_mode: ViewMode) -> After {
    let Some(design) = &app.design else {
        return After::Nothing;
    };
    let slider = cut_slider::publish(ui, &design.session.design);
    let Some(now) = seen_now(ui, app, design, views, slider, view_mode) else {
        // The view has no finite size yet: there is no raster to draw.
        return After::Nothing;
    };
    views
        .pipeline
        .set_display_scale(display_scale(now.size, views.view_size));
    let moved = views
        .seen
        .as_ref()
        .is_some_and(|previous| previous.selected_tier != now.selected_tier);
    if moved && views.follow_selected_tier(now.selected_tier) {
        // The pointer can rest beside the stone, and nothing else refreshes the readout then.
        super::input::refresh_readouts(ui, views);
    }
    let planned_before = views.pipeline.memory().has_stone();
    let (replan, reproject, overlay) = match &views.seen {
        Some(previous) if planned_before && !views.force_replan => (
            previous.needs_replan(&now),
            previous.needs_reproject(&now),
            previous.multi_selected != now.multi_selected || views.overlay_dirty,
        ),
        _ => (true, false, false),
    };
    if !(replan || reproject || overlay) {
        return After::Nothing;
    }
    let start = coalesce_now();
    // Consumed here: the direct-manipulation tools may dirty it again once the frame
    // has landed (a new outline), which then owes one more overlay pass.
    views.overlay_dirty = false;
    let after = if replan {
        replan_now(ui, app, design, views, &now)
    } else {
        let gear = gear_of(design);
        let mut frame = if reproject {
            views
                .pipeline
                .reproject(now.camera, now.size, view_mode, Some(gear))
        } else {
            None
        };
        if overlay {
            let outline = manip::pick_outline(views);
            let multi = outline.unwrap_or_else(|| {
                facets_of_tiers(
                    views.pipeline.memory().tables(),
                    design.session.design.tiers.len(),
                    &now.multi_selected,
                )
            });
            views.overlay.multi_selected = multi;
            views.overlay.numbering = Some(views.pipeline.memory().tables().numbering());
            frame = views
                .pipeline
                .update_overlay(views.overlay.clone())
                .or(frame);
        }
        if let Some(frame) = frame {
            present::show_frame(ui, views, frame, view_mode);
            manip::frame_landed(ui, app, views, view_mode);
            super::surface_overlay::frame_landed(ui, app, views);
            super::axis_overlay::frame_landed(ui, app, views);
        }
        views.seen = Some(now);
        After::Nothing
    };
    let took = coalesce_now().saturating_sub(start);
    present::show_timing(ui, took);
    if matches!(after, After::Nothing) && views.overlay_dirty {
        return After::FollowUp;
    }
    after
}

/// The loaded design's gear (tooth count and index offset in teeth), for a Diagram reproject (the desktop's
/// `RenderContext::design_gear`).
const fn gear_of(design: &DesignState) -> (u32, f64) {
    let meta = &design.session.design.meta;
    (meta.gear_teeth_abs(), meta.gear_index_offset)
}

/// Whether a full solve of `design` may run right here on the main thread: the
/// desktop's synchronous-solve rule (few planes, or a fast last solve), or a design
/// that plans without a solver (every tier pinned and no tier target).
fn full_solve_allowed(app: &WebApp, design: &DesignState) -> bool {
    full_solve_allowed_for(app, &design.session.design)
}

/// [`full_solve_allowed`] for any design (the Slice tool's provisional clone).
fn full_solve_allowed_for(app: &WebApp, design: &Design) -> bool {
    if plans_without_solver(design) {
        return true;
    }
    let last = match &app.solve {
        SolveState::Solved { took, .. } => Some(*took),
        _ => None,
    };
    should_solve_synchronously_for(SolveCostEstimate::of(design), last)
}

/// A replan: plan (budgeted), rasterize and re-apply the highlight -- or, with no usable
/// masts for a design too large to solve here, keep the last frame and ask for a solve.
/// One edit costs one plan: a frame that is held over stays until the next solvable edit.
fn replan_now(
    ui: &AppWindow,
    app: &WebApp,
    design: &DesignState,
    views: &mut ViewsState,
    now: &Seen,
) -> After {
    views.force_replan = false;
    // While a preview candidate is on the stone, the candidate is drawn instead of the open
    // design.
    if let Some((design, masts)) = views
        .candidate
        .as_ref()
        .map(|candidate| (Rc::clone(&candidate.design), candidate.masts.clone()))
    {
        return replan_candidate(ui, app, views, now, &design, &masts);
    }
    // While the Slice tool holds a provisional tier, what is drawn is that design.
    if views.manip.has_provisional() {
        return replan_provisional(ui, app, views, now);
    }
    let basis = replan_basis(
        &design.session.design,
        app.drawn_solve().current_solved(app.generation()),
        views
            .cache
            .as_ref()
            .map(|(cached, masts)| (cached.as_ref(), masts.as_slice())),
    );
    if matches!(basis, ReplanBasis::FullSolve) && !full_solve_allowed(app, design) {
        views.seen = Some(now.clone());
        let failed = matches!(app.drawn_solve(), SolveState::Failed { generation, .. } if *generation == now.generation);
        present::show_waiting(ui, app, now.generation);
        let ask = views.replacements.ask(now.generation, failed);
        return if ask {
            After::RequestSolve
        } else {
            After::Nothing
        };
    }
    let design_arc = Arc::new(design.session.design.clone());
    // The stone after `cut_steps` steps in cutting order (concave tiers included): Cutting
    // Mode's step picture or the Cut slider's position, `None` for the finished stone, so
    // the slider and Cutting Mode step `k` draw the same stone.
    let job = plan_job(ReplanInputs {
        design: Arc::clone(&design_arc),
        generation: now.generation,
        basis,
        camera: now.camera,
        size: now.size,
        selected_tier: now.selected_tier,
        custom_materials: &app.custom_materials,
        view_mode: now.view_mode,
        tint_preform: now.tint_preform,
        enlarged_panel: now.enlarged_panel,
        cut_steps: now.cut_steps,
    });
    let planned = plan_for_theme(job, now.high_contrast);
    // An unsolvable frame chains the OLD masts forward; they belong to the design
    // they were solved for, so the cache keeps that design as the diff base.
    if planned.unsolvable_status.is_none()
        && let Some(solved) = &planned.solved
    {
        views.cache = Some((design_arc, solved.clone()));
        views.cache_rev += 1;
        views.cache_generation = now.generation;
    }
    let Some(frame) = views.pipeline.render_planned(planned) else {
        return After::Nothing;
    };
    let frame = reapply_overlay(
        views,
        frame,
        &now.multi_selected,
        design.session.design.tiers.len(),
    );
    present::show_frame(ui, views, frame, now.view_mode);
    views.seen = Some(now.clone());
    manip::frame_landed(ui, app, views, now.view_mode);
    super::surface_overlay::frame_landed(ui, app, views);
    super::axis_overlay::frame_landed(ui, app, views);
    After::Nothing
}

/// Plans the preview candidate: its design planned from the masts the run solved it with
/// (`ReplanBasis::Current`), with no selected tier and no cut steps, at the live camera of
/// `now`. The frame takes the same present path as any planned frame; the solve cache stays the
/// open design's, so the next edit is still diffed against the open design. The first shown
/// frame of a Design Paths preview candidate returns [`After::PathsPreviewed`] so `refresh`
/// raises `PATHS_PREVIEWED`; a Trials row preview is quiet.
fn replan_candidate(
    ui: &AppWindow,
    app: &WebApp,
    views: &mut ViewsState,
    now: &Seen,
    design: &Rc<Design>,
    masts: &[SolvedTier],
) -> After {
    let job = plan_job(ReplanInputs {
        design: Arc::new((**design).clone()),
        generation: now.generation,
        basis: ReplanBasis::Current {
            masts: masts.to_vec(),
        },
        camera: now.camera,
        size: now.size,
        selected_tier: None,
        custom_materials: &app.custom_materials,
        view_mode: now.view_mode,
        tint_preform: now.tint_preform,
        enlarged_panel: now.enlarged_panel,
        cut_steps: None,
    });
    let planned = plan_for_theme(job, now.high_contrast);
    let Some(frame) = views.pipeline.render_planned(planned) else {
        return After::Nothing;
    };
    let empty = std::collections::BTreeSet::new();
    let frame = reapply_overlay(views, frame, &empty, design.tiers.len());
    present::show_frame(ui, views, frame, now.view_mode);
    views.seen = Some(now.clone());
    let raises_paths_preview = views.candidate.as_mut().is_some_and(|candidate| {
        let notice = candidate.notice;
        notice.first_frame_raises(&mut candidate.announced)
    });
    if raises_paths_preview {
        return After::PathsPreviewed;
    }
    After::Nothing
}

/// The hint when a slice cannot be previewed here: the provisional design needs a full
/// solve, which would freeze the page for a design this large.
const SLICE_TOO_LARGE_HINT: &str = "This design is too large to preview a slice on this page. Add the tier from the tier table instead.";

/// The replan while the Slice tool holds a provisional tier. It plans the session's design
/// (the committed design plus the new tier) under the session's provisional tag, so the frame
/// stays out of the solve cache, and hands the solved masts back to the session. It chains
/// from the session's masts when it has any, else from the committed masts plus the new
/// tier's pinned mast. Only a design with neither is solved in full, and only when that is
/// cheap enough for this page.
fn replan_provisional(ui: &AppWindow, app: &WebApp, views: &mut ViewsState, now: &Seen) -> After {
    let committed = views
        .cache
        .as_ref()
        .map(|(_, masts)| (views.cache_generation, masts.as_slice()));
    let Some(ProvisionalPlan {
        design,
        last_solved,
        dirty,
        generation,
    }) = views.manip.provisional_inputs(committed)
    else {
        return After::Nothing;
    };
    let basis = last_solved.map_or(ReplanBasis::FullSolve, |last_solved| ReplanBasis::Chain {
        last_solved,
        dirty,
    });
    if matches!(basis, ReplanBasis::FullSolve) && !full_solve_allowed_for(app, &design) {
        views.seen = Some(now.clone());
        ui.global::<ManipulateModel>()
            .set_hint_text(SLICE_TOO_LARGE_HINT.into());
        return After::Nothing;
    }
    let flat_tiers = design.tiers.len();
    let job = plan_job(ReplanInputs {
        design,
        generation,
        basis,
        camera: now.camera,
        size: now.size,
        selected_tier: now.selected_tier,
        custom_materials: &app.custom_materials,
        view_mode: now.view_mode,
        tint_preform: now.tint_preform,
        enlarged_panel: now.enlarged_panel,
        cut_steps: now.cut_steps,
    });
    let planned = plan_for_theme(job, now.high_contrast);
    let masts = planned
        .unsolvable_status
        .is_none()
        .then(|| planned.solved.clone())
        .flatten();
    let Some(frame) = views.pipeline.render_planned(planned) else {
        return After::Nothing;
    };
    if let Some(masts) = masts {
        views.manip.note_provisional_masts(generation, masts);
    }
    let frame = reapply_overlay(views, frame, &now.multi_selected, flat_tiers);
    present::show_frame(ui, views, frame, now.view_mode);
    views.seen = Some(now.clone());
    manip::frame_landed(ui, app, views, now.view_mode);
    super::surface_overlay::frame_landed(ui, app, views);
    super::axis_overlay::frame_landed(ui, app, views);
    After::Nothing
}

/// A planned frame starts with no hover, click or multi-select highlight. This puts the
/// current one back. Facet ids read from another facet numbering may name other facets, so
/// hover and the clicked facet are dropped when the numbering of the frame is not the one
/// they were read from; while it is the same they stay. The multi-selection is re-resolved
/// through the new frame's facet-to-tier table; while pick mode is armed the lit ring's
/// outline takes its place.
fn reapply_overlay(
    views: &mut ViewsState,
    frame: RenderedFrame,
    multi_selected: &std::collections::BTreeSet<usize>,
    flat_tiers: usize,
) -> RenderedFrame {
    if views.overlay.numbering != Some(frame.numbering) {
        views.overlay.hovered = None;
        views.forget_picked_facet();
    }
    views.overlay.numbering = Some(frame.numbering);
    views.retain_picks(&frame.tables);
    let outline = manip::pick_outline(views)
        .unwrap_or_else(|| facets_of_tiers(&frame.tables, flat_tiers, multi_selected));
    views.overlay.multi_selected = outline;
    if views.overlay.is_clear() {
        return frame;
    }
    // The overlay frame keeps the planned frame's status and dimming.
    views
        .pipeline
        .update_overlay(views.overlay.clone())
        .unwrap_or(frame)
}
