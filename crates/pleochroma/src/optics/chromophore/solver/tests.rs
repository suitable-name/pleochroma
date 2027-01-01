//! Tests of the inverse solver: the linear model, the search, its budget and its progress.

use std::sync::{Arc, atomic::AtomicBool};

use super::{
    FERMI_ROUNDS, MAX_DEEP_SUBSET, MAX_EVALS, MAX_SUBSET, PhysicsSolveError, SolveProgress,
    SolveRequest,
    combos::{Combinations, binomial, candidate_bound, finalise_reserve, subsets},
    lm::{LM_DIM, solve_small},
    model::Ctx,
    search::Search,
    solve_physics, solve_physics_with,
};
use crate::{
    color::body_color::{Illuminant, body_colors, delta_e_2000},
    optics::chromophore::{
        catalogue::ChromophoreCatalogue,
        fermi::{self, FermiInput, FermiMode},
        recipe::ColorRecipe,
        resolve::resolve,
    },
};

pub(super) fn cat() -> &'static ChromophoreCatalogue {
    ChromophoreCatalogue::global()
}

pub(super) fn forward(recipe: &ColorRecipe) -> [f64; 3] {
    let (t, _) = resolve(recipe, cat()).expect("resolves");
    body_colors(&t, f64::from(recipe.reference_path_mm), Illuminant::D65)
        .unpolarised
        .lab
}

#[test]
fn subsets_are_lexicographic_and_independent() {
    assert_eq!(subsets(3, 2), vec![vec![0, 1], vec![0, 2], vec![1, 2]]);
    assert_eq!(subsets(4, 1).len(), 4);
    assert_eq!(subsets(5, 3).len(), 10);
}

/// `Search::unit_spectrum`: a second use of a cached unit spectrum shares the stored
/// vector instead of cloning its `modes x 401` values.
#[test]
fn a_cached_unit_spectrum_is_shared_not_cloned() {
    let cancel = AtomicBool::new(false);
    let lab_target = [60.0, 10.0, -10.0];
    let req = SolveRequest::new("corundum", lab_target, 5.0);
    let ctx = Ctx::new(&cancel, lab_target, None, 1.0, 5.0);
    let host = cat().host("corundum").expect("corundum");
    let search = Search::new(cat(), host, &req, &ctx);
    let first = search.unit_spectrum("", 0, None);
    let second = search.unit_spectrum("", 0, None);
    assert!(Arc::ptr_eq(&first, &second));
}

#[test]
fn linear_model_matches_resolve_for_ions_and_pairs() {
    // Fe + Ti (pair law) + Cr + V in corundum at several amounts.
    let ctx_cancel = AtomicBool::new(false);
    let lab_target = [60.0, 10.0, -10.0];
    let req = SolveRequest::new("corundum", lab_target, 5.0);
    let ctx = Ctx::new(&ctx_cancel, lab_target, None, 1.0, 5.0);
    let host = cat().host("corundum").expect("corundum");
    let search = Search::new(cat(), host, &req, &ctx);
    let names = ["Cr", "Fe", "Ti", "V"].map(String::from);
    let ids: Vec<&String> = names.iter().collect();
    let mut model = search.build_model(&ids, &[]);
    let amounts = [0.2, 800.0, 150.0, 120.0];
    let r = model.eval(&ctx, &amounts).expect("eval");
    let mut recipe = ColorRecipe::new("corundum", cat().data_version);
    for (n, a) in names.iter().zip(amounts) {
        recipe.set_amount(n, a);
    }
    // The linear model is the pre-budget spectrum; the budgeted (merged) tensor differs by
    // the merge dE00 that `resolve` reports and the solver's final re-score absorbs.
    let t =
        crate::optics::chromophore::resolve::resolve_unbudgeted(&recipe, cat()).expect("resolves");
    let exact = body_colors(&t, 5.0, Illuminant::D65).unpolarised.lab;
    let de_model = ctx.metrics(&r).0;
    let de_exact = delta_e_2000(lab_target, exact);
    assert!(
        (de_model - de_exact).abs() < 0.01,
        "linear model {de_model} vs resolve {de_exact}"
    );
}

