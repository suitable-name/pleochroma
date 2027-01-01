//! Acceptance tests of the chromophore model, criteria 5 and 6: the swatch of a recipe is what
//! the solver reports, the `conc_typical` recipes fit the band budget, and the stone size and the
//! built-in colors agree with the primary-data recipes.

use super::{
    acceptance_support::{REF_MM, REF_MM_F32, Rng, cat, colors_of, random_recipe},
    *,
};
use crate::{
    color::body_color::{Illuminant, body_colors, delta_e_2000},
    geometry::cuts::StandardGemCuts,
    optics::{absorption::AbsorptionTensor, materials::GemMaterial},
    render_setup::{
        materials::{MaterialOverrides, apply_material_overrides, effective_stone_width_mm},
        measure_model_width,
    },
};

// ---------------------------------------------------------------------------------------------
// Criterion 5
// ---------------------------------------------------------------------------------------------

/// Criterion 5: for 50 random recipes per host the swatch from `body_colors(resolved)` equals the
/// swatch recomputed from the stored `resolved_bands` bitwise, and the solver's reported
/// `achieved` is within 0.01 of the swatch of its stored recipe.
#[test]
fn criterion_5_wysiwyg_for_50_random_recipes_per_host() {
    let mut rng = Rng(0x57A7_1C05);
    for host in &cat().hosts {
        if cat().selectable_elements(&host.id).is_empty() {
            continue;
        }
        for _ in 0..50 {
            let recipe = random_recipe(&host.id, &mut rng, 3, 1.0).expect("items");
            let (tensor, _) = resolve(&recipe, cat()).expect("resolves cleanly");
            let swatch = body_colors(&tensor, REF_MM, Illuminant::D65);
            let stored = ResolvedBands::from_tensor(&tensor).to_tensor();
            let from_bands = body_colors(&stored, REF_MM, Illuminant::D65);
            assert_eq!(
                swatch.unpolarised.lab.map(f64::to_bits),
                from_bands.unpolarised.lab.map(f64::to_bits),
                "{}: swatch of resolved vs stored bands differ bitwise ({:?})",
                host.id,
                recipe.entries
            );
            assert_eq!(
                delta_e_2000(swatch.unpolarised.lab, from_bands.unpolarised.lab),
                0.0
            );

            let res = solve_physics(
                cat(),
                &host.id,
                swatch.unpolarised.lab,
                None,
                REF_MM_F32,
                &[],
            )
            .expect("valid recipe");
            let solved = colors_of(&res.recipe, REF_MM, Illuminant::D65).unpolarised;
            let de = delta_e_2000(res.achieved.lab, solved.lab);
            assert!(
                de < 0.01,
                "{}: solver-reported achieved vs swatch dE {de} ({:?})",
                host.id,
                res.recipe.entries
            );
            let stored_swatch = body_colors(
                &res.recipe.resolved_bands.to_tensor(),
                REF_MM,
                Illuminant::D65,
            );
            assert!(
                delta_e_2000(res.achieved.lab, stored_swatch.unpolarised.lab) < 0.01,
                "{}: achieved vs stored resolved_bands",
                host.id
            );
        }
    }
}

/// Hosts allowed to drop or merge bands at `conc_typical` (an explicit allow-list), with the
/// dE00 their pinned `BandsDropped`/`BandsMerged` must stay below. The hosts other than beryl,
/// corundum and nanosital overlap 8-20 chromophores at `conc_typical`; their merges (cheapest
/// color error first, see `resolve::budget_bands`) measure up to dE00 0.77. Corundum's
/// all-elements recipe merges 8 extraordinary bands; with the Fe2+-Fe3+ band of 5950 cm^-1 at
/// 880 nm its merges measure dE00 1.49, so its bound is 2. Two further hosts merge
/// bands at `conc_typical` with a negligible color error: `garnet_andradite` merges 3 o-ray bands
/// (dE00 0.03) and `garnet_grossular` 5 (0.03). Beryl's all-elements recipe includes two Mn
/// chromophores (red beryl 0.1-0.35 wt% `MnO` is a strong absorber at 560 nm), so its rays carry
/// 14 (ordinary) and 13 (extraordinary) bands. Its merges measure up to dE00 1.60 for that
/// near-opaque stone at 5 mm (Cr + V + Fe + Mn at once), so its bound is 2. Nanosital's
/// all-elements recipe holds seven chromophores and 25 bands (the narrow Er3+, Nd3+ and Pr3+
/// lines among them; Nd3+ at 800 and 878 nm lies beyond the rendered range); its merges
/// measure dE00 1.11, so its bound is 2.
const BAND_DROP_ALLOW_LIST: &[(&str, f64)] = &[
    ("beryl", 2.0),
    ("corundum", 2.0),
    ("yag", 1.0),
    ("cubic_zirconia", 1.0),
    ("garnet_andradite", 1.0),
    ("garnet_grossular", 1.0),
    ("garnet_pyralspite", 1.0),
    ("glass_silicate", 1.0),
    ("nanosital", 2.0),
    ("spinel", 1.0),
];

