//! The rings of pick mode on the frame on screen: the corners of the stone cut before the tier,
//! their projection, the outline of the lit corner and the checks every landed frame runs.

use super::{leave, row::publish_row_now};
use crate::{
    EditorModel, MainWindow, ManipulateModel, MeetPickRing, SolidPreviewModel,
    gui::editor::{
        callbacks::{pick_margin, pick_pixels_to_logical, pick_scale, resubmit_facet_overlay},
        manipulate::{
            SESSION, Shared, diagram, frame_updates_mast_cache, handles, set_hint,
            view_offers_tools,
        },
        state::EditorState,
    },
};
use pleochroma_cut_core::{PickCorner, TierMeetPick};
use pleochroma_editor::manipulate::{
    meet_pick::{PickRing, pick_rings, plate_detail},
    pick_mode::{PickArmed, PickMode, PickWorld, pending_exit, resting_rings},
    target::solved_describes,
};
use slint::{ComponentHandle as _, Model as _, ModelRc, VecModel};
use std::{
    rc::Rc,
    sync::{PoisonError, atomic::Ordering},
};

/// The corners of the stone cut before `tier`, from the cache or computed once for this design
/// and these masts. Empty when the design cannot say (masts not aligned, no closed stone).
fn corners_for(ctx: &Shared, st: &EditorState, tier: usize) -> Rc<Vec<PickCorner>> {
    let design_generation = st.current_generation();
    let Some((solved_generation, masts_len)) = handles::solved_summary(ctx) else {
        return Rc::default();
    };
    // Masts of the same tier count that were solved for another edit describe another stone.
    if !solved_describes(
        solved_generation,
        design_generation,
        st.design.tiers.len(),
        masts_len,
    ) {
        return Rc::default();
    }
    SESSION.with_mut(|cell| {
        cell
            .pick
            .corners
            .corners(tier, design_generation, solved_generation, || {
                handles::masts_of_generation(ctx, st.design.tiers.len(), design_generation)
                    .and_then(|masts| st.design.pick_corners(&masts, tier))
            })
    })
}

/// The shown names of all tiers, held in `slot` while the design is at `generation`.
fn names_of(
    slot: &mut Option<(u64, Rc<Vec<String>>)>,
    generation: u64,
    build: impl FnOnce() -> Vec<String>,
) -> Rc<Vec<String>> {
    if let Some((held, names)) = slot
        && *held == generation
    {
        return Rc::clone(names);
    }
    let names = Rc::new(build());
    *slot = Some((generation, Rc::clone(&names)));
    names
}

/// The rings of `corners` on the frame on screen. `None` without a frame, or on a Diagram frame.
fn project(
    ctx: &Shared,
    corners: &[PickCorner],
    names: &[String],
    current: Option<&TierMeetPick>,
    gear_teeth: u32,
) -> Option<Vec<PickRing>> {
    let geometry = ctx
        .geometry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()?;
    if geometry.diagram.is_some() {
        return None;
    }
    let pick = ctx.pick.lock().unwrap_or_else(PoisonError::into_inner);
    let owners = ctx
        .facet_owners
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let rings = pick_rings(
        corners,
        &geometry,
        pick.as_ref()?,
        names,
        |id| owners.flat.get(id as usize).copied().flatten(),
        current,
        gear_teeth,
    );
    drop(owners);
    drop(pick);
    Some(rings)
}

/// Pushes `rings` to the model in logical viewport coordinates, with each ring's plate texts.
fn publish_rings(ui: &MainWindow, rings: &[PickRing], tier: &str, lit: Option<usize>) {
    let scale = pick_scale(ui);
    let margin = pick_margin(ui);
    let items: Vec<MeetPickRing> = rings
        .iter()
        .map(|ring| {
            let (x, y) = pick_pixels_to_logical((ring.at.x, ring.at.y), scale, margin);
            MeetPickRing {
                x,
                y,
                kind: ring.kind.code(),
                label: ring.plate_title().into(),
                sub: plate_detail(ring, tier).into(),
            }
        })
        .collect();
    let model = ui.global::<ManipulateModel>();
    model.set_pick_rings(ModelRc::new(VecModel::from(items)));
    model.set_pick_lit(lit.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1));
}

/// Re-places the rings for the frame that just landed. Armed: all the corners the tier can be
/// cut to, and the exit checks. Not armed: the ring of the selected tier's own pick, if it has
/// one.
pub(in crate::gui::editor::manipulate) fn refresh(ui: &MainWindow, ctx: &Shared) {
    republish_row_when_due(ui, ctx);
    if super::is_armed() {
        refresh_armed(ui, ctx);
    } else {
        refresh_resting(ui, ctx);
    }
}

