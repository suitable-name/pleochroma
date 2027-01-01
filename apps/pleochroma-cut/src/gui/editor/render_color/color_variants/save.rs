//! "Save as Variant" and "Update" without waiting for the library on the UI thread.
//!
//! A library sync can hold the library for a long time, so both go over the vault desk
//! (`gui::vault_desk`) and the answer comes back to the UI thread, where the design edit is
//! made. Everything that can be decided without the library is decided first, on the UI thread,
//! so a refusal still comes at once.
//!
//! A save is bound to the stone its colors were solved for ([`ColorTicket`]): checked when the
//! save starts and again when the answer is applied, so a design, material, width or unit that
//! changed meanwhile refuses it and the saved color is taken back.

use crate::gui::messages::MessageKind;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma::optics::materials::{GemMaterial, variants::ColorVariant};
use pleochroma_cut_core::{MaterialSelection, material::VariantChoice};
use pleochroma_editor::lch_color::{self, LchSolve, MATERIAL_CHANGED, axis_rows};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle as _;
use tracing::warn;

use super::{
    super::{ColorTicket, MaterialEdit, SharedAxes, lch::rows_belong_to, lock_axes},
    NO_VAULT, Update, design_snapshot, persist, update_of,
};
use crate::{
    BodyColorEditorModel, EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        background::{self, Question},
        editor::{BUSY_EDIT_TEXT, state::EditorState},
        optics::color_variant_store::{
            BLANK_NAME, USER_KEY_PREFIX, delete_user_color_variant, load_user_color_variant,
            saved_variants_changed,
        },
        show_toast, vault_desk,
    },
};

/// What "Update" says when the library no longer holds the variant.
const GONE: &str = "The saved color no longer exists. The design keeps its own copy.";

/// What "Update" says when the stone changed while the library was read.
const MOVED: &str = "The design changed meanwhile. Nothing was updated.";

/// What the Save and Update callbacks work with.
pub(super) struct VariantPorts {
    /// The editor state, read on the UI thread only.
    pub(super) state: Rc<RefCell<EditorState>>,
    /// The render context (custom materials).
    pub(super) render_ctx: Arc<Mutex<RenderContext>>,
    /// The design edit.
    pub(super) edit: MaterialEdit,
    /// The editor's rows.
    pub(super) axes: SharedAxes,
    /// The read "Update" is waiting for: a second press replaces the first one.
    pub(super) update: Question,
    /// The openings of the color editor: a save that lands after the editor was opened again
    /// leaves the new one open.
    pub(super) opening: Question,
    /// The read of the suggested name: a newer press or another opening of the editor
    /// replaces it.
    pub(super) naming: Question,
    /// The read "Nearest Variant" is waiting for: a second press replaces the first one.
    pub(super) nearest: Question,
}

/// What a finished save came to.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Settled {
    /// Saved and used by the design; carries the variant's label.
    Applied(String),
    /// The vault refused the save (a blank name, a color the material does not accept, a vault
    /// failure): nothing was saved.
    Failed(String),
    /// Saved, but the design refused the edit or is another stone now: the saved color under
    /// `key` is to be taken back.
    Refused {
        /// The sentence to show.
        message: String,
        /// The key of the saved variant to remove again.
        key: String,
    },
}

/// What a save is made of, read on the UI thread before the vault is asked.
struct Prepared {
    choice: VariantChoice,
    host: GemMaterial,
    owner: Option<String>,
    ticket: Option<ColorTicket>,
}

/// The editor's finished rows as the choice to save, with the host and the stone they belong to.
fn prepare_save(ports: &VariantPorts) -> Result<Prepared, String> {
    let (host_known, rank, width, solves, owner, ticket) = {
        let editor = lock_axes(&ports.axes);
        (
            editor.host_known,
            editor.rank,
            editor.stone_width_mm,
            editor.solves.clone(),
            editor.material_name.clone(),
            editor.ticket.clone(),
        )
    };
    if !host_known {
        return Err(
            "Choose this design's material first: a variant belongs to a material.".to_owned(),
        );
    }
    let solves: Vec<LchSolve> = solves.into_iter().flatten().collect();
    if solves.is_empty() || solves.len() != axis_rows(rank).len() {
        return Err("Wait for the color to finish matching, then save it.".to_owned());
    }
    let choice = lch_color::custom_choice(rank, &solves, width)
        .ok_or_else(|| "The colors of the directions could not be combined.".to_owned())?;
    let (material, host, _) = design_snapshot(&ports.state, &ports.render_ctx)?;
    // The rows were matched for one material; a variant of another would carry the wrong color.
    if !rows_belong_to(owner.as_deref(), &material) {
        return Err(MATERIAL_CHANGED.to_owned());
    }
    ColorTicket::check(ticket.as_ref(), &ports.state, &ports.render_ctx)?;
    Ok(Prepared {
        choice,
        host,
        owner,
        ticket,
    })
}

