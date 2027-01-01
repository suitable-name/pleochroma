//! Reference tables in `data/reference_spectra/*.csv` against the primary data (GIA 2020
//! cross-sections, Caltech spectra) and the catalogue recipes.
//!
//! The tables' stated "measured" CIELAB values are not valid targets. No sample has both a
//! measured spectrum and a measured color (`docs/chromophores/research-2026-10-primary-data.md`
//! section 0), and the stated colors of several rows disagree with their own spectra by
//! dE00 10-38 (`reference_validation`). The recipes are fitted to the primary data
//! (`primary_data_tests`). These tests record where the tables and stated colors differ.
//!
//! Recipe compositions are converted to catalogue units through the host number densities
//! (ppmw -> ppm of cation sites, wt% oxide as is).

use super::{
    primary_data_tests::{PPMA_CM3, data_alpha, hue_deg, ray_lab, sigma_lab, table, tensor},
    reference_validation::{FIXTURES, LabRef, Spectrum, parse},
    *,
};
use crate::{
    color::body_color::{Illuminant, body_color, body_colors, delta_e_2000},
    optics::absorption::{AbsorptionBand, AbsorptionTensor},
};

const N_AVOGADRO: f64 = 6.022_140_76e23;

fn cat() -> &'static ChromophoreCatalogue {
    ChromophoreCatalogue::global()
}

fn fixture(name: &str) -> Spectrum {
    let (n, t) = FIXTURES
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("fixture {name}"));
    parse(n, t)
}

/// ppmw of an element of molar mass `m` in host `host` -> amount in `unit` (per-site basis).
fn ppmw_to(host: &str, ppmw: f64, m: f64, unit: &str) -> f64 {
    let h = cat().host(host).expect("host");
    let n = ppmw * 1e-6 * h.density_g_cm3 / m * N_AVOGADRO;
    n / h.n_site_for_unit(unit)
}

fn recipe(host: &str, entries: &[(&str, f64)], treatments: &[&str]) -> ColorRecipe {
    let mut r = ColorRecipe::new(host, cat().data_version);
    for (id, a) in entries {
        assert!(r.set_amount(id, *a));
    }
    r.treatments = treatments.iter().map(|t| (*t).to_string()).collect();
    r
}

/// color of one mode of `t` (`"o"`, `"e"`, `"b"`), or the mean of the named modes' transmittances.
fn lab_of_modes(t: &AbsorptionTensor, modes: &str, path_cm: f64, ill: Illuminant) -> [f64; 3] {
    let alpha = |m: char, l: f64| -> f64 {
        let bands = match m {
            'o' => &t.o_ray,
            'e' => &t.e_ray,
            _ => t.beta_ray.as_ref().expect("beta ray"),
        };
        f64::from(
            bands
                .iter()
                .map(|b| b.evaluate(crate::cast::f64_to_f32(l)))
                .sum::<f32>(),
        )
    };
    let path_mm = path_cm * 10.0;
    let weights: Vec<(char, f64)> = match modes {
        "uniax" => vec![('o', 2.0 / 3.0), ('e', 1.0 / 3.0)],
        other => other
            .chars()
            .map(|c| (c, 1.0 / other.chars().count() as f64))
            .collect(),
    };
    let eq = |l: f64| {
        let tr: f64 = weights
            .iter()
            .map(|(m, w)| w * (-alpha(*m, l).max(0.0) * path_mm).exp())
            .sum();
        -tr.max(1e-300).ln() / path_mm
    };
    body_color(eq, path_mm, ill).lab
}

fn stated(s: &Spectrum, spec: &str, ill: &str, path: f64) -> LabRef {
    s.labs
        .iter()
        .find(|l| l.spec == spec && l.illuminant_name == ill && (l.path_cm - path).abs() < 1e-9)
        .unwrap_or_else(|| panic!("{} {spec} {ill} {path}", s.name))
        .clone()
}

// ---------------------------------------------------------------------------------------------
// Ruby
// ---------------------------------------------------------------------------------------------

