//! Tests of the search with a co-dopant, the shortlist and the other recipes of a solve.

use std::sync::atomic::AtomicBool;

use super::{
    ACCEPT_DE, ALTERNATIVE_MARGIN_DE, ALTERNATIVE_SHARE, Alternative, FERMI_ROUNDS, KAPPA,
    MAX_ALTERNATIVES, SHORTLIST, SolveProgress, SolveRequest, SolveResult,
    candidate::{Candidate, Scored, Shortlist, near_alternatives, recipe_adds_to},
    combos::candidate_bound,
    level::REALISE_EVALS,
    model::Ctx,
    search::Search,
    solve_physics, solve_physics_with,
    tests::{cat, following_the_dopants, forward},
};
use crate::{
    color::body_color::{BodyColor, delta_e_2000},
    optics::chromophore::{
        fermi::{self, FermiInput, FermiMode},
        recipe::ColorRecipe,
    },
};

/// Grown from the melt in air, the Fermi level following the dopants.
fn from_the_melt_in_air() -> FermiInput {
    FermiInput {
        mode: FermiMode::FromDopants,
        atmosphere: fermi::Atmosphere::Oxidizing,
        growth: fermi::Growth::Melt,
    }
}

/// Nickel with magnesium from the melt in air, and its color through 5 mm.
///
/// The magnesium takes the Fermi level from 3.40 eV down to 3.17 eV and with it more of the
/// nickel to Ni3+: a deeper yellow than nickel alone (the twin: dE00 8.9 apart).
fn nickel_with_magnesium() -> [f64; 3] {
    let mut stone = ColorRecipe::new("corundum", cat().data_version);
    stone.reference_path_mm = 5.0;
    stone.set_amount("Ni", 5.0);
    stone.set_amount("Mg", 100.0);
    stone.fermi = Some(from_the_melt_in_air());
    forward(&stone)
}

#[test]
fn a_co_dopant_holds_the_fermi_level_where_the_color_is() {
    let input = from_the_melt_in_air();
    let target = nickel_with_magnesium();
    let cancel = AtomicBool::new(false);
    let req = SolveRequest {
        fermi: Some(input),
        ..SolveRequest::new("corundum", target, 5.0)
    };
    let ctx = Ctx::new(&cancel, target, None, 1.0, 5.0);
    let host = cat().host("corundum").expect("corundum");
    let search = Search::new(cat(), host, &req, &ctx);
    // The twin: 2.79 eV with magnesium at its bound, 4.98 eV with silicon at its.
    let levels = search
        .co_dopant_range(&input)
        .expect("co-dopants move the level");
    assert!(
        (levels.0 - 2.79).abs() < 0.05 && (levels.1 - 4.98).abs() < 0.05,
        "{levels:?}"
    );
    let pure = search.baseline().expect("not cancelled");
    let nickel = "Ni".to_string();
    let found = search
        .optimise_with_level(&[&nickel], &[], input, levels, &pure)
        .expect("not cancelled")
        .expect("closer than the pure host");
    // The twin: the refinement ends on the stone itself (5.0009 ppma Ni at 3.168 eV), and
    // nickel alone at the level it gives is dE00 8.9 away, so the co-dopant is worth its item.
    assert_eq!(found.ids.len(), 2, "{:?}", found.ids);
    assert_eq!(found.ids[0], "Ni");
    assert!(
        matches!(found.ids[1].as_str(), "Mg" | "Be"),
        "{:?}",
        found.ids
    );
    assert_eq!(found.counted, 2);
    assert_eq!(found.amounts.len(), 2);
    assert!(found.metric < 1.0, "dE {}", found.metric);
    assert!((found.amounts[0] - 5.0).abs() < 0.5, "{:?}", found.amounts);
    assert!(
        ctx.evals() <= 1 + candidate_bound(2) + REALISE_EVALS,
        "{} evaluations",
        ctx.evals()
    );
    // The recipe renders as the search says: its Fermi level follows its amounts there.
    let res = search
        .finish_search(&found, false, vec![found.clone()])
        .expect("verified candidate")
        .result;
    assert!(res.delta_e < 1.0, "dE {}", res.delta_e);
    assert_eq!(res.recipe.fermi, Some(input));
    assert!(res.recipe.amount(&found.ids[1]) > 0.0);
    let state = fermi::recipe_state(cat(), &res.recipe).expect("growth chemistry");
    assert!(
        (state.natural_ef_ev - 3.17).abs() < 0.05,
        "{}",
        state.natural_ef_ev
    );
}

