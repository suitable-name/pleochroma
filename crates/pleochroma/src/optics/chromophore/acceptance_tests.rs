//! Acceptance tests of the chromophore model: criteria 1-4, each asserted at its stated
//! threshold. Criteria 5 and 6 are in `acceptance_budget_tests`, criteria 10-14 in
//! `acceptance_pinned_tests`.

use std::time::Instant;

use super::{
    acceptance_support::{REF_MM, REF_MM_F32, Rng, cat, colors_of, random_recipe_of, recipe_of},
    primary_data_tests::{PPMA_CM3, hue_deg as gia_hue_deg, sigma_lab, table},
    *,
};
use crate::color::body_color::{Illuminant, body_colors, delta_e_2000};

const COLORLESS: [f64; 3] = [100.0, 0.0, 0.0];

fn hue_deg(lab: [f64; 3]) -> f64 {
    lab[2].atan2(lab[1]).to_degrees().rem_euclid(360.0)
}

fn chroma(lab: [f64; 3]) -> f64 {
    lab[1].hypot(lab[2])
}

/// Integrated o-ray absorbance (mm^-1 nm) of a recipe over 380..780 nm.
fn integrated_alpha(recipe: &ColorRecipe) -> f64 {
    let (t, _) = resolve(recipe, cat()).expect("resolves");
    (380..=780)
        .map(|l| {
            t.o_ray
                .iter()
                .map(|b| f64::from(b.evaluate(l as f32)))
                .sum::<f64>()
        })
        .sum()
}

/// Share of the integrated absorbance contributed by `id` alone.
fn alpha_share(recipe: &ColorRecipe, id: &str) -> f64 {
    let alone = recipe_of(&recipe.host, &[(id, recipe.amount(id))]);
    integrated_alpha(&alone) / integrated_alpha(recipe).max(1e-30)
}

// ---------------------------------------------------------------------------------------------
// Criterion 1
// ---------------------------------------------------------------------------------------------

/// Cr amounts of the five criterion-1 steps (0.05 -> 0.5 wt% `Cr2O3`).
fn cr_steps() -> [f64; 5] {
    std::array::from_fn(|i| 0.05 + (0.5 - 0.05) * i as f64 / 4.0)
}

/// Criterion 1: the Cr hue lies in [0, 30] U [330, 360) at every step (5 mm reference path).
///
/// The band comes from the GIA 2020 cross-section. GIA's calculated unpolarised colors
/// (Appendix 2, D65, 100-3000 ppma*cm) have hues 339, 340, 343, 352, 8 and 26 degrees, inside
/// the band. The five steps (67-670 ppma*cm) sit at 336-354 degrees (checked against the
/// cross-section in `criterion_1_chroma_and_hue_follow_the_gia_cross_section`).
#[test]
fn criterion_1_cr_hue() {
    for cr in cr_steps() {
        let lab = colors_of(
            &recipe_of("corundum", &[("Cr", cr)]),
            REF_MM,
            Illuminant::D65,
        )
        .unpolarised
        .lab;
        let h = hue_deg(lab);
        assert!(
            (0.0..=30.0).contains(&h) || (330.0..360.0).contains(&h),
            "Cr {cr} wt%: hue {h:.1} deg outside [0, 30] U [330, 360), Lab {lab:?}"
        );
    }
}

