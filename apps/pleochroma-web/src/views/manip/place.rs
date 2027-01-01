//! Placing the three handles on the selected facet, hit-testing them and lighting the
//! one under the pointer.

use super::{CachedFacetMap, VIEWS, cutoff, drag, set_hint, slice, with_views};
use crate::{
    AppModel, AppWindow, ManipulateModel,
    app::{Ctx, persist, state::WebApp},
    editor::guide::raise,
    views::state::{ViewsState, view_mode_for_tab},
};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    guide::viewing_events as events,
    manipulate::{
        HandleKind, HandleTarget, ProvisionalSlice, ScreenPoint,
        gesture::{kind_from_int, kind_to_int, snap_mode},
        handle_hit_radius,
        selection_hint::{HintChange, SelectionContext, SelectionKey, hint_change},
        target::{DrawnFrame, handle_map, hit_kind_without_angle, masts_aligned, target_for},
        text, tiers_meeting,
    },
};
use pleochroma_solid::{
    facet_map::FacetMap,
    preview::{
        ViewMode,
        view::{ContainFit, contain_fit},
    },
};
use slint::ComponentHandle;
use std::{rc::Rc, sync::Arc};

/// Where the last frame's raster sits in the view (`image-fit: contain`).
pub fn fit_of(views: &ViewsState) -> Option<ContainFit> {
    let geometry = views.geometry.as_ref()?;
    contain_fit(
        views.view_size.0,
        views.view_size.1,
        geometry.size.0,
        geometry.size.1,
    )
}

/// The pick-frame position (fractional, not clamped) under the logical pointer `(x, y)`
/// of the last frame.
pub(super) fn pointer_to_pick(views: &ViewsState, x: f32, y: f32) -> Option<ScreenPoint> {
    let (px, py) = fit_of(views)?.to_image(x, y);
    Some(ScreenPoint::new(px, py))
}

/// The committed design and facet map the last planned frame came from, the map rebuilt
/// only when the solve cache moved. `None` when the masts do not describe the design
/// one to one.
fn committed_map(views: &mut ViewsState) -> Option<(Arc<Design>, Rc<FacetMap>)> {
    let rev = views.cache_rev;
    let (design, masts) = views.cache.as_ref()?;
    if !masts_aligned(design.tiers.len(), masts.len()) {
        return None;
    }
    let design = Arc::clone(design);
    if let Some(cached) = views.manip.facet_map.as_ref().filter(|c| c.rev == rev) {
        return Some((design, Rc::clone(&cached.map)));
    }
    let masts = views.cache.as_ref().map(|(_, masts)| masts.as_slice())?;
    // The planner's provenance, concave tool facets included: the ids of the frame's tables.
    let map = Rc::new(handle_map(&design, masts)?);
    views.manip.facet_map = Some(CachedFacetMap {
        rev,
        map: Rc::clone(&map),
    });
    Some((design, map))
}

/// Works out where the handles go for the current selection and frame, or `None` when
/// they should be hidden: no selection, Diagram view, no geometry, an unsolved or
/// misaligned design, a tier with no facet on screen, or a facet behind the camera.
/// In Slice mode the only handles are the provisional tier's.
fn place_target(
    app: &WebApp,
    views: &mut ViewsState,
    view_mode: ViewMode,
    slice_mode: bool,
) -> Option<HandleTarget> {
    // Pick mode owns the pointer and the hint line; the handles stay hidden.
    if views.manip.pick.mode.is_some() {
        return None;
    }
    if view_mode.is_diagram() {
        return None;
    }
    let geometry = views.geometry.clone()?;
    let drawn = DrawnFrame::of(&views.tables, views.held_over);
    if slice_mode {
        let session = views.manip.provisional.as_mut()?;
        if !session.answers(views.frame_generation) {
            return None;
        }
        return session.place(&geometry, drawn);
    }
    // A provisional frame (or one behind the design) describes another facet-id space
    // than the committed cache: hide rather than land on the wrong facet.
    if views.frame_generation != views.cache_generation {
        return None;
    }
    let tier = app.selected_tier?;
    let (design, map) = committed_map(views)?;
    target_for(
        &geometry,
        drawn,
        &map,
        &design,
        tier,
        views.manip.remembered_facet,
        false,
    )
}