#[test]
fn linear_model_scales_summed_amounts_down_like_resolve() {
    // Andalusite V3+ / Cr3+ bounds V + Cr together at 0.5 wt% V2O3.
    let cancel = AtomicBool::new(false);
    let lab_target = [60.0, 10.0, -10.0];
    let ctx = Ctx::new(&cancel, lab_target, None, 1.0, 5.0);
    let host = cat().host("andalusite").expect("andalusite");
    let names = ["Cr", "V"].map(String::from);
    let ids: Vec<&String> = names.iter().collect();

    let req = SolveRequest::new("andalusite", lab_target, 5.0);
    let search = Search::new(cat(), host, &req, &ctx);
    let mut model = search.build_model(&ids, &[]);
    assert_eq!(model.sum_caps.len(), 1, "one multi-element chromophore");
    let over = model.eval(&ctx, &[0.4, 0.4]).expect("eval");
    assert!(
        model.c_capped.iter().all(|c| (c - 0.25).abs() < 1e-9),
        "{:?}",
        model.c_capped
    );
    let at_cap = model.eval(&ctx, &[0.25, 0.25]).expect("eval");
    assert!(over.iter().zip(&at_cap).all(|(a, b)| (a - b).abs() < 1e-6));

    // A locked partner uses up part of the cap: V locked at 0.3 leaves 0.2 for Cr.
    let locked = [("V".to_string(), 0.3)];
    let req = SolveRequest {
        locked: &locked,
        ..SolveRequest::new("andalusite", lab_target, 5.0)
    };
    let search = Search::new(cat(), host, &req, &ctx);
    let cr = [names[0].clone()];
    let mut model = search.build_model(&[&cr[0]], &[]);
    model.eval(&ctx, &[0.4]).expect("eval");
    assert!(
        (model.c_capped[0] - 0.2).abs() < 1e-9,
        "{:?}",
        model.c_capped
    );
}

#[test]
fn cr_only_target_selects_exactly_cr() {
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    r.set_amount("Cr", 0.3);
    let res = solve_physics(cat(), "corundum", forward(&r), None, 5.0, &[]).expect("valid recipe");
    assert!(res.reachable, "dE {}", res.delta_e);
    let ids: Vec<&str> = res.recipe.entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["Cr"]);
    assert!(!res.capped);
}

#[test]
fn solve_is_deterministic_and_cancellable() {
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    r.set_amount("Cr", 0.1);
    r.set_amount("V", 300.0);
    let lab = forward(&r);
    let a = solve_physics(cat(), "corundum", lab, None, 5.0, &[]).expect("valid recipe");
    let b = solve_physics(cat(), "corundum", lab, None, 5.0, &[]).expect("valid recipe");
    assert_eq!(a, b);

    let flag = AtomicBool::new(true);
    let req = SolveRequest::new("corundum", lab, 5.0);
    assert_eq!(
        solve_physics_with(cat(), &req, &flag),
        Err(PhysicsSolveError::Cancelled)
    );
}

#[test]
fn locks_are_kept_exactly() {
    let lab = [45.0, 40.0, 20.0];
    let locked = [("Cr".to_string(), 0.05)];
    let res = solve_physics(cat(), "corundum", lab, None, 5.0, &locked).expect("valid recipe");
    assert!((res.recipe.amount("Cr") - 0.05).abs() < 1e-12);
}

#[test]
fn colorless_target_returns_the_empty_recipe() {
    let res =
        solve_physics(cat(), "corundum", [100.0, 0.0, 0.0], None, 5.0, &[]).expect("valid recipe");
    assert!(res.reachable);
    assert_eq!(res.recipe.entries.len(), 0, "no entries");
    assert_eq!(res.evals, 1);
}

#[test]
fn garnet_end_members_are_found_and_constrained() {
    let mut r = ColorRecipe::new("garnet_pyralspite", cat().data_version);
    r.set_amount("almandine", 0.4);
    let res = solve_physics(cat(), "garnet_pyralspite", forward(&r), None, 5.0, &[])
        .expect("valid recipe");
    assert!(res.reachable, "dE {}", res.delta_e);
    let sum: f64 = res.recipe.entries.iter().map(|e| e.amount).sum();
    assert!(sum <= 1.0 + 1e-9, "end-member sum {sum}");
}

