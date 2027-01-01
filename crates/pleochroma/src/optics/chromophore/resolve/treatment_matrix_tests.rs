//! Independent catalogue treatment and precursor expectations at version 12.

use std::{collections::BTreeSet, sync::atomic::AtomicBool};

use crate::{
    color::body_color::{Illuminant, body_colors},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        chromophore::{
            Atmosphere, ChromophoreCatalogue, ColorRecipe, FermiInput, FermiMode, Growth,
            ResolveWarning, SolveRequest, TreatmentPolicy, recipe_split, recipe_state, resolve,
            solve_physics_with,
        },
    },
};

#[derive(Clone, Copy)]
enum Effect {
    Inactive,
    Species(&'static str, &'static str, f64),
    OrdinaryBandAdded(f32),
    ExtraordinaryBandRemoved(f32),
    OrdinaryBandRemoved(f32),
    Growth(Atmosphere, f64),
}

struct Case {
    host: &'static str,
    treatment: &'static str,
    inventory: &'static [(&'static str, f64)],
    preceding: &'static [&'static str],
    growth: bool,
    effect: Effect,
}

const fn fixed(
    host: &'static str,
    treatment: &'static str,
    inventory: &'static [(&'static str, f64)],
    preceding: &'static [&'static str],
    effect: Effect,
) -> Case {
    Case {
        host,
        treatment,
        inventory,
        preceding,
        growth: false,
        effect,
    }
}

const fn grown(
    treatment: &'static str,
    inventory: &'static [(&'static str, f64)],
    effect: Effect,
) -> Case {
    Case {
        host: "corundum",
        treatment,
        inventory,
        preceding: &[],
        growth: true,
        effect,
    }
}

use Effect::{
    ExtraordinaryBandRemoved as ExtraordinaryRemoved, Growth as GrowthCondition, Inactive,
    OrdinaryBandAdded as Added, OrdinaryBandRemoved as Removed, Species,
};

const OXIDE: &str = "oxidizing_anneal";
const REDUCE: &str = "reducing_anneal";
const DIFFUSE: &str = "beryllium_diffusion";
const ISOLATED: &str = "isolated_nitrogen_type_ib";
const H3: &str = "irradiation_anneal_h3";
const NV: &str = "irradiation_anneal_nv";
const GAMMA: &str = "gamma_irradiation";
const ANNEAL_450: &str = "thermal_anneal_450";
const ANNEAL_550: &str = "thermal_anneal_550";

