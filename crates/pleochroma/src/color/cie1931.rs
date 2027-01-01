//! CIE 1931 2° Standard Observer color matching functions (CMFs), tabulated at 5 nm and
//! linearly interpolated.
//!
//! # Why a table, not an analytic fit
//!
//! The Wyman/Sloan/Shirley (2013) multi-lobe Gaussian fit deviates from the real observer:
//! about 1-3% in XYZ overall, ~5% by 480 nm, and roughly 50% at the ~500 nm x-bar minimum,
//! where the true value is tiny (table entries as small as 0.0024). A test pins this
//! divergence: `legacy_fit_diverges_from_the_table_at_the_x_bar_trough`.
//!
//! [`CIE_1931_TABLE`] is the standard observer (CIE 15:2004 Table T.4) at its published
//! 5 nm resolution, 380-780 nm. [`cie_1931_cmf`] linearly interpolates between entries.
//!
//! Single source of truth: [`optics::raytracer`](crate::optics::raytracer) delegates to
//! [`cie_1931_cmf`] rather than keeping its own copy of the table.
//!
//! # ULP-budgeted WGSL transcription
//!
//! A WGSL port with the same `const` table and the same `floor`, fraction and lerp steps in
//! the same order reproduces [`cie_1931_cmf`] within a small ULP budget, not bit-for-bit:
//! WGSL leaves `fma` contraction, `/`, `sqrt` and `sin`/`cos` implementation-defined. Keep
//! the lookup and interpolation in plain `f32`, with no `mul_add` and no `f64` intermediates.

/// Wavelength (nm) of the table's first entry.
const TABLE_START_NM: f32 = 380.0;

/// Wavelength (nm) spacing between consecutive table entries.
const TABLE_STEP_NM: f32 = 5.0;

// Standard CIE 1931 2° observer color matching functions `[x_bar, y_bar, z_bar]`,
// 380-780nm at 5nm intervals (81 entries) -- CIE 15:2004 Table T.4 / CIE 1931 2°
// observer, 5 nm, as conventionally published to 4 decimal places.
//
// The numbers live in `cie1931/table.rs`, the one source the build crate also reads for the
// WGSL units.
mod table;
pub(crate) use table::CIE_1931_TABLE;

/// Integral of the tabulated `y_bar` over 380-780 nm, as a left Riemann sum at the 5 nm step.
///
/// The one normaliser the optics integrators divide by (the shaders carry its shortest
/// round-trip decimal), so an equal-energy white spectrum integrates to `Y = 1`. Computed
/// as a `const` from [`CIE_1931_TABLE`] so it cannot drift from the table.
pub const CIE_1931_Y_INTEGRAL_5NM: f32 = {
    let mut sum = 0.0f32;
    let mut i = 0usize;
    while i < CIE_1931_TABLE.len() {
        sum += CIE_1931_TABLE[i][1];
        i += 1;
    }
    sum * TABLE_STEP_NM
};

/// CIE 1931 2° Standard Observer Color Matching Functions at `lambda_nm`, by linear
/// interpolation of [`CIE_1931_TABLE`].
///
/// Returns `[0.0, 0.0, 0.0]` outside the tabulated 380-780 nm range. The renderer's wavelength
/// sampling stays inside that range, so this is a defensive bound.
///
/// # ULP-budgeted WGSL transcription
///
/// Plain `f32` arithmetic in a fixed order (`index = floor((lambda - start) / step)`,
/// `t = position - index`, `lo + (hi - lo) * t`), with no `mul_add` and no `f64`
/// intermediate. The WGSL copies in `renderer/shaders` (`environment.wgsl`, `furnace.wgsl`)
/// must keep these steps in this order; see the module doc for the ULP budget.
///
/// The lerp is deliberately plain (each product is a named intermediate, no `mul_add`/fma), so
/// a WGSL port doing the exact same steps reproduces it within a small ULP budget; see
/// `shaders/{environment,furnace,spectral_transport}.wgsl`'s copies of it.
#[must_use]
pub fn cie_1931_cmf(lambda_nm: f32) -> [f32; 3] {
    const TABLE_SPAN_NM: f32 = (CIE_1931_TABLE.len() - 1) as f32 * TABLE_STEP_NM;
    const TABLE_END_NM: f32 = TABLE_START_NM + TABLE_SPAN_NM;
    const LAST_INDEX: usize = CIE_1931_TABLE.len() - 1;

    if !(TABLE_START_NM..=TABLE_END_NM).contains(&lambda_nm) {
        return [0.0, 0.0, 0.0];
    }

    let position = (lambda_nm - TABLE_START_NM) / TABLE_STEP_NM;
    // `lambda_nm` is inside the table range, so `position` is 0..=table length and the floor is
    // a valid index.
    let index0 = crate::cast::f32_to_usize(position.floor()).min(LAST_INDEX - 1);
    let index1 = index0 + 1;
    let t = position - index0 as f32;

    let lo = CIE_1931_TABLE[index0];
    let hi = CIE_1931_TABLE[index1];
    let step_x = (hi[0] - lo[0]) * t;
    let step_y = (hi[1] - lo[1]) * t;
    let step_z = (hi[2] - lo[2]) * t;
    [lo[0] + step_x, lo[1] + step_y, lo[2] + step_z]
}

