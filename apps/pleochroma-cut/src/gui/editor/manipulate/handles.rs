//! Placing the three handles on the selected facet, hit-testing them and lighting the
//! one under the pointer.

use super::{CachedFacetMap, SESSION, Shared, Target, diagram, set_hint, slice};
use crate::{
    EditorModel, MainWindow, ManipulateModel, SolidPreviewModel, ViewportModel,
    gui::{
        editor::callbacks::{
            map_to_pick_coordinates, pick_margin, pick_pixels_to_logical, pick_scale,
            selected_facet_id,
        },
        solid_preview::{facet_map::FacetMap, facet_selection, preview_state::FrameGeometry},
    },
};
#[cfg(test)]
use glam::Vec3;
#[cfg(test)]
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma::geometry::meet_solver::SolvedTier;
// The handle placement is the editor crate's, shared with the web app: the desktop defines
// none of these, it re-exports them for the modules of this folder.
#[cfg(test)]
use pleochroma_editor::manipulate::handle_layout;
pub(super) use pleochroma_editor::manipulate::{
    DrawnFrame,
    target::{hit_kind, ids_aligned, masts_aligned},
};
use pleochroma_editor::manipulate::{
    HandleAvailability, HandleKind, HandleLayout, ScreenPoint,
    gesture::{kind_from_int, kind_to_int, snap_mode},
    handle_hit_radius, handle_map,
    selection_hint::SelectionKey,
    target::{
        draggable_handles, hit_kind_without_angle,
        masts_of_generation as solved_masts_of_generation,
    },
    target_for as shared_target_for, text, tiers_meeting,
};
use slint::ComponentHandle as _;
use std::{rc::Rc, sync::PoisonError};

mod hints;

/// The handles' anchor and tips in the viewport's LOGICAL coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct LogicalHandles {
    pub(super) anchor: (f32, f32),
    pub(super) angle_tip: (f32, f32),
    pub(super) depth_tip: (f32, f32),
    pub(super) index_tip: (f32, f32),
}

/// `layout` (pick-frame pixels) converted to logical viewport coordinates with the
/// inverse of `map_to_pick_coordinates`'s arithmetic: `(pick + margin) / scale`.
pub(super) fn layout_to_logical(
    layout: &HandleLayout,
    scale: f32,
    margin: (f32, f32),
) -> LogicalHandles {
    let convert = |p: ScreenPoint| pick_pixels_to_logical((p.x, p.y), scale, margin);
    LogicalHandles {
        anchor: convert(layout.anchor),
        angle_tip: convert(layout.angle_tip),
        depth_tip: convert(layout.depth_tip),
        index_tip: convert(layout.index_tip),
    }
}

/// The frame on screen as the handle alignment needs it: the facet numbering and the held-over
/// flag the sink recorded for it. `None` before the first frame.
///
/// The handles hide (see [`ids_aligned`]) when the facet map does not carry this numbering, so
/// a frame behind the design, under the Cut slider, held over or of another stone never gets
/// handles on a wrong facet.
pub(super) fn drawn_frame() -> Option<DrawnFrame> {
    Some(DrawnFrame {
        numbering: facet_selection::drawn_numbering()?,
        // A preview that differs only in angles numbers its facets like the design, so the
        // numbering alone would put the design's handles on it.
        held_over: facet_selection::drawn_held_over() || facet_selection::drawn_is_preview(),
    })
}

/// The relation (as a cutter reads it, `P1 - 2`) that the angle of committed tier `tier`
/// follows, if any.
///
/// Such a tier has no angle handle. `None` for a free angle, for the provisional slice tier (it
/// is not in the design yet) and while the editor state is borrowed.
pub(super) fn driven_relation(ctx: &Shared, tier: usize) -> Option<String> {
    ctx.state
        .try_borrow()
        .ok()
        .and_then(|st| st.design.relation_text(tier))
}

