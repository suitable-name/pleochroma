use std::sync::atomic::AtomicBool;

use super::{
    A_TEMP_K, ACCEPT_DE, Alternative, PhysicsSolveError, SolveRequest, TreatmentPolicy,
    UnresolvedReason,
    candidate::{Candidate, Scored},
    model::Ctx,
    search::{Search, settle_refinement},
    solve_physics_with,
};
use crate::{
    color::body_color::{BodyColor, Illuminant, body_colors, delta_e_2000},
    optics::chromophore::{
        ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve, resolve::resolve_unbudgeted,
    },
};

/// The error says its reason in words.
#[test]
fn the_solver_error_names_its_reason_in_words() {
    let said = |capped, reason| {
        PhysicsSolveError::NoVerifiedRecipe { capped, reason }.to_string()
    };
    assert_eq!(
        said(true, UnresolvedReason::BudgetExhausted),
        "no verified recipe: the evaluation budget was used up (search cut short)"
    );
    assert_eq!(
        said(false, UnresolvedReason::NoEligibleCandidate),
        "no verified recipe: no candidate met the constraints"
    );
    assert_eq!(
        said(false, UnresolvedReason::ResolutionFailed),
        "no verified recipe: a candidate did not resolve"
    );
    assert_eq!(
        said(false, UnresolvedReason::NonFiniteColor),
        "no verified recipe: a candidate gave a color that is not a number"
    );
}

fn catalogue() -> &'static ChromophoreCatalogue {
    ChromophoreCatalogue::global()
}

fn recipe(host: &str, amounts: &[(&str, f64)], treatments: &[&str]) -> ColorRecipe {
    let mut recipe = ColorRecipe::new(host, catalogue().data_version);
    for &(id, amount) in amounts {
        assert!(recipe.set_amount(id, amount));
    }
    recipe.treatments = treatments.iter().map(|&id| id.to_owned()).collect();
    recipe
}

fn target(recipe: &ColorRecipe, ill: Illuminant) -> [f64; 3] {
    body_colors(
        &resolve(recipe, catalogue()).unwrap().0,
        f64::from(recipe.reference_path_mm),
        ill,
    )
    .unpolarised
    .lab
}

#[test]
fn treatment_intercept_is_present_once_in_the_pre_shortlist_spectrum() {
    let cat = catalogue();
    let cancel = AtomicBool::new(false);
    let ctx = Ctx::new(&cancel, [50.0, 0.0, 0.0], None, 1.0, 5.0);
    for (host_id, item, treatment, nm, values) in [
        (
            "zircon",
            "U",
            "reducing_anneal_900",
            650_u16,
            [0.0, 20.0, 100.0, 1000.0],
        ),
        (
            "topaz",
            "Cr",
            "irradiation_250",
            620_u16,
            [0.0, 10.0, 30.0, 100.0],
        ),
    ] {
        let req = SolveRequest::new(host_id, [50.0, 0.0, 0.0], 5.0);
        let search = Search::new(cat, cat.host(host_id).unwrap(), &req, &ctx);
        let id = item.to_owned();
        let treatment_ids = [treatment.to_owned()];
        let mut model = search.build_model(&[&id], &treatment_ids);
        for amount in values {
            model.eval(&ctx, &[amount]).unwrap();
            let forward = recipe(host_id, &[(item, amount)], &[treatment]);
            let tensor = resolve_unbudgeted(&forward, cat).unwrap();
            for wavelength in [430, 525, nm, 722] {
                let independent = tensor
                    .o_ray
                    .iter()
                    .map(|band| f64::from(band.evaluate(f32::from(wavelength))))
                    .sum::<f64>();
                let bin = usize::from(wavelength - 380);
                assert!((model.scratch[bin] - independent).abs() < 1e-6);
            }
            if host_id == "zircon" {
                let natural =
                    resolve_unbudgeted(&recipe(host_id, &[(item, amount)], &[]), cat).unwrap();
                let unheated = natural
                    .o_ray
                    .iter()
                    .map(|band| f64::from(band.evaluate(f32::from(nm))))
                    .sum::<f64>();
                let expected = if amount > 0.0 { 0.8 } else { 0.0 };
                assert!((model.scratch[270] - unheated - expected).abs() < 1e-6);
            }
        }
    }
}

