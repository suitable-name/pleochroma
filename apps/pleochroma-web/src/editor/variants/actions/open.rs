//! Opening a variant and saving a given design as one.

use super::{adopt_open_design, carry_out, find_variant, thumbnail_masts};
use crate::{
    GuideModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::{
        edit::{Dirty, finish_edit, set_selection, with_app},
        variants::{
            Identity, entry_of, is_busy, open_design, publish_ui, refresh, set_busy, standing,
            start_operation, texts, unix_now, with_page,
        },
    },
};
use pleochroma_cut_core::{Design, native::CustomMaterialSnapshot};
use pleochroma_editor::{
    notes::with_notes,
    trials::other_design_refusal,
    variants::{
        ReplacementSource, capture, landing::after_extra_save, open_label, origin::Origin,
        replacement_edit,
        rows::{self, SavedVariant, VariantEntry},
    },
};
use pleochroma_vault::model::design_variant::NewVariant;
use slint::ComponentHandle;

/// How putting a variant in place ended.
enum Placed {
    /// The open design is the variant now.
    Done,
    /// It already was the same.
    AlreadyThere,
    /// It could not be done, with a sentence for the cutter.
    Refused(String),
}

/// Makes the open design the variant's, as one undo step worded `Open variant "<name>"`. The
/// caller has checked that the design is still the one the click was made on.
fn put_in_place(ctx: &Ctx, variant: &Design, name: &str) -> Placed {
    with_app(ctx, |app| {
        let Some(state) = app.design.as_mut() else {
            return Placed::Refused(texts::OPEN_DESIGN_CHANGED_TEXT.to_owned());
        };
        let flat_before = state.session.design.tiers.len();
        match replacement_edit(&state.session.design, variant) {
            Ok(None) => Placed::AlreadyThere,
            Ok(Some(edit)) => {
                let label = open_label(name);
                match state.session.try_apply_mapped(edit, Some(&label)) {
                    Ok((_change, renumbering)) => {
                        let design = &state.session.design;
                        let followed = app.selected_tier.and_then(|row| {
                            renumbering.map_table_row(
                                row,
                                flat_before,
                                design.tiers.len(),
                                design.concave_tiers.len(),
                            )
                        });
                        set_selection(app, followed);
                        Placed::Done
                    }
                    Err(error) => Placed::Refused(texts::refusal_text(&error)),
                }
            }
            Err(refusal) => Placed::Refused(refusal.sentence(ReplacementSource::Variant)),
        }
    })
}