/// The allow-listed dE00 bound of `host_id`, `None` when the host may not budget at all.
fn band_drop_allowance(host_id: &str) -> Option<f64> {
    BAND_DROP_ALLOW_LIST
        .iter()
        .find(|(id, _)| *id == host_id)
        .map(|(_, limit)| *limit)
}

/// All elements of `host` at the middle of their `conc_typical` range, resolved: the band
/// budget warnings and the tensor.
fn conc_typical_resolve(host: &HostData) -> (AbsorptionTensor, Vec<ResolveWarning>) {
    let mut recipe = ColorRecipe::new(&host.id, cat().data_version);
    // A natural stone's recipe: the elements of the fixed split (the Fermi-only elements of a
    // host with a Fermi model are lab-grown dopants and left out).
    for id in cat().fixed_split_elements(&host.id) {
        let Some(unit) = host.element_unit(&id) else {
            // End member: the middle of its typical range.
            let typical = host
                .chromophores
                .iter()
                .filter(|c| c.end_member.as_deref() == Some(id.as_str()))
                .filter_map(|c| c.conc_typical)
                .map(|t| f64::midpoint(t[0], t[1]))
                .fold(0.0, f64::max);
            recipe.set_amount(&id, typical.min(0.3));
            continue;
        };
        let n_in = host.n_site_for_unit(&unit);
        let typical = host
            .chromophores
            .iter()
            .filter(|c| c.is_offered() && c.elements.iter().any(|e| e == &id))
            .filter_map(|c| {
                c.conc_typical
                    .map(|t| f64::midpoint(t[0], t[1]) * host.n_site_for_unit(&c.conc_unit) / n_in)
            })
            .fold(0.0, f64::max);
        recipe.set_amount(&id, typical.min(host.element_conc_max(&id)));
    }
    resolve(&recipe, cat()).expect("resolves cleanly")
}

/// The largest dE00 over the `BandsDropped` / `BandsMerged` warnings of `host`'s `conc_typical`
/// recipe, `None` when it has none.
fn measured_budget_error(host: &HostData) -> Option<f64> {
    let (_, warnings) = conc_typical_resolve(host);
    warnings
        .iter()
        .filter_map(|w| match w {
            ResolveWarning::BandsDropped { delta_e, .. }
            | ResolveWarning::BandsMerged { delta_e, .. } => Some(*delta_e),
            _ => None,
        })
        .reduce(f64::max)
}

/// Measurement step: prints the largest band-budget dE00 of every allow-listed host.
/// On request: `scripts/run_tests_on_request.sh`.
#[test]
#[ignore = "measurement print for the allow-list bounds; run on request"]
fn print_the_measured_band_budget_error_of_every_allow_listed_host() {
    for (id, limit) in BAND_DROP_ALLOW_LIST {
        let host = cat()
            .hosts
            .iter()
            .find(|h| h.id == *id)
            .expect("an allow-listed host exists");
        println!(
            "BUDGET {id} measured {:?} limit {limit}",
            measured_budget_error(host)
        );
    }
}

/// Every allowance is the next whole number above the measured band-budget error of
/// its host.
#[test]
fn every_band_budget_allowance_is_the_next_whole_number_above_the_measured_error() {
    for (id, limit) in BAND_DROP_ALLOW_LIST {
        let host = cat()
            .hosts
            .iter()
            .find(|h| h.id == *id)
            .expect("an allow-listed host exists");
        let measured = measured_budget_error(host)
            .unwrap_or_else(|| panic!("{id} is allow-listed but drops or merges no band"));
        assert!(
            measured < *limit && measured >= *limit - 1.0,
            "{id}: measured dE00 {measured:.2} against the bound {limit}"
        );
        assert!(
            limit.fract().abs() < f64::EPSILON,
            "{id}: a bound is a whole number"
        );
    }
}

/// The doc of the allow-list states a measured value for Nanosital.
#[test]
fn the_allow_list_doc_states_a_measured_value_for_every_named_host() {
    let source = include_str!("acceptance_budget_tests.rs");
    let end = source
        .find("\nconst BAND_DROP_ALLOW_LIST: &[")
        .expect("the allow-list constant exists");
    let mut doc: Vec<&str> = source[..end]
        .lines()
        .rev()
        .take_while(|line| line.starts_with("///"))
        .collect();
    doc.reverse();
    let doc = doc.join(" ");
    let nanosital = doc
        .split_once("Nanosital")
        .expect("the doc names Nanosital")
        .1;
    assert!(nanosital.contains("measure dE00"), "{nanosital}");
    assert!(!doc.contains("before a measured run"), "{doc}");
}