#[test]
fn solved_andalusite_keeps_the_locked_inventory_through_exact_round_trip() {
    let cat = catalogue();
    let expected = recipe("andalusite", &[("V", 0.3), ("Cr", 0.2)], &[]);
    let lab = target(&expected, Illuminant::D65);
    let locks = [("V".to_owned(), 0.3)];
    let request = SolveRequest {
        locked: &locks,
        ..SolveRequest::new("andalusite", lab, 5.0)
    };
    let never = AtomicBool::new(false);
    let result = solve_physics_with(cat, &request, &never).unwrap();
    assert_eq!(result.recipe.amount("V"), 0.3);
    assert!(
        (result.recipe.amount("Cr") - 0.2).abs() < 1e-5,
        "{result:?}"
    );
    assert!(result.reachable);
    let mut reopened: ColorRecipe =
        toml::from_str(&toml::to_string(&result.recipe).unwrap()).unwrap();
    assert_eq!(reopened.clamp_amounts(cat), Ok(0));
    let (tensor, warnings) = resolve(&reopened, cat).unwrap();
    assert_eq!(warnings.len(), 0);
    assert_eq!(reopened.resolved_bands, ResolvedBands::from_tensor(&tensor));
    let actual = target(&reopened, Illuminant::D65);
    assert_eq!(actual, result.achieved.lab);
    assert!((delta_e_2000(actual, lab) - result.delta_e).abs() < 1e-10);

    let impossible = [("V".to_owned(), 0.3), ("Cr".to_owned(), 0.4)];
    let invalid = SolveRequest {
        locked: &impossible,
        ..request
    };
    assert_eq!(
        solve_physics_with(cat, &invalid, &never),
        Err(PhysicsSolveError::InfeasibleLocks)
    );
}

#[test]
fn mixed_locked_iron_and_free_aluminium_keep_each_irradiated_centre_in_search() {
    let cat = catalogue();
    let never = AtomicBool::new(false);
    let combo = ["gamma_irradiation".to_owned()];
    let locks = [("Fe".to_owned(), 100.0)];
    let expected = recipe(
        "quartz",
        &[("Fe", 100.0), ("Al", 50.0)],
        &["gamma_irradiation"],
    );
    let lab = target(&expected, Illuminant::D65);
    let request = SolveRequest {
        locked: &locks,
        treatments: TreatmentPolicy::Allow(&combo),
        ..SolveRequest::new("quartz", lab, 5.0)
    };
    let ctx = Ctx::new(&never, lab, None, 1.0, 5.0);
    let search = Search::new(cat, cat.host("quartz").unwrap(), &request, &ctx);
    let al = "Al".to_owned();
    let mut model = search.build_model(&[&al], &combo);
    for amount in [0.0, 15.0, 50.0, 100.0] {
        let authored = recipe(
            "quartz",
            &[("Fe", 100.0), ("Al", amount)],
            &["gamma_irradiation"],
        );
        let forward = resolve_unbudgeted(&authored, cat).unwrap();
        model.eval(&ctx, &[amount]).unwrap();
        for wavelength in [430_u16, 470, 560, 720] {
            let bin = usize::from(wavelength - 380);
            let integrated = forward
                .o_ray
                .iter()
                .map(|band| f64::from(band.evaluate(f32::from(wavelength))))
                .sum::<f64>();
            assert!((model.scratch[bin] - integrated).abs() < 1e-6);
        }
    }
    let solved = solve_physics_with(cat, &request, &never).unwrap();
    assert!(solved.reachable && solved.delta_e < 1e-3);
    assert_eq!(solved.recipe.treatments, combo);
    assert_eq!(solved.recipe.amount("Fe"), 100.0);
}