/// Criterion 1: chroma C* rises monotonically over the 5 Cr steps (5 mm reference path).
///
/// The tables' stated CIELAB is not used as a target (see `reference_validation`). The C* of
/// the GIA cross-section's unpolarised color rises monotonically over 67-670 ppma*cm (the five
/// steps) and saturates near 700-3000 ppma*cm (GIA Appendix 2 "both", D65: 27.8, 47.6, 65.0,
/// 70.8, 69.5, 70.0 at 100, 200, 375, 750, 1500, 3000 ppma*cm). The recipe gives 22.5, 47.1,
/// 57.1, 61.6, 63.7; the cross-section itself gives 22.7, 48.3, 58.2, 62.5, 64.3.
#[test]
fn criterion_1_cr_chroma_is_monotonic() {
    let mut last = 0.0;
    for cr in cr_steps() {
        let lab = colors_of(
            &recipe_of("corundum", &[("Cr", cr)]),
            REF_MM,
            Illuminant::D65,
        )
        .unpolarised
        .lab;
        let c = chroma(lab);
        assert!(
            c > last,
            "Cr {cr} wt%: C* {c:.2} does not exceed the previous step's {last:.2}"
        );
        last = c;
    }
}

/// Criterion 1: the blue recipe (Fe 1000 + Ti 100 ppm at 5 mm) is > 20 from colorless, its o/e
/// pleochroism is > 3, and Ti alone stays < 1 for any amount up to `conc_max`.
#[test]
fn criterion_1_blue_recipe_ti_alone_and_pleochroism() {
    let blue = colors_of(
        &recipe_of("corundum", &[("Fe", 1000.0), ("Ti", 100.0)]),
        REF_MM,
        Illuminant::D65,
    );
    let de = delta_e_2000(blue.unpolarised.lab, COLORLESS);
    assert!(
        de > 20.0,
        "blue recipe dE from colorless {de:.2} (Lab {:?})",
        blue.unpolarised.lab
    );
    let de_oe = delta_e_2000(blue.o_ray.lab, blue.e_ray.lab);
    assert!(de_oe > 3.0, "blue recipe dE(o, e) {de_oe:.2}");

    let host = cat().host("corundum").expect("corundum");
    for frac in [0.1, 0.5, 1.0] {
        let ti = host.element_conc_max("Ti") * frac;
        let lab = colors_of(
            &recipe_of("corundum", &[("Ti", ti)]),
            REF_MM,
            Illuminant::D65,
        )
        .unpolarised
        .lab;
        let de_ti = delta_e_2000(lab, COLORLESS);
        assert!(de_ti < 1.0, "Ti {ti} alone: dE from colorless {de_ti:.3}");
    }
}

/// Criterion 1: the blue recipe's hue `h_ab`.
///
/// The unpolarised color (2 `E_perp` + `E_par`) / 3 of the recipe's 100 pairs over 5 mm
/// (20 ppma*cm) has hue 291 degrees from the GIA Fe2+-Ti4+ cross-section (`E_perp_c` 289-313,
/// `E_par_c` 245-270 over 50-200 pairs and 2-5 mm). The recipe's own Fe3+ and Fe2+-Fe3+ bands
/// (Fe 1000 ppm) shift the hue by about -25 degrees to 266. The band is the GIA hue -50 / +20
/// degrees (about [241, 311]), intersected with the blue range [220, 310].
#[test]
fn criterion_1_blue_recipe_hue() {
    let lab = colors_of(
        &recipe_of("corundum", &[("Fe", 1000.0), ("Ti", 100.0)]),
        REF_MM,
        Illuminant::D65,
    )
    .unpolarised
    .lab;
    let h = hue_deg(lab);
    // Pairs = min(Fe2+ = 850, Ti 100) = 100 ppm of Al sites = 40 ppma of all atoms; over 5 mm.
    let g = table("gia_v3plus_fe2plus_ti4plus_sigma_5nm");
    let cols = (
        g.col("sigma_FeTi_E_perp_c_cm2"),
        g.col("sigma_FeTi_E_par_c_cm2"),
    );
    let gia = gia_hue_deg(sigma_lab(&g, cols, "both", 40.0 * 0.5, Illuminant::D65));
    eprintln!("blue recipe hue {h:.1}, GIA Fe-Ti hue {gia:.1}");
    assert!(
        (gia - 50.0..=gia + 20.0).contains(&h) && (220.0..=310.0).contains(&h),
        "blue recipe hue {h:.1} deg outside [GIA {gia:.1} - 50, + 20]"
    );
}

