//! Acceptance tests of the chromophore model, criteria 10-14: the pinned band snapshot, the offer
//! rule, the consistency checks, narrow lines and the color change.

use super::{
    acceptance_support::{REF_MM, cat, recipe_of},
    acceptance_visibility_tests::{VISIBLE_ABSORBANCE_MM_NM, integrated_alpha_unbudgeted},
    primary_data_tests::{PPMA_CM3, table},
    *,
};
use crate::color::{
    body_color::{Illuminant, body_color, body_colors, delta_e_2000, xyz_to_lab},
    cie1931::cie_1931_cmf,
};

// ---------------------------------------------------------------------------------------------
// Criterion 10
// ---------------------------------------------------------------------------------------------

/// Pinned band fixture of corundum + 0.20 wt% `Cr2O3` at 5 mm, for `data_version` 12:
/// `(centre nm, fwhm cm^-1, peak mm^-1)` per mode, sorted by centre.
///
/// The recipe carries no growth chemistry, so chromium is all Cr3+ under the fixed split and the
/// bands are those of `data_version` 6. Versions 7–12 changed other chromophores or treatment
/// behaviour. This untreated corundum calibration is preserved.
const PINNED_DATA_VERSION: u32 = 12;
const PINNED_O: [(f32, f32, f32); 5] = [
    (345.0, 3687.4, 0.032_346),
    (404.36, 3286.7002, 1.02598),
    (538.39, 2874.5999, 0.41608),
    (559.87, 1583.9, 0.7246),
    (693.3, 55.0, 0.056_016),
];
const PINNED_E: [(f32, f32, f32); 4] = [
    (345.0, 12000.0, 0.021_274),
    (400.44, 3257.5, 1.7583),
    (537.81, 2416.0, 0.34726),
    (693.3, 55.0, 0.007_282_08),
];