/// Batched form of [`cie_1931_cmf`] over 8 wavelengths.
///
/// A table lookup has no transcendental to share across lanes, so this is a plain per-lane
/// call. Bit-identical to 8 separate [`cie_1931_cmf`] calls.
#[must_use]
pub fn cie_1931_cmf_x8(lambdas: &[f32; 8]) -> [[f32; 3]; 8] {
    lambdas.map(cie_1931_cmf)
}

/// The Wyman, Sloan, Shirley (2013) multi-lobe analytic fit to the CIE 1931 CMFs.
///
/// Test-only reference, to measure the table against (see the module doc).
#[cfg(test)]
fn cie_1931_cmf_legacy_gaussian_fit(lambda_nm: f32) -> [f32; 3] {
    fn lobe(x: f32, mu: f32, sigma_lo: f32, sigma_hi: f32) -> f32 {
        let sigma = if x < mu { sigma_lo } else { sigma_hi };
        let t = (x - mu) / sigma;
        (-0.5 * t * t).exp()
    }

    let l = lambda_nm;
    let x = 0.065f32.mul_add(
        -lobe(l, 501.1, 20.4, 26.2),
        1.056f32.mul_add(
            lobe(l, 599.8, 37.9, 31.0),
            0.362 * lobe(l, 442.0, 16.0, 26.7),
        ),
    );
    let y = 0.286f32.mul_add(
        lobe(l, 530.9, 16.3, 31.1),
        0.821 * lobe(l, 568.8, 46.9, 40.5),
    );
    let z = 0.681f32.mul_add(
        lobe(l, 459.0, 26.0, 13.8),
        1.217 * lobe(l, 437.0, 11.8, 36.0),
    );
    [x.max(0.0), y.max(0.0), z.max(0.0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`cie_1931_cmf_x8`] must return the tabulated CIE 1931 rows, lane by lane:
    ///
    /// - 380, 555 and 780nm are exact table points (`t == 0`), so the lanes must equal
    ///   the table rows `[0.0014, 0.0, 0.0065]`, `[0.5121, 1.0, 0.0057]` and
    ///   `[0.0, 0.0, 0.0]` exactly.
    /// - 552nm lies at position `(552 - 380) / 5 = 34.4`, i.e. between the 550nm row
    ///   `[0.4334, 0.9950, 0.0087]` and the 555nm row `[0.5121, 1.0000, 0.0057]` at
    ///   `t = 0.4`: `x = 0.4334 + 0.0787 * 0.4 = 0.46488`,
    ///   `y = 0.9950 + 0.0050 * 0.4 = 0.9970`, `z = 0.0087 - 0.0030 * 0.4 = 0.0075`.
    /// - 502.5nm lies halfway between the 500nm row `[0.0049, 0.3230, 0.2720]` and the
    ///   505nm row `[0.0024, 0.4073, 0.2123]`: the means are `0.00365`, `0.36515` and
    ///   `0.24215`.
    /// - 379 and 781nm are outside the table and must give zero.
    #[test]
    fn cmf_x8_returns_the_tabulated_rows() {
        let lambdas = [380.0, 555.0, 780.0, 552.0, 502.5, 480.0, 379.0, 781.0];
        let batched = cie_1931_cmf_x8(&lambdas);

        assert_eq!(batched[0], [0.0014, 0.0, 0.0065], "380nm is the first row");
        assert_eq!(batched[1], [0.5121, 1.0, 0.0057], "555nm is the y_bar peak");
        assert_eq!(
            batched[2],
            [0.0, 0.0, 0.0],
            "780nm is the last (all-zero) row"
        );
        assert_eq!(batched[5], [0.0956, 0.1390, 0.8130], "480nm is a table row");
        assert_eq!(batched[6], [0.0, 0.0, 0.0], "379nm is below the table");
        assert_eq!(batched[7], [0.0, 0.0, 0.0], "781nm is above the table");

        let interpolated = [
            (3, [0.46488, 0.9970, 0.0075]),
            (4, [0.00365, 0.36515, 0.24215]),
        ];
        for (lane, expected) in interpolated {
            for (channel, (&got, want)) in batched[lane].iter().zip(expected).enumerate() {
                assert!(
                    (got - want).abs() < 1e-5,
                    "lane {lane} channel {channel}: got {got}, hand-interpolated {want}"
                );
            }
        }
    }

    /// A wavelength exactly on a table entry (555nm = 380 + 35*5, an exact multiple of
    /// the 5nm step) must return that entry exactly: `t` lands on exactly `0.0`, so the
    /// interpolation reduces to `lo + 0.0 == lo` with no rounding.
    #[test]
    fn table_point_555nm_returns_the_table_exactly() {
        let [x, y, z] = cie_1931_cmf(555.0);
        assert_eq!(x, 0.5121, "x_bar(555) must equal the table entry exactly");
        assert_eq!(
            y, 1.0000,
            "y_bar(555) must equal the table entry exactly (the CMF peak)"
        );
        assert_eq!(z, 0.0057, "z_bar(555) must equal the table entry exactly");
    }

    /// Another exact table point away from the peak, so the test above cannot pass only
    /// because `y_bar` is `1.0` there.
    #[test]
    fn table_point_480nm_returns_the_table_exactly() {
        let [x, y, z] = cie_1931_cmf(480.0);
        assert_eq!(x, 0.0956);
        assert_eq!(y, 0.1390);
        assert_eq!(z, 0.8130);
    }

    /// Halfway between two table entries (382.5nm, between the 380nm and 385nm rows)
    /// must return their exact arithmetic mean -- `t == 0.5`, and `lo + (hi-lo)*0.5`.
    #[test]
    fn interpolation_midpoint_is_the_mean_of_its_two_table_entries() {
        let [x, y, z] = cie_1931_cmf(382.5);
        let lo = CIE_1931_TABLE[0];
        let hi = CIE_1931_TABLE[1];
        for (got, (l, h)) in [x, y, z].into_iter().zip(lo.into_iter().zip(hi)) {
            let expected = l.midpoint(h);
            assert!(
                (got - expected).abs() < 1e-6,
                "got {got}, expected midpoint {expected}"
            );
        }
    }

    /// Wavelengths outside 380-780 nm return exactly zero, not the nearest edge row: the
    /// eye's CMFs are ~zero outside this range.
    #[test]
    fn out_of_range_wavelengths_return_zero() {
        assert_eq!(cie_1931_cmf(379.999), [0.0, 0.0, 0.0]);
        assert_eq!(cie_1931_cmf(780.001), [0.0, 0.0, 0.0]);
        assert_eq!(cie_1931_cmf(300.0), [0.0, 0.0, 0.0]);
        assert_eq!(cie_1931_cmf(850.0), [0.0, 0.0, 0.0]);
    }

    /// The boundary wavelengths are in range and return the first and last table rows exactly.
    #[test]
    fn boundary_wavelengths_return_the_table_edges_exactly() {
        assert_eq!(cie_1931_cmf(380.0), CIE_1931_TABLE[0]);
        assert_eq!(cie_1931_cmf(780.0), CIE_1931_TABLE[80]);
    }

    /// [`CIE_1931_Y_INTEGRAL_5NM`] is the one normaliser every integrator divides by, and
    /// its shortest round-trip decimal is the literal the shaders carry.
    #[test]
    fn y_integral_is_the_table_sum_and_the_shader_literal() {
        assert_eq!(
            CIE_1931_Y_INTEGRAL_5NM.to_bits(),
            106.855_47_f32.to_bits(),
            "the shader literal is the shortest decimal that round-trips to the constant"
        );
    }

    /// An equal-energy spectrum integrates to `Y = 1` with a 1 nm rectangle-rule sum divided
    /// by [`CIE_1931_Y_INTEGRAL_5NM`].
    #[test]
    fn equal_energy_spectrum_integrates_to_y_one() {
        let mut xyz = [0.0f32; 3];
        for step in 0..=(780 - 380) {
            let lambda = 380.0f32 + step as f32;
            let cmf = cie_1931_cmf(lambda);
            xyz[0] += cmf[0];
            xyz[1] += cmf[1];
            xyz[2] += cmf[2];
        }
        let y = xyz[1] / CIE_1931_Y_INTEGRAL_5NM;
        assert!(
            (y - 1.0).abs() < 1e-3,
            "equal-energy Y should be ~1.0 (got {y}); tolerance is looser than a 1e-4 an \
             exact analytic integral would allow because this is a 1nm-step rectangle-rule \
             quadrature of a piecewise-LINEAR interpolant of a 5nm table, not the closed-form \
             integral of a smooth curve"
        );
    }

    /// D65 chromaticity from a 401-point 1 nm quadrature against the tabulated D65 SPD (as in
    /// `optics::raytracer::color::compute_illuminant_white_balance`) must land near the
    /// standard (0.3127, 0.3290).
    #[test]
    fn d65_chromaticity_matches_the_standard_value() {
        use crate::optics::raytracer::environment::d65_relative_spectral_power;

        let mut xyz = [0.0f32; 3];
        for step in 0..=(780 - 380) {
            let lambda = 380.0f32 + step as f32;
            let cmf = cie_1931_cmf(lambda);
            let power = d65_relative_spectral_power(lambda);
            xyz[0] = cmf[0].mul_add(power, xyz[0]);
            xyz[1] = cmf[1].mul_add(power, xyz[1]);
            xyz[2] = cmf[2].mul_add(power, xyz[2]);
        }
        let sum = xyz[0] + xyz[1] + xyz[2];
        let x = xyz[0] / sum;
        let y = xyz[1] / sum;
        assert!(
            (x - 0.3127).abs() < 2e-3,
            "D65 chromaticity x should be ~0.3127 (got {x})"
        );
        assert!(
            (y - 0.3290).abs() < 2e-3,
            "D65 chromaticity y should be ~0.3290 (got {y})"
        );
    }

    /// Away from the x-bar trough (e.g. at either lobe's own peak), the analytic fit and
    /// the table stay within 5% relative of each other -- the fit's problem is
    /// specifically the trough between its two lobes, not a globally wrong shape.
    #[test]
    fn legacy_fit_and_table_agree_within_5_percent_at_the_x_bar_lobe_peaks() {
        for lambda in [445.0f32, 600.0] {
            let table_x = cie_1931_cmf(lambda)[0];
            let fit_x = cie_1931_cmf_legacy_gaussian_fit(lambda)[0];
            let rel_err = (fit_x - table_x).abs() / table_x;
            assert!(
                rel_err < 0.05,
                "at {lambda}nm (a lobe peak): table x_bar={table_x}, fit x_bar={fit_x}, \
                 relative error {rel_err} should be < 5%"
            );
        }
    }

    /// The `x_bar` trough between the fit's two lobes (its near-zero minimum, around
    /// 495-510nm -- table entries as small as 0.0024) is exactly where the module doc
    /// comment says the Gaussian fit is worst: a sum of two asymmetric Gaussians
    /// doesn't fall to the real curve's near-zero trough value as sharply as the
    /// tabulated observer actually does, so the fit overshoots there by well over 5%
    /// relative -- this is why this module uses a table instead of an analytic fit.
    #[test]
    fn legacy_fit_diverges_from_the_table_at_the_x_bar_trough() {
        let lambda = 500.0f32;
        let table_x = cie_1931_cmf(lambda)[0];
        let fit_x = cie_1931_cmf_legacy_gaussian_fit(lambda)[0];
        let rel_err = (fit_x - table_x).abs() / table_x;
        assert!(
            rel_err > 0.05,
            "at {lambda}nm (the x_bar trough): table x_bar={table_x}, fit x_bar={fit_x}, \
             expected the old fit to diverge by MORE than 5% relative here -- if this now \
             passes with a smaller error, the trough claim in this module's doc comment is \
             stale and should be re-measured"
        );
    }
}
