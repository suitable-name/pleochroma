use std::{collections::BTreeMap, sync::atomic::AtomicBool};

use super::{
    apply_treatments, clamped_amounts, effective_concentration, resolve, resolve_unbudgeted,
};
use crate::{
    color::body_color::{Illuminant, body_colors},
    optics::{
        absorption::AbsorptionTensor,
        chromophore::{
            Atmosphere, ChromophoreCatalogue, ColorRecipe, FermiInput, RecipeEntry, ResolveWarning,
            SolveRequest, TreatmentPolicy, catalogue::PairCalibration, recipe_split, recipe_state,
            solve_physics_with,
        },
    },
};

fn recipe(host: &str, amounts: &[(&str, f64)], treatments: &[&str]) -> ColorRecipe {
    let mut recipe = ColorRecipe::new(host, ChromophoreCatalogue::global().data_version);
    for &(id, amount) in amounts {
        assert!(recipe.set_amount(id, amount));
    }
    recipe.treatments = treatments.iter().map(|&id| id.to_owned()).collect();
    recipe
}

fn peak(tensor: &AbsorptionTensor, wavelength: f32) -> Option<f32> {
    tensor
        .o_ray
        .iter()
        .find(|band| (band.center_nm - wavelength).abs() < 0.02)
        .map(|band| band.peak)
}

#[test]
fn diamond_centres_consume_only_their_own_nitrogen_species() {
    let h3 = "H3 / H4 (N-V-N, 2N+V; 4N+2V)";
    let h4 = "H4 (4N+2V)";
    let nv = "NV0 / NV- (pink)";
    let procedures = ["irradiation_anneal_h3", "irradiation_anneal_nv"];
    for [isolated, a, b] in [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.25, 0.5, 0.25],
    ] {
        let mut catalogue = ChromophoreCatalogue::global().clone();
        let diamond = catalogue
            .hosts
            .iter_mut()
            .find(|host| host.id == "diamond")
            .unwrap();
        diamond.valence_split.insert(
            "N".to_owned(),
            BTreeMap::from([
                ("Ns0".to_owned(), isolated),
                ("A_aggregate".to_owned(), a),
                ("B_aggregate".to_owned(), b),
            ]),
        );
        let authored = recipe("diamond", &[("N", 500.0)], &procedures);
        let mut warnings = Vec::new();
        let amounts = clamped_amounts(diamond, &authored, &mut warnings).unwrap();
        let state = apply_treatments(diamond, &authored, &amounts, &mut warnings);
        for (id, expected) in [(h3, 5.0 * a), (h4, 2.5 * b), (nv, 5.0 * isolated)] {
            let actual = state.created.get(id).copied().unwrap_or(0.0);
            assert!(
                (actual - expected).abs() < 1e-12,
                "{id}: {actual} != {expected}"
            );
        }
        let remain = &state.split["N"];
        for (species, expected) in [
            ("A_aggregate", a * 0.98),
            ("B_aggregate", b * 0.98),
            ("Ns0", isolated * 0.99),
        ] {
            assert!((remain[species] - expected).abs() < 1e-12);
        }
        let unbudgeted = resolve_unbudgeted(&authored, &catalogue).unwrap();
        assert_eq!(peak(&unbudgeted, 457.46).is_some(), b > 0.0);
        assert_eq!(peak(&unbudgeted, 467.25).is_some(), a > 0.0);
        let eligible = catalogue.selectable_recipe_treatments(&authored).unwrap();
        assert_eq!(eligible.iter().any(|t| t.id == procedures[0]), a + b > 0.0);
        assert_eq!(
            eligible.iter().any(|t| t.id == procedures[1]),
            isolated > 0.0
        );
    }
}

#[test]
fn quartz_anneals_bleach_smoky_aluminium_independently_of_iron() {
    let catalogue = ChromophoreCatalogue::global();
    let irradiated = "gamma_irradiation";
    let spectrum = |amounts: &[(&str, f64)], treatments: &[&str]| {
        resolve_unbudgeted(&recipe("quartz", amounts, treatments), catalogue).unwrap()
    };
    let mixed = [("Al", 50.0), ("Fe", 100.0)];
    let aluminium = [("Al", 50.0)];
    let iron = [("Fe", 100.0)];
    let alpha = |tensor: &AbsorptionTensor, nm| {
        tensor
            .o_ray
            .iter()
            .map(|band| f64::from(band.evaluate(nm)))
            .sum::<f64>()
    };
    let raw_mix = spectrum(&mixed, &[irradiated]);
    let raw_iron = spectrum(&iron, &[irradiated]);
    let raw_al = spectrum(&aluminium, &[irradiated]);
    assert!(peak(&raw_al, 470.0).unwrap() > 0.0);
    for nm in [410.0, 470.0, 560.0, 720.0] {
        assert!((alpha(&raw_mix, nm) - alpha(&raw_iron, nm) - alpha(&raw_al, nm)).abs() < 1e-6);
    }
    for (anneal, remaining) in [
        ("thermal_anneal_450", 469.02),
        ("thermal_anneal_550", 720.0),
    ] {
        let sequence = [irradiated, anneal];
        let mix = spectrum(&mixed, &sequence);
        let fe = spectrum(&iron, &sequence);
        assert_eq!(
            mix, fe,
            "the annealed iron spectrum survives untouched by Al"
        );
        assert!(
            peak(&fe, remaining).is_some(),
            "intended iron population remains"
        );
        assert_eq!(spectrum(&aluminium, &sequence).o_ray.len(), 0);
        let al_recipe = recipe("quartz", &aluminium, &[irradiated]);
        assert!(
            catalogue
                .selectable_recipe_treatments(&al_recipe)
                .unwrap()
                .iter()
                .any(|t| t.id == anneal)
        );
        let before_irrad = recipe("quartz", &aluminium, &[]);
        assert!(
            !catalogue
                .selectable_recipe_treatments(&before_irrad)
                .unwrap()
                .iter()
                .any(|t| t.id == anneal)
        );
    }
}

