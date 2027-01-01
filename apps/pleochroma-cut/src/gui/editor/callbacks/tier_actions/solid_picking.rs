//! The Solid viewport's facet hover/click and the reverse tier-selection link.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

use slint::ComponentHandle;

use super::{facet_overlay::set_hovered_facet, selection::push_multi_selection};
use crate::{
    EditorModel, MainWindow, SolidPreviewModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            auto_solve,
            manipulate::drop_provisional_for_selection,
            state::EditorState,
            tune_panel,
            view::{
                SolidLastSolved, push_selected_tier_chips, submit_selection_replan,
            },
        },
        solid_preview::{
            facet_selection::{
                self, ClickAction, ClickHit, click_action, click_context, run_click,
            },
            preview_state::{SolidPickState, SolidPreviewState},
        },
        tutorial_events::raise,
    },
};
use pleochroma_editor::guide::viewing_events as events;

/// The last clicked facet's id, if the last click landed on a facet: the facet the
/// manipulation handles (`gui::editor::manipulate`) sit on. The Solid and the Diagram view
/// click into the SAME value (`facet_selection::selected_facet_id`), so the handles have
/// an anchor facet whichever view the click was made in. It is `None` as soon as another
/// tier is selected, the stone is renumbered or the design is replaced; the handles then use
/// the tier's first facet.
#[must_use]
pub(in crate::gui::editor) fn selected_facet_id() -> Option<u32> {
    facet_selection::selected_facet_id()
}

/// A list selection replaces a picked facet without changing other overlay state.
pub(in crate::gui::editor) fn clear_selected_facet(
    ui: &MainWindow,
    preview_state: &SolidPreviewState,
) {
    facet_selection::clear_clicked_facet(preview_state);
    ui.global::<SolidPreviewModel>().set_hover_text("".into());
}

/// Maps a Solid-viewport pointer position (`SolidPreviewModel.on_facet_hover`/`on_facet_click`,
/// LOGICAL pixels) onto the pick buffer's PHYSICAL-pixel space.
///
/// In Path-traced/Both mode the rasters are requested at the letterboxed rectangle from
/// `render::camera_lighting::contained_request_size`, which mirrors `image-fit: contain`. That
/// rectangle is centred in the viewport, so the margin is subtracted as well as the scaling.
///
/// Falls back to the plain scaled position when `auto_solve::render_ctx` is not stashed yet or
/// nothing is requested. In Solid and Diagram modes the margin is zero.
pub(in crate::gui::editor) fn map_to_pick_coordinates(
    ui: &MainWindow,
    x: f32,
    y: f32,
) -> (f32, f32) {
    logical_to_pick_pixels((x, y), pick_scale(ui), pick_margin(ui))
}

/// [`map_to_pick_coordinates`]'s arithmetic on plain numbers: a LOGICAL pointer
/// position scaled to physical pixels, less the letterbox `margin`.
#[must_use]
pub(in crate::gui::editor) fn logical_to_pick_pixels(
    logical: (f32, f32),
    scale: f32,
    margin: (f32, f32),
) -> (f32, f32) {
    // Scaled first, then shifted, exactly as the hover/click callbacks do it
    // (a fused multiply-add would round differently by a hair).
    let physical = (logical.0 * scale, logical.1 * scale);
    (physical.0 - margin.0, physical.1 - margin.1)
}

/// The exact inverse of [`logical_to_pick_pixels`]: a pick-frame pixel back to the
/// LOGICAL viewport position it is drawn at, `(pick + margin) / scale`. What the
/// manipulation handles use to place themselves.
#[must_use]
pub(in crate::gui::editor) fn pick_pixels_to_logical(
    pick: (f32, f32),
    scale: f32,
    margin: (f32, f32),
) -> (f32, f32) {
    ((pick.0 + margin.0) / scale, (pick.1 + margin.1) / scale)
}

/// A pixel position as an unsigned pixel index: a negative or NaN position saturates to
/// `0` and an oversized one to `u32::MAX`, which is the contract the pick-buffer lookups
/// rely on (`PickBuffer::facet_at` bounds-checks against the frame's size).
fn pixel_coordinate(position: f32) -> u32 {
    pleochroma::cast::f32_to_u32(position)
}