/// What a finished save comes to: `saved` is the vault's answer, `gate` checks the stone again
/// and `apply` makes the design edit. The design is only asked after the vault saved and the gate
/// opened, and a saved color the design did not take is reported for taking back.
pub(super) fn settle_saved(
    saved: Result<VariantChoice, String>,
    gate: impl FnOnce() -> Result<(), String>,
    apply: impl FnOnce(VariantChoice) -> Result<(), String>,
) -> Settled {
    let chosen = match saved {
        Ok(chosen) => chosen,
        Err(message) => return Settled::Failed(message),
    };
    let (key, label) = (chosen.key.clone(), chosen.label.clone());
    match gate().and_then(|()| apply(chosen)) {
        Ok(()) => Settled::Applied(label),
        Err(message) => Settled::Refused { message, key },
    }
}

/// Uses the saved `chosen` as the design's color (one undoable edit), if the design still is the
/// stone of the rows' material `owner`.
fn apply_saved(
    edit: &MaterialEdit,
    owner: Option<&str>,
    chosen: &VariantChoice,
) -> Result<(), String> {
    let foreign = Cell::new(false);
    edit(&|material| {
        if !rows_belong_to(owner, material) {
            foreign.set(true);
            return None;
        }
        lch_color::recoloured_with_choice(material, chosen.clone())
    })?;
    if foreign.get() {
        Err(MATERIAL_CHANGED.to_owned())
    } else {
        Ok(())
    }
}

/// Removes the saved variant `key` again (a refused save). Runs on the desk's writer.
pub(super) fn take_back(vault: &Database, key: &str) {
    if let Err(error) = delete_user_color_variant(vault, key) {
        warn!("The refused color '{key}' could not be removed again: {error:#}");
    }
}

/// "Save as Variant": the editor's finished rows are saved for the design's material over the
/// vault desk, then used on the design as one undoable edit. If the design refuses the edit,
/// nothing stays saved.
///
/// Text typed elsewhere is applied first; when that is not possible the reason is on screen and
/// `Ok` is returned without a save. Returns once the save is under way, with the editor locked
/// (`saving_variant`); it stays open until the answer, and what the save came to is shown as a
/// message. A second press while one runs does nothing. The `Err` is a refusal that needs no
/// library.
///
/// # Errors
///
/// The sentence for the cutter: a blank name, rows not ready, another stone than the rows were
/// matched for, or no vault.
pub(super) fn save_design_variant(
    ui: &MainWindow,
    ports: &Rc<VariantPorts>,
    name: &str,
) -> Result<(), String> {
    if ui.global::<BodyColorEditorModel>().get_saving_variant() {
        return Ok(());
    }
    if !crate::gui::editor::drain_pending_edits(ui) {
        return Ok(());
    }
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(BLANK_NAME.to_owned());
    }
    let Prepared {
        choice,
        host,
        owner,
        ticket,
    } = prepare_save(ports)?;
    if vault_desk::vault().is_none() {
        return Err(NO_VAULT.to_owned());
    }
    let name = trimmed.to_owned();
    let host_name = host.name.clone();
    let done_ports = Rc::clone(ports);
    let asked = ports.opening.ask();
    ui.global::<BodyColorEditorModel>().set_saving_variant(true);
    vault_desk::write(
        ui,
        move |vault| vault.write(|db| persist(db, &host, &name, &choice)),
        move |ui, answer| {
            let settled = settle_saved(
                background::settled(answer, "The color could not be saved"),
                || ColorTicket::check(ticket.as_ref(), &done_ports.state, &done_ports.render_ctx),
                |chosen| apply_saved(&done_ports.edit, owner.as_deref(), &chosen),
            );
            if matches!(settled, Settled::Applied(_)) {
                saved_variants_changed(ui, &host_name);
            }
            // A refused save is taken back behind the writes already asked for.
            if let Some(key) = land_save(ui, asked.still_wanted(), settled) {
                vault_desk::write(
                    ui,
                    move |vault| vault.write(|db| take_back(db, &key)),
                    move |ui: &MainWindow, _| saved_variants_changed(ui, &host_name),
                );
            }
        },
    );
    Ok(())
}

/// Whether a finished save closes the editor: only a stored color the design uses does, and only
/// while the editor that asked for it is still the one open (`still_open`).
const fn closes_editor(settled: &Settled, still_open: bool) -> bool {
    still_open && matches!(settled, Settled::Applied(_))
}

/// Lands what a save came to: the lock ends, the message is shown and, when
/// [`closes_editor`] says so, the name row closes, `variants_saved` is raised and the host that
/// asked for the save gives the editor back. Returns the key of a saved color that is to be
/// taken back.
fn land_save(ui: &MainWindow, still_open: bool, settled: Settled) -> Option<String> {
    let model = ui.global::<BodyColorEditorModel>();
    model.set_saving_variant(false);
    let closes = closes_editor(&settled, still_open);
    let key = match settled {
        Settled::Applied(label) => {
            show_toast(
                ui,
                &format!("Saved the color '{label}' and applied it to this design."),
                MessageKind::Success,
            );
            None
        }
        Settled::Failed(message) => {
            show_toast(ui, &message, MessageKind::Error);
            None
        }
        Settled::Refused { message, key } => {
            show_toast(ui, &message, MessageKind::Error);
            Some(key)
        }
    };
    if closes {
        model.set_naming(false);
        let host = model.get_open_host();
        model.set_saved_host(host);
        model.set_variants_saved(model.get_variants_saved().wrapping_add(1));
        model.invoke_close_requested(host);
    }
    key
}