#[test]
fn a_pick_that_takes_a_co_dopant_is_solved_with_growth_chemistry() {
    let input = from_the_melt_in_air();
    let target = nickel_with_magnesium();
    let never = AtomicBool::new(false);
    let progress = SolveProgress::new();
    let req = SolveRequest {
        fermi: Some(input),
        progress: Some(&progress),
        ..SolveRequest::new("corundum", target, 5.0)
    };
    let res = solve_physics_with(cat(), &req, &never).expect("not cancelled");
    // Either the rounds reach the color with dopants alone (dE00 1 at most), or the search
    // with a co-dopant runs and finds nickel with an acceptor, which costs 2 items and next
    // to no color difference; whatever is the answer costs no more than that.
    assert!(res.delta_e < 2.0, "dE {}", res.delta_e);
    assert_ne!(
        res.recipe.entries,
        [] as [crate::optics::chromophore::recipe::RecipeEntry; 0]
    );
    assert_eq!(res.recipe.fermi, Some(input));
    let rendered = delta_e_2000(target, forward(&res.recipe));
    assert!(
        (rendered - res.delta_e).abs() < 1e-6,
        "{rendered} vs {}",
        res.delta_e
    );
    let seen = progress.snapshot();
    assert!(
        seen.search >= 1 && seen.search <= FERMI_ROUNDS + 1,
        "{seen:?}"
    );
    // The search with a co-dopant is the last one, and it runs only for a color the rounds
    // did not reach.
    if seen.with_co_dopant {
        assert!(seen.search >= 2, "{seen:?}");
    }
}

#[test]
fn locked_co_dopants_leave_nothing_to_add() {
    let input = from_the_melt_in_air();
    let lab = [60.0, 10.0, 30.0];
    let cancel = AtomicBool::new(false);
    let ctx = Ctx::new(&cancel, lab, None, 1.0, 5.0);
    let host = cat().host("corundum").expect("corundum");
    let locked: Vec<(String, f64)> = ["Mg", "Be", "Si", "Ge"]
        .iter()
        .map(|id| ((*id).to_string(), 1.0))
        .collect();
    let req = SolveRequest {
        fermi: Some(input),
        locked: &locked,
        ..SolveRequest::new("corundum", lab, 5.0)
    };
    let search = Search::new(cat(), host, &req, &ctx);
    assert_eq!(search.co_dopant_range(&input), None);
    // One free acceptor is a range again, downwards only.
    let req = SolveRequest {
        locked: &locked[1..],
        ..req
    };
    let search = Search::new(cat(), host, &req, &ctx);
    let (lowest, highest) = search
        .co_dopant_range(&input)
        .expect("magnesium may be added");
    let own = fermi::natural_ef(host, &search.locked, &input, &[]).expect("a Fermi model");
    assert!(lowest < own, "{lowest} against {own}");
    assert!((highest - own).abs() < 1e-12, "{highest} against {own}");
}

/// A candidate of the items `ids` whose accept metric is `metric`.
fn candidate_of(ids: &[&str], metric: f64) -> Candidate {
    Candidate {
        ids: ids.iter().map(|id| (*id).to_string()).collect(),
        amounts: vec![1.0; ids.len()],
        treatments: Vec::new(),
        metric,
        cost: {
            let metric_sq = metric * metric;
            let size_cost = KAPPA * ids.len() as f64;
            metric_sq + size_cost
        },
        tiebreak: 0.0,
        counted: ids.len(),
    }
}

