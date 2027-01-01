//! The rows of the popup, and the list the cutter last saw: the index of a click is a position
//! in it.
//!
//! Every dot is the oriented face-up color of its row (`variants::face_up_swatch`) for the current
//! Stone Size.

use pleochroma::optics::materials::{
    GemMaterial,
    body_color::BODY_COLOR_PRESETS,
    variants::{ColorVariant, TensorRank, face_up_swatch, host_rank},
};
use pleochroma_cut_core::{MaterialSelection, material::VariantChoice};
use pleochroma_editor::material::{
    ColorEntry, ColorEntryItem, color_entries_for_design, listed_variants, unresolved_host,
};

use super::{display_rgb_for_stone, variant_swatch};

/// The keyed list the toolbar shows ([`color_list`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ColorList {
    /// The rows, in order: Material Default, the variants, the presets (isotropic hosts) or the
    /// Legacy row (an old single color on a pleochroic host), Custom last.
    pub items: Vec<ColorEntryItem>,
    /// The variants behind the rows (what `pick_for_entry` resolves keys against).
    pub variants: Vec<ColorVariant>,
    /// The host's absorption rank.
    pub rank: TensorRank,
    /// The host the list was built for (the stand-in of `unresolved_host` when the material
    /// cannot be resolved): the rows' dots are drawn on it.
    pub host: GemMaterial,
}

/// The keyed list for `host`, with the cutter's `saved` variants and the `shown` color.
///
/// `host` is `None` for the stand-in of `unresolved_host`. The `saved` variants are listed
/// for their own material only. The `shown` color decides whether the Legacy row exists.
#[must_use]
pub fn color_list(
    host: Option<&GemMaterial>,
    saved: &[ColorVariant],
    shown: &MaterialSelection,
) -> ColorList {
    let host = host.cloned().unwrap_or_else(unresolved_host);
    ColorList {
        items: color_entries_for_design(&host, saved, shown),
        variants: listed_variants(&host, saved),
        rank: host_rank(&host),
        host,
    }
}

/// One row of the popup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowView {
    /// The row's position in the list: what `render_color_chosen` hands back.
    pub index: usize,
    /// The label.
    pub label: String,
    /// The tooltip (the per-direction colors of a pleochroic entry).
    pub tip: String,
    /// The dot, `None` for a row with no color of its own (Custom).
    pub swatch: Option<[u8; 3]>,
}

/// The list grouped the way the popup draws it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListView {
    /// Material Default and the variants: text rows with a dot.
    pub rows: Vec<RowView>,
    /// The generic presets: round swatches (isotropic hosts only).
    pub presets: Vec<RowView>,
    /// The Legacy row of an old single color on a pleochroic host.
    pub legacy: Option<RowView>,
    /// The Custom row.
    pub custom: Option<RowView>,
}

/// Groups `list` for the popup.
///
/// The dots of Material Default, the presets, the Legacy row and the variants follow
/// `stone_width_mm`
/// ([`variant_swatch`], [`display_rgb_for_stone`]), like the selected dot, so a dot and the swatch
/// it becomes when picked agree at every Stone Size. Every row with a color of its own follows the
/// stone width.
#[must_use]
pub fn list_view(list: &ColorList, stone_width_mm: f32) -> ListView {
    let mut view = ListView::default();
    let preset_dot = |index: usize| {
        BODY_COLOR_PRESETS
            .get(index)
            .map(|preset| display_rgb_for_stone(preset.absorption_rgb, stone_width_mm))
    };
    for (index, item) in list.items.iter().enumerate() {
        let mut row = RowView {
            index,
            label: item.label.clone(),
            tip: item.tooltip.clone(),
            swatch: item.swatch_rgb(),
        };
        match &item.entry {
            ColorEntry::MaterialDefault => {
                row.swatch = Some(
                    face_up_swatch(
                        &list.host.absorption,
                        list.host.absorption_unit,
                        f64::from(stone_width_mm),
                        &list.host,
                    )
                    .srgb,
                );
                view.rows.push(row);
            }
            ColorEntry::Variant { key } => {
                if let Some(variant) = list.variants.iter().find(|variant| variant.key == *key) {
                    row.swatch = Some(variant_swatch(
                        &VariantChoice::from_variant(variant),
                        stone_width_mm,
                        &list.host,
                    ));
                }
                view.rows.push(row);
            }
            ColorEntry::Preset(preset) => {
                if let Some(dot) = preset_dot(*preset) {
                    row.swatch = Some(dot);
                }
                if list.rank == TensorRank::Isotropic {
                    view.presets.push(row);
                } else {
                    view.legacy = Some(row);
                }
            }
            ColorEntry::Custom => view.custom = Some(row),
        }
    }
    view
}

/// The list as the Slint thread last pushed it: the index `render_color_chosen` hands back is a
/// position in THIS list, never in one rebuilt after the material changed.
struct Remembered {
    items: Vec<ColorEntryItem>,
    variants: Vec<ColorVariant>,
}

crate::gui::window_local::window_local! {
    /// The toolbar's list as the Slint thread last saw it (see [`Remembered`]).
    static REMEMBERED: Option<Remembered>, holds: |_| false;
}

/// Remembers `list` for [`remembered_entry`].
pub(super) fn remember(list: &ColorList) {
    REMEMBERED.with_mut(|slot| {
        *slot = Some(Remembered {
            items: list.items.clone(),
            variants: list.variants.clone(),
        });
    });
}

/// The entry at list position `index` of the list last shown, with the variants behind it;
/// `None` before any list was shown or for a position outside it.
pub(super) fn remembered_entry(index: i32) -> Option<(ColorEntry, Vec<ColorVariant>)> {
    let at = usize::try_from(index).ok()?;
    REMEMBERED.with(|slot| {
        let remembered = slot.as_ref()?;
        Some((
            remembered.items.get(at)?.entry.clone(),
            remembered.variants.clone(),
        ))
    })
}