#[test]
fn constraint_projection_reserves_unequal_units_across_overlapping_caps_and_treatments() {
    let mut cat = catalogue().clone();
    let host = cat
        .hosts
        .iter_mut()
        .find(|host| host.id == "andalusite")
        .unwrap();
    let mut joint = host
        .chromophores
        .iter()
        .find(|chromo| {
            chromo.elements.iter().any(|id| id == "Cr")
                && chromo.elements.iter().any(|id| id == "V")
        })
        .unwrap()
        .clone();
    let input_density = |id| host.n_site_for_unit(&host.element_unit(id).unwrap());
    let bound_density = host.n_site_for_unit("ppma_all");
    let converted = |id, amount| input_density(id) * amount / bound_density;
    let locked_iron = host.element_conc_max("Fe") * 0.1;
    joint.id = "Synthetic overlap control".to_owned();
    joint.elements.push("Fe".to_owned());
    joint.conc_unit = "ppma_all".to_owned();
    joint.conc_typical = None;
    joint.conc_max =
        Some(converted("V", 0.3) + converted("Fe", locked_iron) + converted("Cr", 0.15));
    host.chromophores.push(joint);

    let never = AtomicBool::new(false);
    let ctx = Ctx::new(&never, [50.0, 0.0, 0.0], None, 1.0, 5.0);
    let locks = [("V".to_owned(), 0.3), ("Fe".to_owned(), locked_iron)];
    let req = SolveRequest {
        locked: &locks,
        ..SolveRequest::new("andalusite", [50.0, 0.0, 0.0], 5.0)
    };
    let search = Search::new(&cat, cat.host("andalusite").unwrap(), &req, &ctx);
    let cr = "Cr".to_owned();
    let mut model = search.build_model(&[&cr], &[]);
    model.eval(&ctx, &[0.4]).unwrap();
    assert_eq!(model.amounts["V"], 0.3);
    assert_eq!(model.amounts["Fe"], locked_iron);
    assert!((model.c_capped[0] - 0.15).abs() < 1e-12);

    let glass = cat.host("glass_silicate").unwrap();
    let cu = "Cu".to_owned();
    let treatments = ["reducing_strike".to_owned()];
    let req = SolveRequest::new("glass_silicate", [50.0, 0.0, 0.0], 5.0);
    let search = Search::new(&cat, glass, &req, &ctx);
    let raw = search.build_model(&[&cu], &[]);
    let mut struck = search.build_model(&[&cu], &treatments);
    assert!(raw.items[0].c_max > struck.items[0].c_max);
    let upper = raw.items[0].c_max;
    assert!(struck.capped(&[upper]));
    assert!(struck.c_capped[0] < upper);
    assert!(struck.capped(&[0.0]));
    assert_eq!(struck.c_capped, [0.0]);
}

#[test]
fn empty_and_fully_locked_inventory_searches_use_treatments_without_dummy_amounts() {
    let cat = catalogue();
    let never = AtomicBool::new(false);
    for (recipe, treatment) in [
        (
            recipe("topaz", &[("Cr", 0.0)], &["irradiation_250"]),
            "irradiation_250",
        ),
        (
            recipe(
                "diamond",
                &[("N", 1_500.0), ("B", 0.0)],
                &["irradiation_anneal_h3"],
            ),
            "irradiation_anneal_h3",
        ),
    ] {
        let locks: Vec<_> = cat
            .selectable_elements(&recipe.host)
            .into_iter()
            .map(|id| (id.clone(), recipe.amount(&id)))
            .collect();
        let allowed = [treatment.to_owned()];
        let lab = target(&recipe, Illuminant::D65);
        let request = SolveRequest {
            locked: &locks,
            treatments: TreatmentPolicy::Allow(&allowed),
            ..SolveRequest::new(&recipe.host, lab, 5.0)
        };
        let found = solve_physics_with(cat, &request, &never).unwrap();
        assert_eq!(found.recipe.treatments, allowed);
        assert_eq!(
            found.evals, 2,
            "exhaustive control has the untreated recipe and one treatment"
        );
        assert!(found.delta_e <= 1e-8 && found.reachable);
        assert!(
            found
                .recipe
                .entries
                .iter()
                .all(|entry| entry.amount == recipe.amount(&entry.id))
        );
        let natural = SolveRequest {
            treatments: TreatmentPolicy::NaturalOnly,
            ..request
        };
        let natural = solve_physics_with(cat, &natural, &never).unwrap();
        assert_eq!(natural.recipe.treatments.len(), 0);
        assert_eq!(natural.evals, 1, "only the untreated recipe is allowed");
        assert!(natural.delta_e > found.delta_e);
    }
}

