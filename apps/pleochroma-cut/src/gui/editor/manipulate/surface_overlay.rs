//! The Show Surface Finish overlay (`SurfaceModel`): a dot on every facet with a surface
//! finish, tinted by its grade, and a short scratch tick on polished facets.
//!
//! Which facets are marked, their tints, ticks and placement are
//! `pleochroma_editor::surface_finish::marks`, shared with the browser; this module gates the
//! overlay on the desktop's solve and frame, and fills the Slint model.
//!
//! The scratch direction comes from the Faceting Machine preference. Marks are placed from
//! the last solve (facet finishes and planes) and the centroids of the frame on screen, so
//! they follow the camera. They are drawn only on facets facing the camera, in the Solid,
//! Path-Traced, Ray-Traced and Both views. The Diagram view and a stone partly cut back by
//! the Cut slider show none, because their facet numbering differs from the finished stone's.

use super::{SESSION, Shared, handles};
use crate::{
    MainWindow, SurfaceModel, SurfaceTick,
    gui::editor::callbacks::{pick_margin, pick_pixels_to_logical, pick_scale},
};
use glam::Vec3;
use pleochroma::optics::raytracer::surface::FacetSurface;
use pleochroma_editor::{
    manipulate::{
        crystal_axis::{AxisView, view_of},
        target::solved_describes,
    },
    surface_finish::{
        TICK_HALF_LENGTH, facet_finishes, facets_in_frame, place_marks, surface_marks,
    },
};
use slint::{Color, ComponentHandle as _, ModelRc, VecModel};
use std::{rc::Rc, sync::PoisonError};

/// The outward normal and finish of every facet of one stone, by facet id.
pub(super) type FacetFinishes = Rc<Vec<(Vec3, FacetSurface)>>;

/// [`FacetFinishes`] worked out once for one (design generation, drawn frame numbering): the
/// planes and finishes depend on the design and its solve, not on the camera, so a stream of
/// camera frames reuses them. A field of the manipulation session.
pub(super) struct FinishCache {
    key: (u64, u64),
    finishes: FacetFinishes,
}

/// The finishes held in `slot` for `key`, else what `build` works out (`None`: nothing to say),
/// which is then kept for the next call with the same key.
fn cached_finishes(
    slot: &mut Option<FinishCache>,
    key: (u64, u64),
    build: impl FnOnce() -> Option<Vec<(Vec3, FacetSurface)>>,
) -> Option<FacetFinishes> {
    if let Some(held) = slot.as_ref().filter(|held| held.key == key) {
        return Some(Rc::clone(&held.finishes));
    }
    let finishes = Rc::new(build()?);
    *slot = Some(FinishCache {
        key,
        finishes: Rc::clone(&finishes),
    });
    Some(finishes)
}

/// Whether the solve (`solved_generation`, `masts_len` masts) is the one of this very design
/// (`design_generation`, `tier_count` tiers) and the frame's facet ids number its stone
/// (`ids_aligned`). A stale solve would pair today's finishes with yesterday's planes, and
/// another frame's centroids would put the marks on the wrong facets.
const fn overlay_inputs_trusted(
    (solved_generation, masts_len): (u64, usize),
    (design_generation, tier_count): (u64, usize),
    ids_aligned: bool,
) -> bool {
    ids_aligned && solved_describes(solved_generation, design_generation, tier_count, masts_len)
}

/// Hides the overlay.
fn clear(ui: &MainWindow) {
    let model = ui.global::<SurfaceModel>();
    model.set_overlay_visible(false);
    model.set_ticks(ModelRc::new(VecModel::from(Vec::<SurfaceTick>::new())));
}

/// Recomputes the marks (the switch, the view or the design changed, or a frame landed).
pub(super) fn refresh(ui: &MainWindow, ctx: &Shared) {
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_surface_marks_placed();
    let model = ui.global::<SurfaceModel>();
    if !model.get_show_overlay() {
        clear(ui);
        return;
    }
    let Some(ticks) = compute(ui, ctx) else {
        clear(ui);
        return;
    };
    model.set_ticks(ModelRc::new(VecModel::from(ticks)));
    model.set_overlay_visible(true);
}

