//! The crystal of a material at a wavelength, and the absorption weights of one of its modes.

use glam::Vec3;

use crate::{
    color::principal_axes::PrincipalFrame,
    optics::{materials::GemMaterial, raytracer::refraction::boundary::BoundaryCrystal},
};

/// The crystal of a birefringent `material` at `wavelength_nm`, built as the path cache builds
/// it for each of its wavelengths: from the material's indices and optic axis at that
/// wavelength.
pub(in crate::color::metrics) fn crystal_at(
    material: &GemMaterial,
    wavelength_nm: f32,
) -> BoundaryCrystal {
    material.biaxial_indicatrix(wavelength_nm).map_or_else(
        || {
            let n_o = material.dispersion.evaluate(wavelength_nm);
            let n_e = material.extraordinary_index_at(wavelength_nm, n_o);
            BoundaryCrystal::uniaxial(n_o, n_e, material.c_axis)
        },
        BoundaryCrystal::biaxial,
    )
}

/// The weight of each principal axis for the mode `second` of `crystal` at the wave direction
/// `k`, with `n` the crystal's middle index (`indices.y`, the ordinary index of a uniaxial
/// crystal).
///
/// A uniaxial frame lists its two modes as the solver does, ordinary then extraordinary. A
/// biaxial frame lists the slow mode first, the solver the fast one, so the two are exchanged.
pub(in crate::color::metrics::ledger) fn weights_of_mode(
    frame: &PrincipalFrame,
    crystal: BoundaryCrystal,
    k: Vec3,
    n: f32,
    second: bool,
) -> [f32; 3] {
    let (first_listed, second_listed) = frame.mode_weights(k, n);
    if second == crystal.ordinary_extraordinary {
        second_listed
    } else {
        first_listed
    }
}
