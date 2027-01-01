//! The Stone tab's material edits: the Material list pick, the typed RI override and a
//! body color tile pick. Each control applies only its own value; a pick of another material
//! never carries an index.
//!
//! The typed index waits in a [`TypedDraft`] for the document it was typed for.
//! [`settle_index`] applies it on Enter, on leaving the field and before a pick, another tab
//! or an action that reads or steps the design.
//!
//! [`apply_selection`] is one material combo pick (`combo_pick_edit`, the desktop's too): the
//! material and, when the pick changes the stone's look (precious opal's play-of-color,
//! labradorite's schiller, moonstone's adularescence, white opal's milky body), the render
//! effects in the same undo step. A pick of a zoned custom material drops the color fields,
//! whose color is the material's zones.

use super::colors;
use crate::{
    AppWindow, StoneModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        state::DesignState,
    },
    editor::inspector::{finish_no_tier, refresh},
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{Design, MaterialSelection};
use pleochroma_editor::{
    HistoryDesignId,
    material::{design_material_name_from_index, design_material_options},
    material_pick::{
        CustomRiQuestion, combo_pick_edit, picked_selection, repeats_selection,
        typed_index_selection,
    },
};
use pleochroma_web_core::{material_pick::pick_edit_for, typed_draft::TypedDraft};
use slint::ComponentHandle;
use std::cell::RefCell;

thread_local! {
    /// The index typed and not applied yet, with the document (`WebApp::design_epoch`) it was
    /// typed for.
    static TYPED_INDEX: RefCell<TypedDraft<u64>> = RefCell::default();
    /// The open question "Custom RI..." of the Material list.
    static CUSTOM_INDEX: CustomRiQuestion = CustomRiQuestion::default();
}

/// Whether the cutter picked "Custom RI..." for the design `id` and has not typed the index
/// yet.
pub(super) fn custom_index_pending(id: &HistoryDesignId) -> bool {
    CUSTOM_INDEX.with(|question| question.is_open_for(id))
}

/// Puts `material` on the design as one material pick edit ([`combo_pick_edit`]). `false`: the
/// design has it already.
fn apply_material(
    design_state: &mut DesignState,
    material: MaterialSelection,
    custom: &[GemMaterial],
) -> Result<bool, String> {
    let edit = combo_pick_edit(&design_state.session.design, material, custom);
    if repeats_selection(&design_state.session.design, &edit) {
        return Ok(false);
    }
    design_state
        .session
        .apply(edit)
        .map(|_| true)
        .map_err(|e| e.to_string())
}

/// Applies the selection `make` builds from the design and the rows of the Material list as one
/// material pick edit ([`combo_pick_edit`]). A selection the design has already changes nothing.
/// A refusal shows the message and opens the RI override row.
fn apply_selection(
    ctx: &Ctx,
    make: impl FnOnce(&Design, &[String]) -> Result<MaterialSelection, String>,
) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<StoneModel>();
    let result = {
        let mut borrowed = ctx.state.borrow_mut();
        let app = &mut *borrowed;
        let options = design_material_options(&app.custom_materials);
        let custom = &app.custom_materials;
        let Some(design_state) = app.design.as_mut() else {
            return;
        };
        make(&design_state.session.design, &options)
            .and_then(|material| apply_material(design_state, material, custom))
    };
    match result {
        // No step, but an ended "Custom RI..." question still has to leave the screen.
        Ok(false) => refresh(ctx),
        Ok(true) => finish_no_tier(ctx),
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            model.set_ri_open(true);
            refresh(ctx);
        }
    }
}

/// The Material list picked a row. "Custom RI..." only asks for the index: nothing changes
/// until it is typed.
fn pick_material(ctx: &Ctx, row: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<StoneModel>();
    let color = model.get_color_index();
    let asked = {
        let app = ctx.state.borrow();
        let options = design_material_options(&app.custom_materials);
        app.design.as_ref().is_some_and(|design_state| {
            let session = &design_state.session;
            CUSTOM_INDEX.with(|question| {
                question.note_pick(&session.design, &session.current_design_id(), row, &options)
            })
        })
    };
    if asked {
        refresh(ctx);
        return;
    }
    apply_selection(ctx, |design, options| {
        let name = design_material_name_from_index(row, options);
        let picked = picked_selection(design, name.as_deref());
        // The tile row the user saw decides the color (a Custom row keeps the design's own).
        Ok(colors::material_for_apply(picked, color, &design.material))
    });
}

/// The RI Override field's text and problem for document `epoch`: the typed text and why it was
/// refused, else `design_text` and "".
pub(super) fn field_text(epoch: u64, design_text: &str) -> (String, String) {
    TYPED_INDEX.with_borrow(|draft| {
        draft.text_for(&epoch).map_or_else(
            || (design_text.to_owned(), String::new()),
            |text| (text.to_owned(), draft.problem_for(&epoch).to_owned()),
        )
    })
}