/// The ruby table R-1 (0.05 wt% `Cr2O3`, `E_perp_c`) matches the GIA sample-1110 cross-section
/// within 25 % at 420-575 nm (alpha(555 nm) 2.56 cm^-1 in both). Its stated CIELAB (b* +5.4)
/// does not: the GIA colors of the same absorber are purplish red (b* -20).
#[test]
fn research_ruby_r1_table_is_the_gia_cross_section_but_its_stated_color_is_not() {
    let r1 = fixture("ruby_r1_synthetic_verneuil_0p05wt");
    let g = table("gia_cr3plus_sample1110_sigma");
    let c = g.col("sigma_E_perp_c_cm2");
    let n_wt = cat()
        .host("corundum")
        .expect("corundum")
        .n_site_for_unit("wt_pct_oxide:Cr2O3");
    for nm in [420.0, 450.0, 475.0, 500.0, 525.0, 555.0, 575.0] {
        let ratio = r1.alpha("E_perp_c", nm, true) / (g.at(c, nm) * n_wt * 0.05);
        assert!(
            (ratio - 1.0).abs() < 0.25,
            "{nm} nm: table / GIA = {ratio:.2}"
        );
    }
    let stated_b = stated(&r1, "mean_uniax", "D65", 0.5).lab[2];
    assert!(stated_b > 0.0);
    // 0.05 wt% over 0.5 cm in GIA's units: 67 ppma*cm; the GIA color is purplish red.
    let d = 0.05 * n_wt * 0.5 / PPMA_CM3;
    let cols = (c, g.col("sigma_E_par_c_cm2"));
    let gia = sigma_lab(&g, cols, "both", d, Illuminant::D65);
    assert!(gia[2] < -5.0, "GIA color {gia:.1?}");
}

/// The ruby table R-2 (0.25 wt% `Cr2O3`, 0.5 cm = 335 ppma*cm) has a stated CIELAB of
/// 37.8 / 69.5 / 24.8, an orange-red far from GIA's color. The recipe gives GIA's purplish
/// red: within dE00 2.5 of the GIA cross-section color, and over 15 dE00 from the stated one.
#[test]
fn ruby_r2_composition_gives_the_gia_purplish_red_not_the_stated_orange_red() {
    let r2 = fixture("ruby_r2_synthetic_flux_0p25wt");
    let stated = stated(&r2, "mean_uniax", "D65", 0.5);
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    assert!(r.set_amount("Cr", 0.25));
    let t = tensor(&r);
    let g = table("gia_cr3plus_sample1110_sigma");
    let cols = (g.col("sigma_E_perp_c_cm2"), g.col("sigma_E_par_c_cm2"));
    let n_wt = cat()
        .host("corundum")
        .expect("corundum")
        .n_site_for_unit("wt_pct_oxide:Cr2O3");
    let d = 0.25 * n_wt * 0.5 / PPMA_CM3;
    let unpol = body_colors(&t, 5.0, Illuminant::D65).unpolarised.lab;
    let gia = sigma_lab(&g, cols, "both", d, Illuminant::D65);
    eprintln!(
        "R-2: recipe {unpol:.1?}, GIA sigma {gia:.1?}, stated {:.1?}",
        stated.lab
    );
    assert!(unpol[2] < 0.0 && gia[2] < 0.0 && stated.lab[2] > 0.0);
    assert!(
        delta_e_2000(unpol, gia) <= 2.5,
        "{:.2}",
        delta_e_2000(unpol, gia)
    );
    assert!(delta_e_2000(unpol, stated.lab) > 15.0);
    // Hue near 360 deg (purplish red) for the recipe; near 0 deg (orange-red) for the stated one.
    assert!(hue_deg(unpol) > 330.0 && hue_deg(stated.lab) < 30.0);
}

// ---------------------------------------------------------------------------------------------
// Sapphire and V-corundum
// ---------------------------------------------------------------------------------------------