/// The over-budget findings of `hosts`: bands per mode above 8, or dropped or merged bands
/// whose dE00 reaches the host's allowance (or a host on no allow-list).
fn band_budget_violations<'a>(hosts: impl Iterator<Item = &'a HostData>) -> Vec<String> {
    let mut violations = Vec::new();
    for host in hosts {
        let (tensor, warnings) = conc_typical_resolve(host);
        for (mode, bands) in [
            ("o", Some(&tensor.o_ray)),
            ("e", Some(&tensor.e_ray)),
            ("beta", tensor.beta_ray.as_ref()),
        ] {
            if bands.is_some_and(|b| b.len() > 8) {
                violations.push(format!("{}: {mode} has more than 8 bands", host.id));
            }
        }
        for w in &warnings {
            let (what, mode, count, delta_e) = match w {
                ResolveWarning::BandsDropped {
                    mode,
                    count,
                    delta_e,
                } => ("drops", mode, count, delta_e),
                ResolveWarning::BandsMerged {
                    mode,
                    count,
                    delta_e,
                } => ("merges", mode, count, delta_e),
                _ => continue,
            };
            if !band_drop_allowance(&host.id).is_some_and(|limit| *delta_e < limit) {
                violations.push(format!(
                    "{}: {what} {count} {mode} band(s) (dE00 {delta_e:.2}), not allow-listed with that dE",
                    host.id
                ));
            }
        }
    }
    violations
}

/// Criterion 5: <= 8 bands per mode for `conc_typical` recipes (allow-list with a pinned
/// per-host dE00 bound) for every host that needs no budgeting beyond the data (no warning at
/// all).
#[test]
fn criterion_5_conc_typical_fits_the_band_budget() {
    let within: Vec<&HostData> = cat()
        .hosts
        .iter()
        .filter(|h| band_drop_allowance(&h.id).is_none())
        .collect();
    let v = band_budget_violations(within.iter().copied());
    assert!(v.is_empty(), "{v:#?}");
    for host in within {
        let (_, warnings) = conc_typical_resolve(host);
        assert!(
            !warnings.iter().any(|w| matches!(
                w,
                ResolveWarning::BandsDropped { .. } | ResolveWarning::BandsMerged { .. }
            )),
            "{} is not allow-listed but needs budgeting: {warnings:?}",
            host.id
        );
    }
}

/// Criterion 5: the same for ALL hosts.
#[test]
fn criterion_5_conc_typical_fits_the_band_budget_for_all_hosts() {
    let v = band_budget_violations(cat().hosts.iter());
    assert!(v.is_empty(), "{v:#?}");
}

// ---------------------------------------------------------------------------------------------
// Criterion 6
// ---------------------------------------------------------------------------------------------

#[test]
fn criterion_6_stone_size_default_and_resolved_scale() {
    assert_eq!(effective_stone_width_mm(0.0), 7.0);
    assert_eq!(effective_stone_width_mm(5.0), 5.0);

    let model_width = measure_model_width(&StandardGemCuts::standard_round_brilliant())
        .expect("round brilliant measures");
    let base = GemMaterial::all_materials()
        .into_iter()
        .find(|m| m.name == "Ruby")
        .expect("Ruby built-in");
    let overrides = MaterialOverrides {
        inclusion_sigma_s: 0.0,
        c_axis_override: None,
        alpha_axis_override: None,
        edge_rounding_radius: 0.0,
        stone_width_mm: 0.0,
    };
    // A physics recipe is per millimetre: the 7 mm default applies while no size is set.
    let physics = apply_material_overrides(
        base.clone()
            .with_chromophore_absorption(base.absorption.clone()),
        &overrides,
        Some(model_width),
    );
    let expected = 7.0 / model_width;
    let got = f64::from(physics.absorption_path_scale);
    assert!(
        ((got - expected) / expected).abs() < 1e-6,
        "scale {got} vs 7/model_width {expected}"
    );
    // A per-model-unit material (the built-in table) with no size set gets exactly the face-up
    // calibration `1 / K` (its swatch color over `K` units of path), whatever the model width.
    let plain = apply_material_overrides(base, &overrides, Some(model_width));
    assert_eq!(
        plain.absorption_path_scale.to_bits(),
        (1.0 / crate::render_setup::MODEL_UNIT_FACE_UP_PATH).to_bits()
    );
}