/// The margin [`map_to_pick_coordinates`] subtracts, in pick pixels. When a frame is on screen
/// its contain margin wins ([`contain_pick_transform`]): the frame says what size it was drawn
/// at, which after a resize is not the viewport's size, and the pick buffer is that frame's.
/// Before any frame it is the PHYSICAL-pixel letterbox margin: `(0, 0)` in Solid/Diagram mode
/// and before `auto_solve::render_ctx` is stashed, half the bars' width/height in
/// Path-traced/Both mode.
pub(in crate::gui::editor) fn pick_margin(ui: &MainWindow) -> (f32, f32) {
    if let Some(transform) = drawn_frame_transform(ui) {
        return transform.1;
    }
    let scale = ui.window().scale_factor();
    let viewport_physical = (
        pixel_coordinate(ui.global::<SolidPreviewModel>().get_viewport_width() * scale),
        pixel_coordinate(ui.global::<SolidPreviewModel>().get_viewport_height() * scale),
    );
    let Some(render_ctx) = auto_solve::render_ctx() else {
        return (0.0, 0.0);
    };
    let view_mode = crate::gui::render::camera_lighting::view_mode_index(
        ui.global::<SolidPreviewModel>().get_view_mode(),
    );
    let render_size = {
        let ctx = render_ctx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (ctx.width, ctx.height)
    };
    let contained = crate::gui::render::camera_lighting::contained_request_size(
        view_mode,
        viewport_physical,
        render_size,
    );
    letterbox_margin(viewport_physical, contained)
}

/// The pick-pixel transform of the frame on screen: `(scale, margin)` such that a LOGICAL
/// viewport position `p` is the frame pixel `p * scale - margin`. It is the inverse of
/// the `image-fit: contain` placement of the frame (`pleochroma_solid::preview::view::
/// contain_fit`), so a frame drawn at an older size than the viewport is still mapped
/// exactly as it is shown. `None` for an empty view or frame.
#[must_use]
pub(in crate::gui::editor) fn contain_pick_transform(
    viewport_logical: (f32, f32),
    frame_size: (u32, u32),
) -> Option<(f32, (f32, f32))> {
    let fit = pleochroma_solid::preview::view::contain_fit(
        viewport_logical.0,
        viewport_logical.1,
        frame_size.0,
        frame_size.1,
    )?;
    let scale = 1.0 / fit.scale;
    Some((scale, (fit.offset_x * scale, fit.offset_y * scale)))
}

/// [`contain_pick_transform`] of the frame on screen in the live viewport.
fn drawn_frame_transform(ui: &MainWindow) -> Option<(f32, (f32, f32))> {
    let frame_size = auto_solve::preview_state()?.drawn_frame_size()?;
    let model = ui.global::<SolidPreviewModel>();
    contain_pick_transform(
        (model.get_viewport_width(), model.get_viewport_height()),
        frame_size,
    )
}

/// The scale of the pick transform: frame pixels per LOGICAL unit, `scale_factor` while the
/// frame was drawn at the viewport's size. What the handles pair with [`pick_margin`].
#[must_use]
pub(in crate::gui::editor) fn pick_scale(ui: &MainWindow) -> f32 {
    drawn_frame_transform(ui).map_or_else(|| ui.window().scale_factor(), |t| t.0)
}

/// The frame pixel under a LOGICAL pointer position, `None` off the picture. Pure.
#[must_use]
pub(in crate::gui::editor) fn pick_pixel_in_frame(
    logical: (f32, f32),
    viewport_logical: (f32, f32),
    frame_size: (u32, u32),
) -> Option<(u32, u32)> {
    pleochroma_solid::preview::view::contain_pixel(
        logical.0,
        logical.1,
        viewport_logical.0,
        viewport_logical.1,
        frame_size.0,
        frame_size.1,
    )
}

/// The pick-buffer pixel under a logical pointer: through the drawn frame's own size when it
/// is known (a miss off the picture is `None`), else the scaled position.
fn picked_pixel(ui: &MainWindow, x: f32, y: f32) -> Option<(u32, u32)> {
    if let Some(frame_size) = auto_solve::preview_state().and_then(|state| state.drawn_frame_size())
    {
        let model = ui.global::<SolidPreviewModel>();
        return pick_pixel_in_frame(
            (x, y),
            (model.get_viewport_width(), model.get_viewport_height()),
            frame_size,
        );
    }
    let (px, py) = map_to_pick_coordinates(ui, x, y);
    Some((pixel_coordinate(px), pixel_coordinate(py)))
}

/// The physical-pixel margin [`map_to_pick_coordinates`] subtracts. `image-fit: contain` centres
/// the smaller `contained_physical` rectangle, so the margin on each axis is half the leftover.
/// `saturating_sub` keeps the margin at zero if the rectangle is larger.
///
/// `pub(in crate::gui::editor)`: used by the tests in `super::tests` and in the manipulation
/// module.
#[must_use]
pub(in crate::gui::editor) fn letterbox_margin(
    viewport_physical: (u32, u32),
    contained_physical: (u32, u32),
) -> (f32, f32) {
    (
        viewport_physical.0.saturating_sub(contained_physical.0) as f32 / 2.0,
        viewport_physical.1.saturating_sub(contained_physical.1) as f32 / 2.0,
    )
}