/// The growth chemistry of a new corundum recipe set to Flux: the Fermi level follows the
/// dopants.
pub(super) fn following_the_dopants() -> FermiInput {
    FermiInput {
        mode: FermiMode::FromDopants,
        atmosphere: fermi::Atmosphere::Neutral,
        growth: fermi::Growth::Flux,
    }
}

#[test]
fn every_search_has_an_evaluation_budget_of_its_own() {
    // The rounds of a growth-chemistry solve share one context. A search that starts after an
    // earlier one has spent a whole budget must still search, not return the locks alone.
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    r.set_amount("Cr", 0.3);
    let lab = forward(&r);
    let cancel = AtomicBool::new(false);
    let req = SolveRequest::new("corundum", lab, 5.0);
    let ctx = Ctx::new(&cancel, lab, None, 1.0, 5.0);
    ctx.evals.set(MAX_EVALS);
    let host = cat().host("corundum").expect("corundum");
    let res = Search::new(cat(), host, &req, &ctx)
        .run()
        .expect("not cancelled");
    assert!(res.reachable && !res.capped, "dE {}", res.delta_e);
    let ids: Vec<&str> = res.recipe.entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["Cr"]);
    assert!(res.evals > MAX_EVALS, "the count goes on: {}", res.evals);
}

#[test]
fn the_budget_of_a_search_is_the_one_the_request_asks_for() {
    // A color no corundum recipe reaches makes every stage run, so the budget decides where
    // the search ends.
    let hard = [60.0, -70.0, 70.0];
    let never = AtomicBool::new(false);
    let small = SolveRequest {
        max_evals: 1_500,
        ..SolveRequest::new("corundum", hard, 5.0)
    };
    let cut = solve_physics_with(cat(), &small, &never).expect("not cancelled");
    assert!(cut.capped, "{} evaluations", cut.evals);
    assert!(cut.evals <= 1_500, "{} evaluations", cut.evals);
    let open = SolveRequest {
        max_evals: usize::MAX,
        ..SolveRequest::new("corundum", hard, 5.0)
    };
    let whole = solve_physics_with(cat(), &open, &never).expect("not cancelled");
    assert!(!whole.capped, "{} evaluations", whole.evals);
    assert!(whole.evals > cut.evals, "{} vs {}", whole.evals, cut.evals);
    // The usual budget is enough for the five elements of the fixed split.
    let usual = solve_physics(cat(), "corundum", hard, None, 5.0, &[]).expect("valid recipe");
    assert_eq!(usual.evals, whole.evals);
}

#[test]
fn the_lazy_subsets_come_in_the_same_order() {
    for (n, size) in [(1, 1), (4, 2), (5, 3), (6, 4), (8, 8), (9, 5), (3, 4)] {
        let lazy: Vec<Vec<usize>> = Combinations::new(n, size).collect();
        assert_eq!(lazy, subsets(n, size), "{size} of {n}");
    }
    assert_eq!(Combinations::new(11, 4).count(), binomial(11, 4));
}

#[test]
fn the_small_system_solver_takes_more_than_three_unknowns() {
    // A symmetric, diagonally dominant 5 x 5 system with a known answer.
    let n = 5;
    let x = [1.0, -2.0, 0.5, 3.0, -1.5];
    let mut a = [[0.0; LM_DIM]; LM_DIM];
    let mut b = [0.0; LM_DIM];
    for (i, row) in a.iter_mut().enumerate().take(n) {
        for (j, cell) in row.iter_mut().enumerate().take(n) {
            *cell = if i == j {
                4.0 + i as f64
            } else {
                1.0 / (1.0 + (i + j) as f64)
            };
        }
    }
    for i in 0..n {
        b[i] = (0..n).map(|j| a[i][j] * x[j]).sum();
    }
    let got = solve_small(n, &a, b).expect("not singular");
    for i in 0..n {
        assert!((got[i] - x[i]).abs() < 1e-12, "{i}: {} vs {}", got[i], x[i]);
    }
}