/// The built-in materials' own unpolarised color as the application shows it (the per-model-unit
/// tensor over the swatch path of a 7 mm stone, `face_up_swatch_path`) and the best physics recipe
/// the solver finds for it over the face-up path of the same stone (per millimetre), with the
/// treatments of the host allowed: `(name, target Lab, solve)`.
pub(super) fn builtin_vs_recipe() -> Vec<(&'static str, [f64; 3], SolveResult)> {
    use crate::optics::materials::{AbsorptionUnit, variants::face_up_swatch_path};
    let built_in_path = face_up_swatch_path(AbsorptionUnit::ModelUnit, 0.0);
    let recipe_path = crate::cast::f64_to_f32(face_up_swatch_path(AbsorptionUnit::PerMm, 0.0));
    let names = [
        "Ruby",
        "Sapphire",
        "Emerald",
        "Tanzanite",
        "Peridot",
        "Amethyst",
        "Aquamarine",
        "Citrine",
    ];
    let materials = GemMaterial::all_materials();
    names
        .into_iter()
        .map(|name| {
            let m = materials
                .iter()
                .find(|m| m.name == name)
                .expect("built-in exists");
            let host = cat().host_for_material(name).expect("host for built-in");
            let target = body_colors(&m.absorption, built_in_path, Illuminant::D65)
                .unpolarised
                .lab;
            let all: Vec<String> = host.treatments.iter().map(|t| t.id.clone()).collect();
            let req = SolveRequest {
                treatments: TreatmentPolicy::Allow(&all),
                ..SolveRequest::new(&host.id, target, recipe_path)
            };
            let res = solve_physics_with(cat(), &req, &std::sync::atomic::AtomicBool::new(false))
                .expect("not cancelled");
            eprintln!(
                "{name}: target {target:.1?} -> dE {:.2} {:?} {:?} lab {:.1?}",
                res.delta_e, res.recipe.entries, res.recipe.treatments, res.achieved.lab
            );
            (name, target, res)
        })
        .collect()
}

/// Criterion 6 against the primary-data recipes: the built-in colors against the
/// best physics recipe, pinned per built-in (dE00, see `calibration-records.md`).
///
/// Ruby 0.12 (a Cr + Fe + V recipe), Sapphire 0.29, Emerald 0.15, Tanzanite 3.06, Peridot 0.08,
/// Aquamarine 0.44 (an Fe recipe with a trace of Mn, on the measured aquamarine bands of
/// `data_version` 8) and Citrine 0.47 agree to dE00 3.5. Amethyst (7.33) differs on
/// purpose: its main band sits at 549 nm, the bluer purple of commercial amethyst, not the
/// 537 nm of the Anahi slab that the recipe is fitted to.
#[test]
fn criterion_6_built_in_colors_vs_primary_data_recipes_are_pinned() {
    let pinned = [
        ("Ruby", 0.12),
        ("Sapphire", 0.29),
        ("Emerald", 0.15),
        ("Tanzanite", 3.06),
        ("Peridot", 0.08),
        ("Amethyst", 7.33),
        ("Aquamarine", 0.44),
        ("Citrine", 0.47),
    ];
    let results = builtin_vs_recipe();
    for ((name, _, res), (pin_name, pin)) in results.iter().zip(pinned) {
        assert_eq!(*name, pin_name);
        assert!(
            (res.delta_e - pin).abs() < 0.25,
            "{name}: built-in vs recipe dE00 {:.2}, pinned {pin}",
            res.delta_e
        );
    }
    let agree = results.iter().filter(|(_, _, r)| r.delta_e <= 3.5).count();
    assert_eq!(
        agree, 7,
        "Ruby, Sapphire, Emerald, Tanzanite, Peridot, Aquamarine and Citrine agree to 3.5"
    );
    let ruby = &results[0].2;
    assert!(ruby.delta_e <= 1.25 && ruby.recipe.entries.iter().any(|e| e.id == "Cr"));
}

/// Criterion 6: a plausible recipe reproduces the built-in color as the application shows it
/// (see `builtin_vs_recipe`) within dE00 <= 3 for at least 6 of the 8 built-ins. Six reproduce within 3 (all but Amethyst and Tanzanite, which measures 3.06; see the pins above).
#[test]
fn criterion_6_built_in_sanity_at_least_6_of_8() {
    let results = builtin_vs_recipe();
    let passed = results.iter().filter(|(_, _, r)| r.delta_e <= 3.0).count();
    let report: Vec<String> = results
        .iter()
        .map(|(n, _, r)| format!("{n}: dE {:.2}", r.delta_e))
        .collect();
    assert!(
        passed >= 6,
        "only {passed}/8 built-ins reproduced within dE00 3: {report:?}"
    );
}
