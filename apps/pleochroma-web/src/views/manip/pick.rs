//! Pick mode: choosing the corner a tier is cut to by clicking it in the Solid view.
//!
//! The geometry and every word come from `pleochroma_editor::manipulate::meet_pick`; the
//! life of the mode -- arming, the rings of each landed frame, the lit ring and its outline,
//! accepting a ring and leaving again -- is `pleochroma_editor::manipulate::pick_mode`. This
//! module is the web wiring around it: it keeps the corner cache, the row stamp and the
//! outline in `ManipState::pick`, projects onto the web frame and pushes Slint properties.
//!
//! # Life of the mode
//!
//! Arming ([`arm`]) refuses a tier that cannot take a pick, switches the Slice tool off,
//! parks the Cut slider on the stone before the tier and hides the drag handles. Every landed
//! frame ([`frame_landed`]) re-places the corner rings on the frame. A click on a ring or
//! Enter on the lit ring applies the pick as one undo step; every other exit only restores
//! the view ([`leave`]). [`expire`] runs at the top of every refresh and ends the mode for
//! every reason a landed frame cannot wait for.
//!
//! # Staying cheap
//!
//! The corners of the stone cut before the tier are computed once per (tier, design
//! generation, solved masts generation) and kept in `PickSession::corners`; a landed frame
//! only projects them. While the mode is off, the selected tier's own ring stays on screen,
//! from the same cache.
//!
//! # The outline and the row
//!
//! While armed, the facets of the lit ring take the place of the multi-selection outline
//! ([`super::pick_outline`]) and the Meet Point row follows the selected tier
//! ([`publish_row`]).

use super::{VIEWS, place, place::pointer_to_pick, set_hint, slice, with_views};
use crate::{
    AppModel, AppWindow, InspectorModel, ManipulateModel, MeetPickRing, SolidModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        state::WebApp,
    },
    editor::edit::{Dirty, finish_edit},
    views::{SOLID_TAB, request_refresh, state::ViewsState},
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{PickCorner, TierMeetPick};
use pleochroma_editor::{
    manipulate::{
        DiscardReason,
        meet_pick::{
            PickRing, RING_HIT_RADIUS_PX, hit_ring, pick_rings, plate_detail, toast_cleared,
        },
        pick_mode::{
            PickAfter, PickArmed, PickChoice, PickExit, PickMode, PickWorld, after_pick,
            pending_exit, resting_rings, restored_cutoff,
        },
        provisional::frame_updates_mast_cache,
        target::masts_aligned,
    },
    shown_tier_name, shown_tier_names,
    view_model::meet_pick_row::{MeetPickPanel, meet_pick_panel},
};
use pleochroma_solid::preview::ViewMode;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::rc::Rc;

/// Wires the pick-mode callbacks of `ManipulateModel` and the Meet Point row's Clear button.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<ManipulateModel>();
    let c = ctx.clone();
    model.on_pick_toggled(move || {
        if crate::editor::settle_typed(&c) {
            toggled(&c);
        } else if let Some(ui) = c.ui.upgrade() {
            // The press that was refused leaves the mode as it was.
            let manipulate = ui.global::<ManipulateModel>();
            manipulate.set_pick_mode(!manipulate.get_pick_mode());
        }
    });
    let c = ctx.clone();
    model.on_pick_hover(move |x, y| hover(&c, x, y));
    let c = ctx.clone();
    model.on_pick_click(move |x, y| click(&c, x, y));
    let c = ctx.clone();
    model.on_pick_step(move |delta| step(&c, delta));
    let c = ctx.clone();
    model.on_pick_accept(move || accept(&c));
    let c = ctx.clone();
    ui.global::<InspectorModel>()
        .on_meet_pick_clear(move |index| {
            if crate::editor::settle_typed(&c) {
                clear(&c, index);
            }
        });
}