/// The marks in logical viewport coordinates, or `None` when there is nothing to draw (no
/// frame, a view without marks, a stone without a surface finish).
fn compute(ui: &MainWindow, ctx: &Shared) -> Option<Vec<SurfaceTick>> {
    let geometry = ctx
        .geometry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()?;
    if geometry.diagram.is_some() || geometry.visible_tiers.is_some() {
        return None;
    }
    let facets: Vec<(Vec3, Vec3, FacetSurface)> = {
        let state = ctx.state.try_borrow().ok()?;
        let design = &state.design;
        if !design.has_surface() {
            return None;
        }
        // The finishes and planes come from the design, so the solve must be the one of this
        // very design, and the centroids (indexed by facet id) must number the stone this design
        // and these masts make, not another frame's.
        let generation = state.current_generation();
        let solved = handles::solved_summary(ctx)?;
        let map = handles::facet_map_for(ctx, generation, design)?;
        let drawn = handles::drawn_frame()?;
        let aligned = handles::ids_aligned(&map, drawn, geometry.facet_centroids.len());
        if !overlay_inputs_trusted(solved, (generation, design.tiers.len()), aligned) {
            return None;
        }
        // Planes and finishes are worked out once per (design generation, frame numbering).
        let finishes = SESSION.with_mut(|cell| {
            cached_finishes(
                &mut cell.surface_finishes,
                (generation, drawn.numbering),
                || {
                    let masts = handles::masts_of_generation(ctx, design.tiers.len(), generation)?;
                    facet_finishes(design, &masts)
                },
            )
        })?;
        facets_in_frame(&finishes, &geometry.facet_centroids)?
    };
    let (AxisView::Camera { camera, size, .. }, _) = view_of(&geometry)? else {
        return None;
    };
    let half_length = TICK_HALF_LENGTH * pleochroma::cast::f64_to_f32(geometry.bounding_radius);
    let machine = crate::bridge::render_thread::faceting_machine_of(&ctx.render_ctx);
    let marks = surface_marks(&facets, &machine, camera.origin, half_length);
    let scale = pick_scale(ui);
    let margin = pick_margin(ui);
    let logical = |px: (f32, f32)| pick_pixels_to_logical(px, scale, margin);
    let ticks: Vec<SurfaceTick> = place_marks(&marks, &camera, size)
        .into_iter()
        .map(|mark| {
            let (centre, from, to) = (logical(mark.centre), logical(mark.from), logical(mark.to));
            let [red, green, blue] = mark.tint;
            SurfaceTick {
                cx: centre.0,
                cy: centre.1,
                x0: from.0,
                y0: from.1,
                x1: to.0,
                y1: to.1,
                tint: Color::from_rgb_u8(red, green, blue),
            }
        })
        .collect();
    (!ticks.is_empty()).then_some(ticks)
}

/// Wires `SurfaceModel.overlay_changed`. Called from `wire_drag_callbacks`.
pub(super) fn setup(ui: &MainWindow, ctx: &Shared) {
    let (weak, shared) = (ui.as_weak(), ctx.clone());
    ui.global::<SurfaceModel>().on_overlay_changed(move || {
        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &shared);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The planes and finishes are worked out once per (design
    /// generation, frame numbering); a camera frame of the same key reuses them, a new
    /// generation or numbering works them out again, and a build that has nothing to say keeps
    /// the old entry.
    #[test]
    fn the_finishes_are_worked_out_once_per_generation_and_numbering() {
        let mut slot = None;
        let builds = std::cell::Cell::new(0_u32);
        let build = |facets: usize| {
            builds.set(builds.get() + 1);
            Some(vec![(Vec3::Z, FacetSurface::IDEAL); facets])
        };
        let first = cached_finishes(&mut slot, (4, 9), || build(3)).expect("built");
        let again = cached_finishes(&mut slot, (4, 9), || build(3)).expect("cached");
        assert!(Rc::ptr_eq(&first, &again), "the same key shares the entry");
        assert_eq!(builds.get(), 1, "the second call recomputed nothing");
        let edited = cached_finishes(&mut slot, (5, 9), || build(4)).expect("rebuilt");
        assert_eq!(
            (builds.get(), edited.len()),
            (2, 4),
            "a new design generation"
        );
        let renumbered = cached_finishes(&mut slot, (5, 10), || build(4)).expect("rebuilt");
        assert_eq!(builds.get(), 3, "a new frame numbering");
        assert!(!Rc::ptr_eq(&edited, &renumbered));
        assert!(cached_finishes(&mut slot, (6, 10), || None).is_none());
    }

    /// The overlay is drawn only from the solve of this very design and
    /// a frame whose facet ids number its stone.
    #[test]
    fn the_overlay_trusts_only_the_solve_of_its_design_and_an_aligned_frame() {
        assert!(overlay_inputs_trusted((7, 12), (7, 12), true));
        assert!(
            !overlay_inputs_trusted((6, 12), (7, 12), true),
            "a solve of an earlier edit"
        );
        assert!(
            !overlay_inputs_trusted((7, 11), (7, 12), true),
            "masts of another tier count"
        );
        assert!(
            !overlay_inputs_trusted((7, 12), (7, 12), false),
            "another frame's facet numbering"
        );
    }
}
