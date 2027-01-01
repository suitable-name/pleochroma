//! The explicit material actions, the inferred-material guess "Set material" action, and
//! Symmetry/Mirror Apply (with its live preview). The Stone tab's material row is in
//! `material_row`.

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    CrystalAxisPlan, CrystalOrientation, Design, Edit, PreformSpec, material::VariantChoice,
};
use pleochroma_editor::{
    loading::eval_number,
    material_pick::{material_pick_edit, material_pick_edits, named_material},
    rough_planner::hand_off::{PlannedStone, planned_stone_edits},
};
use slint::{ComponentHandle, SharedString};

use super::misc::refresh_after_size_edit;

mod material_row;
pub(in crate::gui::editor) use material_row::setup_material_row_callbacks;
use crate::{
    EditorModel, MainWindow, ViewportModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        editor::{
            BUSY_EDIT_TEXT, drain_pending_edits, guide,
            state::{EditorState, tiers_incomplete_under_proposed_symmetry},
            view::{
                SolidLastSolved, refresh_editor_panel_finish_only, refresh_editor_panel_stale,
                submit_preview_replan,
            },
        },
        render::{
            material::{ExplicitApply, VIEW_FOLLOWS_DESIGN},
            render_body_color,
        },
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// The Symmetry Order field: a positive whole number, or arithmetic that works out to one
/// (`4*2`). `None` for anything else (text that is no number, a fraction, zero, a negative
/// number).
fn symmetry_order_from_text(text: &str) -> Option<u32> {
    let trimmed = text.trim();
    if let Ok(order) = trimmed.parse::<u32>() {
        return (order >= 1).then_some(order);
    }
    let value = eval_number(trimmed, None).ok()?;
    let whole = value.round();
    if !((value - whole).abs() < 1e-9 && (1.0..=f64::from(u32::MAX)).contains(&whole)) {
        return None;
    }
    // `whole` is an integer checked to lie in 1..=u32::MAX just above.
    Some(pleochroma::cast::f64_to_u32(whole))
}

/// The message the design's own edit gives when it refuses `edit` (a gear or a symmetry order
/// outside the bounds of the file format, for instance), found by applying it to a copy; `None`
/// when the edit applies. Asked before a preview or a confirmation is built, so a mistyped order
/// is refused with the edit's own words before anything is counted over it.
pub(super) fn edit_refusal(design: &Design, edit: Edit) -> Option<String> {
    design
        .clone()
        .apply_edit(edit)
        .err()
        .map(|error| error.to_string())
}

/// What a Symmetry Order that is no positive whole number is refused with.
const UNREADABLE_ORDER_TEXT: &str = "Symmetry order must be a positive whole number.";

/// What the confirm strip says about a proposed symmetry.
#[derive(Debug, PartialEq, Eq)]
enum SymmetryPreview {
    /// The design has this symmetry already.
    Unchanged,
    /// It cannot be applied, and why.
    Refused(String),
    /// It can be applied, and what that does to the tiers.
    Effect(String),
}

/// The sentence for the count of tiers a symmetry change would leave as incomplete orbits.
fn incomplete_text(incomplete: usize) -> String {
    match incomplete {
        0 => "No tiers would become incomplete orbits.".to_string(),
        1 => "1 tier would become incomplete orbits.".to_string(),
        _ => format!("{incomplete} tiers would become incomplete orbits."),
    }
}

/// A dry run of Apply Symmetry with the typed `order_text` and `mirror`.
fn symmetry_preview(design: &Design, order_text: &str, mirror: bool) -> SymmetryPreview {
    let Some(symmetry_order) = symmetry_order_from_text(order_text) else {
        return SymmetryPreview::Refused(UNREADABLE_ORDER_TEXT.to_string());
    };
    if symmetry_order == design.meta.symmetry_order && mirror == design.meta.mirror {
        return SymmetryPreview::Unchanged;
    }
    // An order the edit refuses is never counted over: the orbit count below grows with the
    // square of the order.
    let edit = Edit::SetSchedule {
        gear_teeth: design.meta.gear_teeth,
        symmetry_order,
        mirror,
    };
    if let Some(message) = edit_refusal(design, edit) {
        return SymmetryPreview::Refused(message);
    }
    SymmetryPreview::Effect(incomplete_text(tiers_incomplete_under_proposed_symmetry(
        design,
        symmetry_order,
        mirror,
    )))
}

/// Puts `preview` on the confirm strip and answers whether there is a change to show: an
/// unchanged pair clears the strip.
fn show_symmetry_preview(ui: &MainWindow, preview: &SymmetryPreview) -> bool {
    let (text, refused, shown) = match preview {
        SymmetryPreview::Unchanged => ("", false, false),
        SymmetryPreview::Refused(reason) => (reason.as_str(), true, true),
        SymmetryPreview::Effect(effect) => (effect.as_str(), false, true),
    };
    let editor = ui.global::<EditorModel>();
    editor.set_symmetry_preview_text(text.into());
    editor.set_symmetry_preview_refused(refused);
    shown
}

/// The list of the cutter's own materials a pick is read against.
fn pick_catalog(render_ctx: &Mutex<RenderContext>) -> Arc<Vec<GemMaterial>> {
    RenderContext::custom_catalog(render_ctx)
}

/// What one explicit "use this" action asks of the design on the bench
/// ([`apply_explicit_edits`]); a field left `None` asks nothing of that part.
#[derive(Clone, Copy)]
pub(super) struct ExplicitChoice<'a> {
    /// The material to use, by name (the design's material becomes `named_material` of it).
    pub(super) name: Option<&'a str>,
    /// The design's girdle width in millimetres; only a positive, finite width counts.
    pub(super) width_mm: Option<f64>,
    /// The preform to give the design (the Rough Planner's planned piece of rough).
    pub(super) preform: Option<&'a PreformSpec>,
    /// The stone's crystal orientation in the design's own frame (the Rough Planner's hand-off):
    /// written as the design's Crystal Axis with the override on, in the same edit. `None`
    /// writes nothing.
    pub(super) orientation: Option<&'a CrystalOrientation>,
    /// The orientation rule the stone was planned under, kept on the design for the cutting
    /// sheet. Written together with `orientation` (a stone that arrives with its axis replaces
    /// any record an earlier hand-off left; `None` clears it); ignored without `orientation`.
    pub(super) axis_plan: Option<&'a CrystalAxisPlan>,
    /// The color variant to give the material (the Material Reference's route). Read only
    /// together with `name`.
    pub(super) variant: Option<&'a VariantChoice>,
    /// What the render and the material list take once the design has taken the choice (the
    /// planner's adopted color). It never runs when the apply is refused.
    pub(super) install: Option<&'a dyn Fn()>,
}