/// The saved variant `key` from the library, `None` when there is none any more. Runs on the
/// desk's reader.
///
/// # Errors
///
/// Why the library could not be read.
pub(super) fn load_stored(vault: &Database, key: &str) -> Result<Option<ColorVariant>, String> {
    load_user_color_variant(vault, key).map_err(|error| error.to_string())
}

/// The key of the saved (user) variant `material` holds, or `None` for a design without a
/// variant or with a Custom Color or a built-in one, which the library does not hold.
fn held_variant_key(material: &MaterialSelection) -> Option<String> {
    material
        .color_variant_override
        .as_ref()
        .filter(|choice| choice.key.starts_with(USER_KEY_PREFIX))
        .map(|choice| choice.key.clone())
}

/// Takes the "Variant Changed" marker off the Stone tab.
fn clear_stale_marker(ui: &MainWindow) {
    ui.global::<EditorModel>()
        .set_body_color_variant_stale(false);
}

/// What "Update" says about `update` of the variant called `label`.
fn update_notice(update: &Update, label: &str) -> (String, MessageKind) {
    match update {
        Update::Copy(_) => (
            format!("Updated this design to the saved color '{label}'."),
            MessageKind::Success,
        ),
        Update::Current => (
            format!("This design already has the current numbers of '{label}'."),
            MessageKind::Info,
        ),
        Update::OtherColor => (
            "This design uses another color now. Nothing was updated.".to_owned(),
            MessageKind::Info,
        ),
    }
}

/// Applies the library's answer to "Update": the stored color is copied into the design (one
/// undoable edit) when the design is still the stone `bound` and holds an older copy of it.
fn land_update(
    ui: &MainWindow,
    ports: &VariantPorts,
    bound: &ColorTicket,
    stored: Result<Option<ColorVariant>, String>,
) {
    let stored = match stored {
        Ok(Some(stored)) => stored,
        Ok(None) => {
            show_toast(ui, GONE, MessageKind::Info);
            clear_stale_marker(ui);
            return;
        }
        Err(message) => {
            show_toast(ui, &message, MessageKind::Error);
            return;
        }
    };
    let now = match ColorTicket::now(&ports.state, &ports.render_ctx) {
        Ok(now) => now,
        Err(message) => {
            show_toast(ui, &message, MessageKind::Error);
            return;
        }
    };
    if bound.refusal(&now).is_some() {
        show_toast(ui, MOVED, MessageKind::Info);
        return;
    }
    let found = Cell::new(Update::OtherColor);
    let edited = (ports.edit)(&|material| {
        let update = update_of(material, &stored);
        let next = if let Update::Copy(next) = &update {
            Some((**next).clone())
        } else {
            None
        };
        found.set(update);
        next
    });
    if let Err(message) = edited {
        show_toast(ui, &message, MessageKind::Error);
        return;
    }
    let update = found.into_inner();
    let (message, kind) = update_notice(&update, &stored.label);
    show_toast(ui, &message, kind);
    if !matches!(update, Update::Copy(_)) {
        clear_stale_marker(ui);
    }
}

/// "Update": reads the saved variant the design holds a snapshot of over the vault desk, then
/// copies its stored color into the design. Returns once the read is under way; the result is
/// shown as a message.
///
/// When the design holds no saved color the marker is cleared and nothing is said: there is
/// nothing to update.
///
/// # Errors
///
/// The sentence for the cutter: the design is busy or there is no library.
pub(super) fn update_stale_variant(
    ui: &MainWindow,
    ports: &Rc<VariantPorts>,
) -> Result<(), String> {
    let key = {
        let state = ports
            .state
            .try_borrow()
            .map_err(|_| BUSY_EDIT_TEXT.to_owned())?;
        held_variant_key(&state.design.material)
    };
    let Some(key) = key else {
        clear_stale_marker(ui);
        return Ok(());
    };
    let bound = ColorTicket::now(&ports.state, &ports.render_ctx)?;
    if vault_desk::vault().is_none() {
        return Err(NO_VAULT.to_owned());
    }
    let done_ports = Rc::clone(ports);
    vault_desk::read(
        ui,
        ports.update.ask(),
        move |vault| vault.read(|db| load_stored(db, &key)),
        move |ui: &MainWindow, answer| {
            let stored = background::settled(answer, "The saved color could not be read");
            land_update(ui, &done_ports, &bound, stored);
        },
    );
    Ok(())
}

#[cfg(test)]
pub(super) mod tests;