/// The solid-preview pick-frame pixel the logical pointer `(x, y)` lands on.
pub(super) fn pointer_to_pick(ui: &MainWindow, x: f32, y: f32) -> ScreenPoint {
    let (px, py) = map_to_pick_coordinates(ui, x, y);
    ScreenPoint::new(px, py)
}

/// `(generation, length)` of the cached solved masts, `None` before the first solve.
pub(super) fn solved_summary(ctx: &Shared) -> Option<(u64, usize)> {
    ctx.solid_last_solved
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(|held| (held.generation, held.masts.len()))
}

/// A copy of the cached solved masts when they describe exactly `tier_count` tiers.
pub(super) fn aligned_masts(ctx: &Shared, tier_count: usize) -> Option<Vec<SolvedTier>> {
    ctx.solid_last_solved
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .filter(|held| masts_aligned(tier_count, held.masts.len()))
        .map(|held| held.masts.clone())
}

/// A copy of the cached solved masts when they were solved for exactly the design at
/// `generation` (a stale solve of the same tier count does not count).
pub(super) fn masts_of_generation(
    ctx: &Shared,
    tier_count: usize,
    generation: u64,
) -> Option<Vec<SolvedTier>> {
    let held = ctx
        .solid_last_solved
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let solved = held
        .as_ref()
        .map(|held| (held.generation, held.masts.as_slice()));
    let masts = solved_masts_of_generation(solved, tier_count, generation).map(<[_]>::to_vec);
    drop(held);
    masts
}

/// The facet map of `design` against the cached masts.
///
/// It is rebuilt only when the design generation or the solved-masts generation moved since the
/// last call. `None` when the masts do not describe the design.
pub(super) fn facet_map_for(
    ctx: &Shared,
    design_generation: u64,
    design: &pleochroma_cut_core::Design,
) -> Option<Rc<FacetMap>> {
    let (solved_generation, masts_len) = solved_summary(ctx)?;
    if !masts_aligned(design.tiers.len(), masts_len) {
        return None;
    }
    let cached = SESSION.with(|cell| {
        cell
            .facet_map
            .as_ref()
            .filter(|c| {
                c.design_generation == design_generation && c.solved_generation == solved_generation
            })
            .map(|c| Rc::clone(&c.map))
    });
    if cached.is_some() {
        return cached;
    }
    let masts = aligned_masts(ctx, design.tiers.len())?;
    // The planner's provenance, concave tool facets included: the ids of the frame's tables.
    let map = Rc::new(handle_map(design, &masts)?);
    SESSION.with_mut(|cell| {
        cell.facet_map = Some(CachedFacetMap {
            design_generation,
            solved_generation,
            map: Rc::clone(&map),
        });
    });
    Some(map)
}

/// The handle target on `tier` of `design`.
///
/// `map` ([`handle_map`]) describes the facets, and `geometry` (the frame on screen, numbered
/// as `drawn` says) has their centroids. The placement is the editor crate's
/// (`pleochroma_editor::manipulate::target_for`), which also anchors a `provisional` tier at
/// exact tangency on the contact of its plane with the stone.
pub(super) fn target_for(
    geometry: &FrameGeometry,
    drawn: DrawnFrame,
    map: &FacetMap,
    design: &pleochroma_cut_core::Design,
    tier: usize,
    remembered: Option<u32>,
    provisional: bool,
) -> Option<Target> {
    shared_target_for(geometry, drawn, map, design, tier, remembered, provisional).map(|shared| {
        Target {
            tier: shared.tier,
            frame: shared.frame,
            layout: shared.layout,
            label: shared.label,
            provisional: shared.provisional,
            facet: shared.facet,
            diagram: None,
        }
    })
}

/// Whether the picture on screen offers drag handles: the editor's own design, in a view that
/// draws its facets. The view draws them by the same two properties (`handles_on`).
pub(super) fn view_offers_handles(ui: &MainWindow) -> bool {
    ui.global::<SolidPreviewModel>().get_shows_facets()
        && !ui.global::<ViewportModel>().get_view_only()
}

