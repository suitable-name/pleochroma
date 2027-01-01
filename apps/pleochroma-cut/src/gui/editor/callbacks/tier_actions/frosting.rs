//! The Finish switch of a tier and "Frosted" on a single facet: [`Edit::SetTierFrosting`], and
//! for a ground tier that is polished also its surface finish, one undo step each.
//!
//! Frosting changes no geometry, so, like a tier's note, it needs no replan of the Solid view.
//! The path tracer does need it: the frosted planes live in `RenderContext::active_frosted`.
//! Each edit recomputes them for the stone the viewport shows and claims them under the same
//! lock, so the render restarts at once.

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};

use pleochroma::geometry::plane::GpuFacetPlane;
use pleochroma_cut_core::{Design, Edit, TierFrosting};
use pleochroma_editor::surface_finish::{FACET_POSITION_GONE, polish_edit, stored_facet_position};
use slint::ComponentHandle;

use crate::{
    EditorModel, MainWindow, SurfaceModel,
    bridge::{
        render_effects::surface_table,
        render_thread::{PlanesOwner, RenderContext},
    },
    gui::{
        editor::{
            state::EditorState,
            view::{SolidLastSolved, refresh_editor_panel_finish_only},
        },
        show_toast,
        solid_preview::cut_slider,
    },
};

/// Hands the path tracer the frosted planes of the stone shown after a frosting edit. The planes
/// depend only on the tiers and their masts, which a frosting edit leaves alone, so the last
/// solve's masts are enough. Does nothing unless the editor owns the render context's planes and
/// the last solve fits the design; the background solve the edit schedules then claims them.
pub(super) fn push_frosted_planes(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    solid_last_solved: &SolidLastSolved,
    state: &EditorState,
) {
    let revision = state.current_generation();
    let masts = solid_last_solved
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .filter(|held| held.generation == revision && held.masts.len() == state.design.tiers.len())
        .map(|held| held.masts.clone());
    let Some(masts) = masts else {
        return;
    };
    let steps = cut_slider::current_steps(ui, &state.design);
    let stone = cut_slider::cut_geometry_no_solve(&state.design, Some(&masts), steps);
    let surface_words = surface_table(&state.design, Some(&masts));
    let mut ctx = RenderContext::lock(render_ctx);
    if rendered_cut_matches(&ctx, revision, stone.preform_plane_count, &stone.planes)
        && ctx.active_placements == stone.placements
    {
        ctx.claim_active_frosted(stone.frosted);
        // A frosted facet's roughness is part of its surface word.
        ctx.claim_active_surfaces(surface_words);
        ctx.dirty = true;
    }
}

fn rendered_cut_matches(
    ctx: &RenderContext,
    revision: u64,
    preform_planes: usize,
    planes: &[GpuFacetPlane],
) -> bool {
    matches!(ctx.planes_owner, PlanesOwner::Editor { generation } if generation == revision)
        && ctx.active_preform_planes == preform_planes
        && ctx.active_planes.as_slice() == planes
}

/// Applies the edit `asked` asks for as one undoable step and refreshes the panel, the render and
/// the overlay. `None` is no edit.
fn apply_finish_edit(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    solid_last_solved: &SolidLastSolved,
    asked: impl FnOnce(&Design) -> Option<Edit>,
) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    {
        let mut st = state.borrow_mut();
        let Some(edit) = asked(&st.design) else {
            return;
        };
        if let Err(e) = st.apply(edit) {
            show_toast(ui, &e.to_string(), MessageKind::Error);
            return;
        }
        refresh_editor_panel_finish_only(ui, render_ctx, &mut st);
        push_frosted_planes(ui, render_ctx, solid_last_solved, &st);
        super::surface::publish_selected_tier(ui, &st.design);
    }
    // After the editor state is released: the overlay's watcher reads the design again.
    let model = ui.global::<SurfaceModel>();
    model.set_design_version(model.get_design_version().wrapping_add(1));
}

/// The edit that frosts the tier at `index` as `frosting` says. `None` when it is frosted so
/// already or there is no such tier.
fn frosting_edit(design: &Design, index: usize, frosting: Option<TierFrosting>) -> Option<Edit> {
    (index < design.tiers.len() && design.tier_frosting(index) != frosting.as_ref())
        .then_some(Edit::SetTierFrosting { index, frosting })
}

/// The Finish switch: frost the whole tier, or polish it (`polish_edit`).
fn switch_edit(design: &Design, index: usize, frosted: bool) -> Option<Edit> {
    if frosted {
        frosting_edit(design, index, Some(TierFrosting::Tier))
    } else {
        polish_edit(design, index)
    }
}

/// The Finish switch of the Tier tab (`EditorModel.set_tier_frosted(int, bool)`): frosts the whole
/// tier, or polishes it, which takes the frosting and a ground grade away in one step. Facets with
/// a finish of their own keep it.
pub(super) fn setup_set_tier_frosted_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    solid_last_solved: &SolidLastSolved,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_set_tier_frosted(move |tier_index: i32, frosted: bool| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Ok(index) = usize::try_from(tier_index) else {
                return;
            };
            apply_finish_edit(&ui, &state, &render_ctx, &solid_last_solved, |design| {
                switch_edit(design, index, frosted)
            });
        });
}

