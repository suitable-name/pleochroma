//! The inspector's Stone tab: the desktop's Stone tab
//! (`apps/pleochroma-cut/ui/components/parameters_panel/stone_tab.slint`) as the browser
//! inspector's Stone pill (`InspectorModel.tab == 5`).
//!
//! The tab holds the design's material (the identity card, the Material Menu, the material list
//! and the RI override), its body color tiles with the inline L*C*h editor, the SIZE section's
//! Girdle Width field, the Color Pattern card under COLOR, the MATERIAL EFFECTS section's
//! Crystal Axis, Girdle & Edges, Clarity and Play-of-Color (Schiller) cards with Reset This
//! Tab. `StoneModel`, `AxisCardModel`, `ClarityModel`, `StructureCardModel` and
//! `PatternCardModel` are the tab's state: [`push`] fills them from the
//! design, [`clear`] blanks them when no design is open, and [`wire`] registers their
//! callbacks. Every edit
//! applies at once as one undoable `EditorSession` edit (`pick_edit_for` for the material
//! rows): a Material list pick, an accepted RI override and a body color tile pick all apply
//! the material row, an entered Girdle Width applies `Edit::SetGirdleDiameterMm`, the Color
//! Pattern card opens the Color Pattern window, applies a typical zoning or removes the
//! stone's pattern override (`pleochroma_editor::color_pattern::stone`), the Crystal
//! Axis card's controls edit the design's crystal axis (`pleochroma_editor::crystal_axis`),
//! the Clarity card's Inclusions group edits the design's inclusions
//! (`pleochroma_editor::inclusions`), the Play-of-Color card's controls edit the design's
//! play-of-color (`pleochroma_editor::structure_card`), and the Girdle & Edges, Clarity and
//! Reset This Tab controls edit the design's `StoneRenderEffects`.
//!
//! - [`axis`]: the Crystal Axis card's push into `AxisCardModel`, its width cache and its
//!   callbacks;
//! - [`clarity`]: the Clarity card's Inclusions group: its push into `ClarityModel`, its
//!   coalesced slider gestures, its edits and the Show Silk Directions view aid;
//! - [`material`]: the at-once material pick, the typed RI override and the guess badge's
//!   "Set Material";
//! - [`pattern`]: the Color Pattern card's push into `PatternCardModel`, the Color Pattern
//!   window opening, the typical zoning chips' Worker solve and the edits that store or clear
//!   the stone's pattern;
//! - [`push`]: the push and clear of the option lists, the tile colors, the card texts, the
//!   readouts and the stone effects;
//! - [`colors`]: the keyed color tile list and the cutter's saved color variants;
//! - [`lch`]: the inline color editor's callbacks and its solve jobs;
//! - [`size`]: the SIZE section's Girdle Width apply and its status sentence;
//! - [`look`]: the MATERIAL EFFECTS section (Frosted Girdle, Edge Rounding, Inclusion Haze)
//!   and Reset This Tab;
//! - [`structure`]: the Play-of-Color (Schiller) card's push into `StructureCardModel` and its
//!   callbacks.
//!
//! The Material Menu's "New/Edit Material..." opens the Gem Material Editor
//! (`editor::material_editor`).

mod axis;
mod clarity;
mod colors;
mod lch;
mod look;
mod material;
mod pattern;
mod push;
mod size;
mod structure;

pub use colors::saved_variants;
pub use material::settle_index;
pub use pattern::{Commit, commit_on_source};
pub use push::{clear, push};

use crate::{AppWindow, app::Ctx};

/// Registers the Stone tab's callbacks and reads the cutter's saved color variants.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    axis::wire(ui, ctx);
    clarity::wire(ui, ctx);
    material::wire(ui, ctx);
    lch::wire(ui, ctx);
    size::wire(ui, ctx);
    look::wire(ui, ctx);
    structure::wire(ui, ctx);
    pattern::wire(ui, ctx);
    // The cutter's saved color variants (IndexedDB) join the tile list when they have been read.
    colors::load_saved(ctx);
}
