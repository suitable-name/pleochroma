use super::edit::UndoStep;
use super::*;
use crate::gui::background::Lost;
use pleochroma::{
    color::body_color::{Illuminant, body_colors},
    optics::chromophore::{
        HostData, PhysicsSolveError, ProgressSnapshot,
        fermi::{Atmosphere, Growth},
    },
};
use std::sync::atomic::Ordering;

fn cat() -> &'static ChromophoreCatalogue {
    ChromophoreCatalogue::global()
}

fn ruby_state() -> PhysicsState {
    let mut s = PhysicsState::open("", [0.0; 3], "Ruby", 0.0, cat(), 0);
    s.set_mode(true, None, cat());
    let host = s.host_id.clone();
    assert!(s.select_host(&host, cat()));
    let _ = s.take_prefill();
    s
}

/// Changes the recipe behind the editing rules and resolves it.
fn force(s: &mut PhysicsState, change: impl FnOnce(&mut ColorRecipe)) {
    let recipe = s.mode.last_recipe.as_mut().expect("a recipe");
    change(recipe);
    refresh(recipe, cat()).expect("the changed recipe resolves");
}

/// A physics state whose first fit failed: it has no recipe.
fn state_without_recipe() -> PhysicsState {
    let mut s = PhysicsState::open("", [0.2, 1.0, 2.0], "Ruby", 0.0, cat(), 0);
    let job = s.set_mode(true, None, cat()).expect("initial fit");
    assert!(s.finish_solve(
        job.generation,
        Err(PhysicsSolveError::UnknownHost.into()),
        cat()
    ));
    assert!(s.recipe().is_none());
    s
}

/// The solve of `host_id` for `target_lab` on the calling thread, uncancellable and with the
/// solver's own defaults (the library offers no blocking solve of its own).
fn solve_now(
    host_id: &str,
    target_lab: [f64; 3],
    reference_path_mm: f32,
) -> pleochroma::optics::chromophore::SolveResult {
    use pleochroma::optics::chromophore::{SolveRequest, solve_physics_with};
    let request = SolveRequest::new(host_id, target_lab, reference_path_mm);
    let never = std::sync::atomic::AtomicBool::new(false);
    solve_physics_with(cat(), &request, &never).expect("a flag nobody sets cannot cancel")
}

/// A host with several colored end members (the pyrope/almandine/spessartine garnet host):
/// the catalogue's own data pick it, no id is named.
fn garnet_host() -> &'static HostData {
    cat()
        .hosts
        .iter()
        .find(|h| {
            let selectable = cat().selectable_elements(&h.id);
            h.end_members
                .iter()
                .filter(|m| !m.colorless && selectable.contains(&m.id))
                .count()
                >= 2
        })
        .expect("the catalog has an end-member host with several colored end members")
}

mod recipe;

/// The sum of the share units of the state's recipe.
fn share_total(s: &PhysicsState) -> f64 {
    let host = cat().host(&s.host_id).expect("host");
    share_units(host, s.recipe().expect("recipe"))
        .iter()
        .map(|(_, u)| u)
        .sum()
}

/// The recipe's amount of `id` in the item's own unit.
fn amount_of(s: &PhysicsState, id: &str) -> f64 {
    s.recipe().expect("recipe").amount(id)
}

mod shares;

/// A physics state on the catalogue host `host_id`, opened the way the editor opens one.
fn state_for(host_id: &str) -> PhysicsState {
    let mut s = PhysicsState::open("", [0.0; 3], "x", 0.0, cat(), 0);
    s.set_mode(true, None, cat());
    s.solving = false;
    assert!(s.select_host(host_id, cat()), "{host_id} is a catalog host");
    s
}

mod ranges;