/// The Solid viewport's hover callback. It looks up the facet under the cursor in the pick buffer
/// of the last rendered frame and shows that frame's hover text. Off the silhouette it shows the
/// selected facet's label instead, or nothing.
///
/// # Indexes the frame's own table instead of rebuilding a `FacetMap`
///
/// Rebuilding the facet map on every mouse move would be wasteful. The worker builds the hover
/// text once per rendered frame, so a hover is one `Vec::get`. An edit that has not re-rendered
/// yet shows the previous frame's text, as it shows the previous frame's picks.
///
/// `solid_hover_text` reaches this callback through [`SolidPickState`]. `gui::main_window` builds
/// it and shares it with `gui::solid_sink`'s `SlintSolidSink`, which writes it every frame.
pub(in crate::gui::editor) fn setup_solid_facet_hover_callback(
    ui: &MainWindow,
    solid_pick_state: &SolidPickState,
) {
    let solid_pick = Arc::clone(&solid_pick_state.pick);
    let solid_hover_text = Arc::clone(&solid_pick_state.hover_text);
    let ui_weak = ui.as_weak();
    ui.global::<SolidPreviewModel>()
        .on_facet_hover(move |x: f32, y: f32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            // The pointer is mapped through the size of the frame on screen (`picked_pixel`),
            // which after a resize is not the viewport's size. A position beside the picture
            // is no pixel.
            let pixel = picked_pixel(&ui, x, y);
            let (pick_dimensions, facet_id) = {
                let pick = solid_pick
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                pick.as_ref().map_or((None, None), |pick| {
                    (
                        Some((pick.width(), pick.height())),
                        pixel.and_then(|(px, py)| pick.facet_at(px, py)),
                    )
                })
            };
            let (label_count, hit_label, selected_label) = {
                let labels = solid_hover_text
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                // The clicked facet's label is read from the CURRENT frame's table each time
                // (not cached at click time), so an angle dragged since the click reads at its
                // new value.
                let selected_label = selected_facet_id()
                    .and_then(|id| labels.get(id as usize).cloned())
                    .unwrap_or_default();
                (
                    Some(labels.len()),
                    facet_id.and_then(|id| labels.get(id as usize).cloned()),
                    selected_label,
                )
            };
            #[cfg(not(feature = "ui-harness"))]
            let _ = (pick_dimensions, label_count);
            let Some(facet_id) = facet_id else {
                // Falls back to the last CLICKED facet's own
                // label (if any) instead of blanking the tooltip outright, so the
                // selection stays readable once the pointer leaves it.
                #[cfg(feature = "ui-harness")]
                crate::harness_support::record_hover_diagnostic(
                    crate::harness_support::HoverViewport::Solid,
                    crate::harness_support::HoverProbe {
                        logical_x: x,
                        logical_y: y,
                        scale: ui.window().scale_factor(),
                        pick_dimensions,
                        facet_id: None,
                        label_count,
                        resolved_label: None,
                    },
                );
                ui.global::<SolidPreviewModel>()
                    .set_hover_text(selected_label.into());
                if let Some(preview_state) = auto_solve::preview_state() {
                    set_hovered_facet(&preview_state, None);
                }
                return;
            };
            let text = hit_label.unwrap_or_default();
            #[cfg(feature = "ui-harness")]
            crate::harness_support::record_hover_diagnostic(
                crate::harness_support::HoverViewport::Solid,
                crate::harness_support::HoverProbe {
                    logical_x: x,
                    logical_y: y,
                    scale: ui.window().scale_factor(),
                    pick_dimensions,
                    facet_id: Some(facet_id),
                    label_count,
                    resolved_label: Some(text.clone()),
                },
            );
            ui.global::<SolidPreviewModel>().set_hover_text(text.into());
            if let Some(preview_state) = auto_solve::preview_state() {
                set_hovered_facet(&preview_state, Some(facet_id));
            }
        });
}