/// `InspectorModel.meet-pick-clear`: forgets the picked corner of tier `index` as one undo
/// step. The tier keeps its named meets and meets their shallowest point.
fn clear(ctx: &Ctx, index: i32) {
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    let (outcome, label) = {
        let mut app = ctx.state.borrow_mut();
        let Some(design_state) = app.design.as_mut() else {
            return;
        };
        let label = shown_tier_name(&design_state.session.design, index);
        (design_state.session.clear_meet_pick(index), label)
    };
    match outcome {
        Ok(Some(_)) => {
            finish_edit(ctx, Dirty::All);
            show_message(ctx, MessageKind::Info, &toast_cleared(&label));
        }
        Ok(None) => {}
        Err(error) => show_message(ctx, MessageKind::Error, &error.to_string()),
    }
}

/// `ManipulateModel.pick-toggled`: `pick-mode` already holds its new value.
fn toggled(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if ui.global::<ManipulateModel>().get_pick_mode() {
        arm(&ui, ctx);
    } else {
        leave(ctx, PickExit::Cancel);
    }
}

/// Starts pick mode for the selected tier, or says why not and leaves `pick-mode` off.
fn arm(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<ManipulateModel>();
    let (already, cutting) =
        with_views(|views| (views.manip.pick.mode.is_some(), views.cut_steps.is_some()));
    if already || cutting {
        model.set_pick_mode(already);
        return;
    }
    let saved = ui.global::<SolidModel>().get_tier_cutoff();
    let armed = {
        let app = ctx.state.borrow();
        match (app.design.as_ref(), app.selected_tier) {
            (Some(design), Some(tier)) => PickMode::arm(
                &design.session.design,
                tier,
                app.generation().unwrap_or(0),
                app.design_epoch,
                saved,
            ),
            _ => Err(None),
        }
    };
    let mode = match armed {
        Ok(mode) => mode,
        Err(reason) => {
            model.set_pick_mode(false);
            if let Some(reason) = reason {
                show_message(ctx, MessageKind::Info, &reason);
            }
            return;
        }
    };
    // The two tools exclude each other.
    if model.get_slice_mode() {
        model.set_slice_mode(false);
        slice::cancel_gesture(ctx);
        slice::discard(ctx, DiscardReason::User);
    }
    let parked = mode.armed().parked;
    with_views(|views| {
        views.manip.hover_hint_active = false;
        views.manip.pick.mode = Some(mode);
        views.manip.pick_serial = views.manip.pick_serial.wrapping_add(1);
        place::hide(ui, views);
        // The Cut slider is about to move to the tier's parked value: a frame of the parked
        // stone is owed, even when the slider already stands there.
        views.force_replan = true;
    });
    let solid = ui.global::<SolidModel>();
    if solid.get_tier_cutoff() != parked {
        solid.set_tier_cutoff(parked);
    }
    model.set_pick_lit(-1);
    let app_model = ui.global::<AppModel>();
    if app_model.get_view_tab() != SOLID_TAB {
        app_model.set_view_tab(SOLID_TAB);
        app_model.invoke_view_tab_changed(SOLID_TAB);
    }
    with_views(|views| sync_lit(ui, views));
    request_refresh(ctx);
    let app = ctx.state.borrow();
    publish_row(ui, &app);
}

/// Ends pick mode on the view state: clears the rings and the outline, puts the Cut slider
/// back when `exit` asks for it and words the resting hint. Does nothing but clear
/// `pick-mode` when the mode is not armed.
fn leave_in(ui: &AppWindow, views: &mut ViewsState, exit: PickExit) {
    let model = ui.global::<ManipulateModel>();
    let taken = views.manip.pick.mode.take();
    model.set_pick_mode(false);
    let Some(mode) = taken else {
        return;
    };
    model.set_pick_lit(-1);
    model.set_pick_rings(ModelRc::new(VecModel::<MeetPickRing>::default()));
    views.manip.pick_outline.clear();
    views.overlay.multi_selected.clear();
    views.overlay_dirty = true;
    let solid = ui.global::<SolidModel>();
    let current = solid.get_tier_cutoff();
    if let Some(cutoff) = restored_cutoff(exit, current, mode.armed().parked, mode.saved_cutoff()) {
        solid.set_tier_cutoff(cutoff);
    }
    slice::resting_hint(ui, views);
}