// Expected inventories and effects are written independently of the catalogue's prerequisites.
const CASES: &[Case] = &[
    fixed(
        "beryl",
        "heat_treatment_400",
        &[("Fe", 0.7)],
        &[],
        ExtraordinaryRemoved(403.9),
    ),
    fixed("beryl", "heat_treatment_400", &[("Mn", 0.1)], &[], Inactive),
    fixed(
        "corundum",
        REDUCE,
        &[("Fe", 200.0), ("Ti", 300.0)],
        &[],
        Species("Fe", "Fe2+", 0.97),
    ),
    fixed("corundum", REDUCE, &[("Fe", 200.0)], &[], Inactive),
    grown(
        REDUCE,
        &[("Ni", 20.0)],
        GrowthCondition(Atmosphere::Reducing, 1673.15),
    ),
    fixed(
        "corundum",
        OXIDE,
        &[("Fe", 300.0)],
        &[],
        Species("Fe", "Fe3+", 1.0),
    ),
    fixed("corundum", OXIDE, &[("Ni", 20.0)], &[], Inactive),
    grown(
        OXIDE,
        &[("Ni", 20.0)],
        GrowthCondition(Atmosphere::StronglyOxidizing, 1873.15),
    ),
    grown(
        DIFFUSE,
        &[("Be", 10.0), ("Cr", 0.1)],
        GrowthCondition(Atmosphere::StronglyOxidizing, 2063.15),
    ),
    grown(DIFFUSE, &[("Cr", 0.1)], Inactive),
    fixed(
        "corundum",
        DIFFUSE,
        &[("Be", 10.0), ("Cr", 0.1)],
        &[],
        Inactive,
    ),
    fixed(
        "diamond",
        ISOLATED,
        &[("N", 100.0)],
        &[],
        Species("N", "Ns0", 1.0),
    ),
    fixed("diamond", ISOLATED, &[("B", 1.0)], &[], Inactive),
    fixed("diamond", H3, &[("N", 100.0)], &[], Added(467.25)),
    fixed("diamond", H3, &[("N", 100.0)], &[ISOLATED], Inactive),
    fixed("diamond", NV, &[("N", 100.0)], &[ISOLATED], Added(512.44)),
    fixed("diamond", NV, &[("N", 100.0)], &[], Inactive),
    fixed(
        "glass_silicate",
        "reducing_strike",
        &[("Cu", 0.01)],
        &[],
        Species("Cu", "Cu0", 1.0),
    ),
    fixed(
        "glass_silicate",
        "reducing_strike",
        &[("Co", 0.01)],
        &[],
        Inactive,
    ),
    fixed("quartz", GAMMA, &[("Al", 50.0)], &[], Added(470.0)),
    fixed("quartz", GAMMA, &[], &[], Inactive),
    fixed(
        "quartz",
        ANNEAL_450,
        &[("Al", 50.0)],
        &[GAMMA],
        Removed(470.0),
    ),
    fixed("quartz", ANNEAL_450, &[("Al", 50.0)], &[], Inactive),
    fixed(
        "quartz",
        ANNEAL_550,
        &[("Al", 50.0)],
        &[GAMMA],
        Removed(470.0),
    ),
    fixed("quartz", ANNEAL_550, &[("Al", 50.0)], &[], Inactive),
    fixed(
        "tanzanite",
        "air_anneal_550",
        &[("V", 500.0)],
        &[],
        ExtraordinaryRemoved(441.69),
    ),
    fixed("tanzanite", "air_anneal_550", &[], &[], Inactive),
    fixed("topaz", "irradiation_250", &[], &[], Added(620.0)),
    fixed(
        "zircon",
        "reducing_anneal_900",
        &[("U", 100.0)],
        &[],
        Added(650.0),
    ),
    fixed("zircon", "reducing_anneal_900", &[], &[], Inactive),
    fixed("spinel", "irradiation_250", &[("Cr", 0.1)], &[], Inactive),
];

fn catalogue() -> &'static ChromophoreCatalogue {
    ChromophoreCatalogue::global()
}

fn treatments(recipe: &ColorRecipe) -> BTreeSet<&str> {
    recipe.treatments.iter().map(String::as_str).collect()
}

fn branches(case: &Case) -> (ColorRecipe, ColorRecipe) {
    let cat = catalogue();
    let mut authored = ColorRecipe::new(case.host, cat.data_version);
    for &(element, amount) in case.inventory {
        assert!(authored.set_amount(element, amount));
    }
    if case.growth {
        authored.fermi = Some(FermiInput {
            mode: FermiMode::Fixed { ef_ev: 3.3 },
            atmosphere: Atmosphere::Neutral,
            growth: Growth::Melt,
        });
    }
    // Insert the candidate before its prerequisite in the authored list. Evaluation must use
    // catalogue order so H3/NV conversion and quartz bleaching see the right inventory.
    authored.treatments.push(case.treatment.to_owned());
    authored
        .treatments
        .extend(case.preceding.iter().map(|&id| id.to_owned()));
    authored.clamp_amounts(cat).unwrap();
    let mut baseline = authored.clone();
    baseline.treatments.retain(|id| id != case.treatment);
    (authored, baseline)
}

fn peak(bands: &[AbsorptionBand], nm: f32) -> bool {
    bands
        .iter()
        .any(|band| (band.center_nm - nm).abs() < 0.1 && band.peak > 0.0)
}

fn verify_effect(
    case: &Case,
    authored: &ColorRecipe,
    tensor: &AbsorptionTensor,
    baseline: &ColorRecipe,
    untreated: &AbsorptionTensor,
) {
    let cat = catalogue();
    match case.effect {
        Inactive => assert_eq!(tensor, untreated, "{} {}", case.host, case.treatment),
        Species(element, name, after) => {
            let host = cat.host(case.host).unwrap();
            let prior = recipe_split(host, baseline);
            let actual = recipe_split(host, authored);
            assert!(
                (actual[element][name] - after).abs() < 1e-12,
                "{}",
                case.treatment
            );
            assert!((actual[element][name] - prior[element][name]).abs() > 0.01);
            assert_ne!(tensor, untreated);
        }
        Added(nm) => {
            assert!(peak(&tensor.o_ray, nm), "{}", case.treatment);
            assert!(!peak(&untreated.o_ray, nm), "{}", case.treatment);
        }
        Removed(nm) => {
            assert!(peak(&untreated.o_ray, nm), "{}", case.treatment);
            assert!(!peak(&tensor.o_ray, nm), "{}", case.treatment);
        }
        ExtraordinaryRemoved(nm) => {
            assert!(peak(&untreated.e_ray, nm), "{}", case.treatment);
            assert!(!peak(&tensor.e_ray, nm), "{}", case.treatment);
        }
        GrowthCondition(atmosphere, temperature) => {
            let before = recipe_state(cat, baseline).unwrap();
            let actual = recipe_state(cat, authored).unwrap();
            assert!(!before.annealed && actual.annealed);
            assert_eq!(actual.atmosphere, atmosphere);
            assert!((actual.temperature_k - temperature).abs() < 1e-10);
            assert!((actual.temperature_k - before.temperature_k).abs() > 1.0);
            assert_ne!(actual.split, before.split);
        }
    }
}

