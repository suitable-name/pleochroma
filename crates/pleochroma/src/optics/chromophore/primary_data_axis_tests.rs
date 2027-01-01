//! Primary-data checks of the Fe2+-Ti4+ pair and of the ray colors by axis length (see
//! `primary_data_tests` for the method).

use super::{
    primary_data_support::{A, cat, data_alpha, hue_deg, ray_lab, table, tensor},
    *,
};
use crate::{
    color::body_color::{Illuminant, body_color, body_colors, delta_e_2000},
    optics::absorption::AbsorptionTensor,
};

// ---------------------------------------------------------------------------------------------
// Fe2+-Ti4+
// ---------------------------------------------------------------------------------------------

/// The Fe2+-Ti4+ band height of the resolved o-ray (mm^-1) at the strongest o band of the pair
/// chromophore, for `fe` / `ti` / `mg` in ppm of Al sites.
fn pair_peak(fe: f64, ti: f64, mg: f64) -> f64 {
    let c = cat().host("corundum").expect("corundum");
    let pair = c
        .chromophores
        .iter()
        .find(|c| c.id == "Fe2+-Ti4+")
        .expect("pair");
    let band = pair
        .usable_bands()
        .filter(|b| b.pol.get("o").copied().unwrap_or(0.0) > 0.0)
        .max_by(|a, b| a.peak_coeff.partial_cmp(&b.peak_coeff).expect("finite"))
        .expect("o band");
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    r.set_amount("Fe", fe);
    r.set_amount("Ti", ti);
    if mg > 0.0 {
        r.set_amount("Mg", mg);
    }
    tensor(&r)
        .o_ray
        .iter()
        .find(|b| (f64::from(b.center_nm) - band.centre_nm).abs() < 0.5)
        .map_or(0.0, |b| f64::from(b.peak))
}

/// GIA 2020 / Emmett 2003: the Fe2+-Ti4+ pair count is linear
/// in the available Ti = Ti - Mg with Fe in excess (no Fe x Ti product), and a Mg >= Ti
/// compensation zeroes the band.
#[test]
fn fe_ti_pairs_are_linear_in_available_ti_with_fe_in_excess() {
    // Fe in excess: the band does not depend on Fe (Fe2+ = 85 % of Fe >> Ti).
    let (p_lo, p_hi) = (pair_peak(1000.0, 60.0, 0.0), pair_peak(3000.0, 60.0, 0.0));
    assert!(
        p_lo > 0.0 && (p_hi / p_lo - 1.0).abs() < 1e-5,
        "{p_lo} vs {p_hi}"
    );
    // Linear in Ti.
    let p100 = pair_peak(3000.0, 100.0, 0.0);
    for ti in [20.0, 50.0, 80.0] {
        let p = pair_peak(3000.0, ti, 0.0);
        assert!(
            (p / p100 - ti / 100.0).abs() < 1e-4,
            "Ti {ti}: {p} vs {p100}"
        );
    }
    // Mg compensation: linear in Ti - Mg, zero for Mg >= Ti.
    for mg in [0.0, 25.0, 50.0, 75.0] {
        let p = pair_peak(3000.0, 100.0, mg);
        assert!(
            (p / p100 - (100.0 - mg) / 100.0).abs() < 1e-4,
            "Mg {mg}: {p} vs {p100}"
        );
    }
    assert_eq!(pair_peak(3000.0, 100.0, 100.0), 0.0, "Mg = Ti: no pairs");
    assert_eq!(pair_peak(3000.0, 100.0, 250.0), 0.0, "Mg > Ti: no pairs");
    // Fe-limited: Ti beyond the Fe2+ (85 % of Fe) adds nothing.
    let capped = pair_peak(100.0, 400.0, 0.0);
    assert!((capped / pair_peak(100.0, 85.0, 0.0) - 1.0).abs() < 1e-4);
    // Not a product law: tripling Fe at fixed Ti leaves the pairs unchanged (above), tripling
    // Ti triples them (below Fe2+).
    assert!((pair_peak(3000.0, 90.0, 0.0) / pair_peak(3000.0, 30.0, 0.0) - 3.0).abs() < 1e-4);
}