/// The sapphire tables S-Met and S-Bas imply a Fe2+-Ti4+ cross-section of 0.4-0.7 of the GIA
/// value (1.98e-18 cm^2 +- 25 %), from the net 578 nm peak over the 500 nm continuum per
/// `Ti_active` (Ti - Mg, in ppm of Al sites). The pair law is linear in `Ti_active`, so the two
/// tables should agree within 25 %. The catalogue uses the GIA value. GIA reports that non-Yogo
/// stones deviate by factors 2-3, so the gap is not a contradiction.
#[test]
fn sapphire_tables_imply_a_smaller_pair_cross_section_than_gia() {
    let host = cat().host("corundum").expect("corundum");
    let n_site = host.n_site_for_unit("ppm_site");
    let net = |s: &Spectrum| s.alpha("E_perp_c", 578.0, true) - s.alpha("E_perp_c", 500.0, true);
    let sigma_eff = |name: &str, ti_ppmw: f64, mg_ppmw: f64| {
        let s = fixture(name);
        let ti = ppmw_to("corundum", ti_ppmw, 47.867, "ppm_site");
        let mg = ppmw_to("corundum", mg_ppmw, 24.305, "ppm_site");
        net(&s) / ((ti - mg) * n_site)
    };
    let met = sigma_eff("sapphire_s_met_metamorphic", 160.0, 12.0);
    let bas = sigma_eff("sapphire_s_bas_basaltic", 180.0, 22.0);
    let g = table("gia_v3plus_fe2plus_ti4plus_sigma_5nm");
    let gia = g.at(g.col("sigma_FeTi_E_perp_c_cm2"), 580.0);
    eprintln!("sigma_eff S-Met {met:.2e}, S-Bas {bas:.2e}, GIA {gia:.2e}");
    for (name, sigma) in [("S-Met", met), ("S-Bas", bas)] {
        assert!(
            (0.4..=0.7).contains(&(sigma / gia)),
            "{name}: {:.2}",
            sigma / gia
        );
    }
    assert!(
        (bas / met - 1.0).abs() < 0.25,
        "equal Ti_active, similar pair peak"
    );
    // The catalogue carries the GIA value (see primary_data_tests).
    let ours = data_alpha("corundum", "Fe2+-Ti4+", "o", 580.0, 1.0) / n_site;
    assert!((ours / gia - 1.0).abs() < 0.03);
}

/// The V-corundum table follows the paper text sigma (1.0e-19 cm^2 at 580 nm) at its label
/// composition, 0.26 wt% `V2O3` = 706 ppma. At 575 nm it is more than twice the xlsx value the
/// catalogue uses, while its 400 nm peak agrees with the xlsx.
#[test]
fn v_corundum_report_table_follows_the_paper_text_not_the_xlsx() {
    let v = fixture("corundum_v_0p26wt_v2o3");
    let n_706 = 706.0
        * cat()
            .host("corundum")
            .expect("corundum")
            .n_site_for_unit("ppma_all");
    let sigma = |nm: f64| v.alpha("E_perp_c", nm, true) / n_706;
    let g = table("gia_v3plus_fe2plus_ti4plus_sigma_5nm");
    let xlsx = |nm: f64| g.at(g.col("sigma_V3_E_perp_c_cm2"), nm);
    assert!(
        (sigma(575.0) / 1.0e-19 - 1.0).abs() < 0.15,
        "{:.2e}",
        sigma(575.0)
    );
    assert!(sigma(575.0) > 2.0 * xlsx(575.0));
    assert!(
        (sigma(400.0) / xlsx(400.0) - 1.0).abs() < 0.1,
        "{:.2}",
        sigma(400.0) / xlsx(400.0)
    );
}

// ---------------------------------------------------------------------------------------------
// The corundum Fe2+-Fe3+ band at its published position
// ---------------------------------------------------------------------------------------------

/// The IVCT position of the corundum iron pair in cm^-1 (880.28 nm).
const PAIR_CENTRE_CM1: f64 = 11_360.0;

/// `(fixture, ppmw of Fe, Ti, Mg, specs the refit reads)` of the two sapphire tables.
const PAIR_FIXTURES: [(&str, [f64; 3], &[&str]); 2] = [
    (
        "sapphire_s_met_metamorphic",
        [450.0, 160.0, 12.0],
        &["E_perp_c", "E_par_c"],
    ),
    (
        "sapphire_s_bas_basaltic",
        [2800.0, 180.0, 22.0],
        &["E_perp_c"],
    ),
];

