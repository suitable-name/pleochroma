//! Shared fixtures of the chromophore acceptance tests (`acceptance_tests`,
//! `acceptance_budget_tests`, `acceptance_pinned_tests`).

use super::*;
use crate::color::body_color::{BodyColors, Illuminant, body_colors};

/// The 5 mm reference path of the blue recipe.
pub(super) const REF_MM: f64 = 5.0;
/// [`REF_MM`] as the `f32` path length the solver API takes.
pub(super) const REF_MM_F32: f32 = 5.0;

/// The fixed Fermi levels (eV above the valence-band maximum) the reachability and visibility
/// sweeps try on a host with a Fermi model.
pub(super) const FERMI_LEVELS_EV: [f64; 8] = [0.3, 1.5, 2.2, 3.0, 4.0, 5.0, 6.5, 8.0];

pub(super) fn cat() -> &'static ChromophoreCatalogue {
    ChromophoreCatalogue::global()
}

pub(super) fn recipe_of(host: &str, entries: &[(&str, f64)]) -> ColorRecipe {
    let mut r = ColorRecipe::new(host, cat().data_version);
    for (id, amount) in entries {
        assert!(r.set_amount(id, *amount));
    }
    r
}

pub(super) fn colors_of(recipe: &ColorRecipe, path_mm: f64, ill: Illuminant) -> BodyColors {
    let (tensor, _) = resolve(recipe, cat()).expect("resolves cleanly");
    body_colors(&tensor, path_mm, ill)
}

/// splitmix64: a reproducible seeded generator.
pub(super) struct Rng(pub(super) u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next_u64() % n as u64).expect("a remainder below n fits usize")
    }
}

/// A random recipe of 1..=`max_items` distinct selectable items with amounts up to
/// `max_frac * conc_max`; end-member fractions are scaled to sum <= 1. `None` for a host without
/// selectable items.
pub(super) fn random_recipe(
    host_id: &str,
    rng: &mut Rng,
    max_items: usize,
    max_frac: f64,
) -> Option<ColorRecipe> {
    random_recipe_of(
        &cat().selectable_elements(host_id),
        host_id,
        rng,
        max_items,
        max_frac,
    )
}

/// [`random_recipe`] over the items `ids` of the host instead of all its selectable ones.
pub(super) fn random_recipe_of(
    ids: &[String],
    host_id: &str,
    rng: &mut Rng,
    max_items: usize,
    max_frac: f64,
) -> Option<ColorRecipe> {
    let host = cat().host(host_id)?;
    let mut ids = ids.to_vec();
    if ids.is_empty() {
        return None;
    }
    let k = 1 + rng.below(max_items.min(ids.len()));
    let mut recipe = ColorRecipe::new(host_id, cat().data_version);
    for _ in 0..k {
        let id = ids.remove(rng.below(ids.len()));
        let spread = 0.98 * rng.unit();
        let amount = host.element_conc_max(&id) * max_frac * (0.02 + spread);
        recipe.set_amount(&id, amount);
    }
    let em_sum: f64 = host.end_members.iter().map(|m| recipe.amount(&m.id)).sum();
    if em_sum > 0.95 {
        for m in &host.end_members {
            let a = recipe.amount(&m.id);
            if a > 0.0 {
                recipe.set_amount(&m.id, a * 0.95 / em_sum);
            }
        }
    }
    Some(recipe)
}