/// The Solid viewport's click callback, the forward half of the "click selects the tier in the
/// list" link (see [`setup_solid_selected_tier_changed_callback`] for the reverse half).
///
/// # Indexes the frame's own table instead of rebuilding a `FacetMap`
///
/// See [`setup_solid_facet_hover_callback`]. `solid_facet_owners` is the last rendered frame's
/// `PreviewFrame::facet_owners`, so a clicked facet resolves to its owning tier with one lookup.
/// It reaches this callback through [`SolidPickState`], as `solid_hover_text` does.
pub(in crate::gui::editor) fn setup_solid_facet_click_callback(
    ui: &MainWindow,
    solid_pick_state: &SolidPickState,
) {
    let solid_pick = Arc::clone(&solid_pick_state.pick);
    let solid_facet_owners = Arc::clone(&solid_pick_state.facet_owners);
    let solid_hover_text = Arc::clone(&solid_pick_state.hover_text);
    let ui_weak = ui.as_weak();
    ui.global::<SolidPreviewModel>()
        .on_facet_click(move |x: f32, y: f32| {
            // Without a preview state there is no frame to click.
            let (Some(ui), Some(preview_state)) = (ui_weak.upgrade(), auto_solve::preview_state())
            else {
                return;
            };
            // Mapped like the hover.
            let pixel = picked_pixel(&ui, x, y);
            let hit = solid_pick
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
                .and_then(|pick| pixel.and_then(|(px, py)| pick.facet_at(px, py)))
                .map_or(ClickHit::Background, ClickHit::Facet);
            let owners = Arc::clone(
                &solid_facet_owners
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
            let live_cut = preview_state.live_cut_tiers();
            let context = click_context(&ui, &owners, live_cut.as_deref());
            let action = click_action(&context, hit);
            run_click(&ui, &preview_state, action);
            let label = match action {
                // The label names the clicked facet itself, the same per-facet label the
                // hover shows. The hover re-reads it for the selected facet, so it follows an
                // angle edited since.
                ClickAction::Pick { facet, .. } => solid_hover_text
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(facet as usize)
                    .cloned()
                    .unwrap_or_default(),
                ClickAction::Clear => String::new(),
                ClickAction::Ignore | ClickAction::Tooth(_) => return,
            };
            ui.global::<SolidPreviewModel>()
                .set_hover_text(label.into());
        });
}

/// The reverse link: when the tier list's selection changes (a row click, or a viewport click
/// setting `selected_tier_index`), this re-submits the overlay so the tint follows the new
/// `selected_tier`. The mesh is unchanged, so the worker's `MeshCache` hits and only the style
/// and render are redone.
///
/// It also clears [`EditorState::multi_selected`]. Every path that fires `selected_tier_changed`
/// is a plain selection, since Ctrl+click never changes the selected row. So this is where a
/// forgotten multi-select group is dropped, before it widens the next angle nudge. The tier rows
/// are patched in place, not refreshed: clearing the group is not a `Design` edit, so it must not
/// re-label the validation banner "Not solved".
///
/// Runs [`apply_selected_tier_change`] directly. Slint runs a `changed` handler only after the
/// Rust setter that caused it has returned, so no `RefCell` borrow is held at that point.
pub(in crate::gui::editor) fn setup_solid_selected_tier_changed_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_selected_tier_changed(move |index: i32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            apply_selected_tier_change(
                &ui,
                &state,
                &render_ctx,
                &preview_state,
                &solid_last_solved,
            );
            tune_panel::selection_changed();
            // Every route to a selected tier ends here (a table row, a facet in the Solid or
            // Diagram view); a tutorial step may wait for one. Clearing the selection is not
            // a selection.
            if index >= 0 {
                raise(&ui, events::TIER_SELECTED);
            }
        });
}

/// The body of [`setup_solid_selected_tier_changed_callback`]'s handler.
fn apply_selected_tier_change(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    // A provisional slice cannot outlive a selection change: this replan renders the
    // committed design, so the slice ends first (before `state` is borrowed).
    drop_provisional_for_selection(ui);
    // A facet picked on another row is no pick any more.
    facet_selection::follow_selected_row(ui, preview_state);
    let had_group = {
        let mut st = state.borrow_mut();
        // Ends the current coalescing run of nudges, so a run on the tier being left cannot
        // merge a later nudge of that tier. Runs on a real selection change and on a re-click of
        // the selected row (`editor_view.slint` calls `selected_tier_changed` itself, as a
        // same-value write raises no `changed`). It does not run on the nudge control's own
        // ticks.
        st.end_coalesce_run();
        let had_group = !st.multi_selected.is_empty();
        st.multi_selected.clear();
        had_group
    };
    if had_group {
        push_multi_selection(ui, state);
    }
    let st = state.borrow();
    // The inspector's index chips describe whichever tier is now loaded, and
    // a plain row click (no edit) reaches Rust nowhere else.
    push_selected_tier_chips(ui, &st);
    submit_selection_replan(ui, render_ctx, preview_state, solid_last_solved, &st);
}