/// Why no handles are on screen, in the order [`place`] asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hidden {
    /// Pick mode is armed.
    PickMode,
    /// The view draws no facets of the editor's design.
    NoFacetsInView,
    /// No frame, or no record of the drawn one, is there yet.
    NoFrame,
    /// The last frame is a Diagram frame under a 3D view, or the other way round.
    FrameOfOtherView,
    /// Slice mode without a provisional facet that can carry handles.
    SliceWithoutFacet,
    /// A provisional slice is waiting while the Diagram shows.
    SliceInDiagram,
    /// No tier is selected.
    NothingSelected,
    /// The editor state is borrowed.
    EditorBusy,
    /// The cached solved masts are those of another design, or there are none.
    MastsOfOtherDesign,
    /// No facet of the selected tier can carry handles on the frame.
    NoFacetToHold,
}

impl std::fmt::Display for Hidden {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::PickMode => "pick mode shows the stone before the tier is cut",
            Self::NoFacetsInView => "this view draws no facets of the design",
            Self::NoFrame => "no frame has landed",
            Self::FrameOfOtherView => "the last frame belongs to the other kind of view",
            Self::SliceWithoutFacet => "Slice mode, and no provisional facet can carry handles",
            Self::SliceInDiagram => "the Diagram does not show the provisional slice",
            Self::NothingSelected => "no tier is selected",
            Self::EditorBusy => "the editor state is in use",
            Self::MastsOfOtherDesign => "the solved masts do not describe the design",
            Self::NoFacetToHold => "no facet of the tier can carry handles on this frame",
        })
    }
}

/// Works out where the handles go for the current selection and frame.
///
/// The error says why they should be hidden ([`Hidden`], in the order asked). In the Diagram
/// view they sit on one of its panels instead (see `diagram::place`). In Slice mode the only
/// handles are the provisional tier's.
pub(super) fn place(ui: &MainWindow, ctx: &Shared) -> Result<Target, Hidden> {
    // Pick mode shows the stone as it is before the tier is cut: the tier's own handles would sit
    // on a facet that is not there.
    if super::meet_pick::is_armed() {
        return Err(Hidden::PickMode);
    }
    if !view_offers_handles(ui) {
        return Err(Hidden::NoFacetsInView);
    }
    let geometry = ctx
        .geometry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .ok_or(Hidden::NoFrame)?;
    if diagram::is_diagram_view(ui) {
        return diagram::place(ui, ctx, &geometry);
    }
    // The last frame is still a Diagram one (the view was just switched away from it):
    // its camera pose is meaningless to the 3D handles, so wait for the next frame.
    if geometry.diagram.is_some() {
        return Err(Hidden::FrameOfOtherView);
    }
    if ui.global::<ManipulateModel>().get_slice_mode() {
        return slice::place_provisional(&geometry).ok_or(Hidden::SliceWithoutFacet);
    }
    let tier = usize::try_from(ui.global::<EditorModel>().get_selected_tier_index())
        .map_err(|_| Hidden::NothingSelected)?;
    let st = ctx.state.try_borrow().map_err(|_| Hidden::EditorBusy)?;
    let map = facet_map_for(ctx, st.current_generation(), &st.design)
        .ok_or(Hidden::MastsOfOtherDesign)?;
    let drawn = drawn_frame().ok_or(Hidden::NoFrame)?;
    target_for(
        &geometry,
        drawn,
        &map,
        &st.design,
        tier,
        selected_facet_id(),
        false,
    )
    .ok_or(Hidden::NoFacetToHold)
}

/// The [`SelectionKey`] of `target`.
const fn selection_key(target: &Target) -> SelectionKey {
    (target.tier, target.provisional)
}