#[test]
fn the_shortlist_keeps_the_best_candidates_of_different_item_sets() {
    let sets = |list: &Shortlist| -> Vec<String> {
        list.kept
            .iter()
            .map(|(held, _)| held.ids.join("+"))
            .collect()
    };
    let mut list = Shortlist::default();
    let offer = |list: &mut Shortlist, ids, metric| {
        list.offer(candidate_of(ids, metric), scored_of(ids, metric));
    };
    // The costs: 900 for the locks alone, 145 for chromium, 170 for iron.
    offer(&mut list, &[], 30.0);
    offer(&mut list, &["Cr"], 12.0);
    offer(&mut list, &["Fe"], 13.0);
    // Closer by enough to be worth its second item (143.61): it leads, and chromium stays.
    offer(&mut list, &["Cr", "Fe"], 11.9);
    // Chromium with something that does not pay for itself (146) is not kept.
    offer(&mut list, &["Cr", "Ti"], 12.0);
    offer(&mut list, &["V"], 12.5);
    assert_eq!(sets(&list), ["Cr+Fe", "Cr", "V", "Fe", ""]);
    offer(&mut list, &["Fe", "Ti"], 12.9);
    assert_eq!(sets(&list), ["Cr+Fe", "Cr", "V", "Fe+Ti", "Fe", ""]);
    // Titanium alone ranks before iron with titanium, which is then titanium with
    // something added and goes.
    offer(&mut list, &["Ti"], 12.6);
    assert_eq!(sets(&list), ["Cr+Fe", "Cr", "V", "Ti", "Fe", ""]);
    // The list is full: one more pushes the last one out.
    offer(&mut list, &["Mn"], 12.55);
    assert_eq!(sets(&list), ["Cr+Fe", "Cr", "V", "Mn", "Ti", "Fe"]);
    // One that ranks behind all of them is not taken.
    offer(&mut list, &["Ni"], 20.0);
    assert_eq!(sets(&list), ["Cr+Fe", "Cr", "V", "Mn", "Ti", "Fe"]);
    assert_eq!(list.kept.len(), SHORTLIST);
}

/// A scored corundum recipe of `items`, whose accept metric is `metric`.
fn scored_of(items: &[&str], metric: f64) -> Scored {
    let mut recipe = ColorRecipe::new("corundum", cat().data_version);
    for id in items {
        recipe.set_amount(id, 1.0);
    }
    Scored {
        alternative: Alternative {
            recipe,
            achieved: BodyColor {
                xyz: [0.0; 3],
                lab: [0.0; 3],
                srgb: [0; 3],
                out_of_gamut: false,
            },
            delta_e: metric,
            delta_e_a: None,
            reachable: metric <= ACCEPT_DE,
        },
        metric,
        cost: {
            let metric_sq = metric * metric;
            let size_cost = KAPPA * items.len() as f64;
            metric_sq + size_cost
        },
    }
}

#[test]
fn the_other_recipes_are_near_the_answer_and_nothing_with_something_added() {
    let sets = |list: &[Alternative]| -> Vec<String> {
        list.iter()
            .map(|alt| {
                let ids: Vec<&str> = alt.recipe.entries.iter().map(|e| e.id.as_str()).collect();
                ids.join("+")
            })
            .collect()
    };
    // The answer: chromium with iron at dE00 12, so what is listed lies within 14.
    let best = scored_of(&["Cr", "Fe"], 12.0).alternative.recipe;
    let pool = vec![
        scored_of(&["Cr"], 13.0),
        // The answer's own items, found again in another round.
        scored_of(&["Cr", "Fe"], 12.0),
        // The answer with something added.
        scored_of(&["Cr", "Fe", "Ti"], 11.99),
        scored_of(&["V"], 12.5),
        // Too far.
        scored_of(&["Mn"], 14.5),
        // Vanadium, which is listed before it, with something added.
        scored_of(&["Ti", "V"], 12.6),
        scored_of(&["Cr", "V"], 12.4),
    ];
    // In the order of the cost: 155.76, 157.25, 170.
    assert_eq!(
        sets(&near_alternatives(&best, 12.0, pool)),
        ["Cr+V", "V", "Cr"]
    );
    // A far answer takes a wider margin, a tenth of its own: 33 for dE00 30.
    let far = vec![scored_of(&["Mn"], 32.9), scored_of(&["V"], 33.1)];
    assert_eq!(sets(&near_alternatives(&best, 30.0, far)), ["Mn"]);
    // No more than the list holds.
    let many: Vec<Scored> = ["Co", "Cu", "Mn", "Mo", "Ni", "Pd", "Ru"]
        .iter()
        .enumerate()
        .map(|(at, id)| {
            let step = 0.1 * at as f64;
            scored_of(&[*id], 12.1 + step)
        })
        .collect();
    assert_eq!(
        sets(&near_alternatives(&best, 12.0, many)),
        ["Co", "Cu", "Mn", "Mo", "Ni"]
    );
    // A recipe without a number is not listed.
    let blank = vec![scored_of(&["V"], f64::NAN)];
    assert_eq!(
        near_alternatives(&best, 12.0, blank),
        [] as [Alternative; 0]
    );
}