fn proposal(id: &str, amount: f64, nominal_cost: f64) -> Candidate {
    Candidate {
        ids: vec![id.to_owned()],
        amounts: vec![amount],
        treatments: Vec::new(),
        metric: nominal_cost.sqrt(),
        cost: nominal_cost,
        tiebreak: 0.0,
        counted: 1,
    }
}

#[test]
fn invalid_exact_candidates_cannot_hide_a_verified_recipe_or_claim_reachability() {
    let cat = catalogue();
    let target_recipe = recipe("corundum", &[("Cr", 0.3)], &[]);
    let lab = target(&target_recipe, Illuminant::D65);
    let never = AtomicBool::new(false);
    let ctx = Ctx::new(&never, lab, None, 1.0, 5.0);
    let request = SolveRequest::new("corundum", lab, 5.0);
    let search = Search::new(cat, cat.host("corundum").unwrap(), &request, &ctx);
    let impossible = proposal("Cr", 3.0, 0.0);
    let mut valid = proposal("Cr", 0.3, 0.1);
    valid.ids.push("Fe".to_owned());
    valid.amounts.push(0.0);
    let found = search
        .finish_search(&impossible, false, vec![impossible.clone(), valid])
        .unwrap();
    assert!(found.result.reachable);
    assert_eq!(found.result.recipe.amount("Cr"), 0.3);
    assert_eq!(
        target(&found.result.recipe, Illuminant::D65),
        found.result.achieved.lab
    );
    assert!(matches!(
        search.finish_search(&impossible, false, vec![impossible.clone()]),
        Err(PhysicsSolveError::NoVerifiedRecipe {
            capped: false,
            reason: UnresolvedReason::ResolutionFailed,
        }),
    ));

    let mut black = target_recipe;
    black.reference_path_mm = f32::MAX;
    let lab = target(&black, Illuminant::D65);
    assert!(lab[0] < 1e-6, "physically opaque control, {lab:?}");
    let target_black = SolveRequest::new("corundum", lab, black.reference_path_mm);
    let ctx = Ctx::new(&never, lab, None, 1.0, black.reference_path_mm);
    let search = Search::new(cat, cat.host("corundum").unwrap(), &target_black, &ctx);
    let found = search
        .finish_search(
            &impossible,
            false,
            vec![impossible.clone(), proposal("Cr", 0.3, 0.01)],
        )
        .unwrap();
    assert!(found.result.reachable);
    assert!(found.result.achieved.lab[0] < 1e-6);
}

#[test]
fn inverse_search_matches_a_dense_constrained_control_and_reports_cancellation() {
    let cat = catalogue();
    let never = AtomicBool::new(false);
    let cancel = AtomicBool::new(true);
    let host = cat.host("andalusite").unwrap();
    let locks: Vec<_> = host
        .selectable_elements()
        .into_iter()
        .filter(|id| id != "Cr")
        .map(|id| {
            let amount = if id == "V" { 0.3 } else { 0.0 };
            (id, amount)
        })
        .collect();
    let in_range = recipe("andalusite", &[("Cr", 0.17), ("V", 0.3)], &[]);
    for target_lab in [target(&in_range, Illuminant::D65), [60.0, 60.0, -70.0]] {
        let request = SolveRequest {
            locked: &locks,
            max_items: 1,
            ..SolveRequest::new("andalusite", target_lab, 5.0)
        };
        let mut reference = f64::INFINITY;
        for i in 0..=1024 {
            let chromium = 0.2 * f64::from(i) / 1024.0;
            let sample = recipe("andalusite", &[("Cr", chromium), ("V", 0.3)], &[]);
            let error = delta_e_2000(target_lab, target(&sample, Illuminant::D65));
            let penalty = if i == 0 { 0.0 } else { 1.0 };
            reference = reference.min(error.mul_add(error, penalty));
        }
        let current = solve_physics_with(cat, &request, &never).unwrap();
        let repeated = solve_physics_with(cat, &request, &never).unwrap();
        assert_eq!(current, repeated);
        let penalty = if current.recipe.amount("Cr") > 0.0 {
            1.0
        } else {
            0.0
        };
        assert!(current.delta_e.mul_add(current.delta_e, penalty) <= reference + 1e-3);
        assert!(current.evals <= request.max_evals);
        assert_eq!(
            solve_physics_with(cat, &request, &cancel),
            Err(PhysicsSolveError::Cancelled)
        );
        let exhausted = SolveRequest {
            max_evals: 0,
            ..request
        };
        assert_eq!(
            solve_physics_with(cat, &exhausted, &never),
            Err(PhysicsSolveError::NoVerifiedRecipe {
                capped: true,
                reason: UnresolvedReason::BudgetExhausted,
            },)
        );
    }
}