/// The edits one explicit "use this material / width / preform" action makes to `design`: the
/// material edit when `name` is given and the selection [`named_material`] makes of it differs
/// from the design's, then the planned stone's edits (girdle width, preform, preform offset,
/// crystal axis and rule record) as [`planned_stone_edits`] gives them. Empty when the design
/// has all of it already.
pub(super) fn explicit_edits(
    design: &Design,
    name: Option<&str>,
    stone: &PlannedStone,
) -> Vec<Edit> {
    let mut edits = Vec::new();
    if let Some(name) = name {
        let material = named_material(&design.material, design.meta.refractive_index, name);
        if material != design.material {
            edits.extend(material_pick_edits(design, material));
        }
    }
    edits.extend(planned_stone_edits(design, stone));
    edits
}

/// An explicit "use this material / width / preform" action as ONE undoable design edit, never a
/// hidden preview: the material when `choice.name` is given and differs, the girdle width when
/// `choice.width_mm` is given, positive and differs, the preform when given and differs (with the
/// preform's vertical offset reset to 0, since a planned piece is positioned by its own planes).
/// See [`explicit_edits`].
///
/// Every route runs through here and in the same order: the design is asked first, and the
/// picture, the panel and `choice.install` change only after it took the edit.
///
/// Returns the same [`ExplicitApply`] codes as `EditorModel.apply_named_material`: `Library` when
/// the editor holds no design, `Busy` when the design could not be borrowed (refusal toasted,
/// nothing applied), else `Design` (also when the design already had everything).
///
/// Whether the viewport shows the editor's design is the caller's question, not asked here: the
/// Rough Planner applies a stone to a design it has just loaded, before the load's own refresh has
/// claimed the viewport.
pub(super) fn apply_explicit_edits(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    choice: &ExplicitChoice<'_>,
) -> ExplicitApply {
    let Ok(mut st) = state.try_borrow_mut() else {
        show_toast(ui, BUSY_EDIT_TEXT, MessageKind::Error);
        return ExplicitApply::Busy;
    };
    if !st.has_design {
        return ExplicitApply::Library;
    }
    let stone = PlannedStone {
        entry_id: 0,
        title: String::new(),
        preform: choice.preform.cloned(),
        girdle_mm: choice.width_mm.unwrap_or(0.0),
        orientation: choice.orientation.copied(),
        axis_plan: choice.axis_plan.cloned(),
        result_number: 0,
        stone_number: 0,
    };
    let mut edits = explicit_edits(
        &st.design,
        choice.name.filter(|_| choice.variant.is_none()),
        &stone,
    );
    if let (Some(name), Some(variant)) = (choice.name, choice.variant) {
        let mut material =
            named_material(&st.design.material, st.design.meta.refractive_index, name);
        material.color_variant_override = Some(variant.clone());
        if material != st.design.material {
            let steps = material_pick_edits(&st.design, material);
            edits.splice(0..0, steps);
        }
    }
    let install = || {
        if let Some(install) = choice.install {
            install();
        }
    };
    // The explicit "use this material" asks for that material in the picture, also when the
    // design has it already; a width or preform alone leaves a preview alone.
    let names_material = choice.name.is_some();
    let before = st.design.material.clone();
    if edits.is_empty() {
        install();
        if names_material && end_material_preview(ui, render_ctx) {
            guide::check_progress(ui, &st);
            // The resync borrows the editor state itself.
            drop(st);
            ui.global::<EditorModel>().invoke_resync_render_material();
        }
        return ExplicitApply::Design;
    }
    let edit = if edits.len() == 1 {
        edits.remove(0)
    } else {
        Edit::Batch(edits)
    };
    #[cfg(feature = "ui-harness")]
    let edit = crate::harness_support::material_edit_or_fault(edit);
    let finish_only = edit.keeps_masts();
    match st.apply(edit) {
        Ok(()) => {
            if names_material || st.design.material != before {
                end_material_preview(ui, render_ctx);
            }
            install();
            if choice.name.is_some() {
                // A Load Selected suggestion banner describes the material the design HAD;
                // this explicit pick must not leave that offer to overwrite it.
                ui.global::<EditorModel>()
                    .set_material_suggestion_name("".into());
                ui.global::<EditorModel>()
                    .set_material_suggestion_text("".into());
            }
            refresh_after_explicit_edit(
                ui,
                render_ctx,
                preview_state,
                solid_last_solved,
                &mut st,
                finish_only,
            );
            guide::check_progress(ui, &st);
        }
        Err(e) => {
            show_toast(ui, &e.to_string(), MessageKind::Error);
            return ExplicitApply::Busy;
        }
    }
    ExplicitApply::Design
}

