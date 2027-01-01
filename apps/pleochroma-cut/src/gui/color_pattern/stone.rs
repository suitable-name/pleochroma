//! Opens the existing pattern editor on one stone without creating a material.
//!
//! What a stone's Color Pattern button captures and the pattern a stone opens with are
//! `pleochroma_editor::color_pattern::stone`, shared with the browser; only the window is opened
//! here.

use crate::gui::messages::MessageKind;
use super::{
    session::{Deps, HostSlot},
    wiring::{Opening, StoredForSession, open_session, read_for_session},
};
use crate::{
    MainWindow, Zoning,
    gui::{
        background::{Asked, Lost},
        optics::draft_session::DraftSession,
        show_toast, vault_desk,
    },
};
use pleochroma_editor::color_pattern::{stone::StonePatternOpening, text};
use slint::ComponentHandle;

/// Said when the main window has not set the editor up yet.
const NOT_READY: &str = "The color pattern editor is not ready yet.";

/// Opens the pattern editor on a captured stone target. `drafts` are the main window's: the
/// editor opens in the window they belong to.
pub fn open_stone_pattern(ui: &MainWindow, drafts: &DraftSession, opening: StonePatternOpening) {
    let Some(deps) = HostSlot::of(drafts).deps() else {
        show_toast(ui, NOT_READY, MessageKind::Warning);
        return;
    };
    let zoning = ui.global::<Zoning>();
    if zoning.get_pattern_opening() {
        return;
    }
    zoning.set_pattern_opening(true);
    let material = opening.base_material.name.clone();
    vault_desk::read(
        ui,
        Asked::always(),
        move |vault| vault.read(|db| read_for_session(db, &material)),
        move |ui, answer| {
            ui.global::<Zoning>().set_pattern_opening(false);
            land_stone_opening(ui, &deps, opening, answer);
        },
    );
}

/// Opens the editor on the stone once the lists of the library are here.
fn land_stone_opening(
    ui: &MainWindow,
    deps: &Deps,
    opening: StonePatternOpening,
    answer: Result<StoredForSession, Lost>,
) {
    let stored = match answer {
        Ok(stored) => stored,
        Err(lost) => {
            let text = lost.sentence("The color pattern could not be opened");
            show_toast(ui, &text, MessageKind::Error);
            return;
        }
    };
    let note = if opening.targets_design {
        text::STONE_NOTE
    } else {
        text::PREVIEW_ONLY_NOTE
    };
    open_session(
        ui,
        deps,
        Opening {
            material_apply: None,
            material_name: opening.label,
            stone_apply: Some(opening.apply),
            still_there: Some(opening.still_there),
            targets_design: opening.targets_design,
            pattern: opening.pattern,
            note: Some(note.to_owned()),
            stone_width_mm: opening.stone_width_mm,
            base_material: opening.base_material,
            two_colors_allowed: opening.two_colors_allowed,
            own: opening.own,
            stored,
        },
    );
}