/// Criterion 1 (primary data): chroma and hue of the Cr recipe at the five criterion-1 steps
/// follow the color of the GIA cross-section (2 `E_perp` + `E_par`) / 3 within C* 2.5 and 5 degrees,
/// and the GIA chroma itself rises monotonically over the steps.
#[test]
fn criterion_1_chroma_and_hue_follow_the_gia_cross_section() {
    let g = table("gia_cr3plus_sample1110_sigma");
    let cols = (g.col("sigma_E_perp_c_cm2"), g.col("sigma_E_par_c_cm2"));
    let n_wt = cat()
        .host("corundum")
        .expect("corundum")
        .n_site_for_unit("wt_pct_oxide:Cr2O3");
    let mut last = 0.0;
    for cr in cr_steps() {
        let ours = colors_of(
            &recipe_of("corundum", &[("Cr", cr)]),
            REF_MM,
            Illuminant::D65,
        )
        .unpolarised
        .lab;
        // wt% x n_wt = Cr per cm^3; over 0.5 cm in GIA's ppma*cm.
        let gia = sigma_lab(
            &g,
            cols,
            "both",
            cr * n_wt * 0.5 / PPMA_CM3,
            Illuminant::D65,
        );
        eprintln!(
            "Cr {cr:.4}: recipe C* {:.1} h {:.0}, GIA sigma C* {:.1} h {:.0}",
            chroma(ours),
            hue_deg(ours),
            chroma(gia),
            hue_deg(gia)
        );
        assert!((chroma(ours) - chroma(gia)).abs() <= 2.5);
        assert!((hue_deg(ours) - hue_deg(gia)).abs() <= 5.0);
        assert!(chroma(gia) > last, "the GIA chroma rises over the steps");
        last = chroma(gia);
    }
}

// ---------------------------------------------------------------------------------------------
// Criterion 2
// ---------------------------------------------------------------------------------------------

/// Peak of the E-perp-c Fe2+-Ti4+ band (cm^-1) of the blue recipe under the catalogue `cat`.
fn blue_pair_peak_cm1(cat: &ChromophoreCatalogue) -> f64 {
    let r = recipe_of("corundum", &[("Fe", 1000.0), ("Ti", 100.0)]);
    let (t, _) = resolve(&r, cat).expect("resolves");
    // The E-perp-c Fe2+-Ti4+ band (the strongest o band between 570 and 600 nm).
    let band = t
        .o_ray
        .iter()
        .filter(|b| (570.0..=600.0).contains(&b.center_nm))
        .map(|b| f64::from(b.peak))
        .fold(0.0, f64::max);
    band * 10.0
}

