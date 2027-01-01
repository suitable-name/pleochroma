//! The Design settings dialog: the schedule-wide index gear, symmetry and mirror, the title /
//! header / footnote lines, and the printed proportions. The material, the refractive-index
//! override and the body color live on the inspector's Stone tab (`crate::editor::stone`); the
//! dialog's Material line points there.
//!
//! The dialog opens from Design > Design Settings...
//!
//! Every Apply is one undoable `EditorSession` edit (a gear change is one batch of the
//! index remap and the schedule change, after a confirmation that previews the remap).
//! The details and the printed proportions are also applied by every other action and when
//! the dialog closes ([`settle_details`]); gear and symmetry only by their buttons.
//! [`push`] seeds the dialog's fields from the design group by group
//! (`pleochroma_editor::scratch`), so an unrelated edit never discards what is being
//! typed.
//!
//! `machine` is the Preferences dialog's Faceting Machine preference, a per-user setting
//! stored in the settings payload, not a design edit.

mod gear;
pub mod machine;
mod push;

pub use push::{clear, push};

use crate::{
    AppWindow, DesignSettingsModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::{
        edit::Dirty,
        inspector::{self, finish, finish_no_tier, finish_size},
    },
};
use pleochroma_cut_core::Edit;
use pleochroma_editor::{
    printed_proportions::parse_printed_proportions_form,
    view_model::row_format::tiers_incomplete_under_proposed_symmetry,
};
use pleochroma_web_core::typed_forms::{DetailsTexts, details_edit, printed_texts};
use slint::ComponentHandle;

/// The symmetry order the field holds, if it is a positive whole number.
fn parse_symmetry(text: &str) -> Option<u32> {
    text.trim().parse::<u32>().ok().filter(|&order| order >= 1)
}

