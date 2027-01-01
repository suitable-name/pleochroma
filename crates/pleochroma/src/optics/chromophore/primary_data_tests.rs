//! Checks the physics recipes against the chromophore research's primary data.
//!
//! The data is `docs/chromophores/research-2026-10-primary-data.md`
//! (`data/reference_spectra/gia_*` and `caltech_*`), not the research's stated CIELAB.
//!
//! Method (as `reference_validation`): `T = exp(-alpha L)`, D65 or A (Planckian 2856 K),
//! 380-780 nm at 1 nm, CIE 1931 2 degrees, Lab relative to the illuminant's own white, through
//! `color::body_color`. The GIA cross-sections sigma (cm^2 per ion, Napierian) become
//! `alpha = sigma N` with `N = ppma x PPMA_CM3` cm^-3 for ppma of all atoms.
//!
//! - GIA: the pipeline reproduces GIA's published Appendix 2 colors (dE00 1-2.5), the Cr3+, V3+
//!   and Fe2+-Ti4+ recipes reproduce the GIA cross-sections (shape and magnitude).
//! - Caltech: shape references only (no composition): the fitted ray spectra are compared with
//!   a free scale and flat offset.
//!
//! The fixtures are in `primary_data_support`; this file holds the fixture hygiene and the GIA
//! Cr3+ and V3+ checks, `primary_data_axis_tests` the Fe2+-Ti4+ pair and the ray colors,
//! `primary_data_caltech_tests` the Caltech shape references.

pub(super) use super::primary_data_support::{
    PPMA_CM3, data_alpha, hue_deg, ray_lab, sigma_lab, table, tensor,
};
use super::{
    primary_data_support::{A, PRIMARY, cat, cr_recipe, parse},
    *,
};
use crate::color::body_color::{Illuminant, body_colors, delta_e_2000};

// ---------------------------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------------------------

/// An `appendix2_lab` line reads only `D65` and `A`; any other illuminant name is a
/// fixture error, never silently read as A.
#[test]
#[should_panic(expected = "unknown illuminant D50")]
fn an_appendix2_line_with_an_unknown_illuminant_is_refused() {
    parse(
        "x",
        "# appendix2_lab: E_perp_c | D50 | 10.0 | 50.0 | 1.0 | 2.0\nnm,c\n400,1.0\n",
    )
    .appendix2();
}

/// Hygiene: every primary fixture has the metadata header of the existing fixtures, increasing
/// wavelengths, and the Caltech files say that they carry no composition (shape only).
#[test]
fn primary_fixtures_carry_metadata_and_caltech_files_are_marked_shape_only() {
    assert_eq!(PRIMARY.len(), 14);
    for (name, text) in PRIMARY {
        let t = parse(name, text);
        for key in [
            "sample",
            "host",
            "composition",
            "units",
            "path_cm",
            "source",
        ] {
            assert!(t.meta(key).is_some(), "{name}: missing # {key}:");
        }
        assert!(t.rows.len() >= 9, "{name}: {} rows", t.rows.len());
        assert!(
            t.rows.windows(2).all(|w| w[0][0] < w[1][0]),
            "{name}: wavelengths not increasing"
        );
        if name.starts_with("caltech_") {
            assert!(
                t.meta("composition")
                    .is_some_and(|c| c.contains("no composition, shape only")),
                "{name}: Caltech files carry no composition"
            );
            assert!(t.columns.iter().all(|c| c.starts_with("A_")), "{name}");
        }
    }
    // The GIA Cr3+ sheet is the sample-1110 cross-section with the 36 Appendix 2 colors.
    let gia = table("gia_cr3plus_sample1110_sigma");
    assert_eq!(gia.appendix2().len(), 36);
    assert_eq!(gia.rows.first().expect("rows")[0], 200.0);
    assert_eq!(gia.rows.last().expect("rows")[0], 800.0);
}

// ---------------------------------------------------------------------------------------------
// GIA pipeline and the Cr3+ recipe
// ---------------------------------------------------------------------------------------------