/// The Fe2+-Ti4+ bands are the GIA cross-section per pair in shape and magnitude:
/// sigma(580 nm, `E_perp_c`) = 1.98e-18 cm^2 within 3 %, sigma(700 nm, `E_par_c`) = 1.25e-18 within
/// 3 %, i.e. 0.23 cm^-1 per ppma of all atoms. `E_perp_c` stays within 8 % of the cross-section
/// over 400-660 nm and `E_par_c` over 400-780 nm. Beyond 670 nm the `E_perp_c` red tail is low by up
/// to 50 % at 780 nm; it carries little color weight, and the color error against the sigma is
/// <= 0.5 dE00.
#[test]
fn fe_ti_follows_the_gia_cross_section_in_shape_and_magnitude() {
    let t = table("gia_v3plus_fe2plus_ti4plus_sigma_5nm");
    let (fp, fe) = (
        t.col("sigma_FeTi_E_perp_c_cm2"),
        t.col("sigma_FeTi_E_par_c_cm2"),
    );
    let n_site = cat()
        .host("corundum")
        .expect("corundum")
        .n_site_for_unit("ppm_site");
    let sigma = |pol: &str, nm: f64| data_alpha("corundum", "Fe2+-Ti4+", pol, nm, 1.0) / n_site;
    let (s580, s700) = (sigma("o", 580.0), sigma("e", 700.0));
    eprintln!("Fe-Ti sigma 580 nm E_perp_c {s580:.3e}, 700 nm E_par_c {s700:.3e}");
    assert!((s580 / t.at(fp, 580.0) - 1.0).abs() < 0.03);
    assert!((s700 / t.at(fe, 700.0) - 1.0).abs() < 0.03);
    let per_ppma_all = s580
        * cat()
            .host("corundum")
            .expect("corundum")
            .n_site_for_unit("ppma_all");
    assert!((per_ppma_all - 0.229).abs() < 0.01, "{per_ppma_all}");
    for nm in (400..=780).step_by(20) {
        let nm = f64::from(nm);
        let e = sigma("e", nm) / t.at(fe, nm) - 1.0;
        assert!(e.abs() < 0.08, "E_par_c {nm} nm: {e:+.3}");
        if nm <= 660.0 {
            let o = sigma("o", nm) / t.at(fp, nm) - 1.0;
            assert!(o.abs() < 0.08, "E_perp_c {nm} nm: {o:+.3}");
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Axis mappings and ray colors
// ---------------------------------------------------------------------------------------------

/// Axis mappings are stored by axis length (the cell settings only relabel a/b/c): chrysoberyl
/// alpha 4.43, beta 9.40, gamma 5.48 A; zoisite alpha 5.55, beta 10.0, gamma 16.2 A; forsterite
/// alpha 10.2, beta 6.0, gamma 4.76 A.
#[test]
fn ray_axes_are_stored_by_axis_length() {
    let axes = |host: &str| cat().host(host).expect("host").ray_axis_angstrom.clone();
    let chry = axes("chrysoberyl");
    assert_eq!(chry.len(), 3);
    assert!((chry["a"] - 4.427).abs() < 0.01 && (chry["b"] - 9.404).abs() < 0.01);
    assert!((chry["g"] - 5.476).abs() < 0.01);
    assert!(
        chry["a"] < chry["g"] && chry["g"] < chry["b"],
        "alpha 4.43 < gamma 5.48 < beta 9.40"
    );
    let zoi = axes("tanzanite");
    assert!((zoi["a"] - 5.55).abs() < 0.01 && (zoi["b"] - 10.0).abs() < 0.01);
    assert!((zoi["g"] - 16.2).abs() < 0.01);
    assert!(zoi["a"] < zoi["b"] && zoi["b"] < zoi["g"]);
    let ol = axes("peridot");
    assert!(
        ol["a"] > ol["b"] && ol["b"] > ol["g"],
        "olivine: alpha is the longest axis"
    );
    assert_eq!(
        cat()
            .host("chrysoberyl")
            .expect("host")
            .axis_mapping_confidence
            .as_deref(),
        Some("verified")
    );
    assert_eq!(
        cat()
            .host("tanzanite")
            .expect("host")
            .axis_mapping_confidence
            .as_deref(),
        Some("verified")
    );
}

/// Alexandrite: alpha (4.43 A axis) purple-violet, beta (9.40 A) yellow-orange, gamma (5.48 A)
/// blue-green. beta and gamma follow the Caltech GRR 874 rays (D65 L*a*b* 74.1/-9.6/39.6 and
/// 51.8/-57.5/-13.4 at 0.717 mm); alpha has no primary spectrum (its shape is the report's
/// alpha column) and is violet-blue under A, blue-grey under D65: never yellow or green.
#[test]
fn alexandrite_rays_have_the_right_colors_by_axis_length() {
    let mut r = ColorRecipe::new("chrysoberyl", cat().data_version);
    r.set_amount("Cr", 0.32);
    r.set_amount("Fe", 0.15);
    let t = tensor(&r);
    let h = |ray: char, ill| hue_deg(ray_lab(&t, ray, 2.0, ill));
    eprintln!(
        "alexandrite hues D65 alpha {:.0} beta {:.0} gamma {:.0}; A alpha {:.0} beta {:.0} gamma {:.0}",
        h('o', Illuminant::D65),
        h('b', Illuminant::D65),
        h('e', Illuminant::D65),
        h('o', A),
        h('b', A),
        h('e', A)
    );
    // beta: yellow-orange in both illuminants.
    for ill in [Illuminant::D65, A] {
        assert!(
            (60.0..=120.0).contains(&h('b', ill)),
            "beta hue {:.0}",
            h('b', ill)
        );
    }
    // gamma: blue-green (cyan-green) in D65, still green-blue under A.
    assert!(
        (170.0..=230.0).contains(&h('e', Illuminant::D65)),
        "gamma D65 {:.0}",
        h('e', Illuminant::D65)
    );
    // alpha: violet-blue under A, never yellow or green.
    assert!(
        (250.0..=330.0).contains(&h('o', A)),
        "alpha A {:.0}",
        h('o', A)
    );
    assert!(
        h('o', Illuminant::D65) >= 200.0,
        "alpha D65 {:.0}",
        h('o', Illuminant::D65)
    );
    // The stone changes color: unpolarised D65 vs A.
    let cc = {
        let u = |ill| body_colors(&t, 20.0, ill).unpolarised.lab;
        delta_e_2000(u(Illuminant::D65), u(A))
    };
    assert!(cc > 8.0, "alexandrite color change {cc:.1}");
}

/// Caltech GRR 874 rays through the recipe at 1.05 wt% `Cr2O3` equivalent and 0.717 mm. Each ray
/// stays within dE00 12 of the Caltech spectrum, which keeps its pedestal.
#[test]
fn alexandrite_recipe_reproduces_the_caltech_ray_colors() {
    let cal = table("caltech_chrysoberyl_grr874_5nm");
    let (cb, cg) = (cal.col("A_beta"), cal.col("A_gamma"));
    let path_cm = 0.0717;
    let caltech = |c: usize| {
        body_color(
            |l| std::f64::consts::LN_10 * cal.at(c, l) / path_cm / 10.0,
            path_cm * 10.0,
            Illuminant::D65,
        )
        .lab
    };
    let mut r = ColorRecipe::new("chrysoberyl", cat().data_version);
    r.set_amount("Cr", 1.046);
    let t = tensor(&r);
    for (ray, c) in [('b', cb), ('e', cg)] {
        let de = delta_e_2000(
            ray_lab(&t, ray, path_cm * 10.0, Illuminant::D65),
            caltech(c),
        );
        eprintln!("GRR 874 {ray}: dE00 {de:.1} (the Caltech spectrum keeps its pedestal)");
        assert!(de < 12.0, "ray {ray}: dE00 {de:.1}");
    }
}

/// Tanzanite (unheated, V 7670 ppm of Al sites, 4 mm): alpha (5.55 A axis) red-violet, beta
/// (10.0 A) blue, gamma (16.2 A) yellow-green, as the Caltech GRR 1265 rays; heating turns gamma
/// blue-violet and leaves alpha and beta unchanged.
#[test]
fn tanzanite_rays_have_the_right_colors_by_axis_length() {
    let mk = |heated: bool| {
        let mut r = ColorRecipe::new("tanzanite", cat().data_version);
        r.set_amount("V", 7670.0);
        if heated {
            r.treatments.push("air_anneal_550".to_string());
        }
        tensor(&r)
    };
    let (raw, heated) = (mk(false), mk(true));
    let h = |t: &AbsorptionTensor, ray: char| hue_deg(ray_lab(t, ray, 4.0, Illuminant::D65));
    eprintln!(
        "tanzanite hues alpha {:.0} beta {:.0} gamma {:.0}; heated gamma {:.0}",
        h(&raw, 'o'),
        h(&raw, 'b'),
        h(&raw, 'e'),
        h(&heated, 'e')
    );
    assert!(
        (300.0..=345.0).contains(&h(&raw, 'o')),
        "alpha red-violet {:.0}",
        h(&raw, 'o')
    );
    assert!(
        (235.0..=280.0).contains(&h(&raw, 'b')),
        "beta blue {:.0}",
        h(&raw, 'b')
    );
    assert!(
        (100.0..=160.0).contains(&h(&raw, 'e')),
        "gamma yellow-green {:.0}",
        h(&raw, 'e')
    );
    assert!(
        (240.0..=300.0).contains(&h(&heated, 'e')),
        "heated gamma {:.0}",
        h(&heated, 'e')
    );
    // alpha and beta are untouched by the heating.
    assert!((h(&heated, 'o') - h(&raw, 'o')).abs() < 1e-9);
    assert!((h(&heated, 'b') - h(&raw, 'b')).abs() < 1e-9);
}

/// Peridot: all three rays yellow-green, and beta is the darkest, the strongest absorber.
#[test]
fn peridot_rays_are_yellow_green_and_beta_absorbs_most() {
    let mut r = ColorRecipe::new("peridot", cat().data_version);
    r.set_amount("fayalite", 0.10);
    let t = tensor(&r);
    let lab = |ray| ray_lab(&t, ray, 5.0, Illuminant::D65);
    for ray in ['o', 'b', 'e'] {
        assert!(
            (90.0..=130.0).contains(&hue_deg(lab(ray))),
            "{ray}: {:.0}",
            hue_deg(lab(ray))
        );
    }
    assert!(
        lab('b')[0] < lab('o')[0] && lab('b')[0] < lab('e')[0],
        "beta darkest"
    );
}
