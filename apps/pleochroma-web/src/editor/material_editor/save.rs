//! The Gem Material Editor's Save, Save & Apply and Delete.
//!
//! A save first checks everything that can refuse it (the kept zones, and for Save & Apply the
//! design's edit), then writes the record to the browser's custom-material library
//! (`storage::custom_materials::put`) against the record the page expects there, and only then
//! updates the page's lists. Save & Apply applies the material to the design as one undoable
//! edit (`pleochroma_web_core::material_apply`) only while the dialog, its fields, the design
//! and its revision are those the button was pressed for. The toast, the lesson events (a
//! saved material, the coefficient material, a changed per-axis curve), closing the dialog and
//! the refresh follow.

use std::rc::Rc;

use super::{Open, close_dialog, pattern::refresh_after_store, with_open};
use crate::{
    ColorPatternSectionModel, MaterialEditorModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::{guide::raise, inspector::finish_no_tier},
    storage::custom_materials,
};
use pleochroma_editor::{
    embedded_material::embedded_name_problem,
    guide::viewing_events::{AXIS_CURVE_SAVED, COEFFICIENT_MATERIAL_SAVED, CUSTOM_MATERIAL_SAVED},
    material_editor::{
        MaterialForm, PHYSICS_WITH_PATTERN_SENTENCE, ResolvedSave, check_zoning_fits,
        deleted_toast, save_failed_text, saved_toast, zone_colors::recolor_stored,
    },
};
use pleochroma_web_core::{
    custom_material_store::{
        StoredCustomMaterial,
        commit::{has_zones, kept_material, stored_for_save},
        shows_relative_to_stone,
    },
    material_apply::{PlannedApply, apply_plan, plan_apply},
};
use slint::ComponentHandle;

/// What a press of Save or Save & Apply writes, and what it was pressed for.
struct Press {
    /// The record to write.
    stored: StoredCustomMaterial,
    /// The record the page holds under that name, which the library must still hold.
    expected: Option<StoredCustomMaterial>,
    /// The form the record was made from.
    submitted: MaterialForm,
    /// The design edit of Save & Apply, `None` for Save.
    plan: Option<PlannedApply>,
    /// The design and its revision the edit was planned on.
    design: (u64, Option<u64>),
}

/// Everything a press of Save (`apply` false) or Save & Apply writes; `Err` is the refusal,
/// before anything was changed.
fn prepare(ctx: &Ctx, resolved: &ResolvedSave, apply: bool) -> Result<Press, String> {
    let name = resolved.record.name.as_str();
    let (origin, submitted) = with_open(|open: &Open| (open.origin.clone(), open.form.clone()))
        .ok_or("The material editor is closed.")?;
    let (expected, plan, design) = {
        let app = ctx.state.borrow();
        // The desktop's rule too: the library stores nothing under a selection name of the
        // open document's own materials.
        let held = app.design.iter().flat_map(|state| &state.carried);
        let aliases = held.map(|carried| carried.embedded.selection_name.as_str());
        if let Some(problem) = embedded_name_problem(name, aliases) {
            return Err(problem.to_owned());
        }
        let plan = apply
            .then(|| {
                let snapshot = resolved.record.as_library().try_snapshot();
                plan_apply(app.design.as_ref(), name, snapshot)
            })
            .transpose()?;
        let design = (app.design_epoch, app.generation());
        (app.custom_record(name).cloned(), plan, design)
    };
    // Zones kept from a replaced material the dialog was not opened on: the check box and the
    // form's own zone color spoke about the other material.
    let other_origin = origin
        .as_ref()
        .is_none_or(|origin| !origin.record.name.eq_ignore_ascii_case(name));
    let keeps_own = other_origin && expected.as_ref().is_some_and(has_zones);
    // The relative checkbox of the Color Pattern section writes `zoning_relative` of stored
    // zones without a stored pattern; a stored pattern carries its own setting.
    let relative = expected
        .as_ref()
        .filter(|record| !keeps_own && shows_relative_to_stone(record))
        .and_then(|_| {
            let ui = ctx.ui.upgrade()?;
            Some(
                ui.global::<ColorPatternSectionModel>()
                    .get_relative_to_stone(),
            )
        });
    let kept = kept_material(expected.as_ref(), origin.as_ref());
    let mut stored = stored_for_save(resolved.record.clone(), kept, relative);
    let bands = if keeps_own {
        resolved.base_rows()
    } else {
        resolved.zone_bands.clone()
    };
    if let Some(bands) = bands.as_deref() {
        recolor_stored(&mut stored.zoning_json, &mut stored.pattern_json, bands)?;
    }
    if let Some(zoning) = stored.zoning_json.as_deref() {
        check_zoning_fits(zoning, resolved.material.optical_character)?;
    }
    if resolved.is_physics && has_zones(&stored) {
        return Err(PHYSICS_WITH_PATTERN_SENTENCE.to_owned());
    }
    Ok(Press {
        stored,
        expected,
        submitted,
        plan,
        design,
    })
}

