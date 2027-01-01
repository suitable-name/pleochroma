//! Pushes the Design settings dialog's state.
//!
//! The editable fields of one group (gear, symmetry, details) are re-seeded only when that
//! group changed in the design; the printed proportions follow their own group.

use crate::{AppWindow, DesignSettingsModel, app::state::DesignState, editor::inspector::PushCtx};
use pleochroma_editor::{material::gear_index_from_teeth, scratch::ScratchGroup};
use pleochroma_web_core::typed_forms::{details_texts, printed_texts};
use slint::{ComponentHandle, SharedString};

/// Seeds the printed-proportions fields from the design's stored figures.
pub(super) fn seed_printed(model: &DesignSettingsModel<'_>, design: Option<&DesignState>) {
    let props = design.and_then(|d| d.session.printed_proportions());
    let [volume, length, crown, pavilion, height] = printed_texts(props.as_ref());
    model.set_printed_vol_w3(volume.into());
    model.set_printed_lw(length.into());
    model.set_printed_cw(crown.into());
    model.set_printed_pw(pavilion.into());
    model.set_printed_hw(height.into());
}

/// Blank: no design is loaded.
pub fn clear(ui: &AppWindow) {
    let model = ui.global::<DesignSettingsModel>();
    model.set_open(false);
    model.set_gear_remap_open(false);
    model.set_symmetry_preview_text(SharedString::new());
    seed_printed(&model, None);
}

/// One refresh of the dialog.
pub fn push(pcx: &PushCtx<'_>) {
    let model = pcx.ui.global::<DesignSettingsModel>();
    let design = pcx.design;

    if pcx.delta.changed(ScratchGroup::Gear) {
        model.set_gear_index(gear_index_from_teeth(design.meta.gear_teeth));
        model.set_gear_custom_text(design.meta.gear_teeth.to_string().into());
        model.set_gear_pending(false);
    }
    if pcx.delta.changed(ScratchGroup::Symmetry) {
        model.set_symmetry_order_text(design.meta.symmetry_order.to_string().into());
        model.set_mirror(design.meta.mirror);
        // Whatever the last typed-but-unapplied preview said no longer applies.
        model.set_symmetry_preview_text(SharedString::new());
        model.set_symmetry_pending(false);
    }
    if pcx.delta.changed(ScratchGroup::Meta) {
        let texts = details_texts(design);
        model.set_title(texts.title.into());
        model.set_extra_headers(texts.headers.into());
        model.set_footnotes(texts.footnotes.into());
        model.set_gear_index_offset(texts.offset.into());
        model.set_meta_pending(false);
    }
    if pcx.delta.changed(ScratchGroup::Printed) {
        seed_printed(&model, Some(pcx.design_state));
        model.set_printed_pending(false);
    }
}