#[test]
fn a_candidate_of_eight_items_is_searched_and_refined() {
    // The deepest stage: a grid of 3^8 points and the refinement in eight dimensions.
    let cancel = AtomicBool::new(false);
    let lab_target = [45.0, 30.0, -40.0];
    let fixed = FermiInput {
        mode: FermiMode::Fixed { ef_ev: 4.0 },
        ..following_the_dopants()
    };
    let req = SolveRequest {
        fermi: Some(fixed),
        ..SolveRequest::new("corundum", lab_target, 5.0)
    };
    let ctx = Ctx::new(&cancel, lab_target, None, 1.0, 5.0);
    let host = cat().host("corundum").expect("corundum");
    let search = Search::new(cat(), host, &req, &ctx);
    let names = ["Co", "Cr", "Cu", "Fe", "Mn", "Ni", "Ti", "V"].map(String::from);
    let ids: Vec<&String> = names.iter().collect();
    let found = search.optimise(&ids, &[]).expect("not cancelled");
    assert_eq!(found.ids.len(), MAX_DEEP_SUBSET);
    assert_eq!(found.counted, MAX_DEEP_SUBSET);
    assert!(found.metric.is_finite() && found.cost.is_finite());
    assert!(ctx.evals() > 6_561, "the whole grid: {}", ctx.evals());
    assert!(
        ctx.evals() <= candidate_bound(MAX_DEEP_SUBSET),
        "{} evaluations",
        ctx.evals()
    );
}

#[test]
fn a_request_can_ask_for_fewer_or_more_items_a_recipe() {
    // A color no corundum recipe reaches makes every stage the request allows run.
    let hard = [60.0, -70.0, 70.0];
    let never = AtomicBool::new(false);
    let usual = solve_physics(cat(), "corundum", hard, None, 5.0, &[]).expect("valid recipe");
    assert!(!usual.capped && !usual.reachable, "dE {}", usual.delta_e);
    let solve = |max_items: usize| {
        let req = SolveRequest {
            max_items,
            max_evals: usize::MAX,
            ..SolveRequest::new("corundum", hard, 5.0)
        };
        solve_physics_with(cat(), &req, &never).expect("not cancelled")
    };
    // One item: the first stage alone.
    let single = solve(1);
    assert!(
        single.recipe.entries.len() <= 1,
        "{:?}",
        single.recipe.entries
    );
    assert!(single.evals < usual.evals);
    // The usual three, asked for by number, are the usual search.
    assert_eq!(solve(MAX_SUBSET).evals, usual.evals);
    // Eight: the same three stages first, then every subset of four and more.
    let deep = solve(MAX_DEEP_SUBSET);
    assert!(!deep.capped);
    let n = cat().fixed_split_elements("corundum").len();
    let more: usize = (MAX_SUBSET + 1..=MAX_DEEP_SUBSET.min(n))
        .map(|size| binomial(n, size) * candidate_bound(size))
        .sum();
    assert!(
        deep.evals > usual.evals,
        "{} vs {}",
        deep.evals,
        usual.evals
    );
    assert!(
        deep.evals <= usual.evals + more + finalise_reserve(MAX_DEEP_SUBSET),
        "{} evaluations, {} of them in the first three stages",
        deep.evals,
        usual.evals
    );
    // A request beyond the limit is the limit, and one for nothing is one item.
    assert_eq!(solve(100).evals, deep.evals);
    assert_eq!(solve(0).evals, single.evals);
}

#[test]
fn a_pick_out_of_reach_keeps_its_dopants_with_growth_chemistry() {
    // A saturated purple over 15 mm, which corundum does not reach: every stage runs, so the
    // first round of the alternating solve spends its whole budget. A later round that finds
    // that budget spent returns the pure host, so the last round must not be the answer.
    let target = crate::color::body_color::srgb_to_lab([106.0, 27.0, 154.0].map(|c| c / 255.0));
    let never = AtomicBool::new(false);
    let req = SolveRequest {
        fermi: Some(following_the_dopants()),
        ..SolveRequest::new("corundum", target, 15.0)
    };
    let res = solve_physics_with(cat(), &req, &never).expect("not cancelled");
    let mut pure = ColorRecipe::new("corundum", cat().data_version);
    pure.reference_path_mm = 15.0;
    pure.fermi = Some(following_the_dopants());
    let pure_de = delta_e_2000(target, forward(&pure));
    assert!(
        !res.recipe.entries.is_empty(),
        "the pure host, dE {}",
        res.delta_e
    );
    assert!(
        res.delta_e + 5.0 < pure_de,
        "dE {} against the pure host's {pure_de}",
        res.delta_e
    );
    // The answer is the color the recipe renders with the Fermi level following its dopants.
    assert_eq!(res.recipe.fermi, Some(following_the_dopants()));
    let rendered = delta_e_2000(target, forward(&res.recipe));
    assert!(
        (rendered - res.delta_e).abs() < 1e-6,
        "{rendered} vs {}",
        res.delta_e
    );
    // Every round has a budget, and so has the search with a co-dopant after them.
    assert!(
        res.evals <= (FERMI_ROUNDS + 1) * MAX_EVALS,
        "{} evaluations",
        res.evals
    );
}