/// The refresh of an applied explicit edit. A material alone keeps the solve. A width or a preform
/// can move the masts of tiers cut to a size.
fn refresh_after_explicit_edit(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    st: &mut EditorState,
    finish_only: bool,
) {
    if finish_only {
        refresh_editor_panel_finish_only(ui, render_ctx, st);
        submit_preview_replan(
            ui,
            render_ctx,
            preview_state,
            solid_last_solved,
            st,
            BTreeSet::new(),
            false,
        );
    } else {
        refresh_after_size_edit(ui, render_ctx, preview_state, solid_last_solved, st);
    }
}

/// Ends the material preview after an edit or explicit pick of the design's material: the view
/// follows the design again, its view color is cleared and a toast says so. Returns whether it
/// did. Call it before the panel refresh, whose material sync reads the link.
///
/// Nothing changes while the view already follows the design, or while the viewport holds a
/// library design's or a render job's stone: that preview is not the editor design's to end.
pub(super) fn end_material_preview(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
) -> bool {
    let model = ui.global::<ViewportModel>();
    let linked = model.get_viewport_material_linked();
    let owner = RenderContext::lock(render_ctx).planes_owner;
    if !preview_ends(linked, owner) {
        return false;
    }
    model.set_viewport_material_linked(true);
    render_body_color::clear_view_color(render_ctx);
    show_toast(ui, VIEW_FOLLOWS_DESIGN, MessageKind::Info);
    true
}

