//! [`Design::effective_refractive_index`] and its catalogue-aware sibling.
//!
//! The sibling is [`Design::effective_refractive_index_with`]. They give what the `.asc`
//! export's `I` line and the optimizer/tilt curves/viewport derive their material from.

use crate::design::Design;
use pleochroma::optics::materials::GemMaterial;

/// `n` when it can be a refractive index: finite and above one, the values the `.asc` reader
/// and [`crate::material::MaterialSelection::apply_overrides`] accept. Anything else is skipped,
/// so the exported `I` line is always one the reader takes and names the index the model uses.
fn usable_index(n: f64) -> Option<f64> {
    (n.is_finite() && n > 1.0).then_some(n)
}

impl Design {
    /// This design's effective refractive index -- what [`Self::to_asc_schedule`]
    /// writes to the exported `.asc`'s `I` line, and what the optimizer/tilt
    /// curves/viewport derive their material from.
    ///
    /// Precedence: `self.material.refractive_index_override` when set, else the
    /// selected material's own resolved `n_D` (built-ins only -- a caller that wants
    /// custom catalogue materials folded in too should call
    /// [`crate::material::MaterialSelection::resolve`] directly instead), else the
    /// legacy [`crate::design::ScheduleMeta::refractive_index`], used only for a design
    /// with neither an override nor a recognized material name (e.g. an untouched `.asc`
    /// import).
    ///
    /// An override or material index that is not finite or not above one is skipped, as the
    /// material model skips it, so the `I` line is always one the `.asc` reader accepts.
    #[must_use]
    pub fn effective_refractive_index(&self) -> f64 {
        self.material
            .refractive_index_override
            .and_then(usable_index)
            .or_else(|| {
                self.material
                    .name
                    .as_deref()
                    .and_then(crate::material::built_in_refractive_index)
                    .and_then(usable_index)
            })
            .unwrap_or(self.meta.refractive_index)
    }

    /// Like [`Self::effective_refractive_index`], but also consults `custom` -- a
    /// caller's own resolved catalogue materials -- so a design whose
    /// [`crate::material::MaterialSelection::name`] names a CUSTOM catalogue entry
    /// (not one known to [`crate::material::built_in_refractive_index`]) still scores
    /// against that material's real `n_D` instead of silently falling through to the
    /// legacy schedule field.
    ///
    /// Precedence: `self.material.refractive_index_override` when set, else a
    /// `custom` entry whose `name` matches `self.material.name`
    /// (ASCII-case-insensitively, the same match [`crate::material::MaterialLookup`]
    /// implementations in this codebase use), else the built-in table, else the
    /// legacy [`crate::design::ScheduleMeta::refractive_index`] fallback -- exactly
    /// [`Self::effective_refractive_index`]'s own order with one more rung inserted
    /// between "override" and "built-in".
    ///
    /// A caller that already resolves a design's material against a full catalogue
    /// (built-ins plus custom) should call this instead of
    /// [`Self::effective_refractive_index`], passing that same custom list.
    /// [`Self::to_asc_schedule`]/[`Self::to_asc_schedule_from_solved`] and the
    /// optimizer's own objective keep the built-ins-only version, since neither has a
    /// custom catalogue on hand.
    ///
    /// An index that is not finite or not above one is skipped at every rung, as in
    /// [`Self::effective_refractive_index`].
    #[must_use]
    pub fn effective_refractive_index_with(&self, custom: &[GemMaterial]) -> f64 {
        self.material
            .refractive_index_override
            .and_then(usable_index)
            .or_else(|| {
                self.material.name.as_deref().and_then(|name| {
                    custom
                        .iter()
                        .find(|gem| gem.name.eq_ignore_ascii_case(name))
                        .and_then(|gem| usable_index(f64::from(gem.dispersion.evaluate(589.3))))
                })
            })
            .or_else(|| {
                self.material
                    .name
                    .as_deref()
                    .and_then(crate::material::built_in_refractive_index)
                    .and_then(usable_index)
            })
            .unwrap_or(self.meta.refractive_index)
    }
}