/// The pinned snapshot names the `data_version` it was taken at, so a catalogue
/// number changed without the bump fails here before the band values are compared.
#[test]
fn criterion_10_pinned_snapshot() {
    assert_eq!(
        cat().data_version,
        PINNED_DATA_VERSION,
        "changing a catalogue number requires bumping data_version and this fixture together"
    );
    let recipe = recipe_of("corundum", &[("Cr", 0.20)]);
    let (tensor, _) = resolve(&recipe, cat()).expect("resolves cleanly");
    let rel = |a: f32, b: f32| (f64::from(a) - f64::from(b)).abs() / f64::from(b).abs();
    for (mode, bands, pinned) in [
        ("o", &tensor.o_ray, &PINNED_O[..]),
        ("e", &tensor.e_ray, &PINNED_E[..]),
    ] {
        assert_eq!(bands.len(), pinned.len(), "{mode}: band count");
        for (b, (centre, fwhm, peak)) in bands.iter().zip(pinned.iter().copied()) {
            assert!(
                rel(b.center_nm, centre) < 1e-6,
                "{mode} centre {} vs {centre}",
                b.center_nm
            );
            assert!(
                rel(b.width_nm * 2.354_82, fwhm) < 1e-6,
                "{mode} width {} vs {fwhm}",
                b.width_nm * 2.354_82
            );
            assert!(rel(b.peak, peak) < 1e-6, "{mode} peak {} vs {peak}", b.peak);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Criterion 11
// ---------------------------------------------------------------------------------------------

#[test]
fn criterion_11_offer_rule_and_band_limits() {
    let offered = |host: &str| cat().selectable_elements(host);
    let cor = offered("corundum");
    for el in ["Cr", "Fe", "Ti", "V"] {
        assert!(
            cor.iter().any(|e| e == el),
            "corundum must offer {el}: {cor:?}"
        );
    }
    assert!(offered("chrysoberyl").iter().any(|e| e == "Cr"));
    // Diamond offers its visible N centres: N drives an offered chromophore with a visible band.
    let diamond = cat().host("diamond").expect("diamond");
    assert!(offered("diamond").iter().any(|e| e == "N"));
    assert!(diamond.chromophores.iter().any(|c| {
        c.is_offered()
            && c.elements.iter().any(|e| e == "N")
            && c.usable_bands()
                .any(|b| (380.0..=780.0).contains(&b.centre_nm))
    }));

    for host in &cat().hosts {
        for chromo in &host.chromophores {
            for band in &chromo.bands {
                assert!(
                    (250.0..=1200.0).contains(&band.centre_nm),
                    "{}/{}: band at {} nm outside 250-1200 nm",
                    host.id,
                    chromo.id,
                    band.centre_nm
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Criterion 12
// ---------------------------------------------------------------------------------------------

/// A corundum-like host whose Cr3+ rows carry a 25.9 cm^-1/wt% row (which the loader flags) and
/// the correct 51 cm^-1/wt% row.
const CR_FIXTURE: &str = r#"
data_version = 1

[[host]]
id = "ruby_fixture"
name = "Ruby fixture"
formula = "Al2O3"
optical = "uniaxial"
materials = ["Fixture"]
density_g_cm3 = 3.98
formula_weight_g_mol = 101.96
sites_per_fu = 2.0
cation_site_density_cm3 = 4.701475e+22
total_atom_density_cm3 = 1.175369e+23

  [[host.chromophore]]
  id = "Cr3+ (Report 25.9)"
  kind = "ion"
  elements = ["Cr"]
  conc_unit = "wt_pct_oxide:Cr2O3"
    [[host.chromophore.band]]
    centre_nm = 556.0
    fwhm_cm1 = 2800.0
    shape = "gaussian_energy"
    peak_coeff = 25.9
    pol = { o = 1.0, e = 0.75 }
    sigma_cm2 = 1.62e-19

  [[host.chromophore]]
  id = "Cr3+ (51)"
  kind = "ion"
  elements = ["Cr"]
  conc_unit = "wt_pct_oxide:Cr2O3"
    [[host.chromophore.band]]
    centre_nm = 556.0
    fwhm_cm1 = 2800.0
    shape = "gaussian_energy"
    peak_coeff = 51.0
    pol = { o = 1.0, e = 0.75 }
    sigma_cm2 = 1.62e-19
"#;

#[test]
fn criterion_12_consistency_checks() {
    // The 25.9 row is flagged by the loader; 51 passes (loaded through from_toml).
    let fixture = ChromophoreCatalogue::from_toml(CR_FIXTURE).expect("fixture loads");
    let host = fixture.host("ruby_fixture").expect("fixture host");
    let band_of = |id: &str| {
        &host
            .chromophores
            .iter()
            .find(|c| c.id == id)
            .expect(id)
            .bands[0]
    };
    assert!(
        band_of("Cr3+ (Report 25.9)").suspect.is_some(),
        "25.9 must be flagged suspect"
    );
    assert!(
        band_of("Cr3+ (51)").suspect.is_none(),
        "51 must pass the 2x check"
    );
    let offered = |id: &str| {
        host.chromophores
            .iter()
            .find(|c| c.id == id)
            .expect(id)
            .is_offered()
    };
    assert!(
        !offered("Cr3+ (Report 25.9)") && offered("Cr3+ (51)"),
        "the flagged row is hidden, the 51 row offered"
    );

    // The shipped catalogue carries the 51 row and flags GR1 and [h.-Fe3+].
    let corundum = cat().host("corundum").expect("corundum");
    let cr3 = corundum
        .chromophores
        .iter()
        .find(|c| c.id == "Cr3+")
        .expect("Cr3+");
    assert!(cr3.suspect.is_none() && cr3.bands.iter().all(|b| b.suspect.is_none()));
    // The Cr3+ bands are the GIA cross-section; each carries its sigma, which the loader checks
    // against peak_coeff within 2x. The U band region (E-perp-c, 560 nm) carries the
    // Dodd/Dubinsky anchor sigma 1.62e-19 cm^2 = 51.1 cm^-1/wt% within 8 %.
    let n_wt = corundum.n_site_for_unit("wt_pct_oxide:Cr2O3");
    let u_560: f64 = cr3
        .usable_bands()
        .filter(|b| b.pol.get("o").copied().unwrap_or(0.0) > 0.0)
        .map(|b| {
            let d = 1e7 / 560.0 - 1e7 / b.centre_nm;
            b.peak_coeff.expect("peak")
                * (-4.0 * std::f64::consts::LN_2 * (d / b.fwhm_cm1.expect("fwhm")).powi(2)).exp()
        })
        .sum();
    assert!(
        (u_560 / (1.62e-19 * n_wt) - 1.0).abs() < 0.08,
        "the U band carries ~51 cm^-1/wt% at 560 nm: {u_560}"
    );
    assert!(cr3.bands.iter().all(|b| b.sigma_cm2.is_some()));

    let flagged = |host: &str, needle: &str| {
        let c = cat()
            .host(host)
            .expect("host")
            .chromophores
            .iter()
            .find(|c| c.id.contains(needle))
            .unwrap_or_else(|| panic!("{host}/{needle} exists"));
        c.suspect.is_some() || c.bands.iter().any(|b| b.suspect.is_some())
    };
    assert!(flagged("diamond", "GR1"), "GR1 must be flagged");
    // The needle carries the bracket: the trapped-hole pairs of the growth chemistry
    // ("Cr4+ (h.-Cr3+)" and "Fe4+ (h.-Fe3+)") hold the hole sign too and are not flagged.
    assert!(
        flagged("corundum", "[h\u{2022}"),
        "[h.-Fe3+] must be flagged"
    );
}

// ---------------------------------------------------------------------------------------------
// Criterion 13
// ---------------------------------------------------------------------------------------------

/// Criterion 13: ruby R1 (0.7 nm FWHM) at 1 nm differs from a 0.1 nm reference integral by
/// dE00 < 0.3.
#[test]
fn criterion_13_narrow_lines_ruby_r1() {
    let (centre, sigma, peak) = (694.3, 0.7 / 2.354_82, 3.0);
    let alpha = |lam: f64| peak * (-0.5 * ((lam - centre) / sigma).powi(2)).exp();
    let col_1nm = body_color(alpha, REF_MM, Illuminant::D65);

    let step = 0.1;
    let (mut xyz, mut white) = ([0.0; 3], [0.0; 3]);
    let steps = crate::cast::f64_to_usize(((780.0_f64 - 380.0) / step).round());
    for i in 0..=steps {
        let offset = i as f64 * step;
        let lambda = 380.0 + offset;
        let cmf = cie_1931_cmf(crate::cast::f64_to_f32(lambda));
        let s = Illuminant::D65.spectral_power(lambda);
        let t = (-alpha(lambda) * REF_MM).exp();
        for k in 0..3 {
            let xyz_term = t * s * f64::from(cmf[k]) * step;
            xyz[k] += xyz_term;
            let white_term = s * f64::from(cmf[k]) * step;
            white[k] += white_term;
        }
    }
    let norm = white[1];
    let lab_ref = xyz_to_lab(xyz.map(|v| v / norm), white.map(|v| v / norm));
    let de = delta_e_2000(col_1nm.lab, lab_ref);
    assert!(de < 0.3, "1 nm swatch vs 0.1 nm reference: dE00 {de:.4}");
}

// ---------------------------------------------------------------------------------------------
// Criterion 14
// ---------------------------------------------------------------------------------------------

fn color_change_at(recipe: &ColorRecipe, path_mm: f64) -> f64 {
    let (tensor, _) = resolve(recipe, cat()).expect("resolves");
    let d65 = body_colors(&tensor, path_mm, Illuminant::D65);
    let a = body_colors(&tensor, path_mm, Illuminant::Planckian(3200.0));
    delta_e_2000(d65.unpolarised.lab, a.unpolarised.lab)
}

fn color_change(recipe: &ColorRecipe) -> f64 {
    color_change_at(recipe, REF_MM)
}

/// Criterion 14: an alexandrite-like V + Cr corundum recipe has `dE_cc` (D65 vs 3200 K) > 8.
///
/// The V3+ cross-section is GIA's, which gives a D65 vs A color change of 8-25 dE00 (peak in
/// `E_par_c` at a few hundred ppma*cm). The research table's 2.9-5.8 is not used. V 2000 ppm of
/// Al sites (800 ppma, `conc_max`) over 5 mm is 400 ppma*cm: `dE_cc` 17.1 alone. The color-change
/// stone is V-dominated, so Cr 0.02 wt% (54 ppma) leaves 13.0. Adding Cr 0.1 wt% to V 2000 ppm
/// gives a ruby-like 5.65, since Cr dominates.
#[test]
fn criterion_14_alexandrite_like_color_change() {
    let alexandrite_like = recipe_of("corundum", &[("Cr", 0.02), ("V", 2000.0)]);
    let cc = color_change(&alexandrite_like);
    assert!(cc > 8.0, "V+Cr corundum dE_cc {cc:.2} (needs > 8)");
    let v_alone = color_change(&recipe_of("corundum", &[("V", 2000.0)]));
    assert!(
        (8.0..=25.0).contains(&v_alone),
        "V corundum dE_cc {v_alone:.2}"
    );
    // Cr takes the color change away again.
    assert!(color_change(&recipe_of("corundum", &[("Cr", 0.1), ("V", 2000.0)])) < cc);
}

/// Criterion 14: a Cr-only ruby recipe has `dE_cc` < 7 (D65 vs 3200 K).
///
/// The color of the GIA Cr3+ cross-section (2 `E_perp` + `E_par`) / 3 changes by 2.4 / 2.8 / 5.0 /
/// 5.9 dE00 at 0.05 / 0.1 / 0.3 / 0.5 wt% over 5 mm (ruby is darker and redder under
/// incandescent light). The recipe is within 0.4 of that value. The limit 7 keeps a Cr-only
/// ruby apart from the color-change recipes above (> 8).
#[test]
fn criterion_14_ruby_has_no_color_change() {
    let g = table("gia_cr3plus_sample1110_sigma");
    let cols = (g.col("sigma_E_perp_c_cm2"), g.col("sigma_E_par_c_cm2"));
    let n_wt = cat()
        .host("corundum")
        .expect("corundum")
        .n_site_for_unit("wt_pct_oxide:Cr2O3");
    let planck = Illuminant::Planckian(3200.0);
    for cr in [0.05, 0.1, 0.3, 0.5] {
        let cc = color_change(&recipe_of("corundum", &[("Cr", cr)]));
        let d = cr * n_wt * 0.5 / PPMA_CM3;
        // GIA sigma colors under the same two illuminants, over the same 5 mm.
        let n = d * PPMA_CM3;
        let t = |l: f64, col: usize| (-g.at(col, l) * n).exp();
        let mix = |l: f64| {
            let twice_perp = 2.0 * t(l, cols.0);
            -((twice_perp + t(l, cols.1)) / 3.0).ln() / 5.0
        };
        let gia_cc = delta_e_2000(
            body_color(mix, 5.0, Illuminant::D65).lab,
            body_color(mix, 5.0, planck).lab,
        );
        eprintln!("Cr {cr} wt%: recipe dE_cc {cc:.2}, GIA sigma {gia_cc:.2}");
        assert!(
            (cc - gia_cc).abs() < 0.5,
            "Cr {cr}: {cc:.2} vs GIA {gia_cc:.2}"
        );
        assert!(
            cc < 7.0,
            "Cr-only ruby ({cr} wt%) dE_cc {cc:.2} (needs < 7)"
        );
    }
}

/// The entries the recipe builder offers for rose quartz, the diamond H3 / H4 treatment and the
/// diamond C centre give a visible absorbance inside their `conc_typical`: each adds at least
/// 5 mm^-1 nm over 380..780 nm (a peak of 0.1 mm^-1 over about 50 nm).
#[test]
fn offered_pairs_and_treatments_reach_a_visible_coefficient_inside_conc_typical() {
    const VISIBLE: f64 = VISIBLE_ABSORBANCE_MM_NM;

    // Rose quartz: the Fe-Ti pair at the top of its conc_typical, untreated.
    let fe_only = integrated_alpha_unbudgeted(&recipe_of("quartz", &[("Fe", 200.0)]));
    let rose = integrated_alpha_unbudgeted(&recipe_of("quartz", &[("Fe", 200.0), ("Ti", 200.0)]));
    assert!(
        rose - fe_only >= VISIBLE,
        "rose quartz pair adds {:.3} mm^-1 nm",
        rose - fe_only
    );

    // Diamond: the H3 / H4 centre created from 1500 ppma of nitrogen (top of its conc_typical).
    let mut plain = recipe_of("diamond", &[("N", 1500.0)]);
    let before = integrated_alpha_unbudgeted(&plain);
    plain.treatments.push("irradiation_anneal_h3".to_string());
    let after = integrated_alpha_unbudgeted(&plain);
    assert!(
        after - before >= VISIBLE,
        "H3 / H4 treatment adds {:.3} mm^-1 nm",
        after - before
    );

    // Diamond: the C centre at the bottom of its conc_typical (10 ppma of nitrogen, all of it
    // isolated in the type Ib state).
    let mut isolated = recipe_of("diamond", &[("N", 10.0)]);
    isolated
        .treatments
        .push("isolated_nitrogen_type_ib".to_string());
    let type_ib = integrated_alpha_unbudgeted(&isolated);
    assert!(
        type_ib >= VISIBLE,
        "C centre at 10 ppma gives {type_ib:.3} mm^-1 nm"
    );
}