/// Writes `resolved` to the browser's library and the page's lists, then reports and closes.
///
/// The record written keeps the Color Pattern and color zones of [`kept_material`], and `put`
/// stamps its write time. The toast says whether it overwrote a stored material and, for
/// Save & Apply, that it was applied.
pub(super) fn write(ctx: &Ctx, resolved: ResolvedSave, apply: bool) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    ui.global::<MaterialEditorModel>().set_confirm_open(false);
    let press = match prepare(ctx, &resolved, apply) {
        Ok(press) => press,
        Err(sentence) => {
            let text = save_failed_text(&resolved.record.name, &sentence);
            show_message(ctx, MessageKind::Error, &text);
            return;
        }
    };
    let Some(session) = super::begin_write(ctx) else {
        return;
    };
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let outcome = custom_materials::put(&press.stored, press.expected.as_ref()).await;
        super::end_write(&ctx, &session);
        match outcome {
            Ok(committed) => saved(&ctx, &session, press, &committed, &resolved),
            Err(refusal) => super::save_refused(&ctx, &press.stored.record.name, &refusal),
        }
    });
}

/// `committed` is in the library: finishes what `press` asked for, as far as it still belongs
/// to the dialog and the design it was pressed for.
fn saved(
    ctx: &Ctx,
    session: &Rc<()>,
    press: Press,
    committed: &StoredCustomMaterial,
    resolved: &ResolvedSave,
) {
    let name = committed.record.name.as_str();
    let overwrote = press.expected.is_some();
    let current = super::is_draft(ctx, session, &press.submitted);
    super::follow_store(ctx, name, Some(committed));
    let apply = press.plan.is_some();
    let applied = press.plan.map(|plan| {
        let mut app = ctx.state.borrow_mut();
        if !current || (app.design_epoch, app.generation()) != press.design {
            return Err("The editor or the design changed while it was saving.".to_owned());
        }
        let design = app.design.as_mut().ok_or("No design is open.")?;
        apply_plan(design, plan)
    });
    // A dialog that was edited or whose apply was refused stays, on the saved material.
    let done = current && !matches!(applied, Some(Err(_)));
    if done {
        close_dialog(ctx);
    } else {
        super::keep_open(session, committed, press.submitted);
        super::pattern_changed(ctx);
    }
    let gravity = resolved.specific_gravity;
    if let Some(Err(reason)) = &applied {
        let toast = saved_toast(name, overwrote, false, gravity);
        show_message(
            ctx,
            MessageKind::Warning,
            &format!("{toast}. It was not applied. {reason}"),
        );
    } else {
        show_message(
            ctx,
            MessageKind::Success,
            &saved_toast(name, overwrote, apply, gravity),
        );
    }
    // A lesson step may wait for a material to be saved; the coefficients lesson waits for a
    // save that carries a typed curve, the axis-curves lesson for a changed per-axis one.
    if done {
        raise(ctx, CUSTOM_MATERIAL_SAVED);
        if resolved.typed_coefficients {
            raise(ctx, COEFFICIENT_MATERIAL_SAVED);
        }
        if resolved.axis_curve_changed {
            raise(ctx, AXIS_CURVE_SAVED);
        }
    }
    if matches!(applied, Some(Ok(()))) {
        finish_no_tier(ctx);
    } else {
        refresh_after_store(ctx);
    }
}

/// Deletes the stored custom material `name` from the library, the catalogue and the records,
/// closes the dialog that asked, shows the deleted toast and refreshes the Stone tab and the
/// render.
pub(super) fn delete_material(ctx: &Ctx, name: &str) {
    let Some(expected) = ctx.state.borrow().custom_record(name).cloned() else {
        return;
    };
    let Some(session) = super::begin_write(ctx) else {
        return;
    };
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let outcome = custom_materials::delete(&expected).await;
        super::end_write(&ctx, &session);
        if let Err(refusal) = outcome {
            super::refused(&ctx, &refusal);
            return;
        }
        let name = expected.record.name.as_str();
        super::follow_store(&ctx, name, None);
        let asked = with_open(|open| Rc::ptr_eq(&open.session, &session)).unwrap_or(false);
        if asked {
            close_dialog(&ctx);
        }
        show_message(&ctx, MessageKind::Info, &deleted_toast(name));
        refresh_after_store(&ctx);
    });
}