/// Ends pick mode: clears the rings and the outline, puts the Cut slider back when `exit`
/// asks for it and publishes the Meet Point row.
pub(super) fn leave(ctx: &Ctx, exit: PickExit) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    with_views(|views| leave_in(&ui, views, exit));
    request_refresh(ctx);
    let app = ctx.state.borrow();
    publish_row(&ui, &app);
}

/// The world as the armed mode judges it now: a tab other than Solid or Cutting Mode is
/// another view.
fn world_of(ui: &AppWindow, app: &WebApp, views: &ViewsState, armed: &PickArmed) -> PickWorld {
    armed.world(
        ui.global::<AppModel>().get_view_tab() != SOLID_TAB || views.cut_steps.is_some(),
        app.selected_tier,
        app.generation().unwrap_or(0),
        app.design_epoch,
        ui.global::<SolidModel>().get_tier_cutoff(),
    )
}

/// Ends pick mode when the world moved on since the mode was armed: the viewport left the
/// Solid view (another tab, Cutting Mode), the selection changed, another design replaced
/// this one, the design was edited, or the Cut slider was moved by hand. Runs at the top of
/// every refresh, before the views plan; the refresh that follows reads the restored Cut
/// slider.
pub fn expire(ctx: &Ctx) {
    let Ok(app) = ctx.state.try_borrow() else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let left = VIEWS.with(|cell| {
        let mut views = cell.borrow_mut();
        let Some(armed) = views.manip.pick.mode.as_ref().map(PickMode::armed) else {
            return false;
        };
        let world = world_of(&ui, &app, &views, &armed);
        pending_exit(&armed, &world).is_some_and(|exit| {
            leave_in(&ui, &mut views, exit);
            true
        })
    });
    if left {
        publish_row(&ui, &app);
    }
}

/// Runs after every shown frame (from `place::frame_landed`): notes the generation a
/// committed frame carries, re-places the rings for the frame and publishes the Meet Point
/// row again when its masts changed or its wait for a solve ended.
pub(super) fn frame_landed(
    ui: &AppWindow,
    app: &WebApp,
    views: &mut ViewsState,
    view_mode: ViewMode,
) {
    // A provisional Slice frame is not a frame of the committed design.
    let generation = views.frame_generation;
    if frame_updates_mast_cache(generation) {
        views.manip.pick.row.note_landed(generation);
    }
    if views.manip.pick.mode.is_some() {
        refresh_armed(ui, app, views, view_mode);
    } else {
        refresh_resting(ui, app, views, view_mode);
    }
    let tier_count = app
        .design
        .as_ref()
        .map_or(0, |design| design.session.design.tiers.len());
    let masts_generation = aligned_masts(views, tier_count).map(|_| views.cache_generation);
    let design_generation = app.generation().unwrap_or(0);
    if views
        .manip
        .pick
        .row
        .due(design_generation, masts_generation)
    {
        publish_row_with(ui, app, views);
    }
}

/// The cached solved masts when they describe exactly `tier_count` tiers.
fn aligned_masts(views: &ViewsState, tier_count: usize) -> Option<&[SolvedTier]> {
    views
        .cache
        .as_ref()
        .filter(|(_, masts)| masts_aligned(tier_count, masts.len()))
        .map(|(_, masts)| masts.as_slice())
}

/// Writes the Meet Point row's pick fields into `ManipulateModel`, and its texts, state and
/// hints into `InspectorModel` for the stored tier `tier` (`-1`: none).
fn write_panel(ui: &AppWindow, tier: i32, panel: &MeetPickPanel) {
    let model = ui.global::<ManipulateModel>();
    model.set_pick_available(panel.pick_available);
    model.set_pick_blocked_reason(panel.blocked_reason.as_str().into());
    let inspector = ui.global::<InspectorModel>();
    inspector.set_meet_pick_tier(tier);
    inspector.set_meet_pick_state(panel.state);
    inspector.set_meet_pick_chip(panel.chip.as_str().into());
    inspector.set_meet_pick_note(panel.note.as_str().into());
    inspector.set_meet_pick_button_hint(panel.button_hint.as_str().into());
    inspector.set_meet_pick_clear_hint(panel.clear_hint.as_str().into());
}