/// Whether the hint line is free to take the selection hint: no drag, no Slice tool, and
/// the pointer is not resting on a handle (whose own hover hint wins).
fn hint_line_is_free(ui: &MainWindow) -> bool {
    let model = ui.global::<ManipulateModel>();
    !model.get_dragging()
        && !model.get_slice_mode()
        && SESSION.with(|cell| cell.hovered.is_none())
}

/// Shows `hint` (the selection hint: what the handles do, or why the angle has none).
///
/// Marked as ours (`hover_hint_active`) so hiding the handles, or the pointer touching and
/// leaving a handle, clears it again.
fn show_selection_hint(ui: &MainWindow, hint: &str) {
    SESSION.with_mut(|cell| cell.hover_hint_active = true);
    set_hint(ui, hint);
}

/// Re-places the handles for the frame that just landed, or hides them -- see [`place`].
/// A newly selected facet also gets the selection hint
/// (`pleochroma_editor::manipulate::selection_hint`).
pub(super) fn refresh_handles(ui: &MainWindow, ctx: &Shared) {
    let before = slice::shown_handles();
    let placed = place(ui, ctx);
    // The provisional tier's hint names its handles: rewrite it when they change.
    if before != slice::shown_handles()
        && !ui.global::<ManipulateModel>().get_dragging()
        && SESSION.with(|cell| cell.hovered.is_none())
    {
        slice::resting_hint(ui);
    }
    match placed {
        Ok(target) => {
            let driven_by = driven_relation(ctx, target.tier);
            show(ui, target, driven_by.is_none());
            let model = ui.global::<ManipulateModel>();
            if !model.get_dragging() {
                let hovered = SESSION.with(|cell| cell.hovered);
                let hidden = match hovered {
                    Some(HandleKind::Angle) => !model.get_angle_visible(),
                    Some(HandleKind::Depth) => !model.get_depth_visible(),
                    Some(HandleKind::Index) => !model.get_index_visible(),
                    None => false,
                };
                if hidden {
                    SESSION.with_mut(|cell| cell.hovered = None);
                    apply_hover(ui, ctx, None);
                }
            }
            hints::refresh(ui, driven_by);
        }
        Err(_) => hide(ui),
    }
}

/// The handles drawn for `target`: those that can be dragged in this view, and the
/// `dragged` one. A hidden handle is neither drawn nor grabbable.
///
/// `angle_free` is `false` for a tier whose angle follows a relation. A Diagram panel's
/// layout already says which handles that panel offers.
pub(super) fn drawn_handles(
    target: &Target,
    angle_free: bool,
    dragged: Option<HandleKind>,
) -> HandleAvailability {
    draggable_handles(&target.layout, target.frame.is_indexless(), angle_free).including(dragged)
}

/// Stores `target` in the session and pushes its logical positions to the model.
///
/// `angle_free` is `false` for a tier whose angle follows a relation.
fn show(ui: &MainWindow, target: Target, angle_free: bool) {
    // The scale and margin of the frame on screen, which after a resize is not the viewport's.
    let logical = layout_to_logical(&target.layout, pick_scale(ui), pick_margin(ui));
    // A handle a Diagram panel does not offer has a NaN tip (so no pointer ever hits it); the
    // model gets the anchor instead, and the visibility flags below keep it undrawn.
    let finite_tip = |tip: (f32, f32)| {
        if tip.0.is_finite() && tip.1.is_finite() {
            tip
        } else {
            logical.anchor
        }
    };
    let (angle_tip, depth_tip, index_tip) = (
        finite_tip(logical.angle_tip),
        finite_tip(logical.depth_tip),
        finite_tip(logical.index_tip),
    );
    let model = ui.global::<ManipulateModel>();
    model.set_anchor_x(logical.anchor.0);
    model.set_anchor_y(logical.anchor.1);
    model.set_angle_tip_x(angle_tip.0);
    model.set_angle_tip_y(angle_tip.1);
    model.set_depth_tip_x(depth_tip.0);
    model.set_depth_tip_y(depth_tip.1);
    model.set_index_tip_x(index_tip.0);
    model.set_index_tip_y(index_tip.1);
    let dragged = model
        .get_dragging()
        .then(|| kind_from_int(model.get_hovered_handle()))
        .flatten();
    let drawn = drawn_handles(&target, angle_free, dragged);
    model.set_index_visible(drawn.index);
    model.set_angle_visible(drawn.angle);
    model.set_depth_visible(drawn.depth);
    model.set_handles_visible(true);
    SESSION.with_mut(|cell| cell.target = Some(target));
}

