//! The Tier tab's Surface Finish section: the grade combo, the Custom values, the Custom Angle
//! and No Sweep switches and the per-facet override (`ui/editor/inspector_surface.slint`).
//!
//! Every change is one undoable `Edit::SetTierSurface` through `EditorSession::apply`, built by
//! the shared rules of `pleochroma_editor::surface_finish`, and ends in the ordinary post-edit
//! refresh, so undo, autosave and the live render all follow. The section's state is published
//! into `SurfaceModel` on every inspector push (`super::form::push`), so a selection change, an
//! undo, a redo and a load all reach it. The Show Surface Finish `CheckBox` in the section writes
//! `SurfaceModel.show-overlay`, which `views::surface_overlay` draws; every applied edit also
//! redraws those marks at once.

use super::finish_no_tier;
use crate::{
    AppWindow, InspectorModel, SurfaceModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
};
use pleochroma_cut_core::{Design, SurfaceFinish, TierSurface};
use pleochroma_editor::{
    surface_finish::{
        SurfaceControls, facet_option_names, finish_from_controls, finish_with_grade, grade_at,
        grade_labels, surface_edit, surface_section, tier_with_finish,
        tier_with_shown_facet_option,
    },
    tier_hidden::HiddenTierValues,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// Pushes the loaded tier's surface finish into `SurfaceModel`. Called with the rest of the Tier
/// tab's state on every inspector push, so an undo, a redo, a load and a selection change all
/// reach the section.
pub fn publish(ui: &AppWindow, design: &Design, selected: Option<usize>) {
    let model = ui.global::<SurfaceModel>();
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
    model.set_facet_labels(strings(
        state
            .facet_labels
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    ));
    model.set_facet_positions(ModelRc::new(VecModel::from(state.facet_positions)));
    model.set_facet_pick(state.facet_pick);
    model.set_facet_option(state.facet_option);
    ui.global::<InspectorModel>().set_hides_values(
        selected.is_some_and(|index| HiddenTierValues::of(design, index).in_use_in_browser()),
    );
}

/// The tier's stored surface and its tier-wide finish (`SurfaceFinish::IDEAL` when unset).
fn stored_of(design: &Design, index: usize) -> (Option<TierSurface>, SurfaceFinish) {
    let surface = design.tier_surface(index).cloned();
    let finish = surface
        .as_ref()
        .map_or(SurfaceFinish::IDEAL, |surface| surface.finish);
    (surface, finish)
}

/// The inspector's controls as the model holds them.
fn controls_of(ui: &AppWindow) -> SurfaceControls {
    let model = ui.global::<SurfaceModel>();
    SurfaceControls {
        rq_nm: model.get_custom_rq(),
        aniso: model.get_custom_aniso(),
        use_angle: model.get_use_angle(),
        angle_deg: model.get_angle_deg(),
        no_sweep: model.get_no_sweep(),
    }
}

/// Applies `surface` to the tier at `index` as one undoable edit and refreshes the panels. A
/// surface equal to the stored one is no edit (no empty undo step). A surface finish moves no
/// mast, so a finished solve stays current and the live render restarts only when its effects
/// changed.
fn apply(ctx: &Ctx, index: usize, surface: Option<TierSurface>) {
    let result = {
        let mut app = ctx.state.borrow_mut();
        let Some(design_state) = app.design.as_mut() else {
            return;
        };
        let Some(edit) = surface_edit(&design_state.session.design, index, surface) else {
            return;
        };
        design_state.session.apply(edit)
    };
    match result {
        Ok(_) => {
            finish_no_tier(ctx);
            // The Show Surface Finish marks follow the edited finish.
            if let Some(ui) = ctx.ui.upgrade() {
                crate::views::surface_overlay::refresh(&ui, ctx);
            }
        }
        Err(e) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// A grade was chosen for tier `tier` from the grade combo.
fn grade_chosen(ctx: &Ctx, tier: i32, grade: i32) {
    let (Ok(index), Some(grade)) = (usize::try_from(tier), grade_at(grade)) else {
        return;
    };
    let (current, old) = {
        let app = ctx.state.borrow();
        let Some(design) = app.design.as_ref().map(|d| &d.session.design) else {
            return;
        };
        stored_of(design, index)
    };
    let finish = finish_with_grade(&old, grade);
    apply(ctx, index, tier_with_finish(current.as_ref(), finish));
}

/// Roughness, anisotropy, Custom Angle or No Sweep changed for tier `tier`.
fn controls_changed(ctx: &Ctx, tier: i32) {
    let (Some(ui), Ok(index)) = (ctx.ui.upgrade(), usize::try_from(tier)) else {
        return;
    };
    let controls = controls_of(&ui);
    let (current, old) = {
        let app = ctx.state.borrow();
        let Some(design) = app.design.as_ref().map(|d| &d.session.design) else {
            return;
        };
        stored_of(design, index)
    };
    let finish = finish_from_controls(&old, &controls);
    apply(ctx, index, tier_with_finish(current.as_ref(), finish));
}

/// The override row picked another facet of tier `tier`: show that facet's override.
fn facet_picked(ctx: &Ctx, tier: i32, facet: i32) {
    let (Some(ui), Ok(index)) = (ctx.ui.upgrade(), usize::try_from(tier)) else {
        return;
    };
    let app = ctx.state.borrow();
    let Some(design) = app.design.as_ref().map(|d| &d.session.design) else {
        return;
    };
    let state = surface_section(design, Some(index), facet);
    let model = ui.global::<SurfaceModel>();
    model.set_facet_pick(state.facet_pick);
    model.set_facet_option(state.facet_option);
}

/// The override row chose `option` for the facet at `position` of tier `tier`.
fn facet_option_chosen(ctx: &Ctx, tier: i32, position: f32, option: i32) {
    let Ok(index) = usize::try_from(tier) else {
        return;
    };
    let chosen = {
        let app = ctx.state.borrow();
        let Some(design) = app.design.as_ref().map(|d| &d.session.design) else {
            return;
        };
        tier_with_shown_facet_option(design, index, position, option)
    };
    match chosen {
        Ok(updated) => apply(ctx, index, updated),
        Err(refusal) => {
            republish(ctx);
            show_message(ctx, MessageKind::Error, &refusal.to_string());
        }
    }
}

/// Re-publishes the section after a refused entry, so a combo that showed the refused option
/// returns to the facet's stored override.
fn republish(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let app = ctx.state.borrow();
    let Some(design) = app.design.as_ref().map(|d| &d.session.design) else {
        return;
    };
    let loaded = usize::try_from(ui.global::<InspectorModel>().get_loaded_tier_index()).ok();
    publish(&ui, design, loaded);
}

/// Wires the section's callbacks and fills the grade lists from the editor's own lists.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<SurfaceModel>();
    model.set_grade_names(strings(grade_labels()));
    model.set_facet_option_names(strings(facet_option_names()));

    let c = ctx.clone();
    model.on_grade_chosen(move |tier: i32, grade: i32| grade_chosen(&c, tier, grade));
    let c = ctx.clone();
    model.on_controls_changed(move |tier: i32| controls_changed(&c, tier));
    let c = ctx.clone();
    model.on_facet_picked(move |tier: i32, facet: i32| facet_picked(&c, tier, facet));
    let c = ctx.clone();
    model.on_facet_option_chosen(move |tier: i32, position: f32, option: i32| {
        facet_option_chosen(&c, tier, position, option);
    });
}

/// A Slint string list from the editor's labels.
fn strings(labels: Vec<&str>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        labels
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}
