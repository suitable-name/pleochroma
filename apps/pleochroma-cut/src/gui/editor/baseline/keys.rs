//! The comparison keys the strip files its figures under.
//!
//! The Trials view reads the Baseline's figures only against a design whose key names the same
//! conditions. So the Baseline's key is the whole trial key (material, its optics, effects and
//! axis), not the bare material: a design with inclusions, play of color, an abraded edge or a
//! custom material still matches its own Baseline.

use crate::gui::editor::trials::Catalogue;
use pleochroma_cut_core::{Design, StoneRenderEffects};

/// The optics `now` is scored under, apart from its own effects and axis: its material, the
/// library row behind a custom one and, unnamed, the schedule's refractive index. Both sides of
/// the strip are scored under them.
#[must_use]
pub(super) fn optics_of(catalogue: &Catalogue, now: &Design) -> String {
    catalogue.key_of(
        &now.material,
        &StoneRenderEffects::default(),
        now.meta.refractive_index,
    )
}

/// The key of the figures of `scored`, the design now or the Baseline: the material and optics
/// of `now` (both sides are scored under them) with the effects and axis of `scored`.
#[must_use]
pub(super) fn side_key(catalogue: &Catalogue, now: &Design, scored: &Design) -> String {
    catalogue.key_of(
        &now.material,
        &scored.render_effects,
        now.meta.refractive_index,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::{ConstraintTier, EdgeAbrasionEffects, PreformSpec, ScheduleMeta};

    fn design(effects: StoneRenderEffects) -> Design {
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.render_effects = effects;
        design
    }

    /// The Baseline of a design with effects carries the effects in its
    /// key, so the two keys are equal and the Trials show the Baseline's figures; a Baseline
    /// with other effects has another key. The old key was the bare material and never matched
    /// a design whose key named effects.
    #[test]
    fn a_baseline_with_the_designs_effects_has_the_designs_key() {
        let abraded = StoneRenderEffects {
            edge_abrasion: EdgeAbrasionEffects {
                width: 0.02,
                alpha: 0.4,
                halo_rq_nm: 0.0,
            },
            ..StoneRenderEffects::default()
        };
        let now = design(abraded);
        let catalogue = Catalogue::default();
        let design_key = side_key(&catalogue, &now, &now);
        assert!(design_key.contains(";fx="), "{design_key}");
        assert_eq!(side_key(&catalogue, &now, &now.clone()), design_key);

        let polished = design(StoneRenderEffects::default());
        let other = side_key(&catalogue, &now, &polished);
        assert_ne!(other, design_key, "a Baseline with other effects");
    }
}
