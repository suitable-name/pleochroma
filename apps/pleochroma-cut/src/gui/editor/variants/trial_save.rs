//! Saves a design of another view as a variant: a trial (named "Trial N") or a path of Design
//! Paths (named by its title).
//!
//! The design is that one, not the open design. When the name is taken the variant gets the
//! next free "Variant N"; the save job decides that from the list it reads with the insert.
//! The note goes along. The library is written on a worker thread, as for every save here.

use super::{
    Deps, Origin, VariantsHandle,
    actions::{carry_out, is_busy, set_busy},
    adopt_open_design, capture, identity_of,
    jobs::landing,
    store, unix_now,
};
use crate::{
    MainWindow,
    gui::{
        background::{Lost, run_in_background},
        messages::MessageKind,
        show_toast,
        vault_desk,
    },
};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    trials::other_design_refusal,
    variants::{
        landing::after_extra_save,
        rows::{self, SavedVariant},
        texts::{EDITOR_BUSY_TEXT, NO_DESIGN_TEXT},
    },
};
use std::rc::Rc;

/// Saves `design`, a trial of the design opened at `design_epoch`, as a variant of the open
/// design. Refuses a trial of a design that is no longer open. `variants` is the handle the
/// calling view was given for this window; a handle of a released window saves nothing.
pub(in crate::gui::editor) fn save_design(
    ui: &MainWindow,
    variants: &VariantsHandle,
    design: Design,
    preferred_name: &str,
    note: &str,
    design_epoch: u64,
) {
    let Some(deps) = variants.upgrade() else {
        return;
    };
    if is_busy(ui, &deps) {
        return;
    }
    let Some(identity) = deps.with_state(identity_of) else {
        show_toast(ui, EDITOR_BUSY_TEXT, MessageKind::Info);
        return;
    };
    let Some(uuid) = identity.uuid else {
        show_toast(ui, NO_DESIGN_TEXT, MessageKind::Info);
        return;
    };
    if let Some(refusal) = other_design_refusal(design_epoch, identity.epoch) {
        show_toast(ui, refusal, MessageKind::Warning);
        return;
    }
    // The page starts over when it is about another design, before its branch is read.
    adopt_open_design(ui, &deps);
    let note = rows::clean_note(note).ok().flatten();
    let parent = deps.page.borrow().branch.get(&uuid, identity.epoch);
    let Some(origin) = deps.origin() else {
        show_toast(ui, EDITOR_BUSY_TEXT, MessageKind::Info);
        return;
    };
    let Some(extras) = deps.with_state(|state| state.file_extras.clone()) else {
        show_toast(ui, EDITOR_BUSY_TEXT, MessageKind::Info);
        return;
    };
    set_busy(ui, &deps, true);
    let (preferred, now) = (preferred_name.to_owned(), unix_now());
    let done = landing(
        &deps,
        "The variant could not be saved",
        move |ui: &MainWindow, deps, answer| finish(ui, deps, &origin, answer),
    );
    let Some(vault) = vault_desk::vault() else {
        return done(ui, Err(Lost::Closed));
    };
    run_in_background(
        "variant-save-trial",
        ui,
        move || {
            let picture = capture::picture_png(&design);
            vault.write(|db| {
                let text = store::variant_text(&design, &extras, db)?;
                store::save(
                    db,
                    &store::SaveRequest {
                        uuid: &uuid,
                        name: store::VariantName::Preferred(&preferred),
                        note: note.as_deref(),
                        design_text: &text,
                        picture_png: picture.as_deref(),
                        parent,
                        now,
                    },
                )
            })
        },
        done,
    );
}

/// [`save_design`]'s continuation. What the answer does is [`after_extra_save`]'s decision.
fn finish(
    ui: &MainWindow,
    deps: &Rc<Deps>,
    origin: &Origin,
    answer: Result<SavedVariant, String>,
) {
    carry_out(
        ui,
        deps,
        origin,
        after_extra_save(deps.standing(origin), answer),
    );
}