/// Hides the handles and drops the hover hint if it is ours.
fn hide(ui: &MainWindow) {
    let had_hint = SESSION.with_mut(|session| {
        session.target = None;
        session.hovered = None;
        session.selection_hint_context = None;
        std::mem::take(&mut session.hover_hint_active)
    });
    let model = ui.global::<ManipulateModel>();
    model.set_handles_visible(false);
    model.set_hovered_handle(-1);
    if had_hint {
        slice::resting_hint(ui);
    }
}

/// The grab radius in pixels of the frame on screen: the shared radius of the drawn handle
/// size, times the frame pixels per logical pixel.
pub(super) const fn grab_radius_in_frame(handle_scale: f32, pick_scale: f32) -> f32 {
    handle_hit_radius(handle_scale) * pick_scale
}

/// The handle under the logical pointer `(x, y)`, per the last placed layout.
fn hit_kind_at(ui: &MainWindow, x: f32, y: f32) -> Option<HandleKind> {
    let (layout, indexless) = SESSION.with(|cell| {
        cell
            .target
            .as_ref()
            .map(|t| (t.layout, t.frame.is_indexless()))
    })?;
    let model = ui.global::<ManipulateModel>();
    let radius = diagram::hit_radius(
        ui,
        grab_radius_in_frame(model.get_handle_scale(), pick_scale(ui)),
    );
    let pointer = pointer_to_pick(ui, x, y);
    if model.get_angle_visible() {
        hit_kind(&layout, indexless, pointer, radius)
    } else {
        hit_kind_without_angle(&layout, indexless, pointer, radius)
    }
}

/// `ManipulateModel.handle_hit_test`: the handle under the pointer as an int, `-1` none.
pub(super) fn hit_test_int(ui: &MainWindow, x: f32, y: f32) -> i32 {
    hit_kind_at(ui, x, y).map_or(-1, kind_to_int)
}