fn scored(cost: f64) -> Scored {
    let color = BodyColor {
        xyz: [0.0; 3],
        lab: [0.0; 3],
        srgb: [0; 3],
        out_of_gamut: false,
    };
    Scored {
        alternative: Alternative {
            recipe: recipe("corundum", &[("Cr", 0.3)], &[]),
            achieved: color,
            delta_e: cost,
            delta_e_a: None,
            reachable: false,
        },
        metric: cost,
        cost,
    }
}

/// A refinement that fails with a non-finite result, an unresolved recipe or broken locks
/// leaves the verified initial recipe; a cut-short one leaves it and reports the cap; a
/// cancellation and any other error propagate; a cheaper refinement replaces it.
#[test]
fn each_refinement_error_either_keeps_the_verified_recipe_or_propagates() {
    for error in [
        PhysicsSolveError::NonFiniteResult,
        PhysicsSolveError::RecipeDidNotResolve,
        PhysicsSolveError::InfeasibleLocks,
    ] {
        let (kept, capped) = settle_refinement(scored(1.0), Err(error)).unwrap();
        assert_eq!((kept.cost, capped), (1.0, false), "{error:?}");
    }
    for flag in [false, true] {
        let cut = PhysicsSolveError::NoVerifiedRecipe {
            capped: flag,
            reason: UnresolvedReason::BudgetExhausted,
        };
        let (kept, capped) = settle_refinement(scored(1.0), Err(cut)).unwrap();
        assert_eq!((kept.cost, capped), (1.0, flag));
    }
    for error in [PhysicsSolveError::Cancelled, PhysicsSolveError::UnknownHost] {
        assert_eq!(
            settle_refinement(scored(1.0), Err(error)).err(),
            Some(error)
        );
    }
    let (better, _) = settle_refinement(scored(1.0), Ok(scored(0.5))).unwrap();
    assert_eq!(better.cost, 0.5);
    let (kept, _) = settle_refinement(scored(1.0), Ok(scored(2.0))).unwrap();
    assert_eq!(kept.cost, 1.0);
}