/// A solid-preview frame stamped `generation` has landed and is stored: notes it, so a row that
/// waited for this design's solve gets its state, and re-places the rings ([`refresh`]).
pub(in crate::gui::editor::manipulate) fn on_frame_landed(
    ui: &MainWindow,
    ctx: &Shared,
    generation: u64,
) {
    // A provisional Slice frame is not a frame of the committed design.
    if frame_updates_mast_cache(generation) {
        SESSION.with_mut(|cell| cell.pick.row.note_landed(generation));
    }
    refresh(ui, ctx);
}

/// Publishes the Meet Point row again when the solved masts are not the ones the row was last
/// worked out from, or when the row no longer waits (or now has to wait) for a solve.
///
/// An edit publishes the row at once, with the masts of the solve before it on hand; the row
/// waits then (`pick_mode::row_awaits_solve`). The solve of the edit writes its masts before
/// its frame lands, so the row is right from then on.
fn republish_row_when_due(ui: &MainWindow, ctx: &Shared) {
    let masts = handles::solved_summary(ctx).map(|(generation, _)| generation);
    let Ok(st) = ctx.state.try_borrow() else {
        return;
    };
    let due = SESSION.with(|cell| cell.pick.row.due(st.current_generation(), masts));
    drop(st);
    if due {
        publish_row_now(ui, ctx);
    }
}

/// What the world looks like now to the mode `armed`, for [`pending_exit`]: the viewport,
/// the selection, the design (epoch and generation) and the Cut slider.
pub(super) fn now_of(ui: &MainWindow, armed: &PickArmed, st: &EditorState) -> PickWorld {
    armed.world(
        !view_offers_tools(ui),
        usize::try_from(ui.global::<EditorModel>().get_selected_tier_index()).ok(),
        st.current_generation(),
        st.design_epoch.load(Ordering::Relaxed),
        ui.global::<SolidPreviewModel>().get_tier_cutoff(),
    )
}

/// The armed half of [`refresh`].
fn refresh_armed(ui: &MainWindow, ctx: &Shared) {
    let Some(armed) = SESSION.with(|cell| cell.pick.mode.as_ref().map(PickMode::armed))
    else {
        return;
    };
    let Ok(st) = ctx.state.try_borrow() else {
        return;
    };
    if let Some(exit) = pending_exit(&armed, &now_of(ui, &armed, &st)) {
        drop(st);
        leave(ui, ctx, exit);
        return;
    }
    let corners = corners_for(ctx, &st, armed.tier);
    let current = st.design.current_ring_pick(armed.tier).copied();
    let gear = st.design.meta.gear_teeth_abs();
    drop(st);
    let names = SESSION.with(|cell| {
        cell
            .pick
            .mode
            .as_ref()
            .map_or_else(Vec::new, |mode| mode.names().to_vec())
    });
    let rings = project(ctx, &corners, &names, current.as_ref(), gear).unwrap_or_default();
    let first_count = SESSION.with_mut(|cell| {
        cell
            .pick
            .mode
            .as_mut()
            .is_some_and(|mode| mode.set_rings(rings, corners.len()))
    });
    sync_lit(ui, ctx);
    if first_count {
        publish_row_now(ui, ctx);
    }
}

/// The resting half of [`refresh`]: the green ring of the selected tier's pick.
fn refresh_resting(ui: &MainWindow, ctx: &Shared) {
    let model = ui.global::<ManipulateModel>();
    let clear = |ui: &MainWindow| {
        let model = ui.global::<ManipulateModel>();
        if model.get_pick_rings().row_count() > 0 {
            model.set_pick_rings(ModelRc::new(VecModel::<MeetPickRing>::default()));
        }
        model.set_pick_lit(-1);
    };
    if model.get_dragging() || model.get_slice_mode() || diagram::is_diagram_view(ui) {
        clear(ui);
        return;
    }
    let Ok(selected) = usize::try_from(ui.global::<EditorModel>().get_selected_tier_index()) else {
        clear(ui);
        return;
    };
    let Ok(st) = ctx.state.try_borrow() else {
        return;
    };
    let gear = st.design.meta.gear_teeth_abs();
    let Some(pick) = st.design.current_ring_pick(selected).copied() else {
        drop(st);
        clear(ui);
        return;
    };
    let generation = st.current_generation();
    let names = SESSION.with_mut(|session| {
        names_of(&mut session.tier_names, generation, || {
            pleochroma_editor::shown_tier_names(&st.design)
        })
    });
    let Some(label) = names.get(selected) else {
        drop(st);
        clear(ui);
        return;
    };
    let corners = corners_for(ctx, &st, selected);
    drop(st);
    let rings =
        resting_rings(project(ctx, &corners, &names, Some(&pick), gear).unwrap_or_default());
    if rings.is_empty() {
        clear(ui);
    } else {
        publish_rings(ui, &rings, label, None);
    }
}