/// The hover hint for `kind` on the current target: what dragging does, how it snaps
/// and how many tiers meet this one by name.
fn hover_hint(ui: &MainWindow, ctx: &Shared, kind: HandleKind) -> Option<String> {
    let (tier, label, provisional) = SESSION.with(|cell| {
        cell
            .target
            .as_ref()
            .map(|t| (t.tier, t.label.clone(), t.provisional))
    })?;
    // A provisional tier is pinned by a scale reference: nothing meets it by name.
    let meeting = if provisional {
        0
    } else {
        ctx.state
            .try_borrow()
            .map_or(0, |st| tiers_meeting(&st.design, tier).len())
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
fn apply_hover(ui: &MainWindow, ctx: &Shared, kind: Option<HandleKind>) {
    let model = ui.global::<ManipulateModel>();
    model.set_hovered_handle(kind.map_or(-1, kind_to_int));
    let Some(hint) = kind.and_then(|kind| hover_hint(ui, ctx, kind)) else {
        // Off every handle: drop the hint, but only if it is still ours.
        let had_hint =
            SESSION.with_mut(|cell| std::mem::take(&mut cell.hover_hint_active));
        if had_hint {
            slice::resting_hint(ui);
        }
        return;
    };
    SESSION.with_mut(|cell| cell.hover_hint_active = true);
    set_hint(ui, &hint);
}

/// `ManipulateModel.handle_hover`: the pointer moved with no drag in progress.
pub(super) fn hover(ui: &MainWindow, ctx: &Shared, x: f32, y: f32) {
    if ui.global::<ManipulateModel>().get_dragging() {
        return;
    }
    // In the Diagram view the handles first follow the pointer onto the panel it entered.
    diagram::follow_pointer(ui, ctx, x, y);
    let kind = hit_kind_at(ui, x, y);
    let changed = SESSION.with_mut(|session| {
        let changed = session.hovered != kind;
        session.hovered = kind;
        changed
    });
    if changed {
        apply_hover(ui, ctx, kind);
        if kind.is_none() {
            let driven_by = SESSION
                .with(|cell| cell.target.as_ref().map(|target| target.tier))
                .and_then(|tier| driven_relation(ctx, tier));
            hints::refresh(ui, driven_by);
        }
    }
}

/// Writes the selected tier's hint again after something else stood on the line. Nothing without
/// placed handles, or while the line is not free.
pub(super) fn reword_selection_hint(ui: &MainWindow, ctx: &Shared) {
    let tier = SESSION.with_mut(|session| {
        // Without this the unchanged context counts as handled and nothing is written.
        session.selection_hint_context = None;
        session.target.as_ref().map(|target| target.tier)
    });
    let driven_by = tier.and_then(|tier| driven_relation(ctx, tier));
    hints::refresh(ui, driven_by);
}

/// Re-words the hover hint for the handle still under the pointer (the Snap pill just
/// changed what dragging it would snap to).
pub(super) fn refresh_hover_hint(ui: &MainWindow, ctx: &Shared) {
    if ui.global::<ManipulateModel>().get_dragging() {
        return;
    }
    let hovered = SESSION.with(|cell| cell.hovered);
    if hovered.is_some() {
        apply_hover(ui, ctx, hovered);
    }
}

#[cfg(test)]
pub(super) fn sample_layout() -> HandleLayout {
    let camera = pleochroma::optics::raytracer::Camera::new(0.5, 0.4, 2.4, 42.0)
        .expect("a fixed pose is a valid camera");
    let tier = pleochroma_cut_core::ConstraintTier {
        angle_deg: 34.5,
        name: "C1".to_string(),
        indices: vec![24.0],
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let frame = pleochroma_editor::manipulate::FacetFrame::from_tier(
        &tier,
        24.0,
        96,
        Vec3::new(0.5, 0.4, 0.0),
    );
    handle_layout(
        &frame,
        &camera,
        pleochroma_editor::manipulate::ScreenSize::new(640.0, 480.0),
        0.35,
    )
    .expect("in view")
}

#[cfg(test)]
mod tests {
    use super::Hidden;

    #[test]
    fn each_reason_reads_as_a_sentence_part() {
        let table = [
            (Hidden::PickMode, "pick mode shows the stone before the tier is cut"),
            (Hidden::NoFacetsInView, "this view draws no facets of the design"),
            (Hidden::NoFrame, "no frame has landed"),
            (
                Hidden::FrameOfOtherView,
                "the last frame belongs to the other kind of view",
            ),
            (
                Hidden::SliceWithoutFacet,
                "Slice mode, and no provisional facet can carry handles",
            ),
            (
                Hidden::SliceInDiagram,
                "the Diagram does not show the provisional slice",
            ),
            (Hidden::NothingSelected, "no tier is selected"),
            (Hidden::EditorBusy, "the editor state is in use"),
            (
                Hidden::MastsOfOtherDesign,
                "the solved masts do not describe the design",
            ),
            (
                Hidden::NoFacetToHold,
                "no facet of the tier can carry handles on this frame",
            ),
        ];
        for (reason, text) in table {
            assert_eq!(reason.to_string(), text, "{reason:?}");
        }
    }
}