/// Writes the Meet Point row for the selected tier of `app` into `ManipulateModel` and
/// `InspectorModel`. Skips while the views are borrowed (a refresh owns the state then).
pub fn publish_row(ui: &AppWindow, app: &WebApp) {
    VIEWS.with(|cell| {
        if let Ok(mut views) = cell.try_borrow_mut() {
            publish_row_with(ui, app, &mut views);
        }
    });
}

/// [`publish_row`] under the views borrow of a refresh.
pub(super) fn publish_row_with(ui: &AppWindow, app: &WebApp, views: &mut ViewsState) {
    let Some(design_state) = app.design.as_ref() else {
        write_panel(ui, -1, &MeetPickPanel::default());
        return;
    };
    let design = &design_state.session.design;
    let selected = app
        .selected_tier
        .filter(|&index| index < design.tiers.len());
    let tier = selected
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1);
    let ViewsState {
        cache,
        manip,
        cache_generation,
        ..
    } = views;
    let masts = cache
        .as_ref()
        .filter(|(_, masts)| masts_aligned(design.tiers.len(), masts.len()))
        .map(|(_, masts)| masts.as_slice());
    let masts_generation = masts.map(|_| *cache_generation);
    let awaits = manip
        .pick
        .row
        .stamp(design_state.session.current_generation(), masts_generation);
    let note = manip
        .pick
        .mode
        .as_ref()
        .filter(|mode| Some(mode.armed().tier) == app.selected_tier)
        .map(PickMode::note);
    let panel = meet_pick_panel(design, masts.unwrap_or_default(), selected, awaits, note);
    write_panel(ui, tier, &panel);
}

/// The corners of the stone cut before `tier`, from the cache or computed once for this
/// design generation and these masts. Empty when the cached masts were solved for another
/// design or another edit, or the design has no corners for the tier.
fn corners_for(views: &mut ViewsState, app: &WebApp, tier: usize) -> Rc<Vec<PickCorner>> {
    let Some(design) = app.design.as_ref().map(|d| &d.session.design) else {
        return Rc::default();
    };
    let design_generation = app.generation().unwrap_or(0);
    let ViewsState {
        cache,
        manip,
        cache_generation,
        ..
    } = views;
    let solved_generation = *cache_generation;
    // Masts of the same tier count that were solved for another edit describe another stone.
    let masts = if solved_generation == design_generation {
        cache
            .as_ref()
            .filter(|(_, masts)| masts_aligned(design.tiers.len(), masts.len()))
            .map(|(_, masts)| masts.as_slice())
    } else {
        None
    };
    manip
        .pick
        .corners
        .corners(tier, design_generation, solved_generation, || {
            masts.and_then(|masts| design.pick_corners(masts, tier))
        })
}

/// The rings of `corners` on the frame on screen: empty unless the frame in `views` is a
/// Solid frame of the solved design, with geometry and pick buffer.
fn project(
    views: &ViewsState,
    corners: &[PickCorner],
    names: &[String],
    current: Option<&TierMeetPick>,
    gear_teeth: u32,
    view_mode: ViewMode,
) -> Vec<PickRing> {
    if view_mode != ViewMode::Solid || views.frame_generation != views.cache_generation {
        return Vec::new();
    }
    let (Some(geometry), Some(pick)) = (views.geometry.as_ref(), views.pick.as_ref()) else {
        return Vec::new();
    };
    pick_rings(
        corners,
        geometry,
        pick,
        names,
        |id| views.tables.facet_tier.get(id as usize).copied().flatten(),
        current,
        gear_teeth,
    )
}