/// The GIA sample-1110 cross-sections through the color code reproduce GIA's Appendix 2 colors.
/// Up to 375 ppma*cm: dE00 <= 2 per polarisation, and <= 3 for the "both" column
/// (2 `E_perp` + `E_par`) / 3, since GIA does not state its exact mix.
#[test]
fn gia_sigma_through_our_color_code_reproduces_appendix_2() {
    let t = table("gia_cr3plus_sample1110_sigma");
    let cols = (t.col("sigma_E_perp_c_cm2"), t.col("sigma_E_par_c_cm2"));
    let mut worst: f64 = 0.0;
    for a in t.appendix2().iter().filter(|a| a.ppma_cm <= 375.0) {
        let lab = sigma_lab(&t, cols, &a.spec, a.ppma_cm, a.illuminant);
        let de = delta_e_2000(lab, a.lab);
        eprintln!(
            "GIA {} {:?} {} ppma*cm: ours {lab:.1?} GIA {:.1?} dE00 {de:.2}",
            a.spec, a.illuminant, a.ppma_cm, a.lab
        );
        let limit = if a.spec == "both" { 3.0 } else { 2.0 };
        assert!(
            de <= limit,
            "{} {} ppma*cm: dE00 {de:.2}",
            a.spec,
            a.ppma_cm
        );
        worst = worst.max(de);
    }
    assert!(worst > 0.5, "the check compares real colors: {worst}");
}

/// The corundum Cr3+ recipe at 100 and 375 ppma*cm reproduces GIA's Appendix 2 colors
/// (`E_perp_c`, `E_par_c`; D65 and A) within dE00 3, and the unpolarised "both" mix within 4.
#[test]
fn cr_recipe_reproduces_gia_appendix_2_colors() {
    let t = table("gia_cr3plus_sample1110_sigma");
    for a in t
        .appendix2()
        .iter()
        .filter(|a| (a.ppma_cm - 100.0).abs() < 1e-9 || (a.ppma_cm - 375.0).abs() < 1e-9)
    {
        let r = cr_recipe(a.ppma_cm);
        let c = body_colors(&tensor(&r), 10.0, a.illuminant);
        let lab = match a.spec.as_str() {
            "E_perp_c" => c.o_ray.lab,
            "E_par_c" => c.e_ray.lab,
            _ => c.unpolarised.lab,
        };
        let de = delta_e_2000(lab, a.lab);
        eprintln!(
            "Cr recipe {} {:?} {} ppma*cm: {lab:.1?} vs GIA {:.1?} dE00 {de:.2}",
            a.spec, a.illuminant, a.ppma_cm, a.lab
        );
        let limit = if a.spec == "both" { 4.0 } else { 3.0 };
        assert!(
            de <= limit,
            "{} {:?} {} ppma*cm: dE00 {de:.2}",
            a.spec,
            a.illuminant,
            a.ppma_cm
        );
    }
}

/// The recipe follows the GIA cross-section itself (not only the published colors) from 30 to
/// 3000 ppma*cm: dE00 <= 3 per polarisation, including the dark colors where Appendix 2 and the
/// cross-section differ.
#[test]
fn cr_recipe_tracks_the_gia_sigma_color_up_to_3000_ppma_cm() {
    let t = table("gia_cr3plus_sample1110_sigma");
    let cols = (t.col("sigma_E_perp_c_cm2"), t.col("sigma_E_par_c_cm2"));
    for d in [30.0, 100.0, 200.0, 375.0, 750.0, 1500.0, 3000.0] {
        let tens = tensor(&cr_recipe(d));
        for ill in [Illuminant::D65, A] {
            for (which, ray) in [("E_perp_c", 'o'), ("E_par_c", 'e')] {
                let de = delta_e_2000(
                    ray_lab(&tens, ray, 10.0, ill),
                    sigma_lab(&t, cols, which, d, ill),
                );
                assert!(de <= 3.0, "{which} {ill:?} {d} ppma*cm: dE00 {de:.2}");
            }
        }
    }
}