/// A key was typed in the RI Override field.
fn type_index(ctx: &Ctx, text: &str) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<StoneModel>();
    let stored = model.get_design_ri_text();
    let epoch = ctx.state.borrow().design_epoch;
    TYPED_INDEX.with_borrow_mut(|draft| draft.typed(epoch, text, &stored));
    model.set_ri_problem("".into());
}

/// Applies the typed index as one undo step; nothing typed is done at once. `false`: it was
/// refused, and the reason is on screen.
pub fn settle_index(ctx: &Ctx) -> bool {
    let epoch = ctx.state.borrow().design_epoch;
    let held = TYPED_INDEX.with_borrow_mut(|draft| {
        let held = draft.text_for(&epoch).is_some();
        if !held {
            // A text of another document goes with it.
            draft.discard();
        }
        held
    });
    if !held {
        return true;
    }
    // Read before the draft is borrowed: the question belongs to the design as it is now.
    let asked = ctx
        .state
        .borrow()
        .design
        .as_ref()
        .is_some_and(|design| custom_index_pending(&design.session.current_design_id()));
    let mut applied = false;
    let settled = TYPED_INDEX.with_borrow_mut(|draft| {
        draft.settle(|_, text| {
            let mut borrowed = ctx.state.borrow_mut();
            let app = &mut *borrowed;
            let Some(design_state) = app.design.as_mut() else {
                return Ok(());
            };
            let Some(material) =
                typed_index_selection(&design_state.session.design, asked, text)?
            else {
                return Ok(());
            };
            applied = apply_material(design_state, material, &app.custom_materials)?;
            Ok(())
        })
    });
    // The refresh reads the draft, so it runs after the borrow of it has ended.
    match settled {
        Ok(()) => {
            if applied {
                finish_no_tier(ctx);
            } else {
                refresh(ctx);
            }
            true
        }
        Err(reason) => {
            if let Some(ui) = ctx.ui.upgrade() {
                ui.global::<StoneModel>().set_ri_open(true);
            }
            refresh(ctx);
            show_message(ctx, MessageKind::Error, &reason);
            false
        }
    }
}

/// Escape in the RI Override field: the typed text goes, and an open "Custom RI..." question
/// ends.
fn dismiss_index(ctx: &Ctx) {
    TYPED_INDEX.with_borrow_mut(TypedDraft::discard);
    CUSTOM_INDEX.with(CustomRiQuestion::withdraw);
    refresh(ctx);
}

/// The body color tile of row `row` was picked.
fn pick_color(ctx: &Ctx, row: i32) {
    apply_selection(ctx, |design, _| {
        Ok(colors::material_for_apply(
            design.material.clone(),
            row,
            &design.material,
        ))
    });
}

/// "Set Material" on the inferred-material guess: only the NAME changes ("confirm the
/// guess", not "reconfigure the material"), applied through [`pick_edit_for`] so the
/// confirmed material's look switches on in the same undo step.
fn set_material_from_guess(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let name = ui.global::<StoneModel>().get_guess_name().to_string();
    if name.is_empty() {
        return;
    }
    let result = {
        let mut app = ctx.state.borrow_mut();
        let Some(design_state) = app.design.as_mut() else {
            return;
        };
        let mut material = design_state.session.design.material.clone();
        material.name = Some(name.clone());
        let edit = pick_edit_for(&design_state.session.design, material);
        design_state.session.apply(edit).map(|_| ())
    };
    match result {
        Ok(()) => {
            finish_no_tier(ctx);
            show_message(
                ctx,
                MessageKind::Success,
                &format!("Material set to {name}."),
            );
        }
        Err(e) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// Registers the material callbacks: the Material list pick, the RI override and the Color pick
/// each apply their own value, a pick after the typed index; the guess badge's button sets the
/// guessed name.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<StoneModel>();
    let c = ctx.clone();
    model.on_material_picked(move |row| {
        if settle_index(&c) {
            pick_material(&c, row);
        }
    });
    let c = ctx.clone();
    model.on_ri_typed(move |text| type_index(&c, &text));
    let c = ctx.clone();
    model.on_ri_accepted(move || {
        let _ = settle_index(&c);
    });
    let c = ctx.clone();
    model.on_ri_dismissed(move || dismiss_index(&c));
    let c = ctx.clone();
    model.on_color_picked(move |row| {
        if settle_index(&c) {
            pick_color(&c, row);
        }
    });
    let c = ctx.clone();
    model.on_set_material_from_guess(move || {
        if settle_index(&c) {
            set_material_from_guess(&c);
        }
    });
}