#[test]
fn a_watched_solve_reports_its_stages_and_changes_nothing() {
    // A color no corundum recipe reaches: every stage runs.
    let hard = [60.0, -70.0, 70.0];
    let never = AtomicBool::new(false);
    let unwatched = solve_physics(cat(), "corundum", hard, None, 5.0, &[]).expect("valid recipe");
    let progress = SolveProgress::new();
    assert_eq!(progress.snapshot().search, 0);
    assert_eq!(progress.snapshot().closest_delta_e, None);
    assert!(!progress.stop_requested());
    let req = SolveRequest {
        progress: Some(&progress),
        ..SolveRequest::new("corundum", hard, 5.0)
    };
    let watched = solve_physics_with(cat(), &req, &never).expect("not cancelled");
    assert_eq!(watched, unwatched);
    let seen = progress.snapshot();
    assert_eq!(seen.search, 1);
    assert!(!seen.with_co_dopant);
    assert_eq!(seen.stage_items, MAX_SUBSET);
    assert!(seen.stage_total >= 1, "{seen:?}");
    assert_eq!(seen.stage_done, seen.stage_total);
    assert!(seen.evals > 0 && seen.evals <= watched.evals, "{seen:?}");
    let closest = seen.closest_delta_e.expect("a search ran");
    assert!(closest.is_finite() && closest > 0.0, "{closest}");
    assert_eq!(binomial(5, 3), 10);
    assert_eq!(binomial(11, 0), 1);
    assert_eq!(binomial(3, 4), 0);
}

#[test]
fn a_stopped_solve_answers_with_the_closest_recipe_so_far() {
    let hard = [60.0, -70.0, 70.0];
    let never = AtomicBool::new(false);
    let progress = SolveProgress::new();
    progress.stop();
    assert!(progress.stop_requested());
    // Stopped before its first candidate, the search holds the pure host and says that it
    // was cut short. That is an answer, not a cancellation.
    let req = SolveRequest {
        progress: Some(&progress),
        ..SolveRequest::new("corundum", hard, 5.0)
    };
    let res = solve_physics_with(cat(), &req, &never).expect("stopped, not cancelled");
    assert!(res.capped);
    assert!(res.recipe.entries.is_empty(), "{:?}", res.recipe.entries);
    assert_eq!(progress.snapshot().stage_done, 0);
    // With growth chemistry the first round ends the solve: no further round, and no search
    // with a co-dopant.
    let growing = SolveRequest {
        fermi: Some(following_the_dopants()),
        ..req
    };
    let res = solve_physics_with(cat(), &growing, &never).expect("stopped, not cancelled");
    assert!(res.capped);
    assert!(res.recipe.entries.is_empty(), "{:?}", res.recipe.entries);
    let seen = progress.snapshot();
    assert_eq!(seen.search, 2, "one search for each solve");
    assert!(!seen.with_co_dopant);
}

#[test]
fn physics_reports_invalid_requests_without_a_color() {
    let never = AtomicBool::new(false);
    let unknown = SolveRequest::new("not-a-host", [50.0, 0.0, 0.0], 5.0);
    assert_eq!(
        solve_physics_with(cat(), &unknown, &never),
        Err(PhysicsSolveError::UnknownHost)
    );
    let nonfinite = SolveRequest::new("corundum", [50.0, f64::NAN, 0.0], 5.0);
    assert_eq!(
        solve_physics_with(cat(), &nonfinite, &never),
        Err(PhysicsSolveError::NonFiniteInput)
    );
}