/// The recipe's Cr absorption at 450, 475 and 500 nm follows the GIA cross-section within 25 %.
/// Every Cr3+ band centred in 430-520 nm is narrower than 4500 cm^-1, and the charge-transfer
/// bands are UV edge tails below 380 nm.
#[test]
fn ruby_window_is_open_and_the_lmct_window_band_is_removed() {
    let t = table("gia_cr3plus_sample1110_sigma");
    let c = t.col("sigma_E_perp_c_cm2");
    let n_wt = cat()
        .host("corundum")
        .expect("corundum")
        .n_site_for_unit("wt_pct_oxide:Cr2O3");
    for nm in [450.0, 475.0, 500.0] {
        let model = data_alpha("corundum", "Cr3+", "o", nm, 1.0);
        let gia = t.at(c, nm) * n_wt;
        eprintln!("Cr window {nm} nm: recipe {model:.2} vs GIA {gia:.2} cm^-1 per wt%");
        assert!(
            (model / gia - 1.0).abs() < 0.25,
            "{nm} nm: {model:.2} vs GIA {gia:.2}"
        );
    }
    let cr = cat()
        .host("corundum")
        .expect("corundum")
        .chromophores
        .iter()
        .find(|c| c.id == "Cr3+")
        .expect("Cr3+");
    for b in cr.usable_bands() {
        let fwhm = b.fwhm_cm1.expect("fwhm");
        assert!(
            !(430.0..=520.0).contains(&b.centre_nm) || fwhm < 4500.0,
            "no broad window band: {} nm, {fwhm} cm^-1",
            b.centre_nm
        );
        assert!(
            b.transition_class.as_deref() != Some("charge_transfer") || b.centre_nm < 380.0,
            "charge-transfer bands are UV edge tails: {} nm",
            b.centre_nm
        );
    }
}

/// Ruby `E_perp_c` is purplish red at moderate Cr*L: from 50 to 750 ppma*cm b* is negative, and
/// the hue is within 4 degrees of Appendix 2 (D65). b* turns positive only at high Cr*L.
#[test]
fn ruby_e_perp_c_is_purplish_red_with_gia_hue() {
    let t = table("gia_cr3plus_sample1110_sigma");
    for d in [50.0, 100.0, 200.0, 375.0, 750.0] {
        let lab = ray_lab(&tensor(&cr_recipe(d)), 'o', 10.0, Illuminant::D65);
        assert!(
            lab[2] < 0.0,
            "{d} ppma*cm: b* {:.1} must be negative",
            lab[2]
        );
        assert!(lab[1] > 20.0, "{d} ppma*cm: red, a* {:.1}", lab[1]);
    }
    for a in t
        .appendix2()
        .iter()
        .filter(|a| a.spec == "E_perp_c" && matches!(a.illuminant, Illuminant::D65))
        .filter(|a| a.ppma_cm <= 750.0)
    {
        let lab = ray_lab(&tensor(&cr_recipe(a.ppma_cm)), 'o', 10.0, Illuminant::D65);
        let dh = (hue_deg(lab) - hue_deg(a.lab) + 540.0).rem_euclid(360.0) - 180.0;
        eprintln!(
            "ruby E_perp_c {} ppma*cm: hue {:.1} vs GIA {:.1}",
            a.ppma_cm,
            hue_deg(lab),
            hue_deg(a.lab)
        );
        assert!(
            dh.abs() < 4.0,
            "{} ppma*cm: hue off by {dh:.1} deg",
            a.ppma_cm
        );
    }
    let dark = ray_lab(&tensor(&cr_recipe(3000.0)), 'o', 10.0, Illuminant::D65);
    assert!(
        dark[2] > 10.0,
        "b* turns positive only at very high Cr*L: {dark:.1?}"
    );
}

// ---------------------------------------------------------------------------------------------
// V3+
// ---------------------------------------------------------------------------------------------