/// One fixture with the catalogue tensor of its composition and the pair concentration in it.
struct PairFixture {
    spectrum: Spectrum,
    specs: &'static [&'static str],
    tensor: AbsorptionTensor,
    c_pair: f64,
}

/// The tabulated rows of the two sapphire tables from 600 nm to their end.
const PAIR_NM: [f64; 13] = [
    600.0, 620.0, 640.0, 660.0, 680.0, 700.0, 730.0, 760.0, 800.0, 840.0, 880.0, 950.0, 1050.0,
];

/// One row of one ray: what the pair band has to supply for the pair difference of the two
/// stones (cm^-1).
struct PairPoint {
    extraordinary: bool,
    nm: f64,
    residual: f64,
}

/// The refit: width, the amplitude of each ray per pair-ppm, the sum of squares, and whether a
/// parameter rests on a bound.
struct PairFit {
    fwhm: f64,
    a_o: f64,
    a_e: f64,
    sum_sq: f64,
    at_bound: bool,
}

/// The catalogue's pair band with the longest centre.
fn pair_old_band() -> &'static BandData {
    cat()
        .host("corundum")
        .expect("corundum")
        .chromophores
        .iter()
        .find(|c| c.id == "Fe2+-Fe3+")
        .expect("the iron pair")
        .bands
        .iter()
        .max_by(|a, b| a.centre_nm.total_cmp(&b.centre_nm))
        .expect("the pair has bands")
}

/// The band of `bands` that lies within 0.5 nm of `centre_nm`.
fn pair_band_at(bands: &[AbsorptionBand], centre_nm: f64) -> Option<&AbsorptionBand> {
    bands
        .iter()
        .find(|b| (f64::from(b.center_nm) - centre_nm).abs() < 0.5)
}

/// The sapphire fixtures with their resolved compositions (no band budget).
fn pair_fixtures() -> Vec<PairFixture> {
    let host = cat().host("corundum").expect("corundum");
    let old = pair_old_band();
    let weight_e = old.pol.get("e").copied().unwrap_or(1.0);
    PAIR_FIXTURES
        .iter()
        .map(|(name, ppmw, specs)| {
            let mut r = ColorRecipe::new("corundum", cat().data_version);
            for (element, mass, ppmw) in [
                ("Fe", 55.845, ppmw[0]),
                ("Ti", 47.867, ppmw[1]),
                ("Mg", 24.305, ppmw[2]),
            ] {
                let unit = host.element_unit(element).expect("element unit");
                assert!(r.set_amount(element, ppmw_to("corundum", ppmw, mass, &unit)));
            }
            let tensor = super::resolve::resolve_unbudgeted(&r, cat()).expect("resolves");
            let peak_mm =
                pair_band_at(&tensor.e_ray, old.centre_nm).map_or(0.0, |b| f64::from(b.peak));
            let c_pair = peak_mm * 10.0 / (old.peak_coeff.expect("peak") * weight_e * r.strength);
            PairFixture {
                spectrum: fixture(name),
                specs,
                tensor,
                c_pair,
            }
        })
        .collect()
}

/// Measured alpha minus the catalogue without the pair's long-wave band (cm^-1).
fn pair_excess(f: &PairFixture, extraordinary: bool, nm: f64) -> f64 {
    let old = pair_old_band();
    let (spec, bands) = if extraordinary {
        ("E_par_c", &f.tensor.e_ray)
    } else {
        ("E_perp_c", &f.tensor.o_ray)
    };
    let at = crate::cast::f64_to_f32(nm);
    let total = 10.0 * f64::from(bands.iter().map(|b| b.evaluate(at)).sum::<f32>());
    let own = pair_band_at(bands, old.centre_nm).map_or(0.0, |b| 10.0 * f64::from(b.evaluate(at)));
    f.spectrum.alpha(spec, nm, true) - (total - own)
}