/// Apply Symmetry: the order and mirror, keeping the design's current gear (only a gear
/// change goes through the remap confirmation).
fn apply_symmetry(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<DesignSettingsModel>();
    let Some(symmetry_order) = parse_symmetry(&model.get_symmetry_order_text()) else {
        show_message(
            ctx,
            MessageKind::Error,
            "Symmetry order must be a positive whole number.",
        );
        return;
    };
    let mirror = model.get_mirror();
    let result = {
        let mut app = ctx.state.borrow_mut();
        let Some(design_state) = app.design.as_mut() else {
            return;
        };
        let gear_teeth = design_state.session.design.meta.gear_teeth;
        design_state
            .session
            .apply(Edit::SetSchedule {
                gear_teeth,
                symmetry_order,
                mirror,
            })
            .map(|_| ())
    };
    match result {
        Ok(()) => {
            model.set_symmetry_pending(false);
            // Symmetry can move every tier's index positions, untracked: trust no mast.
            finish(ctx, Dirty::All);
        }
        Err(e) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// The symmetry field or the mirror switch changed: previews how many tiers would be left
/// with an incomplete orbit.
fn symmetry_edited(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<DesignSettingsModel>();
    let text = parse_symmetry(&model.get_symmetry_order_text()).map_or_else(String::new, |order| {
        let app = ctx.state.borrow();
        let incomplete = app.design.as_ref().map_or(0, |d| {
            tiers_incomplete_under_proposed_symmetry(&d.session.design, order, model.get_mirror())
        });
        match incomplete {
            0 => "No tiers would become incomplete orbits.".to_string(),
            1 => "1 tier would become an incomplete orbit.".to_string(),
            n => format!("{n} tiers would become incomplete orbits."),
        }
    });
    model.set_symmetry_preview_text(text.into());
}

/// Apply Details: the title (the first header that is no marker), the further header lines,
/// the footnotes and the gear index offset, as one edit of what was typed. `false`: refused,
/// and the reason is on screen.
fn put_details(ctx: &Ctx) -> bool {
    let Some(ui) = ctx.ui.upgrade() else {
        return true;
    };
    let model = ui.global::<DesignSettingsModel>();
    let typed = DetailsTexts {
        title: model.get_title().into(),
        headers: model.get_extra_headers().into(),
        footnotes: model.get_footnotes().into(),
        offset: model.get_gear_index_offset().into(),
    };
    let result = {
        let mut app = ctx.state.borrow_mut();
        let Some(design_state) = app.design.as_mut() else {
            return true;
        };
        let held = design_state.session.design.meta.gear_index_offset.to_bits();
        details_edit(&design_state.session.design, &typed).and_then(|edit| {
            let Some(edit) = edit else {
                return Ok(None);
            };
            design_state
                .session
                .apply(edit)
                .map_err(|e| e.to_string())?;
            let now = design_state.session.design.meta.gear_index_offset.to_bits();
            Ok(Some(held != now))
        })
    };
    match result {
        Ok(turned) => {
            model.set_meta_pending(false);
            // A new offset is an input of the tiers cut to a size; the texts move nothing.
            match turned {
                Some(true) => finish_size(ctx),
                Some(false) => finish_no_tier(ctx),
                None => {}
            }
            true
        }
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            false
        }
    }
}

/// The five figures a design file carries in its `[source]` table. `pressed` is the Apply
/// button: without it, untouched texts are left alone and success is not announced. `false`:
/// refused, and the reason is on screen.
fn put_printed(ctx: &Ctx, pressed: bool) -> bool {
    let Some(ui) = ctx.ui.upgrade() else {
        return true;
    };
    let model = ui.global::<DesignSettingsModel>();
    let texts = [
        model.get_printed_vol_w3(),
        model.get_printed_lw(),
        model.get_printed_cw(),
        model.get_printed_pw(),
        model.get_printed_hw(),
    ];
    let shown = {
        let app = ctx.state.borrow();
        let Some(design_state) = app.design.as_ref() else {
            return true;
        };
        printed_texts(design_state.session.printed_proportions().as_ref())
    };
    if !pressed && texts.iter().zip(&shown).all(|(typed, held)| typed.as_str() == held) {
        return true;
    }
    let [volume, length, crown, pavilion, height] = &texts;
    let props = match parse_printed_proportions_form(volume, length, crown, pavilion, height) {
        Ok(props) => props,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            return false;
        }
    };
    let has_any = props.vol_w3.is_some()
        || props.lw.is_some()
        || props.cw.is_some()
        || props.pw.is_some()
        || props.hw.is_some();
    let result = {
        let mut app = ctx.state.borrow_mut();
        let Some(design_state) = app.design.as_mut() else {
            return true;
        };
        design_state
            .session
            .set_printed_proportions(has_any.then_some(props))
    };
    let changed = match result {
        Ok(change) => change.is_some(),
        Err(error) => {
            show_message(ctx, MessageKind::Error, &error.to_string());
            return false;
        }
    };
    push::seed_printed(&model, ctx.state.borrow().design.as_ref());
    model.set_printed_pending(false);
    if changed {
        finish_no_tier(ctx);
    }
    if pressed {
        show_message(
            ctx,
            MessageKind::Success,
            if has_any {
                "Printed proportions saved with the design."
            } else {
                "Printed proportions cleared."
            },
        );
    }
    true
}

/// Applies the typed details and printed figures without their buttons. `false`: one was
/// refused.
pub fn settle_details(ctx: &Ctx) -> bool {
    put_details(ctx) && put_printed(ctx, false)
}

/// Registers the dialog's callbacks.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<DesignSettingsModel>();
    let c = ctx.clone();
    model.on_apply_symmetry(move || {
        if crate::editor::settle_typed(&c) {
            apply_symmetry(&c);
        }
    });
    let c = ctx.clone();
    model.on_symmetry_edited(move || symmetry_edited(&c));
    let c = ctx.clone();
    model.on_apply_meta(move || {
        let _ = put_details(&c);
    });
    let c = ctx.clone();
    model.on_apply_printed(move || {
        let _ = put_printed(&c, true);
    });
    let c = ctx.clone();
    model.on_closed(move || {
        // Texts of a design that was replaced must not reach the new one.
        inspector::refresh(&c);
        let _ = settle_details(&c);
    });
    gear::wire(&model, ctx);
}
