//! What the design color combo's list was built from.

use pleochroma::optics::materials::{GemMaterial, variants::ColorVariant};
use pleochroma_cut_core::Design;

/// What a combo list was built from: it is rebuilt only when one of these changes, not on every
/// refresh (a refresh runs after every edit).
#[derive(Debug)]
pub(super) struct ListKey {
    /// Whether the design's material resolved (else the list is the stand-in's).
    resolved: bool,
    /// The material the rows were drawn for: they read its color, its crystal frame and its
    /// rank.
    host: GemMaterial,
    /// The legacy preset triple of the design (the "Legacy" row exists only for it).
    legacy_triple: Option<[f32; 3]>,
    /// Whether the design stores legacy L*C*h bands (the "Legacy" row exists only without them).
    legacy_bands: bool,
    /// The saved variants of the host's material.
    saved: Vec<ColorVariant>,
}

/// The saved variants that belong to the host called `host_name`.
fn saved_for<'a>(
    saved: &'a [ColorVariant],
    host_name: &'a str,
) -> impl Iterator<Item = &'a ColorVariant> {
    saved
        .iter()
        .filter(|variant| variant.material.eq_ignore_ascii_case(host_name))
}

/// Whether the design stores the N-band form of the old L*C*h editor.
fn has_legacy_bands(design: &Design) -> bool {
    design
        .material
        .body_color_bands_override
        .as_ref()
        .is_some_and(|bands| !bands.is_empty())
}

impl ListKey {
    /// The key of the list built for `host`.
    pub(super) fn of(
        resolved: bool,
        host: &GemMaterial,
        design: &Design,
        saved: &[ColorVariant],
    ) -> Self {
        Self {
            resolved,
            host: host.clone(),
            legacy_triple: design.material.body_color_override,
            legacy_bands: has_legacy_bands(design),
            saved: saved_for(saved, &host.name).cloned().collect(),
        }
    }

    /// Whether [`Self::of`] of these inputs would build this key, compared in place without
    /// copying any tensor. The cheap fields go first, the whole host after them.
    pub(super) fn matches(
        &self,
        resolved: bool,
        host: &GemMaterial,
        design: &Design,
        saved: &[ColorVariant],
    ) -> bool {
        self.resolved == resolved
            && self.host.name == host.name
            && self.legacy_triple == design.material.body_color_override
            && self.legacy_bands == has_legacy_bands(design)
            && self.host == *host
            && self.saved.iter().eq(saved_for(saved, &host.name))
    }
}
