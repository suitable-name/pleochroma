//! [`UnknownFileKeys`]: what a self-contained design file carried that this build does not
//! claim, carried on the [`crate::design::Design`] from Open to Save.
//!
//! Every table of the file ([`pleochroma_formats::native::design::DesignFile`]) keeps a
//! flattened `unknown` map of the keys a newer build wrote. [`super::design_from_file`]
//! fills this type and [`super::design_to_file`] writes it back, so a Save keeps them.
//! A tier's or concave tier's keys are keyed by its stable [`TierId`], so they follow the
//! tier through add, remove, move and undo. Keys of a removed tier are not written.
//!
//! A table whose value this build cannot hold (an inclusion preset or a surface grade it does
//! not know, a rule word it does not know, a color variant with a unit it does not know) is
//! kept whole. A save writes it back while the design still holds what the loader derived from
//! it; once the cutter has changed that part of the design, the new value is written and only
//! the unknown keys of the old table stay.

use crate::design::TierId;
use pleochroma_formats::native::{
    ColorVariantTable, MeetPickFacetTable, RayBandsTable, SurfaceColumns,
    design::{CrystalAxisPlanTable, InclusionEffectsTable, StructureEffectsTable},
};
use std::collections::BTreeMap;

/// Keys a design file carried that this build does not claim, per table.
///
/// Opaque bookkeeping, not authored content: a [`crate::design::Design`] holds it in
/// an `Option<Arc<..>>` and leaves it out of its `PartialEq`.
#[derive(Debug, Clone, Default)]
pub struct UnknownFileKeys {
    /// Top-level keys.
    pub top: toml::Table,
    /// Keys of `[preform]`.
    pub preform: toml::Table,
    /// Keys of `[material]`.
    pub material: toml::Table,
    /// Keys of `[schedule]`.
    pub schedule: toml::Table,
    /// Keys of `[history]`.
    pub history: toml::Table,
    /// Keys of each `[[tiers]]` entry, by the tier's id.
    pub tiers: BTreeMap<TierId, toml::Table>,
    /// Keys of each `[[concave_tiers]]` entry, by the concave tier's id.
    pub concave_tiers: BTreeMap<TierId, toml::Table>,
    /// Keys of `[render_effects]`.
    pub render_effects: toml::Table,
    /// `[render_effects.inclusions]` as read, kept when this build holds less than it states
    /// (an unknown preset, sheen or color word, a value out of range, unknown keys).
    pub inclusions: Option<InclusionEffectsTable>,
    /// `[render_effects.structure]` as read, kept when this build holds less than it states.
    pub structure: Option<StructureEffectsTable>,
    /// `[crystal_axis_plan]` as read, kept when this build holds less than it states (an
    /// unknown rule, preset, strength or source word, unknown keys).
    pub crystal_axis_plan: Option<CrystalAxisPlanTable>,
    /// `[material.color_variant]` as read, kept when it uses a unit or band shape this build does
    /// not know and the design therefore opened with the legacy color.
    pub color_variant: Option<ColorVariantTable>,
    /// Keys of `[material.color_variant]` that this build did not claim, for a variant it reads.
    pub color_variant_keys: toml::Table,
    /// The surface columns of each tier whose record this build cannot hold whole (a grade
    /// label it does not know, a value it repairs, a key a facet entry carries), by the
    /// tier's id.
    pub surfaces: BTreeMap<TierId, SurfaceColumns>,
    /// Keys of `[source]`.
    pub source: toml::Table,
    /// The `meet_pick` entries of each tier whose entries carry keys this build does not claim,
    /// by the tier's id. Written back while the tier's pick is still what they state.
    pub meet_picks: BTreeMap<TierId, Vec<MeetPickFacetTable>>,
    /// `[material.color_variant]` as read, kept for a variant this build reads when a band
    /// carries keys it does not claim. The keys follow a band while it is unchanged.
    pub color_variant_bands: Option<ColorVariantTable>,
    /// `[material.custom.absorption_ray_bands_per_mm]` as read, kept when it carries keys this
    /// build does not claim. The keys are written back while the rows are unchanged.
    pub ray_bands: Option<RayBandsTable>,
    /// Keys of each `[[attachments]]` entry that this build did not claim, and a role it does
    /// not know, by the attachment's name.
    pub attachments: BTreeMap<String, toml::Table>,
}

impl UnknownFileKeys {
    /// Whether there is nothing to carry (the usual case).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.top.is_empty()
            && self.preform.is_empty()
            && self.material.is_empty()
            && self.schedule.is_empty()
            && self.history.is_empty()
            && self.tiers.values().all(toml::Table::is_empty)
            && self.concave_tiers.values().all(toml::Table::is_empty)
            && self.render_effects.is_empty()
            && self.inclusions.is_none()
            && self.structure.is_none()
            && self.crystal_axis_plan.is_none()
            && self.color_variant.is_none()
            && self.color_variant_keys.is_empty()
            && self.surfaces.is_empty()
            && self.source.is_empty()
            && self.meet_picks.is_empty()
            && self.color_variant_bands.is_none()
            && self.ray_bands.is_none()
            && self.attachments.values().all(toml::Table::is_empty)
    }
}