/// "Open" on a row: replaces the open design with the variant.
pub(in crate::editor::variants) fn open_variant(ctx: &Ctx, key: &str) {
    if is_busy(ctx) {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if !ui.global::<GuideModel>().invoke_allows_history() {
        return;
    }
    let Some(variant) = find_variant(ctx, key) else {
        return;
    };
    let Some(open) = open_design(ctx) else {
        show_message(ctx, MessageKind::Info, texts::EDITOR_BUSY_TEXT);
        return;
    };
    let Some(uuid) = open.uuid else {
        show_message(ctx, MessageKind::Info, texts::NO_DESIGN_TEXT);
        return;
    };
    let Some(origin) = start_operation(ctx) else {
        return;
    };
    let c = ctx.clone();
    let id = variant.variant_id;
    crate::platform::spawn_local(async move {
        let answer = match crate::storage::library::load_variant(&uuid, id).await {
            Ok(Some(loaded)) => capture::stored_design_with_notes(&loaded.design_text)
                .map(|(design, data, notes)| (loaded.summary.name, design, data, notes)),
            Ok(None) => Err(texts::VARIANT_GONE_TEXT.to_owned()),
            Err(error) => Err(error.user_text()),
        };
        finish_open(&c, &origin, id, answer);
    });
}

/// Remembers that the open design of `origin` now comes from the variant `id`.
fn mark_branch(origin: &Origin, id: i64) {
    if let Some(uuid) = origin.design.uuid.as_deref() {
        with_page(|page| page.branch.set(uuid, origin.design.epoch, id));
    }
}

/// [`open_variant`]'s continuation; `origin` is where the click was made. Nothing of the
/// variant's material is looked at before the design is known to be the one of the click.
fn finish_open(
    ctx: &Ctx,
    origin: &Origin,
    id: i64,
    answer: Result<(String, Design, Option<CustomMaterialSnapshot>, String), String>,
) {
    if with_page(|page| page.ticket()) != origin.ticket {
        return;
    }
    set_busy(ctx, false);
    let (name, mut variant, data, notes) = match answer {
        Ok(loaded) => loaded,
        Err(reason) => {
            show_message(ctx, MessageKind::Error, &reason);
            refresh(ctx);
            return;
        }
    };
    let ticket = with_page(|page| page.ticket());
    if let Some(reason) = origin.open_refusal(ticket, open_design(ctx).as_ref()) {
        show_message(ctx, MessageKind::Warning, reason);
        return refresh(ctx);
    }
    // Data the library does not hold is the document's own, as after an open.
    let added = with_app(ctx, |app| app.hold_stored_material(&mut variant, data));
    let placed = put_in_place(ctx, &variant, &name);
    if !matches!(placed, Placed::Done)
        && let Some(added) = &added
    {
        with_app(ctx, |app| app.release_stored_material(&added.name));
    }
    match placed {
        Placed::Done => {
            finish_edit(ctx, Dirty::All);
            mark_branch(origin, id);
            let material_note = added
                .as_ref()
                .and_then(|held| held.problem_note.as_deref())
                .unwrap_or_default();
            let (message, warns) = with_notes(
                &texts::opened_text(&name),
                &[notes.as_str(), material_note],
            );
            let kind = if warns {
                MessageKind::Warning
            } else {
                MessageKind::Success
            };
            show_message(ctx, kind, &message);
        }
        Placed::AlreadyThere => {
            mark_branch(origin, id);
            let (message, warns) =
                with_notes(&texts::already_same_text(&name), &[notes.as_str()]);
            let kind = if warns {
                MessageKind::Warning
            } else {
                MessageKind::Info
            };
            show_message(ctx, kind, &message);
        }
        Placed::Refused(reason) => {
            show_message(ctx, MessageKind::Warning, &reason);
            // The list on screen may be another design's by now.
            return refresh(ctx);
        }
    }
    if let Some(ui) = ctx.ui.upgrade() {
        publish_ui(&ui);
    }
}

// --- saving another view's design ------------------------------------------------------------

/// Saves `design`, a trial's or a path's design, as a variant of the open design. `name` is the
/// name offered ("Trial 3", a path's title); a name already in use becomes the next free
/// "Variant N". `note` is stored with the variant; an empty one is none. Nothing changes in the
/// open design. `design_epoch` is the epoch `design` was made in: a design of one that is no
/// longer open is refused, as on the desktop.
pub fn save_design(
    ctx: &Ctx,
    design: Design,
    name: Option<&str>,
    note: &str,
    design_epoch: u64,
) {
    if is_busy(ctx) {
        return;
    }
    let start = {
        let Ok(app) = ctx.state.try_borrow() else {
            show_message(ctx, MessageKind::Info, texts::EDITOR_BUSY_TEXT);
            return;
        };
        let identity = Identity::of(&app);
        identity.uuid.clone().map(|uuid| {
            let file = app.design_file_material(&design);
            (identity, uuid, app.custom_materials.clone(), file)
        })
    };
    let Some((identity, uuid, custom, file)) = start else {
        show_message(ctx, MessageKind::Info, texts::NO_DESIGN_TEXT);
        return;
    };
    if let Some(refusal) = other_design_refusal(design_epoch, identity.epoch) {
        show_message(ctx, MessageKind::Warning, refusal);
        return;
    }
    adopt_open_design(ctx, &identity);
    let name = name
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned);
    let parent = with_page(|page| page.branch.get(&uuid, identity.epoch));
    let Some(origin) = start_operation(ctx) else {
        return;
    };
    let note = (!note.is_empty()).then(|| note.to_owned());
    let c = ctx.clone();
    crate::platform::spawn_local(async move {
        let written =
            file.and_then(|file| capture::stored_text(&file.design, file.snapshot.as_ref()));
        let answer = match written {
            Ok(text) => {
                let masts = thumbnail_masts(&design);
                let picture = crate::library::thumbs::render_png(&design, &masts, &custom);
                // The free name comes from the list as it is now; no other save of this page
                // runs while `busy` is on.
                match crate::storage::library::list_variants(&uuid).await {
                    Ok(summaries) => {
                        let list: Vec<VariantEntry> =
                            summaries.into_iter().map(entry_of).collect();
                        let chosen = name.as_deref().map_or_else(
                            || rows::default_name(&list),
                            |name| rows::name_not_taken(&list, name),
                        );
                        let new = NewVariant {
                            name: &chosen,
                            parent_variant_id: parent,
                            note: note.as_deref(),
                            design_text: &text,
                            thumbnail_png: picture.as_deref(),
                            created_at: unix_now(),
                        };
                        crate::storage::library::save_variant(&uuid, &new)
                            .await
                            .map(|summary| SavedVariant {
                                id: summary.variant_id,
                                name: summary.name,
                            })
                            .map_err(|error| error.user_text())
                    }
                    Err(error) => Err(error.user_text()),
                }
            }
            Err(reason) => Err(reason),
        };
        finish_saved_design(&c, &origin, answer);
    });
}

/// [`save_design`]'s continuation. What the answer does is [`after_extra_save`]'s decision.
fn finish_saved_design(ctx: &Ctx, origin: &Origin, answer: Result<SavedVariant, String>) {
    let landing = after_extra_save(standing(ctx, origin), answer);
    carry_out(ctx, origin, landing);
}
