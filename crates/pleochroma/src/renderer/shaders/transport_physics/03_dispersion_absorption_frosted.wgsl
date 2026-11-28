
// ---------------------------------------------------------------------------------
// optics::dispersion::DispersionModel::evaluate -- takes the dispersion params as
// explicit arguments (rather than reading a `material: GpuGemMaterial` binding
// directly) so the exact same function body is callable both from the megakernel
// (which has that binding) and from Tier 2's `dispersion_main` (which reads per-case
// values out of its own `DispersionCase` storage buffer instead).
// ---------------------------------------------------------------------------------

fn dispersion_evaluate(model_type: u32, param_a: vec4<f32>, param_b: vec4<f32>, lambda_nm: f32) -> f32 {
    let lambda_um = lambda_nm * 1e-3;
    let l2 = lambda_um * lambda_um;
    if (model_type == 0u) {
        let n2 = 1.0 + (param_a.x * l2) / (l2 - param_b.x);
        return sqrt(max(n2, 1.0));
    } else if (model_type == 1u) {
        var n2: f32 = 1.0;
        n2 = n2 + (param_a.x * l2) / (l2 - param_b.x);
        n2 = n2 + (param_a.y * l2) / (l2 - param_b.y);
        n2 = n2 + (param_a.z * l2) / (l2 - param_b.z);
        return sqrt(max(n2, 1.0));
    } else {
        let l4 = l2 * l2;
        // Floored at 1.0 like the CPU's Cauchy branch and the Sellmeier branches above. An
        // extrapolation outside the fit range (the renderer samples 380-780 nm, while most
        // Cauchy fits are verified only at 486-656 nm) must not give an unphysical n < 1.
        return max(param_a.x + (param_a.y / l2) + (param_a.z / l4), 1.0);
    }
}

// optics::dispersion::DispersionModel::evaluate on a material's OPTIONAL independent
// extraordinary-ray curve (the `extraordinary_*` fields of `GpuGemMaterial`, see
// `renderer::buffers`). It is a separate function because it evaluates a different curve.
// It is the same model on a different parameter set, so it is `dispersion_evaluate` (whose
// `n >= 1` floor matches the CPU's `DispersionModel::evaluate`, which floors every variant).
fn extraordinary_dispersion_evaluate(model_type: u32, param_a: vec4<f32>, param_b: vec4<f32>, lambda_nm: f32) -> f32 {
    return dispersion_evaluate(model_type, param_a, param_b, lambda_nm);
}

// ---------------------------------------------------------------------------------
// optics::raytracer::spectral_absorption -- takes the band array/count as explicit
// arguments (rather than reading `material.o_ray_bands`/`material.e_ray_bands`
// directly) for the same reason as `dispersion_evaluate` above: one shared body, two
// different binding shapes at the call sites. The megakernel calls this once per
// eigenmode (`material.o_ray_bands`/`o_ray_band_count`, then `e_ray_bands`/
// `e_ray_band_count`), avoiding two near-identical `_o`/`_e` copies of this function.
// ---------------------------------------------------------------------------------

// `shape` selects the domain this band is Gaussian in (0 = GaussianWavelength, 1 =
// GaussianEnergy), see `optics::absorption::BandShape`. Mirrors `renderer::buffers::
// GpuAbsorptionBand` field for field. `renderer::gpu::layout_check` checks the layout against
// `layout_echo.wgsl`.
struct AbsorptionBand {
    center_nm: f32,
    width_nm: f32,
    peak: f32,
    shape: u32,
}

// optics::raytracer::spectral_absorption / optics::absorption::AbsorptionBand::evaluate.
// The `shape == 0u` (GaussianWavelength) branch keeps a fixed f32 op order, so existing
// wavelength-domain materials keep bit-identical GPU results.
fn spectral_absorption(bands: array<AbsorptionBand, 8>, band_count: u32, lambda_nm: f32) -> f32 {
    var sum: f32 = 0.0;
    for (var i: u32 = 0u; i < min(band_count, 8u); i = i + 1u) {
        let band = bands[i];
        if (band.shape == 1u) {
            // Well-conditioned wavenumber-difference form -- see
            // optics::absorption::AbsorptionBand::evaluate's GaussianEnergy branch (in
            // absorption.rs) for the full derivation and the f64-verified measurement.
            // Must stay op-for-op identical to that branch.
            let delta_nm = band.center_nm - lambda_nm;
            let nu_diff = 1.0e7 * delta_nm / (lambda_nm * band.center_nm);
            let t = nu_diff / band.width_nm;
            sum = sum + band.peak * exp(-0.5 * t * t);
        } else {
            let t = (lambda_nm - band.center_nm) / band.width_nm;
            sum = sum + band.peak * exp(-0.5 * t * t);
        }
    }
    return sum;
}

// ---------------------------------------------------------------------------------
// Frosted-facet frame: optics::raytracer::frosted_orthonormal_basis, the tangent frame of a
// ground (frosted or bruted) facet and of the scattering lobes. The megakernel takes the ground
// arm for a frosted facet: `ground_sample` (`transport_physics/13_surface_ggx.wgsl`) draws the
// direction and `nee_contribution_ground` (`transport_bounce/06_nee_sampling.wgsl`) the direct
// light. The cosine-weighted frosted bounce and its NEE are not in any kernel.
// ---------------------------------------------------------------------------------

struct FrostedBasis {
    t: vec3<f32>,
    b: vec3<f32>,
}

// optics::raytracer::frosted_orthonormal_basis
fn frosted_orthonormal_basis(n: vec3<f32>) -> FrostedBasis {
    let t = arbitrary_perpendicular(n);
    return FrostedBasis(t, cross(n, t));
}


