//! The picture toolbar's "Color" control: a quick color change that needs no custom
//! material.
//!
//! The control offers the same keyed list as the design's color combo, for the viewed material
//! (`pleochroma_editor::material::color_entries_for_design`): "Material Default", the material's
//! color variants (built in and saved), the nine generic presets (only for a material that looks
//! the same in every direction), a "Legacy" row for an old single color on a pleochroic stone, and
//! "Custom Color..." (the per-axis L*C*h editor). Where a pick goes depends on what the view shows
//! (see `ColorTarget`):
//!
//! * the editor's open design with the render material linked to it: the pick is that
//!   design's own color, the same undoable edit the Stone tab's color box makes (the editor side
//!   supplies it as a [`DesignColorPort`]; a color variant is stored as the design's variant
//!   snapshot);
//! * anything else (a library design, or a material preview from the Stone tab): a view-only
//!   setting, never written to a design.
//!
//! The render pipeline applies the setting in one place
//! (`RenderContext::tinted_material_override`), so the live view, high-resolution export,
//! tilt video and remote workers all render the same color. A variant replaces only the absorption
//! tensor (`GemMaterial::with_color_variant_tensor`), so a pleochroic stone keeps every direction;
//! a legacy color is one color and flattens it, exactly as it was saved. A material that defines
//! its own color (a physics recipe) is never recolored and the control is greyed out.
//!
//! Saved variants ("My Variants") come from the window's own lists through
//! [`DesignColorPort::saved_variants`]; a list that was not read yet is empty, and the control is
//! refreshed when it lands.
//!
//! Everything decided here is a plain function ([`control_view`], [`shown_selection`],
//! [`color_list`], [`list_view`], [`pick_for_entry`], [`display_rgb_for_stone`]) so it is tested
//! without a window.

use std::sync::{Arc, Mutex};

use pleochroma::optics::materials::{GemMaterial, variants::ColorVariant};
use pleochroma_cut_core::MaterialSelection;
pub use pleochroma_editor::material::{display_rgb_for_stone, shown_swatch, variant_swatch};

use crate::bridge::render_thread::{RenderContext, ViewColor};

mod control;
mod list;
mod pick;
mod push;
mod view_color;
mod wiring;

pub use control::{ControlInput, ControlView, control_view, legacy_note, shown_selection};
pub use list::{ListView, RowView, color_list, list_view};
pub use pick::{ColorChange, ColorOverride, Pick, pick_for_entry};
pub use view_color::clear_view_color;
pub use wiring::{apply_view_choice, apply_view_color, setup_render_body_color_callbacks};

#[cfg(test)]
use control::LEGACY_NOTE;
#[cfg(test)]
use list::ColorList;
use list::{remember, remembered_entry};
use push::{push_list, push_view};
#[cfg(test)]
use view_color::persisted_parts;
use view_color::{applicable_view_color, restored_view_color, store_view_color, update_context};
#[cfg(test)]
use wiring::refresh;

/// Why a view color is not applied once the picture shows the open design again.
pub const PICTURE_SHOWS_DESIGN: &str = "The picture shows the open design now, so the color was \
                                        not applied. Open the color editor again.";

/// Why a view color is not applied to a material with a color of its own.
const OWN_COLOR: &str = "This material defines its own color, so the color was not applied.";

/// Reads the open design's material selection (`None`: it cannot be read right now).
pub type CurrentColorFn = dyn Fn() -> Option<MaterialSelection>;

/// Changes the open design's color as ONE undoable edit, or says why it could not.
pub type ApplyColorFn = dyn Fn(ColorChange) -> Result<(), String>;

/// The color variants the cutter saved for the material named.
pub type SavedVariantsFn = dyn Fn(&str) -> Vec<ColorVariant>;

/// What the editor side offers the control: reading and editing the open design's color. Kept
/// behind closures so this module needs nothing from the editor.
pub struct DesignColorPort {
    /// The open design's material selection (its color fields are what the control shows: a
    /// legacy color, or a color variant with its label and tensor). The outer `None` means it
    /// cannot be read right now (the editor state is busy); the control then keeps what it shows.
    pub current: Box<CurrentColorFn>,
    /// Changes the open design's color as ONE undoable edit (the Stone tab's color box does the
    /// same), or says why it could not.
    pub apply: Box<ApplyColorFn>,
    /// The color variants the cutter saved for the material named (the vault's "My Variants"; an
    /// empty list for a port with no vault). The list shows them for that material only.
    pub saved_variants: Box<SavedVariantsFn>,
}

/// The material whose colors the toolbar offers right now (the traced material without any color
/// applied): the host of the per-axis editor of the view-only color.
///
/// `None` when the name resolves to nothing.
#[must_use]
pub fn view_host(render_ctx: &Arc<Mutex<RenderContext>>) -> Option<GemMaterial> {
    RenderContext::lock(render_ctx).color_host()
}

/// The view-only color as the color fields of a selection.
///
/// That is a variant snapshot, else the legacy triple and band rows; none for the material's
/// own color. The per-axis editor of the view seeds its rows from it
/// (`lch_color::seed_axis_lch`).
#[must_use]
pub fn view_color_selection(render_ctx: &Arc<Mutex<RenderContext>>) -> MaterialSelection {
    RenderContext::lock(render_ctx)
        .view_body_color
        .as_ref()
        .map_or_else(MaterialSelection::none, ViewColor::as_selection)
}

#[cfg(test)]
mod tests;