/// Whether a material edit of the editor's design ends a preview: there is one (`linked` is
/// false) and the viewport's planes are not a library row's or a render job's.
const fn preview_ends(linked: bool, owner: PlanesOwner) -> bool {
    !linked
        && !matches!(
            owner,
            PlanesOwner::Catalogue { .. } | PlanesOwner::Job { .. }
        )
}

/// `EditorModel.apply_named_material`: an explicit "use this material" action as ONE undoable
/// design edit (the material, plus the girdle width when the caller gives one), never as a
/// hidden preview. Returns an [`ExplicitApply`] code: `Library` when no editable design is on the
/// viewport (a library design is shown, so the caller uses the library view selection instead),
/// `Busy` when the waiting edits could not be settled or the design could not be borrowed (the
/// reason is on screen, nothing applied). `Job` while a render job's view shows: nothing is
/// applied, and `apply_explicit_material` tells the cutter. The work is [`apply_explicit_edits`].
fn setup_apply_named_material_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    register_reference_variant(state, render_ctx, preview_state, solid_last_solved);
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_apply_named_material(
        move |name: SharedString, width_mm: f32| -> i32 {
            let Some(ui) = ui_weak.upgrade() else {
                return ExplicitApply::Library.code();
            };
            let viewport = ui.global::<ViewportModel>();
            if let Some(answer) = ExplicitApply::for_picture(
                viewport.get_view_owner(),
                viewport.get_shows_editor_design(),
            ) {
                return answer.code();
            }
            if !drain_pending_edits(&ui) {
                return ExplicitApply::Busy.code();
            }
            let choice = ExplicitChoice {
                name: Some(name.as_str()),
                width_mm: (width_mm > 0.0).then(|| f64::from(width_mm)),
                preform: None,
                orientation: None,
                axis_plan: None,
                variant: None,
                install: None,
            };
            apply_explicit_edits(
                &ui,
                &state,
                &render_ctx,
                &preview_state,
                &solid_last_solved,
                &choice,
            )
            .code()
        },
    );
}

fn register_reference_variant(
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    crate::gui::material_reference::install_variant_apply(move |ui, name, variant| {
        if !ui.global::<ViewportModel>().get_shows_editor_design() {
            return ExplicitApply::Library;
        }
        if !drain_pending_edits(ui) {
            return ExplicitApply::Busy;
        }
        let choice = ExplicitChoice {
            name: Some(name),
            width_mm: None,
            preform: None,
            orientation: None,
            axis_plan: None,
            variant,
            install: None,
        };
        apply_explicit_edits(
            ui,
            &state,
            &render_ctx,
            &preview_state,
            &solid_last_solved,
            &choice,
        )
    });
}

/// The edit "Set Material" on a guess makes: only the name changes, through the shared material
/// transition, so the confirmed material's look switches on in the same undo step, as in the
/// browser.
fn guessed_material_edit(design: &Design, name: &str) -> Edit {
    let mut material = design.material.clone();
    material.name = Some(name.to_owned());
    material_pick_edit(design, material)
}