/// Re-places the handles for the frame that just landed, or hides them -- see
/// [`place_target`].
///
/// A tier whose angle follows a relation gets no angle handle. A newly selected committed
/// facet also gets the selection hint (the reason for the missing handle, or what the handles
/// do while "Larger Handles" is on), unless a drag or Slice mode owns the line or the pointer
/// rests on a handle (whose hover hint wins).
pub(super) fn refresh_handles(
    ui: &AppWindow,
    app: &WebApp,
    views: &mut ViewsState,
    view_mode: ViewMode,
) {
    let slice_mode = ui.global::<ManipulateModel>().get_slice_mode();
    let slice_handles = |views: &ViewsState| {
        views
            .manip
            .provisional
            .as_ref()
            .map(ProvisionalSlice::shown_handles)
    };
    let before = slice_handles(views);
    let placed = place_target(app, views, view_mode, slice_mode);
    // The provisional tier's hint names its handles: rewrite it when they change.
    let model = ui.global::<ManipulateModel>();
    if before != slice_handles(views) && !model.get_dragging() && views.manip.hovered.is_none() {
        slice::resting_hint(ui, views);
    }
    match placed {
        Some(target) => {
            let selection: SelectionKey = (target.tier, target.provisional);
            let label = target.label.clone();
            // The provisional Slice tier is not in the design, so it follows no relation.
            let driven_by = app
                .design
                .as_ref()
                .filter(|_| !target.provisional)
                .and_then(|design| design.session.design.relation_text(target.tier));
            let shown = target.shown_handles(driven_by.is_none(), None);
            show(ui, views, target, driven_by.is_none());
            if views.manip.target.is_none() {
                return;
            }
            let model = ui.global::<ManipulateModel>();
            if !model.get_dragging() && views.manip.hovered.is_some_and(|kind| !shown.offers(kind))
            {
                views.manip.hovered = None;
                model.set_hovered_handle(-1);
                if std::mem::take(&mut views.manip.hover_hint_active) {
                    slice::resting_hint(ui, views);
                }
            }
            if model.get_dragging() || slice_mode || views.manip.hovered.is_some() {
                return;
            }
            let context = SelectionContext {
                key: selection,
                label,
                driven_by,
                large_handles: app.preferences.large_handles,
                shown,
            };
            let change = hint_change(views.manip.selection_context.as_ref(), &context);
            if change == HintChange::Keep {
                return;
            }
            views.manip.selection_context = Some(context);
            if let HintChange::Show(hint) = change {
                views.manip.hover_hint_active = true;
                set_hint(ui, &hint);
            } else if std::mem::take(&mut views.manip.hover_hint_active) {
                slice::resting_hint(ui, views);
            }
        }
        None => hide(ui, views),
    }
}

/// [`refresh_handles`] for a caller outside `refresh` (a tool that just changed what the
/// handles should be on).
pub(super) fn refresh_now(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let view_mode = view_mode_for_tab(ui.global::<AppModel>().get_view_tab()).unwrap_or_default();
    let app = ctx.state.borrow();
    with_views(|views| refresh_handles(&ui, &app, views, view_mode));
}