/// A facet chip's frost button (`EditorModel.toggle_facet_frosted(int, float)`): flips that one
/// facet of the tier between frosted and polished
/// ([`pleochroma_cut_core::Design::frosting_with_facet_toggled`]).
pub(super) fn setup_toggle_facet_frosted_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    solid_last_solved: &SolidLastSolved,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_toggle_facet_frosted(move |tier_index: i32, position: f32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Ok(index) = usize::try_from(tier_index) else {
                return;
            };
            // The waiting edits may move or remove the facet, so they are applied first.
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let toggled = {
                let st = state.borrow();
                stored_facet_position(&st.design, index, position)
                    .map(|stored| st.design.frosting_with_facet_toggled(index, stored))
            };
            let Some(frosting) = toggled else {
                show_toast(&ui, FACET_POSITION_GONE, MessageKind::Error);
                return;
            };
            apply_finish_edit(&ui, &state, &render_ctx, &solid_last_solved, |design| {
                frosting_edit(design, index, frosting)
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, SurfaceFinish, SurfaceGrade, TierSurface};

    #[test]
    fn rounded_fractional_positions_resolve_to_the_exact_stored_tooth() {
        let mut state = EditorState::fresh();
        state.design.tiers.push(ConstraintTier {
            angle_deg: 40.0,
            name: "C1".to_owned(),
            indices: vec![12.1, 24.0],
            constraint: MeetConstraint::MeetExisting,
            detached: vec![12.1],
            imported_meet: None,
            original_notes: None,
        });
        let tooth = stored_facet_position(&state.design, 0, 12.1_f32).unwrap();
        assert_eq!(tooth.to_bits(), 12.1_f64.to_bits());
        let edit = state.design.reattach_orbit_member(0, tooth).unwrap();
        state.apply(edit).unwrap();
        assert_eq!(state.design.tiers[0].detached, [] as [f64; 0]);
        assert_eq!(stored_facet_position(&state.design, 0, f32::INFINITY), None);
    }

    #[test]
    fn the_finish_controls_ask_for_the_right_edit() {
        let mut state = EditorState::fresh();
        state.design.tiers.push(ConstraintTier {
            angle_deg: 40.0,
            name: "C1".to_owned(),
            indices: vec![12.1, 24.0],
            constraint: MeetConstraint::MeetExisting,
            detached: Vec::new(),
            imported_meet: None,
            original_notes: None,
        });
        let frost = Edit::SetTierFrosting {
            index: 0,
            frosting: Some(TierFrosting::Tier),
        };
        let unfrost = Edit::SetTierFrosting {
            index: 0,
            frosting: None,
        };
        assert_eq!(switch_edit(&state.design, 0, true), Some(frost.clone()));
        state.apply(frost).unwrap();
        assert_eq!(switch_edit(&state.design, 0, true), None);
        assert_eq!(switch_edit(&state.design, 0, false), Some(unfrost.clone()));
        state.apply(unfrost.clone()).unwrap();
        assert_eq!(switch_edit(&state.design, 0, false), None);
        assert_eq!(frosting_edit(&state.design, 0, None), None);
        assert_eq!(switch_edit(&state.design, 5, true), None);
        assert_eq!(switch_edit(&state.design, 5, false), None);
        assert_eq!(frosting_edit(&state.design, 5, None), None);

        let toggled = state.design.frosting_with_facet_toggled(0, 12.1);
        let one = Edit::SetTierFrosting {
            index: 0,
            frosting: Some(TierFrosting::Facets(vec![12.1])),
        };
        assert_eq!(
            frosting_edit(&state.design, 0, toggled),
            Some(one.clone())
        );
        state.apply(one).unwrap();
        let back = state.design.frosting_with_facet_toggled(0, 12.1);
        assert_eq!(frosting_edit(&state.design, 0, back), Some(unfrost.clone()));
        state.apply(unfrost).unwrap();

        let coarse = SurfaceFinish::of_grade(SurfaceGrade::GroundCoarse);
        state
            .apply(Edit::SetTierSurface {
                index: 0,
                surface: Some(TierSurface::of_tier(coarse)),
            })
            .unwrap();
        assert_eq!(
            switch_edit(&state.design, 0, false),
            Some(Edit::SetTierSurface {
                index: 0,
                surface: None
            })
        );
    }

    #[test]
    fn rendered_finish_requires_matching_owner_revision_cut_and_plane_order() {
        let a = GpuFacetPlane {
            normal: [1.0, 0.0, 0.0],
            d: -1.0,
        };
        let b = GpuFacetPlane {
            normal: [0.0, 1.0, 0.0],
            d: -1.0,
        };
        let mut ctx = RenderContext {
            planes_owner: PlanesOwner::Editor { generation: 7 },
            active_planes: Arc::new(vec![a, b]),
            ..RenderContext::default()
        };
        assert!(rendered_cut_matches(&ctx, 7, 0, &[a, b]));
        assert!(!rendered_cut_matches(&ctx, 8, 0, &[a, b]));
        assert!(!rendered_cut_matches(&ctx, 7, 1, &[a, b]));
        assert!(!rendered_cut_matches(&ctx, 7, 0, &[b, a]));
        ctx.planes_owner = PlanesOwner::Catalogue { entry_id: 7 };
        assert!(!rendered_cut_matches(&ctx, 7, 0, &[a, b]));
    }
}