/// "Set material" on an inferred-material guess, which is shown as a guess and never as a fact.
/// Writes `name` into the design's [`pleochroma_cut_core::MaterialSelection`] as one undoable
/// edit ([`guessed_material_edit`]). Only the name changes: the specific gravity and RI
/// override are kept. Once a name is set, `view::inspector::refresh_design_settings` stops guessing, so the guess
/// label disappears and the next save writes the confirmed name.
pub(in crate::gui::editor) fn setup_material_guess_set_callback(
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
        .on_set_material_from_guess(move |name: SharedString| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !drain_pending_edits(&ui) {
                return;
            }
            let Ok(mut st) = state.try_borrow_mut() else {
                show_toast(&ui, BUSY_EDIT_TEXT, MessageKind::Warning);
                return;
            };
            // The name the design has already: no edit, no undo step and no new picture.
            if st.design.material.name.as_deref() == Some(name.as_str()) {
                return;
            }
            let before = st.design.material.clone();
            let edit = guessed_material_edit(&st.design, &name);
            match st.apply(edit) {
                Ok(()) => {
                    let followed =
                        st.design.material != before && end_material_preview(&ui, &render_ctx);
                    // A material name change never moves a mast: a solved design stays solved.
                    refresh_editor_panel_finish_only(&ui, &render_ctx, &mut st);
                    // same reasoning as the material row's
                    // matching clear -- this is a second path that sets the design's
                    // material directly, so a stale Load Selected suggestion banner
                    // must not survive it either.
                    ui.global::<EditorModel>()
                        .set_material_suggestion_name("".into());
                    ui.global::<EditorModel>()
                        .set_material_suggestion_text("".into());
                    submit_preview_replan(
                        &ui,
                        &render_ctx,
                        &preview_state,
                        &solid_last_solved,
                        &st,
                        BTreeSet::new(),
                        false,
                    );
                    // One toast: the end of a preview has told its own.
                    if !followed {
                        show_toast(&ui, &format!("Material set to {name}."), MessageKind::Success);
                    }
                }
                Err(e) => show_toast(&ui, &e.to_string(), MessageKind::Error),
            }
        });
}

/// The design settings panel's Symmetry/Mirror "Apply": a wholesale [`Edit::SetSchedule`] that
/// keeps the current gear. Gear changes go through [`setup_gear_apply_callback`], which needs the
/// remap confirmation. It answers `true` when the design has the asked symmetry afterwards; the
/// present symmetry makes no edit. Also registers
/// [`EditorModel::on_request_symmetry_preview`], a dry run of the same change that says why it
/// cannot be applied, or counts the tiers which would become incomplete orbits, as the Symmetry
/// Order is entered or Mirror is toggled, before Apply is clicked.
pub(in crate::gui::editor) fn setup_apply_symmetry_callback(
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
    // Cloned before `on_apply_symmetry` below moves the original `state` into its closure.
    let state_preview = Rc::clone(&state);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_apply_symmetry(
        move |symmetry_order_text: SharedString, mirror: bool| {
            let Some(ui) = ui_weak.upgrade() else {
                return false;
            };
            if !drain_pending_edits(&ui) {
                return false;
            }
            let Some(symmetry_order) = symmetry_order_from_text(&symmetry_order_text) else {
                show_toast(&ui, UNREADABLE_ORDER_TEXT, MessageKind::Error);
                return false;
            };
            let Ok(mut st) = state.try_borrow_mut() else {
                show_toast(&ui, BUSY_EDIT_TEXT, MessageKind::Warning);
                return false;
            };
            if symmetry_preview(&st.design, &symmetry_order_text, mirror)
                == SymmetryPreview::Unchanged
            {
                return true;
            }
            let gear_teeth = st.design.meta.gear_teeth;
            match st.apply(Edit::SetSchedule {
                gear_teeth,
                symmetry_order,
                mirror,
            }) {
                Ok(()) => {
                    // Symmetry/mirror can move every tier's index-wheel position, not
                    // tracked precisely here, so force a full (non-blocking) solve --
                    // and trust no cached mast either.
                    refresh_editor_panel_stale(
                        &ui,
                        &render_ctx,
                        &st,
                        &(0..st.design.tiers.len()).collect(),
                    );
                    submit_preview_replan(
                        &ui,
                        &render_ctx,
                        &preview_state,
                        &solid_last_solved,
                        &st,
                        BTreeSet::new(),
                        true,
                    );
                    true
                }
                Err(e) => {
                    show_toast(&ui, &e.to_string(), MessageKind::Error);
                    false
                }
            }
        },
    );

    let ui_weak_preview = ui.as_weak();
    ui.global::<EditorModel>().on_request_symmetry_preview(
        move |symmetry_order_text: SharedString, mirror: bool| -> bool {
            let Some(ui) = ui_weak_preview.upgrade() else {
                return false;
            };
            // While the design is in use the last preview stays, and the proposal with it; the
            // next change asks again.
            let Ok(st) = state_preview.try_borrow() else {
                return true;
            };
            let preview = symmetry_preview(&st.design, &symmetry_order_text, mirror);
            drop(st);
            show_symmetry_preview(&ui, &preview)
        },
    );
}

#[cfg(test)]
mod tests;