/// Stores `target` and pushes its logical positions to the model. `angle_offered` is `false`
/// for a tier whose angle follows a relation.
fn show(ui: &AppWindow, views: &mut ViewsState, target: HandleTarget, angle_offered: bool) {
    let Some(fit) = fit_of(views) else {
        hide(ui, views);
        return;
    };
    let layout = &target.layout;
    let at = |p: ScreenPoint| fit.to_view(p.x, p.y);
    let (anchor, angle, depth, index) = (
        at(layout.anchor),
        at(layout.angle_tip),
        at(layout.depth_tip),
        at(layout.index_tip),
    );
    let model = ui.global::<ManipulateModel>();
    model.set_anchor_x(anchor.0);
    model.set_anchor_y(anchor.1);
    model.set_angle_tip_x(angle.0);
    model.set_angle_tip_y(angle.1);
    model.set_depth_tip_x(depth.0);
    model.set_depth_tip_y(depth.1);
    model.set_index_tip_x(index.0);
    model.set_index_tip_y(index.1);
    // A hidden handle is neither drawn nor grabbable; one being dragged stays.
    let dragged = model
        .get_dragging()
        .then(|| kind_from_int(model.get_hovered_handle()))
        .flatten();
    let shown = target.shown_handles(angle_offered, dragged);
    model.set_index_visible(shown.index);
    model.set_angle_visible(shown.angle);
    model.set_depth_visible(shown.depth);
    model.set_handles_visible(true);
    views.manip.target = Some(target);
}

/// Hides the handles and drops the hover hint if it is ours.
pub(super) fn hide(ui: &AppWindow, views: &mut ViewsState) {
    views.manip.target = None;
    views.manip.hovered = None;
    views.manip.selection_context = None;
    let had_hint = std::mem::take(&mut views.manip.hover_hint_active);
    let model = ui.global::<ManipulateModel>();
    model.set_handles_visible(false);
    model.set_hovered_handle(-1);
    if had_hint {
        slice::resting_hint(ui, views);
    }
}

/// The handle under the logical pointer `(x, y)`, per the last placed layout;
/// `angle_offered` is `false` while the tier has no angle handle.
///
/// The grab radius keeps its size on screen however the raster is scaled, and grows with the
/// drawn `handle_scale` of the markers.
fn hit_kind_at(
    views: &ViewsState,
    handle_scale: f32,
    angle_offered: bool,
    x: f32,
    y: f32,
) -> Option<HandleKind> {
    let target = views.manip.target.as_ref()?;
    let fit = fit_of(views)?;
    let pick = pointer_to_pick(views, x, y)?;
    let radius = fit.length_to_image(handle_hit_radius(handle_scale));
    if angle_offered {
        target.hit(pick, radius)
    } else {
        hit_kind_without_angle(&target.layout, target.frame.is_indexless(), pick, radius)
    }
}

/// `ManipulateModel.handle-hit-test`: the handle under the pointer as an int, `-1` none.
fn hit_test_int(ui: &AppWindow, x: f32, y: f32) -> i32 {
    let model = ui.global::<ManipulateModel>();
    let (scale, angle) = (model.get_handle_scale(), model.get_angle_visible());
    VIEWS
        .with(|cell| hit_kind_at(&cell.borrow(), scale, angle, x, y))
        .map_or(-1, kind_to_int)
}

/// The hover hint for `kind` on the current target: what dragging does, how it snaps and
/// how many tiers meet this one by name.
fn hover_hint(ctx: &Ctx, ui: &AppWindow, kind: HandleKind) -> Option<String> {
    let (tier, label, provisional) = VIEWS.with(|cell| {
        cell.borrow()
            .manip
            .target
            .as_ref()
            .map(|t| (t.tier, t.label.clone(), t.provisional))
    })?;
    // A provisional tier is pinned by a scale reference: nothing meets it by name.
    let meeting = if provisional {
        0
    } else {
        ctx.state.try_borrow().map_or(0, |app| {
            app.design
                .as_ref()
                .map_or(0, |d| tiers_meeting(&d.session.design, tier).len())
        })
    };
    let snap = snap_mode(false, ui.global::<ManipulateModel>().get_snap_off());
    Some(text::handle_hover_hint(
        kind,
        &label,
        meeting,
        snap,
        text::InputStyle::Pointer,
    ))
}

