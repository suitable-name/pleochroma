//! Surface finish of a tier and of a single facet: one undo step each.
//!
//! The tier table's right-click menu (Surface Finish), the inspector's Surface Finish section and
//! the per-facet override all end here. Like frosting, a surface finish changes no geometry, so an
//! edit needs no solid-preview replan; what it needs is the path tracer, which is handed the
//! stone's new facet words at once ([`super::frosting::push_frosted_planes`]).
//!
//! The scratch direction is not authored here: it comes from the user's Faceting Machine
//! preference, so a saved design holds only the choices (the grade, the Custom values, a
//! Custom Angle and No Sweep, per tier and per facet).
//!
//! Every rule (the grade and override lists, what a grade keeps, the labels, the edit itself) is
//! `pleochroma_editor::surface_finish`, shared with the browser; this module moves it between the
//! window, the editor state and the renderer.

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma_cut_core::{Design, SurfaceFinish, TierSurface};
use pleochroma_editor::surface_finish::{
    SurfaceControls, facet_option_names, finish_from_controls, finish_with_grade, grade_at,
    grade_labels, surface_edit, surface_section, tier_with_finish, tier_with_shown_facet_option,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::frosting::push_frosted_planes;
use crate::{
    EditorModel, MainWindow, SurfaceModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            state::EditorState,
            view::{SolidLastSolved, refresh_editor_panel_finish_only},
        },
        show_toast,
    },
};

/// Pushes the loaded tier's surface finish into `SurfaceModel` for the inspector. Called with the
/// other selected-tier state (`view::inspector::push_selected_tier_chips`) after every refresh, so
/// an undo, a redo, a load and a selection change all reach the section.
pub(in crate::gui::editor) fn publish_selected_tier(ui: &MainWindow, design: &Design) {
    let model = ui.global::<SurfaceModel>();
    let selected = usize::try_from(ui.global::<EditorModel>().get_selected_tier_index()).ok();
    let state = surface_section(design, selected, model.get_facet_pick());
    model.set_tier_grade(state.grade);
    model.set_custom_rq(state.controls.rq_nm);
    model.set_custom_aniso(state.controls.aniso);
    model.set_use_angle(state.controls.use_angle);
    model.set_angle_deg(state.controls.angle_deg);
    model.set_no_sweep(state.controls.no_sweep);
    model.set_is_custom(state.is_custom);
    model.set_directional(state.directional);
    model.set_summary(state.summary.into());
    model.set_facet_labels(ModelRc::new(VecModel::from(
        state
            .facet_labels
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    )));
    model.set_facet_positions(ModelRc::new(VecModel::from(state.facet_positions)));
    model.set_facet_pick(state.facet_pick);
    model.set_facet_option(state.facet_option);
}

/// Everything an edit callback shares.
#[derive(Clone)]
struct Wiring {
    ui: slint::Weak<MainWindow>,
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    solid_last_solved: SolidLastSolved,
}

impl Wiring {
    /// Applies `surface` to the tier at `index` as one undoable edit and refreshes the panel, the
    /// render and the overlay. A surface equal to the stored one is no edit (no empty undo step).
    fn apply(&self, index: usize, surface: Option<TierSurface>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        {
            let mut st = self.state.borrow_mut();
            let Some(edit) = surface_edit(&st.design, index, surface) else {
                return;
            };
            if let Err(e) = st.apply(edit) {
                show_toast(&ui, &e.to_string(), MessageKind::Error);
                return;
            }
            refresh_editor_panel_finish_only(&ui, &self.render_ctx, &mut st);
            push_frosted_planes(&ui, &self.render_ctx, &self.solid_last_solved, &st);
            publish_selected_tier(&ui, &st.design);
        }
        // After the editor state is released: the overlay's watcher reads the design again.
        let model = ui.global::<SurfaceModel>();
        model.set_design_version(model.get_design_version().wrapping_add(1));
    }

    /// The tier-wide finish of the tier at `index` as stored.
    fn finish_of(&self, index: usize) -> SurfaceFinish {
        self.state
            .borrow()
            .design
            .tier_surface(index)
            .map_or(SurfaceFinish::IDEAL, |surface| surface.finish)
    }