#[test]
fn treatment_discovery_uses_the_capped_inventory_and_active_charge_model() {
    let cat = ChromophoreCatalogue::global();
    let anneal = "oxidizing_anneal";
    let mut nickel = recipe("corundum", &[("Ni", 1.0e6)], &[anneal]);
    let allowed = |r: &ColorRecipe, treatment| {
        cat.selectable_recipe_treatments(r)
            .unwrap()
            .iter()
            .any(|t| t.id == treatment)
    };
    assert!(!allowed(&nickel, anneal));
    assert!(allowed(&recipe("corundum", &[("Fe", 300.0)], &[]), anneal));
    assert!(!allowed(&recipe("corundum", &[], &[]), anneal));
    let input = FermiInput {
        atmosphere: Atmosphere::Reducing,
        ..FermiInput::default()
    };
    nickel.fermi = Some(input);
    nickel.entries.push(RecipeEntry {
        id: "Ni".to_owned(),
        amount: 1.0e6,
    });
    assert!(allowed(&nickel, anneal));
    assert!(!allowed(&nickel, "beryllium_diffusion"));
    let mut canonical = nickel.clone();
    assert!(canonical.clamp_amounts(cat).unwrap() > 0);
    assert_eq!(canonical.entries.len(), 1);
    let st = recipe_state(cat, &nickel).unwrap();
    assert_eq!(st.atmosphere, Atmosphere::StronglyOxidizing);
    let host = cat.host("corundum").unwrap();
    assert_eq!(recipe_split(host, &nickel), recipe_split(host, &canonical));
    assert_eq!(
        resolve(&nickel, cat).unwrap().0,
        resolve(&canonical, cat).unwrap().0
    );
    let mut inverse_target = recipe("corundum", &[("Ni", 20.0)], &[anneal]);
    inverse_target.fermi = Some(input);
    let color = body_colors(
        &resolve(&inverse_target, cat).unwrap().0,
        5.0,
        Illuminant::D65,
    )
    .unpolarised;
    let locks = [("Ni".to_owned(), 20.0)];
    let treatment_ids = [anneal.to_owned()];
    let request = SolveRequest {
        locked: &locks,
        treatments: TreatmentPolicy::Allow(&treatment_ids),
        fermi: Some(input),
        ..SolveRequest::new("corundum", color.lab, 5.0)
    };
    let solved = solve_physics_with(cat, &request, &AtomicBool::new(false)).unwrap();
    assert!(solved.reachable && solved.delta_e < 1e-6);
    assert_eq!(solved.recipe.treatments, treatment_ids);
}

fn tourmaline_calibration() -> ChromophoreCatalogue {
    let mut cat = ChromophoreCatalogue::global().clone();
    let host = cat
        .hosts
        .iter_mut()
        .find(|host| host.id == "tourmaline")
        .unwrap();
    host.valence_split.insert(
        "Mn".to_owned(),
        BTreeMap::from([("Mn2+".to_owned(), 0.5), ("Mn3+".to_owned(), 0.5)]),
    );
    let fe = host
        .chromophores
        .iter_mut()
        .find(|c| c.id == "Fe2+-Ti4+ IVCT")
        .unwrap();
    fe.pairing = Some("clustered_min".to_owned());
    let mut mn = fe.clone();
    mn.id = "Synthetic Mn-Ti competition control".to_owned();
    mn.elements = vec!["Mn".to_owned(), "Ti".to_owned()];
    mn.partners[0] = "Mn2+".to_owned();
    mn.bands[0].centre_nm = 617.0;
    mn.pair_calibration = Some(PairCalibration {
        sites_per_fu: 3.0,
        max_occupancy: 0.12,
        source: "Synthetic test fixture".to_owned(),
    });
    host.chromophores.push(mn);
    ChromophoreCatalogue::from_toml(&toml::to_string(&cat).unwrap()).unwrap()
}