#[test]
fn a_recipe_nearly_as_close_is_listed_beside_the_answer() {
    // A faint pink: chromium just above its smallest amount. The twin: the pure host misses
    // it by dE00 1.74, which is no match and yet nearly as close. Every other element alone
    // stays farther away than the pure host (1.74 to 2.05), so it is the pure host with
    // something added and is not listed.
    let mut stone = ColorRecipe::new("corundum", cat().data_version);
    stone.set_amount("Cr", 0.0022);
    let target = forward(&stone);
    let res = solve_physics(cat(), "corundum", target, None, 5.0, &[]).expect("valid recipe");
    assert!(res.reachable, "dE {}", res.delta_e);
    let ids: Vec<&str> = res.recipe.entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["Cr"]);
    assert_eq!(res.alternatives.len(), 1, "{:?}", res.alternatives);
    let pure = &res.alternatives[0];
    assert!(pure.recipe.entries.is_empty(), "{:?}", pure.recipe.entries);
    assert!(!pure.reachable);
    assert!((pure.delta_e - 1.74).abs() < 0.05, "dE {}", pure.delta_e);
    let rendered = delta_e_2000(target, forward(&pure.recipe));
    assert!(
        (rendered - pure.delta_e).abs() < 1e-6,
        "{rendered} vs {}",
        pure.delta_e
    );
}

/// What every list of other recipes holds, whatever is in it.
fn check_alternatives(res: &SolveResult, target: [f64; 3]) {
    assert!(res.alternatives.len() <= MAX_ALTERNATIVES);
    let near = res.delta_e + ALTERNATIVE_MARGIN_DE.max(ALTERNATIVE_SHARE * res.delta_e);
    for (at, alt) in res.alternatives.iter().enumerate() {
        let rendered = delta_e_2000(target, forward(&alt.recipe));
        assert!(
            (rendered - alt.delta_e).abs() < 1e-6,
            "{rendered} vs {}",
            alt.delta_e
        );
        assert!(alt.delta_e <= near + 1e-9, "{} beyond {near}", alt.delta_e);
        assert_eq!(alt.reachable, alt.delta_e <= ACCEPT_DE);
        assert_eq!(alt.recipe.fermi, res.recipe.fermi);
        assert!(
            !recipe_adds_to(&alt.recipe, &res.recipe),
            "{:?}",
            alt.recipe.entries
        );
        assert!(
            res.alternatives[..at]
                .iter()
                .all(|closer| !recipe_adds_to(&alt.recipe, &closer.recipe)),
            "{:?}",
            alt.recipe.entries
        );
    }
}

#[test]
fn the_other_recipes_of_a_solve_are_what_they_say() {
    // Without growth chemistry, a color out of reach: every stage runs.
    let hard = [60.0, -70.0, 70.0];
    let res = solve_physics(cat(), "corundum", hard, None, 5.0, &[]).expect("valid recipe");
    check_alternatives(&res, hard);
    // With it and the Fermi level following the dopants: the candidates of every round and
    // of the search with a co-dopant, each as the recipe it is with the level following.
    let purple = crate::color::body_color::srgb_to_lab([106.0, 27.0, 154.0].map(|c| c / 255.0));
    let never = AtomicBool::new(false);
    let req = SolveRequest {
        fermi: Some(following_the_dopants()),
        ..SolveRequest::new("corundum", purple, 15.0)
    };
    let res = solve_physics_with(cat(), &req, &never).expect("not cancelled");
    assert_eq!(res.recipe.fermi, Some(following_the_dopants()));
    check_alternatives(&res, purple);
}