/// The armed half of [`frame_landed`]: re-places the rings on the frame that just landed and
/// syncs the lit ring, its outline and the hint.
fn refresh_armed(ui: &AppWindow, app: &WebApp, views: &mut ViewsState, view_mode: ViewMode) {
    let Some(armed) = views.manip.pick.mode.as_ref().map(PickMode::armed) else {
        return;
    };
    let Some(design) = app.design.as_ref().map(|d| &d.session.design) else {
        return;
    };
    let current = design.current_ring_pick(armed.tier);
    let gear = design.meta.gear_teeth_abs();
    let corners = corners_for(views, app, armed.tier);
    let names = views
        .manip
        .pick
        .mode
        .as_ref()
        .map_or_else(Vec::new, |mode| mode.names().to_vec());
    let rings = project(views, &corners, &names, current, gear, view_mode);
    let first = views
        .manip
        .pick
        .mode
        .as_mut()
        .is_some_and(|mode| mode.set_rings(rings, corners.len()));
    if first {
        publish_row_with(ui, app, views);
    }
    sync_lit(ui, views);
}

/// Empties the rings and lights none.
fn clear_rings(ui: &AppWindow) {
    let model = ui.global::<ManipulateModel>();
    model.set_pick_rings(ModelRc::new(VecModel::<MeetPickRing>::default()));
    model.set_pick_lit(-1);
}

/// The resting half of [`frame_landed`]: the green ring of the selected tier's own pick.
fn refresh_resting(ui: &AppWindow, app: &WebApp, views: &mut ViewsState, view_mode: ViewMode) {
    let model = ui.global::<ManipulateModel>();
    let Some(design) = app.design.as_ref().map(|d| &d.session.design) else {
        clear_rings(ui);
        return;
    };
    let Some(selected) = app.selected_tier else {
        clear_rings(ui);
        return;
    };
    if model.get_dragging() || model.get_slice_mode() || view_mode != ViewMode::Solid {
        clear_rings(ui);
        return;
    }
    let gear = design.meta.gear_teeth_abs();
    let Some(picked) = design.current_ring_pick(selected) else {
        clear_rings(ui);
        return;
    };
    let names = shown_tier_names(design);
    let Some(label) = names.get(selected) else {
        clear_rings(ui);
        return;
    };
    let corners = corners_for(views, app, selected);
    let rings = resting_rings(project(
        views,
        &corners,
        &names,
        Some(picked),
        gear,
        view_mode,
    ));
    if rings.is_empty() {
        clear_rings(ui);
    } else {
        publish_rings(ui, views, &rings, label, None);
    }
}

/// Pushes `rings` to `ManipulateModel.pick-rings` in logical view coordinates, with each
/// plate's title and detail line, and sets the lit index (`None`: -1).
fn publish_rings(
    ui: &AppWindow,
    views: &ViewsState,
    rings: &[PickRing],
    label: &str,
    lit: Option<usize>,
) {
    let Some(fit) = place::fit_of(views) else {
        clear_rings(ui);
        return;
    };
    let items: Vec<MeetPickRing> = rings
        .iter()
        .map(|ring| {
            let (x, y) = fit.to_view(ring.at.x, ring.at.y);
            MeetPickRing {
                x,
                y,
                kind: ring.kind.code(),
                label: ring.plate_title().into(),
                sub: plate_detail(ring, label).into(),
            }
        })
        .collect();
    let model = ui.global::<ManipulateModel>();
    model.set_pick_rings(ModelRc::new(VecModel::from(items)));
    model.set_pick_lit(lit.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1));
}

/// Brings everything that follows the lit ring in line: the model's rings and lit index,
/// the corner's outline in place of the multi-selection and the hint line.
fn sync_lit(ui: &AppWindow, views: &mut ViewsState) {
    let Some((rings, label, lit, outline, hint)) = views.manip.pick.mode.as_ref().map(|mode| {
        (
            mode.rings().to_vec(),
            mode.label().to_owned(),
            mode.lit(),
            mode.outline(),
            mode.hint(),
        )
    }) else {
        return;
    };
    publish_rings(ui, views, &rings, &label, lit);
    if outline != views.manip.pick_outline {
        views.manip.pick_outline = outline;
        views.overlay.multi_selected = views.manip.pick_outline.clone();
        views.overlay_dirty = true;
    }
    set_hint(ui, &hint);
}

