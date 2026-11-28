//! Fixtures the material tests share.

use pleochroma::optics::{
    chromophore::{ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve},
    dispersion::DispersionModel,
};

/// A corundum recipe with 0.3 chromium and its resolved bands.
pub(super) fn ruby() -> ColorRecipe {
    let catalogue = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", catalogue.data_version);
    recipe.set_amount("Cr", 0.3);
    let (tensor, _) = resolve(&recipe, catalogue).expect("ruby resolves");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    recipe
}

/// A Cauchy curve `a + b / lambda^2` without the third term.
pub(super) const fn cauchy(a: f32, b: f32) -> DispersionModel {
    DispersionModel::Cauchy { a, b, c: 0.0 }
}