/// A stored physics material: a ruby recipe with its stored bands and a fantasy color of its own.
fn stored_physics_mode(fantasy_rgb: [f32; 3]) -> ColorMode {
    let mut recipe = ColorRecipe::new("corundum", cat().data_version);
    recipe.set_amount("Cr", 0.3);
    refresh(&mut recipe, cat()).expect("the ruby resolves");
    ColorMode::physics(recipe, fantasy_rgb)
}

mod color_mode;

mod path;

mod pattern_color;

mod growth_tests;

mod solve_failures;
mod solving;

/// Each shown row carries the texts [`item_sources`] writes for its id.
fn assert_rows_carry_their_sources(view: &PhysicsView, host_id: &str) {
    let host = cat().host(host_id).expect("host");
    assert_eq!(view.banner, host_banner(host));
    for row in &view.rows {
        assert_eq!(
            (row.confidence.clone(), row.sources.clone()),
            item_sources(host, &row.id),
            "{}",
            row.id
        );
    }
}

#[test]
fn the_sources_of_an_element_are_written_once_per_host() {
    let mut s = ruby_state();
    assert!(s.add_item("Cr", cat()));
    assert!(s.add_item("Fe", cat()));
    for i in 0..32 {
        s.set_strength(0.01f64.mul_add(f64::from(i), 0.5), cat());
        assert_rows_carry_their_sources(&s.view(cat()), "corundum");
    }
    assert_eq!(s.profile_counts().3, 2);

    assert!(s.select_host("garnet_pyralspite", cat()));
    assert!(s.add_item("almandine", cat()));
    for _ in 0..2 {
        let view = s.view(cat());
        assert_eq!(view.rows.len(), 1);
        assert_eq!(view.rows[0].id, "almandine");
        assert_rows_carry_their_sources(&view, "garnet_pyralspite");
    }
    assert_eq!(s.profile_counts().3, 3);
}

/// The confidence shown in the chromium row of `view`.
fn chromium_confidence(view: &PhysicsView) -> String {
    let row = view.rows.iter().find(|row| row.id == "Cr");
    row.expect("a chromium row").confidence.clone()
}

#[test]
fn other_color_data_are_never_answered_from_the_cache() {
    let mut s = ruby_state();
    assert!(s.add_item("Cr", cat()));
    let first = chromium_confidence(&s.view(cat()));

    let mut own = cat().clone();
    let corundum = own
        .hosts
        .iter_mut()
        .find(|h| h.id == "corundum")
        .expect("corundum");
    for c in &mut corundum.chromophores {
        if drivers(c).iter().any(|d| d == "Cr") {
            c.confidence = "estimate".to_string();
        }
    }
    assert_eq!(chromium_confidence(&s.view(&own)), "estimate");
    assert_eq!(chromium_confidence(&s.view(cat())), first);
    assert_eq!(s.profile_counts().3, 1);
}

#[test]
fn repeated_physics_views_reuse_one_encoding_and_one_neutrality_solve_per_recipe() {
    const VIEWS: usize = 32;
    let mut state = ruby_state();
    assert!(state.add_item("Cr", cat()));
    for _ in 0..VIEWS {
        assert_eq!(state.view(cat()).mode_error, None);
    }
    let first = state.profile_counts();
    assert_eq!(first, (1, 1, 1, 1));
    state.set_strength(0.75, cat());
    for _ in 0..VIEWS {
        assert_eq!(state.view(cat()).mode_error, None);
    }
    let second = state.profile_counts();
    assert_eq!(second, (2, 2, 2, 1));
    let mut uncached = ruby_state();
    assert!(uncached.add_item("Cr", cat()));
    for index in 0..VIEWS * 2 {
        if index == VIEWS {
            uncached.set_strength(0.75, cat());
        }
        uncached.clear_cached_view_payloads();
        assert_eq!(uncached.view(cat()).mode_error, None);
    }
    let baseline = uncached.profile_counts();
    assert_eq!(baseline, (VIEWS * 2, VIEWS * 2, VIEWS * 2, VIEWS * 2));
}