/// The ring under the logical pointer `(x, y)`, as an index into the mode's rings. The hit
/// radius is logical pixels and grows with `ManipulateModel.handle-scale`, as the ring
/// markers do.
fn ring_at(ui: &AppWindow, views: &ViewsState, x: f32, y: f32) -> Option<usize> {
    let fit = place::fit_of(views)?;
    let pointer = pointer_to_pick(views, x, y)?;
    let mode = views.manip.pick.mode.as_ref()?;
    let scale = ui.global::<ManipulateModel>().get_handle_scale();
    hit_ring(
        mode.rings(),
        pointer,
        fit.length_to_image(RING_HIT_RADIUS_PX * scale),
    )
}

/// `ManipulateModel.pick-hover`: the pointer moved over the viewport in pick mode; the ring
/// under it lights and nothing else hovers.
fn hover(ctx: &Ctx, x: f32, y: f32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let changed = with_views(|views| {
        let index = ring_at(&ui, views, x, y);
        views
            .manip
            .pick
            .mode
            .as_mut()
            .is_some_and(|mode| mode.light(index))
    });
    if changed {
        with_views(|views| sync_lit(&ui, views));
    }
}

/// `ManipulateModel.pick-click`: a left release that moved little. Cuts the tier to the ring
/// under the pointer; a miss changes nothing.
fn click(ctx: &Ctx, x: f32, y: f32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let index = with_views(|views| ring_at(&ui, views, x, y));
    if let Some(index) = index {
        accept_ring(ctx, index);
    }
}

/// `ManipulateModel.pick-step`: the arrow keys walk the rings.
fn step(ctx: &Ctx, delta: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let changed = with_views(|views| {
        views
            .manip
            .pick
            .mode
            .as_mut()
            .is_some_and(|mode| mode.step(delta))
    });
    if changed {
        with_views(|views| sync_lit(&ui, views));
    }
}

/// `ManipulateModel.pick-accept`: Enter picks the lit ring.
fn accept(ctx: &Ctx) {
    let lit = with_views(|views| views.manip.pick.mode.as_ref().and_then(PickMode::lit));
    if let Some(index) = lit {
        accept_ring(ctx, index);
    }
}

/// Accept a current ring by leaving silently. A new pick updates the design and shows a toast.
fn accept_ring(ctx: &Ctx, index: usize) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let judged = {
        let Ok(app) = ctx.state.try_borrow() else {
            return;
        };
        with_views(|views| {
            let armed = views.manip.pick.mode.as_ref()?.armed();
            let now = world_of(&ui, &app, views, &armed);
            Some((armed.tier, views.manip.pick.accept(index, &now)))
        })
    };
    let Some((tier, choice)) = judged else {
        return;
    };
    let (corner, toast) = match choice {
        PickChoice::Nothing => return,
        PickChoice::Leave(exit) => {
            leave(ctx, exit);
            return;
        }
        PickChoice::Cut { corner, toast } => (corner, toast),
    };
    let outcome = {
        let Ok(mut app) = ctx.state.try_borrow_mut() else {
            return;
        };
        let Some(design) = app.design.as_mut() else {
            return;
        };
        design
            .session
            .pick_meet_corner(tier, &corner)
            .map(|change| change.is_some())
            .map_err(|error| error.to_string())
    };
    match after_pick(outcome, toast) {
        PickAfter::Leave { exit, toast } => {
            leave(ctx, exit);
            if exit == PickExit::Picked {
                finish_edit(ctx, Dirty::All);
            }
            if let Some(toast) = toast {
                show_message(ctx, MessageKind::Info, &toast);
            }
        }
        PickAfter::Refused(text) => show_message(ctx, MessageKind::Error, &text),
    }
}