#[test]
fn calibrated_tourmaline_pairs_share_titanium_and_uncalibrated_pairs_are_reported() {
    let stock = ChromophoreCatalogue::global();
    let diagnostic = |w: &[ResolveWarning]| {
        w.iter()
            .any(|w| matches!(w, ResolveWarning::PairUnavailable { donor, .. } if donor == "Mn2+"))
    };
    let mn_ti = recipe("tourmaline", &[("Mn", 0.5), ("Ti", 0.2)], &[]);
    assert!(diagnostic(&resolve(&mn_ti, stock).unwrap().1));
    let mn_without_ti = recipe("tourmaline", &[("Mn", 0.5)], &[]);
    assert!(!diagnostic(&resolve(&mn_without_ti, stock).unwrap().1));

    for include_inventory_note in [true, false] {
        let mut custom = tourmaline_calibration();
        if !include_inventory_note {
            custom
                .hosts
                .iter_mut()
                .find(|host| host.id == "tourmaline")
                .unwrap()
                .uncalibrated_pairs
                .clear();
        }
        check_calibrated_tourmaline(&custom);
    }
}

fn check_calibrated_tourmaline(cat: &ChromophoreCatalogue) {
    let diagnostic = |w: &[ResolveWarning]| {
        w.iter()
            .any(|w| matches!(w, ResolveWarning::PairUnavailable { donor, .. } if donor == "Mn2+"))
    };
    let host = cat.host("tourmaline").unwrap();
    let fe = host
        .chromophores
        .iter()
        .find(|c| c.id == "Fe2+-Ti4+ IVCT")
        .unwrap();
    let mn = host
        .chromophores
        .iter()
        .find(|c| c.pair_calibration.is_some())
        .unwrap();
    let unit_density = |element| host.n_site_for_unit(&host.element_unit(element).unwrap());
    let titanium_basis = unit_density("Ti");
    let iron = 0.4 * titanium_basis / (0.7 * unit_density("Fe"));
    let manganese = 0.3 * titanium_basis / (0.5 * unit_density("Mn"));
    for (ti, has_iron, has_mn) in [
        (0.0, true, true),
        (0.1, true, true),
        (0.2, true, false),
        (0.2, false, true),
        (0.8, true, true),
    ] {
        let v = |present, amount| if present { amount } else { 0.0 };
        let row = [
            ("Fe", v(has_iron, iron)),
            ("Mn", v(has_mn, manganese)),
            ("Ti", ti),
        ];
        let r = recipe("tourmaline", &row, &[]);
        let mut warnings = Vec::new();
        let amounts = clamped_amounts(host, &r, &mut warnings).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let treated = apply_treatments(host, &r, &amounts, &mut warnings);
        let want_fe = v(has_iron, 0.4_f64.min(ti));
        let want_mn = v(has_mn, 0.3_f64.min(ti));
        let scale = if want_mn + want_fe > ti {
            ti / (want_mn + want_fe)
        } else {
            1.0
        };
        let actual_fe = effective_concentration(host, fe, &amounts, &treated);
        let actual_mn = effective_concentration(host, mn, &amounts, &treated);
        assert!(
            (-want_fe).mul_add(scale, actual_fe).abs() < 1e-12,
            "{row:?} {actual_fe}"
        );
        assert!(
            (-want_mn).mul_add(scale, actual_mn).abs() < 1e-12,
            "{row:?} {actual_mn}"
        );
        assert!(actual_fe + actual_mn <= ti + 1e-12);
        let tensor = resolve_unbudgeted(&r, cat).unwrap();
        assert_eq!(peak(&tensor, 617.0).is_some(), actual_mn > 0.0);
        assert!(!diagnostic(&resolve(&r, cat).unwrap().1));
    }

    let mixed = recipe(
        "tourmaline",
        &[("Fe", iron), ("Mn", manganese), ("Ti", 0.1)],
        &[],
    );
    let budgeted = resolve(&mixed, cat).unwrap().0;
    let lab = body_colors(&budgeted, 5.0, Illuminant::D65).unpolarised.lab;
    let locks: Vec<_> = host
        .selectable_elements()
        .into_iter()
        .map(|id| (id.clone(), mixed.amount(&id)))
        .collect();
    let request = SolveRequest {
        locked: &locks,
        ..SolveRequest::new("tourmaline", lab, 5.0)
    };
    let found = solve_physics_with(cat, &request, &AtomicBool::new(false)).unwrap();
    assert!(found.reachable && found.delta_e < 1e-8);
    assert_eq!(found.recipe.resolved_bands.to_tensor(), budgeted);

    let mut invalid = cat.clone();
    let set_maximum = |catalogue: &mut ChromophoreCatalogue, max| {
        let host = catalogue
            .hosts
            .iter_mut()
            .find(|host| host.id == "tourmaline")
            .unwrap();
        let data = host
            .chromophores
            .iter_mut()
            .find_map(|chromo| chromo.pair_calibration.as_mut())
            .unwrap();
        data.max_occupancy = max;
    };
    set_maximum(&mut invalid, 0.001);
    assert!(diagnostic(&resolve(&mixed, &invalid).unwrap().1));
    set_maximum(&mut invalid, 1.01);
    assert!(ChromophoreCatalogue::from_toml(&toml::to_string(&invalid).unwrap()).is_err());
}