/// V3+ sigma: the recipe's `E_perp_c` absorption at 580 nm is the GIA xlsx value 3.4e-20 cm^2 per
/// ion (the paper text's 1.0e-19 is not used), and the 400 nm / 405 nm peaks of both
/// polarisations follow the xlsx within 10 %.
#[test]
fn v3_sigma_follows_the_gia_xlsx_not_the_paper_text() {
    let t = table("gia_v3plus_fe2plus_ti4plus_sigma_5nm");
    let n_all = cat()
        .host("corundum")
        .expect("corundum")
        .n_site_for_unit("ppma_all");
    let (vp, ve) = (
        t.col("sigma_V3_E_perp_c_cm2"),
        t.col("sigma_V3_E_par_c_cm2"),
    );
    let sigma = |pol: &str, nm: f64| data_alpha("corundum", "V3+", pol, nm, 1.0) / n_all;
    assert!(
        (sigma("o", 580.0) / t.at(vp, 580.0) - 1.0).abs() < 0.1,
        "{:e}",
        sigma("o", 580.0)
    );
    assert!(
        sigma("o", 580.0) < 5.0e-20,
        "the text value 1.0e-19 is not used"
    );
    assert!((sigma("o", 400.0) / t.at(vp, 400.0) - 1.0).abs() < 0.1);
    assert!((sigma("e", 405.0) / t.at(ve, 405.0) - 1.0).abs() < 0.1);
}

/// The V-corundum D65 vs A color change from the GIA xlsx sigma is 8-25 dE00. The recipe
/// reproduces it (within 0.8 dE00) at V*L = 110 and 340 ppma*cm, and is at least 8 for `E_par_c`
/// at 340 ppma*cm.
#[test]
fn v_corundum_color_change_matches_the_gia_derived_range() {
    let t = table("gia_v3plus_fe2plus_ti4plus_sigma_5nm");
    let cols = (
        t.col("sigma_V3_E_perp_c_cm2"),
        t.col("sigma_V3_E_par_c_cm2"),
    );
    for d in [110.0, 340.0] {
        let mut r = ColorRecipe::new("corundum", cat().data_version);
        // 1 ppma of all atoms = 2.5 ppm of Al sites; V is entered in ppm of Al sites.
        assert!(r.set_amount("V", d * 2.5));
        let tens = tensor(&r);
        for (which, ray) in [("E_perp_c", 'o'), ("E_par_c", 'e')] {
            let cc_sigma = delta_e_2000(
                sigma_lab(&t, cols, which, d, Illuminant::D65),
                sigma_lab(&t, cols, which, d, A),
            );
            let cc_recipe = delta_e_2000(
                ray_lab(&tens, ray, 10.0, Illuminant::D65),
                ray_lab(&tens, ray, 10.0, A),
            );
            eprintln!("V {d} ppma*cm {which}: sigma {cc_sigma:.1}, recipe {cc_recipe:.1}");
            assert!(
                (cc_recipe - cc_sigma).abs() <= 0.8,
                "{which} {d}: recipe {cc_recipe:.2} vs sigma {cc_sigma:.2}"
            );
            assert!(
                (8.0..=26.0).contains(&cc_recipe),
                "{which} {d}: {cc_recipe:.1}"
            );
        }
        let mix = |ill| body_colors(&tens, 10.0, ill).unpolarised.lab;
        let cc_mix = delta_e_2000(mix(Illuminant::D65), mix(A));
        assert!(
            (8.0..=25.0).contains(&cc_mix),
            "unpolarised {d}: {cc_mix:.1}"
        );
    }
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    assert!(r.set_amount("V", 340.0 * 2.5));
    let tens = tensor(&r);
    let cc_e = delta_e_2000(
        ray_lab(&tens, 'e', 10.0, Illuminant::D65),
        ray_lab(&tens, 'e', 10.0, A),
    );
    assert!(cc_e >= 8.0, "V 340 ppma*cm E_par_c: dE_cc {cc_e:.2}");
}