/// The excess of S-Bas minus the excess of S-Met, both rays, all rows. The two stones hold the
/// same available titanium (145 ppm of Al sites), so the Fe2+-Ti4+ bands, which the tables and
/// the GIA cross sections disagree on, cancel; the difference scales with the pair count.
fn pair_points(met: &PairFixture, bas: &PairFixture) -> Vec<PairPoint> {
    let mut points = Vec::new();
    for extraordinary in [false, true] {
        for nm in PAIR_NM {
            points.push(PairPoint {
                extraordinary,
                nm,
                residual: pair_excess(bas, extraordinary, nm) - pair_excess(met, extraordinary, nm),
            });
        }
    }
    points
}

/// The band shape per unit peak at `nm` for the centre `PAIR_CENTRE_CM1` and the FWHM `fwhm_cm1`.
fn pair_shape(nm: f64, fwhm_cm1: f64) -> f64 {
    let sigma = fwhm_cm1 / 2.354_82;
    (-0.5 * ((1e7 / nm - PAIR_CENTRE_CM1) / sigma).powi(2)).exp()
}

/// Scan of the width 1000..=12000 cm^-1 in steps of 50; per width the amplitude of each ray is
/// the least-squares solution, held at 0 when it would be negative.
fn pair_scan(points: &[PairPoint], c_pair: f64) -> PairFit {
    let mut best: Option<PairFit> = None;
    for fwhm in (1000..=12000).step_by(50).map(f64::from) {
        let (mut amps, mut sum_sq, mut clamped) = ([0.0; 2], 0.0, false);
        for (i, extraordinary) in [false, true].into_iter().enumerate() {
            let ray = || {
                points
                    .iter()
                    .filter(move |p| p.extraordinary == extraordinary)
            };
            let model = |p: &PairPoint| c_pair * pair_shape(p.nm, fwhm);
            let num: f64 = ray().map(|p| model(p) * p.residual).sum();
            let den: f64 = ray().map(|p| model(p).powi(2)).sum();
            let a = (num / den).max(0.0);
            clamped |= num < 0.0;
            amps[i] = a;
            sum_sq += ray()
                .map(|p| a.mul_add(-model(p), p.residual).powi(2))
                .sum::<f64>();
        }
        if best.as_ref().is_none_or(|b| sum_sq < b.sum_sq) {
            best = Some(PairFit {
                fwhm,
                a_o: amps[0],
                a_e: amps[1],
                sum_sq,
                at_bound: clamped || fwhm <= 1000.0 || fwhm >= 12000.0,
            });
        }
    }
    best.expect("the scan has rows")
}

/// The fixture tensor with its pair band replaced by the refitted one at the published centre.
fn pair_refitted(f: &PairFixture, fit: &PairFit) -> AbsorptionTensor {
    let old = pair_old_band();
    let swap = |bands: &[AbsorptionBand], amplitude: f64| {
        let mut out: Vec<AbsorptionBand> = bands
            .iter()
            .filter(|b| (f64::from(b.center_nm) - old.centre_nm).abs() >= 0.5)
            .copied()
            .collect();
        out.push(AbsorptionBand::energy(
            crate::cast::f64_to_f32(1e7 / PAIR_CENTRE_CM1),
            crate::cast::f64_to_f32(fit.fwhm),
            crate::cast::f64_to_f32(f.c_pair * amplitude / 10.0),
        ));
        out
    };
    AbsorptionTensor::uniaxial(
        swap(&f.tensor.o_ray, fit.a_o),
        swap(&f.tensor.e_ray, fit.a_e),
    )
}

/// The row of one ray at `nm`, linearly interpolated over `PAIR_NM`; 0 below 600 nm.
fn pair_target(points: &[PairPoint], extraordinary: bool, nm: f64) -> f64 {
    if nm < PAIR_NM[0] {
        return 0.0;
    }
    let row = |i: usize| {
        points
            .iter()
            .filter(|p| p.extraordinary == extraordinary)
            .nth(i)
            .map_or(0.0, |p| p.residual)
    };
    let last = PAIR_NM.len() - 1;
    if nm >= PAIR_NM[last] {
        return row(last);
    }
    let i = PAIR_NM.iter().rposition(|&x| x <= nm).unwrap_or(0);
    let t = (nm - PAIR_NM[i]) / (PAIR_NM[i + 1] - PAIR_NM[i]);
    t.mul_add(row(i + 1) - row(i), row(i))
}

