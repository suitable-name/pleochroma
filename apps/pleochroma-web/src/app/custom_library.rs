//! The browser's custom-material library: loaded once at start-up from `IndexedDB`
//! (`storage::custom_materials`) into the page's catalogue.
//!
//! The pure parts -- the stored record, its key, the JSON and the catalogue build -- are
//! `pleochroma_web_core::custom_material_store`. [`load`] reads the store in the background,
//! adds its materials to the page's records and catalogue, renames stored names that collide
//! with a built-in material or a combo sentinel label once, and refreshes the material
//! options. A material saved while the library was still loading stays as saved. A design
//! restored before the library arrived carries its file's material; when the library holds
//! that name with equal data, the design moves onto the library's material
//! (`WebApp::adopt_library_material`).

use crate::{
    app::{
        Ctx,
        push::{MessageKind, push_all, push_settings, show_message},
    },
    editor::inspector,
    storage::custom_materials,
};
use pleochroma_editor::material::renamed_materials_sentence;
use pleochroma_web_core::custom_material_store::{
    StoredCustomMaterial,
    commit::{adopt_loaded, register_stored},
    with_renames,
};

/// Reads the custom-material library from `IndexedDB` (in the background) and adds it to the
/// page's catalogue.
///
/// A browser where `IndexedDB` is refused runs with an empty library and one info message.
/// Each stored record that cannot be read or loaded, and the stored names that were renamed
/// because they collide with a built-in material or a reserved label, is shown as an info
/// message once the window exists; the material options are refreshed when the library has
/// arrived.
pub(super) fn load(ctx: &Ctx) {
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let library = match custom_materials::load_all().await {
            Ok(library) => library,
            Err(error) => {
                show_message(
                    &ctx,
                    MessageKind::Info,
                    &format!("Custom materials unavailable: {error}"),
                );
                return;
            }
        };
        let unavailable: Vec<String> = library
            .unreadable
            .iter()
            .map(|(key, _)| key.clone())
            .collect();
        let mut problems: Vec<String> = library
            .unreadable
            .iter()
            .map(|(key, reason)| {
                format!(
                    "The custom material stored as '{key}' could not be read and was left as it \
                     is. {reason}"
                )
            })
            .collect();
        let stored = library.records.clone();
        let (records, renames) = with_renames(stored, &unavailable);
        // Each renamed record beside the one the store still holds.
        let to_write_back: Vec<(StoredCustomMaterial, StoredCustomMaterial)> = library
            .records
            .into_iter()
            .zip(&records)
            .filter(|(old, new)| old.record.name != new.record.name)
            .map(|(old, new)| (old, new.clone()))
            .collect();
        {
            let mut state = ctx.state.borrow_mut();
            let app = &mut *state;
            problems.extend(adopt_loaded(
                &mut app.custom_materials,
                &mut app.custom_records,
                records,
            ));
        }
        for (old, new) in &to_write_back {
            match custom_materials::rename(old, new).await {
                Ok(committed) => {
                    let mut state = ctx.state.borrow_mut();
                    let app = &mut *state;
                    problems.extend(register_stored(
                        &mut app.custom_materials,
                        &mut app.custom_records,
                        &committed.record.name,
                        Some(&committed),
                    ));
                }
                Err(error) => problems.push(format!(
                    "The custom material '{}' could not be saved under its new name: {error}",
                    old.record.name
                )),
            }
        }
        let adopted = ctx.state.borrow_mut().adopt_library_material();
        if let Some(ui) = ctx.ui.upgrade() {
            push_settings(&ui, &ctx.state.borrow());
            if adopted {
                push_all(&ui, &ctx.state.borrow());
            }
        }
        inspector::refresh(&ctx);
        if let Some(sentence) = renamed_materials_sentence(&renames) {
            show_message(&ctx, MessageKind::Info, &sentence);
        }
        for problem in &problems {
            show_message(&ctx, MessageKind::Info, problem);
        }
    });
}