/// Criterion 2: random pairing would give < 0.1 cm^-1, the clustered law >= 2 and within 5 % of
/// the GIA value; the pure host transmits Y >= 0.98 at 10 mm.
///
/// The Fe2+-Ti4+ pair band uses the GIA 2020 cross-section per pair, sigma = 1.98e-18 cm^2 at
/// 580 nm: 100 pairs (ppm of Al sites) = 4.70e18 cm^-3 give 9.31 cm^-1 (`E_perp_c`), 0.093 per
/// pair-ppm.
#[test]
fn criterion_2_pairing_regression_and_pure_host() {
    let clustered = blue_pair_peak_cm1(cat());
    let g = table("gia_v3plus_fe2plus_ti4plus_sigma_5nm");
    let n_site = cat()
        .host("corundum")
        .expect("corundum")
        .n_site_for_unit("ppm_site");
    let gia = g.at(g.col("sigma_FeTi_E_perp_c_cm2"), 580.0) * 100.0 * n_site;
    assert!(
        clustered >= 2.0 && (clustered / gia - 1.0).abs() <= 0.05,
        "clustered pair peak {clustered} cm^-1 (GIA {gia:.2})"
    );

    let mut random = cat().clone();
    let pair = random
        .hosts
        .iter_mut()
        .find(|h| h.id == "corundum")
        .expect("corundum")
        .chromophores
        .iter_mut()
        .find(|c| c.kind == "ivct_pair" && c.partners[1] == "Ti4+")
        .expect("Fe2+-Ti4+ pair");
    pair.pairing = Some("random".to_string());
    pair.pair_z = Some(6.0);
    let random_peak = blue_pair_peak_cm1(&random);
    assert!(
        random_peak < 0.1,
        "random pairing would give {random_peak} cm^-1 (must be < 0.1)"
    );

    for host in &cat().hosts {
        if cat().selectable_elements(&host.id).is_empty() {
            continue;
        }
        let pure = colors_of(
            &ColorRecipe::new(&host.id, cat().data_version),
            10.0,
            Illuminant::D65,
        );
        assert!(
            pure.unpolarised.xyz[1] >= 0.98,
            "pure {} at 10 mm: Y = {:.4}",
            host.id,
            pure.unpolarised.xyz[1]
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Criterion 3
// ---------------------------------------------------------------------------------------------

/// Criterion 3: 200 reproducibly seeded recipes of <= 3 items (amounts <= 0.5 `c_max`) in corundum,
/// beryl, garnet and tanzanite: dE <= 1 for >= 95 %, <= 2 for 100 %, `reachable` iff dE <= 1.
///
/// The recipes hold the items the solver searches without growth chemistry
/// (`fixed_split_elements`). On a host with a Fermi model the other elements color a recipe
/// without growth chemistry too (at the undoped Fermi level), but the solver leaves them out,
/// so a recipe of copper and silicon is none it can find again.
#[test]
fn criterion_3_round_trip_of_200_seeded_recipes() {
    let mut rng = Rng(0x00C0_1042_5EED);
    let hosts = ["corundum", "beryl", "garnet_pyralspite", "tanzanite"];
    let (mut total, mut within_1) = (0usize, 0usize);
    let mut worst: Vec<String> = Vec::new();
    for host in hosts {
        for _ in 0..50 {
            let ids = cat().fixed_split_elements(host);
            let recipe = random_recipe_of(&ids, host, &mut rng, 3, 0.5).expect("host has items");
            let target = colors_of(&recipe, REF_MM, Illuminant::D65).unpolarised.lab;
            let res =
                solve_physics(cat(), host, target, None, REF_MM_F32, &[]).expect("valid recipe");
            total += 1;
            within_1 += usize::from(res.delta_e <= 1.0);
            assert_eq!(
                res.reachable,
                res.delta_e <= 1.0,
                "{host}: reachable flag disagrees with dE {}",
                res.delta_e
            );
            if res.delta_e > 1.0 {
                worst.push(format!(
                    "{host} {:?} -> dE {:.2}",
                    recipe.entries, res.delta_e
                ));
            }
            assert!(
                res.delta_e <= 2.0,
                "{host}: round trip of {:?} left dE {:.2} > 2.0",
                recipe.entries,
                res.delta_e
            );
        }
    }
    assert_eq!(total, 200);
    assert!(
        within_1 * 100 >= total * 95,
        "only {within_1}/{total} round trips reach dE <= 1.0; misses: {worst:#?}"
    );
}

/// Criterion 3: a ruby pick (L* 40, a* 55, b* 30 +- 5) yields a Cr-dominated recipe
/// (Cr share of alpha >= 70 %), and so do the GIA ruby colors.
///
/// A ruby with b* +30 (orange-red) is not reachable from the GIA Cr3+ cross-section: b* turns
/// positive only at 1500+ ppma*cm, and the solver leaves dE00 12-16 with Cr 96-99 %. The GIA
/// Appendix 2 unpolarised D65 colors at 100-375 ppma*cm (purplish red, b* -10 to -19)
/// are reached with Cr alone to dE00 0.7, 1.1 and 2.7. The GIA "both" column is itself 2.5 off its
/// cross-section at 375 ppma*cm, so the limit is 3.
#[test]
fn criterion_3_ruby_pick_is_cr_dominated() {
    for (da, db) in [
        (0.0, 0.0),
        (5.0, 5.0),
        (5.0, -5.0),
        (-5.0, 5.0),
        (-5.0, -5.0),
    ] {
        let target = [40.0, 55.0 + da, 30.0 + db];
        let res =
            solve_physics(cat(), "corundum", target, None, REF_MM_F32, &[]).expect("valid recipe");
        let share = alpha_share(&res.recipe, "Cr");
        assert!(
            share >= 0.7,
            "ruby pick {target:?}: Cr share of alpha {share:.2} (recipe {:?}, dE {:.2})",
            res.recipe.entries,
            res.delta_e
        );
    }
    let g = table("gia_cr3plus_sample1110_sigma");
    for a in g.appendix2().iter().filter(|a| {
        a.spec == "both" && matches!(a.illuminant, Illuminant::D65) && a.ppma_cm <= 375.0
    }) {
        let res =
            solve_physics(cat(), "corundum", a.lab, None, REF_MM_F32, &[]).expect("valid recipe");
        let share = alpha_share(&res.recipe, "Cr");
        assert!(
            share >= 0.7 && res.delta_e <= 3.0,
            "GIA ruby {:?}: Cr share {share:.2}, dE {:.2} (recipe {:?})",
            a.lab,
            res.delta_e,
            res.recipe.entries
        );
    }
}

/// Criterion 3: an unreachable green reports its dE and `reachable = false`; locks are honoured
/// to 1e-12.
#[test]
fn criterion_3_unreachable_green_and_locks() {
    let green = [95.0, -90.0, 90.0];
    let res = solve_physics(cat(), "corundum", green, None, REF_MM_F32, &[]).expect("valid recipe");
    assert!(!res.reachable);
    assert!(
        res.delta_e > 1.0,
        "unreachable pick reports dE {:.2}",
        res.delta_e
    );

    let target = colors_of(
        &recipe_of("corundum", &[("Cr", 0.3)]),
        REF_MM,
        Illuminant::D65,
    )
    .unpolarised
    .lab;
    for locked in [("Cr".to_string(), 0.22), ("Fe".to_string(), 123.456)] {
        let res = solve_physics(
            cat(),
            "corundum",
            target,
            None,
            REF_MM_F32,
            std::slice::from_ref(&locked),
        )
        .expect("valid recipe");
        assert!(
            (res.recipe.amount(&locked.0) - locked.1).abs() < 1e-12,
            "lock {} changed to {}",
            locked.0,
            res.recipe.amount(&locked.0)
        );
    }
}

/// Criterion 3: color-change target pair (D65 + 3200 K) for alexandrite: both dE <= 3.
#[test]
fn criterion_3_color_change_dual_target() {
    let source = recipe_of("chrysoberyl", &[("Cr", 0.12), ("Fe", 0.05)]);
    let (tensor, _) = resolve(&source, cat()).expect("resolves");
    let d65 = body_colors(&tensor, REF_MM, Illuminant::D65)
        .unpolarised
        .lab;
    let a = body_colors(&tensor, REF_MM, Illuminant::Planckian(3200.0))
        .unpolarised
        .lab;
    let req = SolveRequest {
        target_a_lab: Some(a),
        ..SolveRequest::new("chrysoberyl", d65, REF_MM_F32)
    };
    let never = std::sync::atomic::AtomicBool::new(false);
    let res = solve_physics_with(cat(), &req, &never).expect("not cancelled");
    let de_a = res.delta_e_a.expect("dual target reports dE_A");
    assert!(res.delta_e <= 3.0, "alexandrite dE_D65 {:.2}", res.delta_e);
    assert!(de_a <= 3.0, "alexandrite dE_A {de_a:.2}");
}

// ---------------------------------------------------------------------------------------------
// Criterion 4
// ---------------------------------------------------------------------------------------------

/// The host with the most selectable items.
fn largest_host() -> &'static str {
    cat()
        .hosts
        .iter()
        .max_by_key(|h| {
            (
                cat().fixed_split_elements(&h.id).len(),
                std::cmp::Reverse(h.id.clone()),
            )
        })
        .map(|h| h.id.as_str())
        .expect("hosts")
}

/// Criterion 4: evaluation budget (<= 40 000, the gate), stage-1 exit
/// (<= 400 evaluations), |S| = 1 for a pure-Cr target, and determinism. The wall time is only
/// printed: it depends on the machine.
#[test]
fn criterion_4_budget_time_stage_exit_and_determinism() {
    let host = largest_host();
    // The elements the solver searches without growth chemistry (on a host with a Fermi model
    // the Fermi-only elements are left out).
    let ids = cat().fixed_split_elements(host);
    assert!(ids.len() >= 6, "{host} offers {} items", ids.len());

    // Worst case: an unreachable target forces every stage over all subsets.
    let hard = [60.0, -70.0, 70.0];
    let start = Instant::now();
    let worst = solve_physics(cat(), host, hard, None, REF_MM_F32, &[]).expect("valid recipe");
    let elapsed = start.elapsed();
    assert!(
        worst.evals <= MAX_EVALS,
        "{host}: {} evaluations",
        worst.evals
    );
    // The evaluation count is the gate; the wall time depends on the machine and is only printed.
    eprintln!("{host}: worst case {} evals, {elapsed:?}", worst.evals);

    // Stage 1 exits after <= 400 evaluations for a size-1 target (corundum and the largest host).
    for (host, entry) in [("corundum", "Cr"), (host, ids[0].as_str())] {
        let host_data = cat().host(host).expect("host");
        let amount = 0.3 * host_data.element_conc_max(entry);
        let target = colors_of(
            &recipe_of(host, &[(entry, amount)]),
            REF_MM,
            Illuminant::D65,
        )
        .unpolarised
        .lab;
        let res = solve_physics(cat(), host, target, None, REF_MM_F32, &[]).expect("valid recipe");
        assert!(res.delta_e <= 1.0, "{host}/{entry}: dE {:.3}", res.delta_e);
        assert!(
            res.evals <= 400,
            "{host}/{entry}: {} evaluations before exiting stage 1",
            res.evals
        );
        assert_eq!(
            res.recipe.entries.len(),
            1,
            "{host}/{entry}: {:?}",
            res.recipe.entries
        );
    }

    // Pure Cr in corundum: |S| = 1 and it is Cr.
    let target = colors_of(
        &recipe_of("corundum", &[("Cr", 0.25)]),
        REF_MM,
        Illuminant::D65,
    )
    .unpolarised
    .lab;
    let res =
        solve_physics(cat(), "corundum", target, None, REF_MM_F32, &[]).expect("valid recipe");
    let solved: Vec<&str> = res.recipe.entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        solved,
        ["Cr"],
        "a pure-Cr target must never select more items"
    );

    // Determinism: identical input, identical bits.
    let again =
        solve_physics(cat(), "corundum", target, None, REF_MM_F32, &[]).expect("valid recipe");
    assert_eq!(res.delta_e.to_bits(), again.delta_e.to_bits());
    assert_eq!(res.recipe, again.recipe);
    for (a, b) in res.recipe.entries.iter().zip(&again.recipe.entries) {
        assert_eq!(a.amount.to_bits(), b.amount.to_bits());
    }
    assert_eq!(
        res.achieved.lab.map(f64::to_bits),
        again.achieved.lab.map(f64::to_bits)
    );
}