/// The figure `fit_residual_de00` records: dE00 between the color of the interpolated difference
/// and the color of the fitted band, per ray, path (0.2 and 0.5 cm) and illuminant (D65, A);
/// the largest of the eight.
fn pair_fit_residual(points: &[PairPoint], fit: &PairFit, c_pair: f64) -> f64 {
    let mut worst = 0.0_f64;
    for extraordinary in [false, true] {
        let amplitude = if extraordinary { fit.a_e } else { fit.a_o };
        let model = |l: f64| {
            if l < PAIR_NM[0] {
                0.0
            } else {
                c_pair * amplitude * pair_shape(l, fit.fwhm)
            }
        };
        for path_cm in [0.2, 0.5] {
            for ill in [Illuminant::D65, Illuminant::Planckian(2856.0)] {
                let target = body_color(
                    |l| pair_target(points, extraordinary, l).max(0.0) / 10.0,
                    path_cm * 10.0,
                    ill,
                )
                .lab;
                let fitted = body_color(|l| model(l).max(0.0) / 10.0, path_cm * 10.0, ill).lab;
                worst = worst.max(delta_e_2000(target, fitted));
            }
        }
    }
    worst
}

/// The sum of squares of the catalogue's present pair band (its own centre, width, peak and ray
/// weights) on the same points as the refit.
fn pair_old_sum_sq(points: &[PairPoint], c_pair: f64) -> f64 {
    let old = pair_old_band();
    let sigma = old.fwhm_cm1.expect("the pair band has a width") / 2.354_82;
    let peak = old.peak_coeff.expect("peak");
    points
        .iter()
        .map(|p| {
            let weight = old
                .pol
                .get(if p.extraordinary { "e" } else { "o" })
                .copied()
                .unwrap_or(1.0);
            let shape = (-0.5 * ((1e7 / p.nm - 1e7 / old.centre_nm) / sigma).powi(2)).exp();
            (c_pair * peak * weight).mul_add(-shape, p.residual).powi(2)
        })
        .sum()
}