/// The module doc describes the current flow: the exactly resolved recipe is published
/// and an over-bound lock is typed infeasible; the retired `clamp_amounts` step and the
/// budgeted re-score are gone from it.
#[test]
fn module_doc_describes_the_exact_resolver_flow() {
    let source = include_str!("../solver.rs");
    let doc: String = source
        .lines()
        .take_while(|line| line.starts_with("//!"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(doc.contains("exactly resolved"));
    assert!(doc.contains("InfeasibleLocks"));
    assert!(!doc.contains("clamp_amounts"));
    assert!(!doc.contains("budgeted tensor"));
}

/// A lock over its bound is infeasible in a treatment-bearing (dynamic) model too, so the
/// solve reports the typed `InfeasibleLocks` and not a failed resolution.
#[test]
fn over_bound_lock_makes_a_dynamic_model_infeasible() {
    let cat = catalogue();
    let never = AtomicBool::new(false);
    let combo = ["gamma_irradiation".to_owned()];
    let ok_locks = [("Fe".to_owned(), 100.0)];
    let over_locks = [("Fe".to_owned(), 1.0e12)];
    let al = "Al".to_owned();
    for (locks, feasible) in [(&ok_locks, true), (&over_locks, false)] {
        let request = SolveRequest {
            locked: locks,
            treatments: TreatmentPolicy::Allow(&combo),
            ..SolveRequest::new("quartz", [50.0, 0.0, 0.0], 5.0)
        };
        let ctx = Ctx::new(&never, [50.0, 0.0, 0.0], None, 1.0, 5.0);
        let search = Search::new(cat, cat.host("quartz").unwrap(), &request, &ctx);
        let model = search.build_model(&[&al], &combo);
        assert!(model.dynamic.is_some(), "the treated model is dynamic");
        assert_eq!(model.feasible_locks, feasible, "locks {locks:?}");
    }
}

/// The public solver answers a treatment-bearing over-bound lock with
/// `InfeasibleLocks`. Fails if the infeasibility of the treated mixture becomes a resolution
/// error. The control differs in the one locked amount.
#[test]
fn an_over_bound_lock_of_a_treated_mixture_is_the_public_infeasible_error() {
    let cat = catalogue();
    let never = AtomicBool::new(false);
    let combo = ["gamma_irradiation".to_owned()];
    let authored = recipe(
        "quartz",
        &[("Fe", 100.0), ("Al", 50.0)],
        &["gamma_irradiation"],
    );
    let lab = target(&authored, Illuminant::D65);
    // Ten times the catalogue's own iron bound of quartz, above any valence split's share of it.
    let too_much = 10.0 * cat.host("quartz").unwrap().element_conc_max("Fe");
    assert!(too_much > 100.0, "{too_much}");
    let feasible = [("Fe".to_owned(), 100.0)];
    let infeasible = [("Fe".to_owned(), too_much)];
    let request = SolveRequest {
        locked: &feasible,
        treatments: TreatmentPolicy::Allow(&combo),
        ..SolveRequest::new("quartz", lab, 5.0)
    };
    let solved = solve_physics_with(cat, &request, &never).unwrap();
    assert_eq!(solved.recipe.treatments, combo);
    assert_eq!(solved.recipe.amount("Fe"), 100.0);

    let over = SolveRequest {
        locked: &infeasible,
        ..request
    };
    assert_eq!(
        solve_physics_with(cat, &over, &never),
        Err(PhysicsSolveError::InfeasibleLocks)
    );
}

#[test]
fn inactive_secondary_target_keeps_its_actual_error_without_affecting_selection() {
    let cat = catalogue();
    let selected = recipe("corundum", &[("Cr", 0.35)], &[]);
    let lab = target(&selected, Illuminant::D65);
    let secondary = [95.0, 0.0, 0.0];
    let never = AtomicBool::new(false);
    let primary = SolveRequest::new("corundum", lab, 5.0);
    let single = solve_physics_with(cat, &primary, &never).unwrap();
    assert_eq!(single.delta_e_a, None);
    let request = SolveRequest {
        target_a_lab: Some(secondary),
        dual_weight: 0.0,
        ..primary
    };
    let same = solve_physics_with(cat, &request, &never).unwrap();
    assert_eq!(same.recipe, single.recipe);
    let expected = delta_e_2000(
        secondary,
        target(&same.recipe, Illuminant::Planckian(A_TEMP_K)),
    );
    assert!(expected > 1.0);
    assert!((same.delta_e_a.unwrap() - expected).abs() < 1e-10);
    let weighted = solve_physics_with(
        cat,
        &SolveRequest {
            dual_weight: 2.0,
            ..request
        },
        &never,
    )
    .unwrap();
    let combined = 2.0_f64
        .mul_add(
            weighted.delta_e_a.unwrap().powi(2),
            weighted.delta_e.powi(2),
        )
        .sqrt();
    assert_eq!(weighted.reachable, combined <= ACCEPT_DE);
    for weight in [-1.0, f64::NAN, f64::INFINITY] {
        assert!(
            solve_physics_with(
                cat,
                &SolveRequest {
                    dual_weight: weight,
                    ..request
                },
                &never
            )
            .is_err()
        );
    }
}