    /// The tier's stored surface, cloned.
    fn surface_of(&self, index: usize) -> Option<TierSurface> {
        self.state.borrow().design.tier_surface(index).cloned()
    }
}

/// The inspector's controls as the model holds them.
fn controls_of(ui: &MainWindow) -> SurfaceControls {
    let model = ui.global::<SurfaceModel>();
    SurfaceControls {
        rq_nm: model.get_custom_rq(),
        aniso: model.get_custom_aniso(),
        use_angle: model.get_use_angle(),
        angle_deg: model.get_angle_deg(),
        no_sweep: model.get_no_sweep(),
    }
}

/// A list of fixed labels as the model holds it.
fn label_model(labels: Vec<&'static str>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        labels
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// Wires every `SurfaceModel` edit callback and fills the grade lists. Called from
/// `tier_list::setup_tier_list_callbacks`.
pub(super) fn setup_surface_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    solid_last_solved: &SolidLastSolved,
) {
    let model = ui.global::<SurfaceModel>();
    model.set_grade_names(label_model(grade_labels()));
    model.set_facet_option_names(label_model(facet_option_names()));

    let wiring = Wiring {
        ui: ui.as_weak(),
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        solid_last_solved: Arc::clone(solid_last_solved),
    };

    // A grade, from the context menu or the inspector's combo.
    let w = wiring.clone();
    model.on_grade_chosen(move |tier: i32, grade: i32| {
        let (Ok(index), Some(grade)) = (usize::try_from(tier), grade_at(grade)) else {
            return;
        };
        let finish = finish_with_grade(&w.finish_of(index), grade);
        w.apply(
            index,
            tier_with_finish(w.surface_of(index).as_ref(), finish),
        );
    });

    // Rq, anisotropy, Custom Angle or No Sweep of the loaded tier.
    let w = wiring.clone();
    model.on_controls_changed(move |tier: i32| {
        let (Some(ui), Ok(index)) = (w.ui.upgrade(), usize::try_from(tier)) else {
            return;
        };
        let finish = finish_from_controls(&w.finish_of(index), &controls_of(&ui));
        w.apply(
            index,
            tier_with_finish(w.surface_of(index).as_ref(), finish),
        );
    });

    // The context menu's No Sweep entries.
    let w = wiring.clone();
    model.on_no_sweep_set(move |tier: i32, on: bool| {
        let Ok(index) = usize::try_from(tier) else {
            return;
        };
        let mut finish = w.finish_of(index);
        finish.no_sweep = on;
        w.apply(
            index,
            tier_with_finish(w.surface_of(index).as_ref(), finish.sanitised()),
        );
    });

    // The override row picked another facet: show that facet's override.
    let w = wiring.clone();
    model.on_facet_picked(move |tier: i32, facet: i32| {
        let (Some(ui), Ok(index)) = (w.ui.upgrade(), usize::try_from(tier)) else {
            return;
        };
        let st = w.state.borrow();
        let state = surface_section(&st.design, Some(index), facet);
        let model = ui.global::<SurfaceModel>();
        model.set_facet_pick(state.facet_pick);
        model.set_facet_option(state.facet_option);
    });

    // The override row chose a finish for a facet.
    let w = wiring;
    model.on_facet_option_chosen(move |tier: i32, position: f32, option: i32| {
        let (Some(ui), Ok(index)) = (w.ui.upgrade(), usize::try_from(tier)) else {
            return;
        };
        // The waiting edits may move or remove the facet, so they are applied first.
        if !crate::gui::editor::drain_pending_edits(&ui) {
            // The box goes back to the stored finish; "busy" can mean the state is in use.
            if let Ok(st) = w.state.try_borrow() {
                publish_selected_tier(&ui, &st.design);
            }
            return;
        }
        let chosen =
            tier_with_shown_facet_option(&w.state.borrow().design, index, position, option);
        match chosen {
            Ok(updated) => w.apply(index, updated),
            Err(refusal) => {
                {
                    let st = w.state.borrow();
                    publish_selected_tier(&ui, &st.design);
                }
                show_toast(&ui, &refusal.to_string(), MessageKind::Error);
            }
        }
    });
}