/// Measurement step: refits the width and the two ray amplitudes of the corundum
/// Fe2+-Fe3+ band with its centre fixed at the published 880.28 nm, against the difference S-Bas
/// minus S-Met at the 13 tabulated rows from 600 to 1050 nm, and prints the result with the dE00
/// of each stated color before and after. On request: `scripts/run_tests_on_request.sh`.
#[test]
#[ignore = "pair refit print; run on request"]
fn print_the_fe2_fe3_ivct_refit_with_the_centre_at_880_nm() {
    let fixtures = pair_fixtures();
    let [met, bas] = &fixtures[..] else {
        panic!("two sapphire fixtures");
    };
    assert!(met.spectrum.name.contains("s_met") && bas.spectrum.name.contains("s_bas"));
    let c_pair = bas.c_pair - met.c_pair;
    let points = pair_points(met, bas);
    let fit = pair_scan(&points, c_pair);
    let peak = fit.a_o.max(fit.a_e);
    println!(
        "pair fwhm_cm1 {} peak_coeff {peak:.6} pol_o {:.6} pol_e {:.6} sum_sq {:.6} at_bound {}",
        fit.fwhm,
        fit.a_o / peak,
        fit.a_e / peak,
        fit.sum_sq,
        fit.at_bound
    );
    println!(
        "pair old_band_sum_sq {:.6}",
        pair_old_sum_sq(&points, c_pair)
    );
    println!(
        "pair fit_residual_de00 {:.2}",
        pair_fit_residual(&points, &fit, c_pair)
    );
    for f in &fixtures {
        let refitted = pair_refitted(f, &fit);
        for spec in f.specs {
            let mode = if *spec == "E_par_c" { "e" } else { "o" };
            let target = stated(&f.spectrum, spec, "D65", 0.2).lab;
            let before = lab_of_modes(&f.tensor, mode, 0.2, Illuminant::D65);
            let after = lab_of_modes(&refitted, mode, 0.2, Illuminant::D65);
            println!(
                "pair {} {spec} dE00 before {:.2} after {:.2}",
                f.spectrum.name,
                delta_e_2000(target, before),
                delta_e_2000(target, after)
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Alexandrite
// ---------------------------------------------------------------------------------------------

/// The alexandrite table's rays disagree with Caltech GRR 874 in the U/Y ratio of the 4T2 and
/// 4T1 peaks: beta 0.65 and gamma 0.81 in the table against 0.18 and 1.6 in the primary
/// spectrum (net of the pedestal). Its stated colors do not match its spectrum (dE00 20-38).
/// The recipe is checked to follow Caltech.
#[test]
fn alexandrite_table_rays_disagree_with_the_caltech_u_over_y_ratio() {
    let tab = fixture("alexandrite_natural_russian");
    let peak = |s: &Spectrum, col: &str, lo: f64, hi: f64| {
        (crate::cast::f64_to_i32(lo)..=crate::cast::f64_to_i32(hi))
            .map(|nm| s.alpha(col, f64::from(nm), true))
            .fold(0.0, f64::max)
    };
    let ratio = |col: &str| peak(&tab, col, 560.0, 600.0) / peak(&tab, col, 400.0, 430.0);
    let (tb, tg) = (ratio("beta_par_b"), ratio("gamma_par_a"));
    assert!(
        (tb - 0.65).abs() < 0.02 && (tg - 0.81).abs() < 0.02,
        "{tb:.2} {tg:.2}"
    );
    let mut r = ColorRecipe::new("chrysoberyl", cat().data_version);
    assert!(r.set_amount("Cr", 1.0));
    let t = tensor(&r);
    let at = |ray: char, nm: f64| {
        let nm32 = crate::cast::f64_to_f32(nm);
        match ray {
            'b' => t.beta_ray.as_ref().map_or(0.0, |b| {
                f64::from(b.iter().map(|x| x.evaluate(nm32)).sum::<f32>())
            }),
            _ => f64::from(t.e_ray.iter().map(|x| x.evaluate(nm32)).sum::<f32>()),
        }
    };
    let peak_of =
        |ray: char, lo: i32, hi: i32| (lo..=hi).map(|n| at(ray, f64::from(n))).fold(0.0, f64::max);
    let (rb, rg) = (
        peak_of('b', 560, 600) / peak_of('b', 400, 450),
        peak_of('e', 560, 620) / peak_of('e', 400, 450),
    );
    eprintln!("U/Y beta: table {tb:.2}, recipe {rb:.2}; gamma: table {tg:.2}, recipe {rg:.2}");
    assert!(
        rb < 0.3 && rg > 1.2,
        "recipe follows Caltech: {rb:.2} {rg:.2}"
    );
}

// ---------------------------------------------------------------------------------------------
// Amethyst
// ---------------------------------------------------------------------------------------------

/// Fe 80 ppmw, with gamma irradiation turning 10 % of it into `[FeO4]0`. The stated CIELAB
/// agrees with the table's own spectrum (dE00 3.4), and the recipe stays within dE00 5 of it.
#[test]
fn recipe_vs_measured_amethyst_e_perp_c() {
    let s = fixture("amethyst_80ppmw_fe");
    let fe = ppmw_to("quartz", 80.0, 55.845, "ppma_all");
    let r = recipe("quartz", &[("Fe", fe)], &["gamma_irradiation"]);
    let m = stated(&s, "E_perp_c", "D65", 0.6);
    let ours = lab_of_modes(&tensor(&r), "o", 0.6, m.illuminant);
    let de = delta_e_2000(m.lab, ours);
    eprintln!(
        "amethyst: stated {:.1?}, recipe {ours:.1?}, dE00 {de:.2}",
        m.lab
    );
    assert!(de <= 5.0, "amethyst E-perp-c dE00 {de:.2}");
    assert!(
        ray_lab(&tensor(&r), 'o', 6.0, Illuminant::D65)[1] > 0.0,
        "violet"
    );
}