/// Lights `kind`'s handle and words the hint (or clears both for `None`).
fn apply_hover(ctx: &Ctx, ui: &AppWindow, kind: Option<HandleKind>) {
    let model = ui.global::<ManipulateModel>();
    model.set_hovered_handle(kind.map_or(-1, kind_to_int));
    let Some(hint) = kind.and_then(|kind| hover_hint(ctx, ui, kind)) else {
        // Off every handle: drop the hint, but only if it is still ours.
        with_views(|views| {
            if std::mem::take(&mut views.manip.hover_hint_active) {
                slice::resting_hint(ui, views);
            }
        });
        return;
    };
    with_views(|views| views.manip.hover_hint_active = true);
    set_hint(ui, &hint);
}

/// `ManipulateModel.handle-hover`: the pointer moved with no drag in progress.
fn hover(ctx: &Ctx, x: f32, y: f32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<ManipulateModel>();
    if model.get_dragging() {
        return;
    }
    let (scale, angle) = (model.get_handle_scale(), model.get_angle_visible());
    let (kind, changed) = with_views(|views| {
        let kind = hit_kind_at(views, scale, angle, x, y);
        let changed = views.manip.hovered != kind;
        views.manip.hovered = kind;
        (kind, changed)
    });
    if changed {
        apply_hover(ctx, &ui, kind);
    }
}

/// Re-words the hover hint for the handle still under the pointer (the Snap pill just
/// changed what dragging it would snap to).
fn refresh_hover_hint(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if ui.global::<ManipulateModel>().get_dragging() {
        return;
    }
    let hovered = VIEWS.with(|cell| cell.borrow().manip.hovered);
    if hovered.is_some() {
        apply_hover(ctx, &ui, hovered);
    }
}

/// Runs after every shown frame (from `refresh`): re-places the handles on the new
/// frame, or, mid-drag, refreshes the "follows your drag" feedback; syncs the
/// provisional outline and, when something new landed, the resting hint; then re-places
/// the pick-mode rings and publishes the Meet Point row ([`super::pick::frame_landed`]).
pub fn frame_landed(ui: &AppWindow, app: &WebApp, views: &mut ViewsState, view_mode: ViewMode) {
    let outline_new = slice::sync_outline(views);
    let cut = cutoff(ui);
    let cutoff_new = views.manip.last_cutoff.replace(cut) != Some(cut);
    let dragging = ui.global::<ManipulateModel>().get_dragging();
    if dragging {
        drag::update_feedback(ui, views);
    } else {
        refresh_handles(ui, app, views, view_mode);
    }
    if (outline_new || cutoff_new) && !dragging && !views.manip.hover_hint_active {
        slice::resting_hint(ui, views);
    }
    super::pick::frame_landed(ui, app, views, view_mode);
}

/// Words the hint line again for a switch of "Larger Handles": its selection hint comes with
/// the larger handles and leaves with them. A drag or Slice mode owns the line and a handle
/// under the pointer keeps its own hover hint.
pub fn handles_resized(ctx: &Ctx) {
    refresh_now(ctx);
}

/// Wires the pointer callbacks: hit-testing, hover and the Snap pill.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<ManipulateModel>();
    let ui_weak = ui.as_weak();
    model
        .on_handle_hit_test(move |x, y| ui_weak.upgrade().map_or(-1, |ui| hit_test_int(&ui, x, y)));
    let c = ctx.clone();
    model.on_handle_hover(move |x, y| hover(&c, x, y));
    let c = ctx.clone();
    model.on_snap_toggled(move || snap_toggled(&c));
}

/// `ManipulateModel.snap-toggled`: the Snap pill (or the Preferences dialog's Snap switch)
/// changed `snap-off`. Stores the choice and schedules the save.
fn snap_toggled(ctx: &Ctx) {
    refresh_hover_hint(ctx);
    // A lesson step may wait for the Snap pill to be clicked.
    raise(ctx, events::SNAP_TOGGLED);
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let snap_off = ui.global::<ManipulateModel>().get_snap_off();
    ctx.state.borrow_mut().preferences.snap_off = snap_off;
    persist::schedule_save(ctx);
}
