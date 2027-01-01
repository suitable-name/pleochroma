//! Primary-data checks against the Caltech raw spectra, which carry no composition: shapes only
//! (see `primary_data_tests` for the method).

use super::primary_data_support::{Table, cat, data_alpha, table};
use crate::color::{
    body_color::{Illuminant, body_color},
    cie1931::cie_1931_cmf,
};

// ---------------------------------------------------------------------------------------------
// Caltech shape references (no composition)
// ---------------------------------------------------------------------------------------------

/// color weight `xbar + ybar + zbar` at `lambda` (the weight of the fits).
fn weight(lambda: f64) -> f64 {
    let c = cie_1931_cmf(crate::cast::f64_to_f32(lambda));
    f64::from(c[0] + c[1] + c[2])
}

/// color-weighted shape residual of `model` (alpha per unit, cm^-1) against `target` (cm^-1)
/// over `from_nm`-780 nm at 1 nm after the best scale and flat offset: returns
/// `(scale, offset, rms / weighted spread of the target)`.
fn shape_residual(
    model: &dyn Fn(f64) -> f64,
    target: &dyn Fn(f64) -> f64,
    from_nm: i32,
) -> (f64, f64, f64) {
    let pts: Vec<(f64, f64, f64)> = (from_nm..=780)
        .map(|l| {
            let l = f64::from(l);
            (model(l), target(l), weight(l))
        })
        .collect();
    let (mut sw, mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &(x, y, w) in &pts {
        let w = w * w;
        sw += w;
        let wx = w * x;
        let wy = w * y;
        let wxx = w * x * x;
        let wxy = w * x * y;
        sx += wx;
        sy += wy;
        sxx += wxx;
        sxy += wxy;
    }
    let cross_weighted = sw * sxy;
    let cross_plain = sx * sy;
    let square_weighted = sw * sxx;
    let mean_square = sx.powi(2);
    let scale = (cross_weighted - cross_plain) / (square_weighted - mean_square);
    let scaled_mean = scale * sx;
    let offset = (sy - scaled_mean) / sw;
    let (mut res, mut spread) = (0.0, 0.0);
    for &(x, y, w) in &pts {
        let w = w * w;
        let predicted = scale * x;
        let fit_sq = (predicted + offset - y).powi(2);
        let res_term = w * fit_sq;
        res += res_term;
        let spread_term = w * (y - sy / sw).powi(2);
        spread += spread_term;
    }
    (scale, offset, (res / spread).sqrt())
}

/// Napierian alpha (cm^-1) of an `A_` column of a Caltech file of path `path_cm`.
fn caltech_alpha(t: &Table, col: usize, path_cm: f64) -> impl Fn(f64) -> f64 + '_ {
    move |l| std::f64::consts::LN_10 * t.at(col, l) / path_cm
}

/// The recipe's alpha (cm^-1 per unit) of one chromophore and polarisation, as a function of nm.
fn eval(host: &str, id: &str, pol: &str) -> impl Fn(f64) -> f64 + use<> {
    let (host, id, pol) = (host.to_string(), id.to_string(), pol.to_string());
    move |l: f64| data_alpha(&host, &id, &pol, l, 1.0)
}

/// Prints each `(name, residual, limit)` row and asserts the residual is within its limit.
fn assert_residuals_within_limits(checks: Vec<(&str, f64, f64)>) {
    for (name, rel, limit) in checks {
        eprintln!(
            "shape {name}: residual {:.1} % of the weighted spread",
            100.0 * rel
        );
        assert!(
            rel <= limit,
            "{name}: {:.1} % > {:.0} %",
            100.0 * rel,
            100.0 * limit
        );
    }
}

/// Shape of the refitted hosts against the Caltech raw spectra: the color-weighted residual
/// after a free scale and flat offset (the pedestal), as a share of the target's weighted
/// spread. The scale is not asserted (no composition); the shapes are.
#[test]
fn recipe_shapes_follow_the_caltech_spectra() {
    // Chrysoberyl beta (raw ch874.a) and gamma (5 nm digest of ch874.b).
    let raw = table("caltech_chrysoberyl_grr874_beta_ch874a_0p717mm");
    let digest = table("caltech_chrysoberyl_grr874_5nm");
    let checks: Vec<(&str, f64, f64)> = vec![
        (
            "chrysoberyl beta",
            shape_residual(
                &eval("chrysoberyl", "Cr3+", "b"),
                &caltech_alpha(&raw, 1, 0.0717),
                380,
            )
            .2,
            0.10,
        ),
        (
            "chrysoberyl gamma",
            shape_residual(
                &eval("chrysoberyl", "Cr3+", "g"),
                &caltech_alpha(&digest, digest.col("A_gamma"), 0.0717),
                380,
            )
            .2,
            0.15,
        ),
        // Emerald GRR 3570.
        (
            "beryl Cr3+ o",
            {
                let t = table("caltech_emerald_grr3570_5nm");
                shape_residual(
                    &eval("beryl", "Cr3+", "o"),
                    &caltech_alpha(&t, t.col("A_E_perp_c"), 0.0859),
                    380,
                )
                .2
            },
            0.12,
        ),
        (
            "beryl Cr3+ e",
            {
                let t = table("caltech_emerald_grr3570_5nm");
                shape_residual(
                    &eval("beryl", "Cr3+", "e"),
                    &caltech_alpha(&t, t.col("A_E_par_c"), 0.0859),
                    380,
                )
                .2
            },
            0.25,
        ),
        // Peridot GRR 418 (the three raw files).
        (
            "peridot alpha",
            shape_residual(
                &eval("peridot", "Fe2+ (fayalite component, M1/M2)", "a"),
                &caltech_alpha(&table("caltech_olivine_grr418_alpha"), 1, 0.1141),
                380,
            )
            .2,
            0.12,
        ),
        (
            "peridot beta",
            shape_residual(
                &eval("peridot", "Fe2+ (fayalite component, M1/M2)", "b"),
                &caltech_alpha(&table("caltech_olivine_grr418_beta"), 1, 0.11381),
                380,
            )
            .2,
            0.12,
        ),
        (
            "peridot gamma",
            shape_residual(
                &eval("peridot", "Fe2+ (fayalite component, M1/M2)", "g"),
                &caltech_alpha(&table("caltech_olivine_grr418_gamma"), 1, 0.066),
                380,
            )
            .2,
            0.15,
        ),
        // Amethyst (Anahi).
        (
            "quartz amethyst centre",
            {
                let t = table("caltech_quartz_amethyst_ameth_bo_5nm");
                shape_residual(
                    &eval("quartz", "Fe4+ (amethyst centre)", "o"),
                    &caltech_alpha(&t, t.col("A_E_perp_c"), 0.617),
                    380,
                )
                .2
            },
            0.15,
        ),
    ];
    assert_residuals_within_limits(checks);
}

