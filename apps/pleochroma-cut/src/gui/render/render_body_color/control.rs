//! What the pill shows for a color.

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{MaterialSelection, material::CUSTOM_VARIANT_LABEL};
use pleochroma_editor::material::{
    ColorEntry, ColorEntryItem, entry_for_selection, legacy_color_on_pleochroic_host,
};

use super::shown_swatch;
use crate::bridge::render_thread::ColorTarget;

/// The name shown when the list has no row at the selected position.
const NO_COLOR_LABEL: &str = "Material Default";

/// The note under the list while the shown color is an old single color on a pleochroic stone.
pub(super) const LEGACY_NOTE: &str = "Legacy Color: No Pleochroism";

/// The color the control shows, as the color fields of a selection.
///
/// It is the design's while picks go
/// to the design, the view color while they go to the view (and the material can be recolored at
/// all). A view color never applies to a material with its own color (a physics recipe, color
/// zones): none is shown.
#[must_use]
pub fn shown_selection(
    target: ColorTarget,
    own_color: bool,
    design: &MaterialSelection,
    view: &MaterialSelection,
) -> MaterialSelection {
    match (target, own_color) {
        (ColorTarget::Design, _) => design.clone(),
        (ColorTarget::View, false) => view.clone(),
        (ColorTarget::View, true) => MaterialSelection::none(),
    }
}

/// What [`control_view`] decides from.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlInput<'a> {
    /// Who a pick changes right now.
    pub target: ColorTarget,
    /// The traced material defines its own color (a physics recipe).
    pub physics: bool,
    /// The traced material has color zones (color zoning): its color is its zones, so no
    /// override applies to it.
    pub zoned: bool,
    /// The color shown ([`shown_selection`]).
    pub shown: &'a MaterialSelection,
    /// The rows of the list built for it (`color_list`).
    pub items: &'a [ColorEntryItem],
    /// The host the list was built for (`ColorList::host`): the dot of a variant is drawn on it.
    pub host: Option<&'a GemMaterial>,
    /// The stone size the render uses (`RenderContext::stone_width_mm`, `0.0` = not set), which
    /// the dot is shown at.
    pub stone_width_mm: f32,
}

/// What the control shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlView {
    /// The selected row: its position in the list (`entry_for_selection`).
    pub choice: usize,
    /// The shown color's name: a variant's own label ("Padparadscha", "Custom Color"), else the
    /// selected row's.
    pub summary: String,
    /// The color the selection renders in; `None` for "Material Default".
    pub swatch: Option<[u8; 3]>,
    /// A reason the control is greyed out: a physics recipe.
    pub physics: bool,
    /// A body color cannot be picked here because the color is the zones.
    pub zoned: bool,
    /// A pick edits the open design (true) or only the view (false).
    pub targets_design: bool,
}

impl ControlView {
    /// Whether the control is open: false for a material that defines its own color (a physics
    /// recipe), which greys it out. A zoned material keeps the control open for its Color Zoning
    /// section.
    #[must_use]
    pub const fn enabled(&self) -> bool {
        !self.physics
    }

    /// Whether the body colors (Material Default, the rows, Custom Color) can be picked: false
    /// for a physics recipe and for color zones, whose color is the zones.
    #[must_use]
    pub const fn colors_enabled(&self) -> bool {
        !(self.physics || self.zoned)
    }
}

/// The control's state for the color in `input.shown`: for a design that carries a color variant
/// it is the variant's label and its face-up dot, never "Material Default".
#[must_use]
pub fn control_view(input: &ControlInput<'_>) -> ControlView {
    let choice = entry_for_selection(input.shown, input.items);
    let summary = match (&input.shown.color_variant_override, input.items.get(choice)) {
        (Some(variant), _) => variant.label.clone(),
        (None, Some(item)) if matches!(item.entry, ColorEntry::Custom) => {
            CUSTOM_VARIANT_LABEL.to_owned()
        }
        (None, Some(item)) => item.label.clone(),
        (None, None) => NO_COLOR_LABEL.to_owned(),
    };
    ControlView {
        choice,
        summary,
        swatch: shown_swatch(input.shown, input.stone_width_mm, input.host),
        physics: input.physics,
        zoned: input.zoned,
        targets_design: input.target == ColorTarget::Design,
    }
}

/// The note under the list for the shown color: "Legacy Color: No Pleochroism" while it is an old
/// single color on a pleochroic `host`, else empty.
#[must_use]
pub fn legacy_note(shown: &MaterialSelection, host: Option<&GemMaterial>) -> &'static str {
    if host.is_some_and(|host| legacy_color_on_pleochroic_host(shown, host)) {
        LEGACY_NOTE
    } else {
        ""
    }
}