/// Every value the rings of the frame on screen are worked out from, for a harness finding:
/// the mode and why it last ended, what the armed mode compares, the solve, the frame and
/// what each of them gives.
#[cfg(feature = "ui-harness")]
pub(in crate::gui::editor::manipulate) fn explain(ui: &MainWindow, ctx: &Shared) -> String {
    let armed = SESSION.with(|cell| cell.pick.mode.as_ref().map(PickMode::armed));
    let exit = super::LAST_EXIT.peek(|exit| *exit);
    let Ok(st) = ctx.state.try_borrow() else {
        return format!("armed {armed:?}, last exit {exit:?}, the editor state is borrowed");
    };
    let selected = usize::try_from(ui.global::<EditorModel>().get_selected_tier_index()).ok();
    let tier = armed.map(|armed| armed.tier).or(selected);
    let corners = tier.map_or_else(Rc::default, |tier| corners_for(ctx, &st, tier));
    let names = pleochroma_editor::shown_tier_names(&st.design);
    let gear = st.design.meta.gear_teeth_abs();
    let due = armed.and_then(|armed| pending_exit(&armed, &now_of(ui, &armed, &st)));
    let generation = st.current_generation();
    drop(st);
    let projected = project(ctx, &corners, &names, None, gear).map(|rings| rings.len());
    let frame = ctx
        .geometry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(|frame| {
            let visible = frame.visible_tiers.as_ref();
            (
                frame.size,
                frame.corner_points.len(),
                visible.map(|tiers| tiers.iter().filter(|&&shown| shown).count()),
                frame.diagram.is_some(),
            )
        });
    let pick = ctx
        .pick
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(|pick| (pick.width(), pick.height()));
    format!(
        "armed {armed:?}, exit due {due:?}, last exit {exit:?}, selected {selected:?}, cutoff {}, \
         generation {generation}, solved {:?}, {} corners, projected {projected:?}, frame (size, \
         points, tiers shown, diagram) {frame:?}, pick buffer {pick:?}, {} rings on screen",
        ui.global::<SolidPreviewModel>().get_tier_cutoff(),
        handles::solved_summary(ctx),
        corners.len(),
        ui.global::<ManipulateModel>().get_pick_rings().row_count()
    )
}

/// Brings everything that follows the lit ring in line: the model's lit index, the corner's
/// outline and the hint line.
pub(in crate::gui::editor::manipulate) fn sync_lit(ui: &MainWindow, ctx: &Shared) {
    let Some((rings, label, lit, wanted, text)) = SESSION.with(|cell| {
        cell.pick.mode.as_ref().map(|mode| {
            (
                mode.rings().to_vec(),
                mode.label().to_owned(),
                mode.lit(),
                mode.outline(),
                mode.hint(),
            )
        })
    }) else {
        return;
    };
    publish_rings(ui, &rings, &label, lit);
    if SESSION.with(|cell| cell.pick_outline != wanted) {
        let ids = wanted.clone();
        resubmit_facet_overlay(&ctx.preview_state, move |overlay| {
            overlay.multi_selected = ids;
        });
        SESSION.with_mut(|cell| cell.pick_outline = wanted);
    }
    set_hint(ui, &text);
}

#[cfg(test)]
mod tests {
    use super::names_of;
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn the_tier_names_are_built_once_per_design_generation() {
        let mut slot = None;
        let builds = Cell::new(0);
        let build = || {
            builds.set(builds.get() + 1);
            vec!["P1".to_owned()]
        };
        let first = names_of(&mut slot, 4, build);
        let again = names_of(&mut slot, 4, build);
        assert_eq!(builds.get(), 1);
        assert!(Rc::ptr_eq(&first, &again));
        let next = names_of(&mut slot, 5, build);
        assert_eq!(builds.get(), 2);
        assert!(!Rc::ptr_eq(&first, &next));
    }
}