/// Zoisite GRR 1265 (405-780 nm only; no data below): the tanzanite shapes.
#[test]
fn tanzanite_shapes_follow_the_caltech_zoisite_spectra() {
    let z = table("caltech_zoisite_grr1265_5nm");
    let id = "V3+ (natural unheated, trichroic)";
    for (name, pol, col, limit) in [
        ("tanzanite alpha", "a", "A_b_alpha", 0.08),
        ("tanzanite beta", "b", "A_c_beta", 0.40),
        ("tanzanite gamma", "g", "A_a_gamma", 0.20),
    ] {
        let rel = shape_residual(
            &eval("tanzanite", id, pol),
            &caltech_alpha(&z, z.col(col), 0.3),
            405,
        )
        .2;
        eprintln!("shape {name}: residual {:.1} %", 100.0 * rel);
        assert!(rel <= limit, "{name}: {:.1} %", 100.0 * rel);
    }
}

/// The GIA Cr3+ sigma itself through the same metric (scale ~ 1 per wt%).
#[test]
fn the_gia_cr3plus_sigma_fits_the_recipe_with_unit_scale() {
    let g = table("gia_cr3plus_sample1110_sigma");
    let n_wt = cat()
        .host("corundum")
        .expect("corundum")
        .n_site_for_unit("wt_pct_oxide:Cr2O3");
    for (pol, col, limit) in [
        ("o", "sigma_E_perp_c_cm2", 0.18),
        ("e", "sigma_E_par_c_cm2", 0.18),
    ] {
        let c = g.col(col);
        let (s, _, rel) =
            shape_residual(&eval("corundum", "Cr3+", pol), &|l| g.at(c, l) * n_wt, 380);
        eprintln!(
            "shape Cr3+ {pol}: scale {s:.3}, residual {:.1} %",
            100.0 * rel
        );
        assert!(
            (s - 1.0).abs() < 0.08 && rel <= limit,
            "{pol}: scale {s:.3}, {:.1} %",
            100.0 * rel
        );
    }
}

/// The Caltech ruby GRR 1843 (`E_perp_c`, no composition) has a negative b* like the GIA ruby:
/// computed from the raw file, D65 b* -12.6 (0.787 mm) with the file's own baseline offset.
#[test]
fn caltech_ruby_e_perp_c_is_purplish_red_too() {
    let t = table("caltech_ruby_grr1843_eperpc_0p787mm");
    let lab = body_color(
        |l| std::f64::consts::LN_10 * t.at(1, l) / 0.0787 / 10.0,
        0.787,
        Illuminant::D65,
    )
    .lab;
    eprintln!("Caltech GRR 1843 E_perp_c D65: {lab:.1?}");
    assert!(lab[1] > 25.0 && lab[2] < -5.0, "{lab:.1?}");
}

/// The Caltech blue sapphire GRR 1020a has its Fe2+-Fe3+ maximum at 870-890 nm and `E_par_c`
/// weaker than `E_perp_c` at 580 nm, as the recipe's Fe2+-Ti4+ cross-sections are. The file's
/// pedestal makes the absolute ratio unusable.
#[test]
fn caltech_sapphire_has_the_expected_pleochroism() {
    let o = table("caltech_sapphire_grr1020a_eperpc_4p289mm");
    let e = table("caltech_sapphire_grr1020a_eparc_4p289mm");
    let peak = o
        .rows
        .iter()
        .filter(|r| r[0] > 700.0 && r[0] < 1000.0)
        .max_by(|a, b| a[1].total_cmp(&b[1]))
        .expect("rows");
    assert!(
        (860.0..=900.0).contains(&peak[0]),
        "Fe2+-Fe3+ maximum at {} nm",
        peak[0]
    );
    assert!(e.at(1, 580.0) < o.at(1, 580.0));
    let (ro, re) = (
        data_alpha("corundum", "Fe2+-Ti4+", "o", 580.0, 1.0),
        data_alpha("corundum", "Fe2+-Ti4+", "e", 580.0, 1.0),
    );
    assert!(re < ro);
}