fn verify_inverse(case: &Case, authored: &ColorRecipe, tensor: &AbsorptionTensor) {
    let cat = catalogue();
    let active = !matches!(case.effect, Inactive);
    let cancel = AtomicBool::new(false);
    let locks: Vec<_> = cat
        .selectable_elements(case.host)
        .into_iter()
        .map(|id| {
            let amount = authored.amount(&id);
            (id, amount)
        })
        .collect();
    let allowed = authored.treatments.clone();
    let target = body_colors(tensor, 5.0, Illuminant::D65).unpolarised.lab;
    let request = SolveRequest {
        locked: &locks,
        treatments: TreatmentPolicy::Allow(&allowed),
        fermi: authored.fermi,
        max_evals: 32,
        ..SolveRequest::new(case.host, target, 5.0)
    };
    let found = solve_physics_with(cat, &request, &cancel).unwrap();
    assert!(
        found.reachable && found.delta_e < 1e-8,
        "{} {}",
        case.host,
        case.treatment
    );
    let want = treatments(authored);
    let qualified = std::iter::once(&found.recipe)
        .chain(
            found
                .alternatives
                .iter()
                .map(|alternative| &alternative.recipe),
        )
        .find(|recipe| treatments(recipe) == want);
    assert_eq!(
        qualified.is_some(),
        active,
        "{} {}",
        case.host,
        case.treatment
    );
    if let Some(recipe) = qualified {
        let (round_trip, warnings) = resolve(recipe, cat).unwrap();
        assert_eq!(&round_trip, tensor);
        assert!(
            warnings
                .iter()
                .all(|w| !matches!(w, ResolveWarning::TreatmentSkipped { .. }))
        );
        assert!(
            locks
                .iter()
                .all(|(id, amount)| recipe.amount(id) == *amount)
        );
    }
}

#[test]
fn shipped_treatment_matrix_agrees_in_catalogue_forward_and_inverse() {
    let cat = catalogue();
    let covered: BTreeSet<_> = CASES
        .iter()
        .filter(|case| !matches!(case.effect, Inactive))
        .map(|case| (case.host, case.treatment))
        .collect();
    let shipped: BTreeSet<_> = cat
        .hosts
        .iter()
        .flat_map(|host| {
            host.treatments
                .iter()
                .map(|t| (host.id.as_str(), t.id.as_str()))
        })
        .collect();
    assert_eq!(covered.len(), 14);
    assert_eq!(
        shipped, covered,
        "each shipped treatment needs its own positive row"
    );
    for case in CASES {
        let (authored, baseline) = branches(case);
        let active = !matches!(case.effect, Inactive);
        let options = cat.selectable_recipe_treatments(&baseline).unwrap();
        assert_eq!(
            options.iter().any(|t| t.id == case.treatment),
            active,
            "{} {}",
            case.host,
            case.treatment
        );
        let (tensor, warnings) = resolve(&authored, cat).unwrap();
        let skipped_ids: Vec<_> = warnings
            .iter()
            .filter_map(|warning| match warning {
                ResolveWarning::TreatmentSkipped { id, .. } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        let expected = if active {
            Vec::new()
        } else {
            vec![case.treatment]
        };
        assert_eq!(skipped_ids, expected, "{} {}", case.host, case.treatment);
        let (untreated, _) = resolve(&baseline, cat).unwrap();
        verify_effect(case, &authored, &tensor, &baseline, &untreated);
        verify_inverse(case, &authored, &tensor);
    }
}
