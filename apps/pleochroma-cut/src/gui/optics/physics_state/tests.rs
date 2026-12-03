use super::*;

fn cat() -> &'static ChromophoreCatalogue {
    ChromophoreCatalogue::global()
}

fn ruby_state() -> PhysicsState {
    let mut s = PhysicsState::open("", [0.0; 3], "Ruby", 0.0, cat(), 0);
    s.set_mode(true, None, cat());
    // The initial-solve job is not run in these tests; clear the in-flight flag.
    s.solving = false;
    s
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

#[test]
fn log_slider_maps_bounds_and_round_trips() {
    for max in [0.5, 1.0, 2000.0] {
        assert_eq!(pos_to_amount(0.0, max), 0.0);
        assert!((pos_to_amount(1.0, max) - max).abs() < 1e-9 * max);
        assert_eq!(amount_to_pos(0.0, max), 0.0);
        assert!((amount_to_pos(max, max) - 1.0).abs() < 1e-12);
        let mut last = 0.0;
        for i in 1..=20 {
            let pos = f64::from(i) / 20.0;
            let amount = pos_to_amount(pos, max);
            assert!(amount > last, "monotonic");
            assert!((amount_to_pos(amount, max) - pos).abs() < 1e-9);
            last = amount;
        }
    }
    // Hostile input never escapes the range.
    assert_eq!(pos_to_amount(f64::NAN, 1.0), 0.0);
    assert!(pos_to_amount(7.0, 1.0) <= 1.0);
}

#[test]
fn the_host_list_comes_from_the_catalogue() {
    let s = ruby_state();
    let view = s.view(cat());
    let names: Vec<&str> = cat().hosts.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(
        view.host_names
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        names
    );
    assert_eq!(cat().hosts[view.host_index].id, s.host_id);
    assert_eq!(
        s.host_id,
        cat().host_for_material("Ruby").expect("ruby host").id
    );
}

#[test]
fn opening_resets_all_physics_state() {
    let mut s = ruby_state();
    assert!(s.add_item(&cat().selectable_elements(&s.host_id)[0].clone(), cat()));
    s.toggle_lock("x");
    let job = s.pick([200, 20, 30]);
    let again = PhysicsState::open("", [0.0; 3], "Ruby", 0.0, cat(), s.generation);
    assert!(again.generation > job.generation);
    assert!(again.locked.is_empty());
    assert!(again.target.is_none());
    assert!(!again.history.can_undo());
    assert!(!again.solving);
    assert!(!again.is_dirty());
    assert!(!again.is_physics());
}

#[test]
fn adding_an_element_is_undoable_and_restores_exactly() {
    let mut s = ruby_state();
    let before = s.recipe().cloned();
    let id = cat().selectable_elements(&s.host_id)[0].clone();
    assert!(s.add_item(&id, cat()));
    assert!(s.recipe().unwrap().amount(&id) > 0.0);
    assert!(s.undo());
    assert_eq!(s.recipe().cloned(), before);
    assert!(s.redo());
    assert!(s.recipe().unwrap().amount(&id) > 0.0);
}

#[test]
fn a_slider_drag_is_one_undo_step_committed_on_release() {
    let mut s = ruby_state();
    let id = cat().selectable_elements(&s.host_id)[0].clone();
    assert!(s.add_item(&id, cat()));
    let before_drag = s.recipe().cloned().unwrap();
    for pos in [0.2, 0.4, 0.6, 0.8] {
        s.set_amount_pos(&id, pos, cat());
    }
    assert!(s.history.can_undo());
    s.release();
    assert!(s.undo());
    assert_eq!(
        s.recipe().cloned().unwrap(),
        before_drag,
        "one step back undoes the whole drag"
    );
    // Undoing again goes back before the add, not into the middle of the drag.
    assert!(s.undo());
    assert_eq!(
        s.recipe().unwrap().entries.len(),
        0,
        "back before the first add"
    );
}

#[test]
fn the_undo_stack_holds_fifty_entries() {
    let mut s = ruby_state();
    let id = cat().selectable_elements(&s.host_id)[0].clone();
    for i in 0..60 {
        if i % 2 == 0 {
            s.add_item(&id, cat());
        } else {
            s.remove_item(&id, cat());
        }
    }
    let mut steps = 0;
    while s.undo() {
        steps += 1;
    }
    assert_eq!(steps, RecipeHistory::CAPACITY);
}

#[test]
fn recipe_edits_make_the_dialog_dirty_and_undo_cleans_it() {
    let mut s = PhysicsState::open("", [0.0; 3], "Ruby", 0.0, cat(), 0);
    assert!(!s.is_dirty());
    s.set_mode(true, None, cat());
    assert!(s.is_dirty(), "switching to physics is a change");
    s.set_mode(false, None, cat());
    assert!(
        !s.is_dirty(),
        "a pristine blank recipe on a fantasy material is no change"
    );
    s.set_mode(true, None, cat());
    s.solving = false;
    let id = cat().selectable_elements(&s.host_id)[0].clone();
    s.add_item(&id, cat());
    s.set_mode(false, None, cat());
    assert!(
        s.is_dirty(),
        "an edited recipe keeps the dialog dirty even in fantasy mode"
    );
    s.set_mode(true, None, cat());
    assert!(s.undo());
    s.set_mode(false, None, cat());
    assert!(!s.is_dirty());
}

#[test]
fn switching_to_physics_solves_the_current_fantasy_color() {
    let fantasy = [0.2, 2.8, 2.4];
    let mut s = PhysicsState::open("", fantasy, "Ruby", 0.0, cat(), 0);
    let job = s
        .set_mode(true, None, cat())
        .expect("a first switch solves");
    assert_eq!(s.solving_kind, Some(SolveKind::InitialFromFantasy));
    assert_eq!(
        job.target_lab,
        ColorMode::fantasy(fantasy).fantasy_target_lab()
    );
    assert_eq!(job.host, s.host_id);
    assert!(s.solving);
    // A second switch keeps the recipe and does not solve again.
    s.solving = false;
    s.set_mode(false, None, cat());
    assert!(s.set_mode(true, None, cat()).is_none());
}

#[test]
fn saving_in_fantasy_mode_keeps_the_recipe() {
    let mut s = ruby_state();
    let id = cat().selectable_elements(&s.host_id)[0].clone();
    s.add_item(&id, cat());
    s.set_mode(false, Some([0.1, 0.2, 0.3]), cat());
    let json = s.mode_json();
    let mode = ColorMode::from_json(&json).expect("both payloads are saved");
    assert_eq!(mode.active, ActiveColor::Fantasy);
    assert_eq!(mode.fantasy_rgb, [0.1, 0.2, 0.3]);
    assert!(
        mode.last_recipe
            .as_ref()
            .is_some_and(|r| r.amount(&id) > 0.0)
    );
    // Reopening from that JSON restores the parked recipe.
    let reopened = PhysicsState::open(&json, [0.0; 3], "x", 0.0, cat(), 0);
    assert_eq!(reopened.mode, mode);
    assert!(!reopened.is_dirty());
}

#[test]
fn a_plain_fantasy_material_saves_no_recipe() {
    let s = PhysicsState::open("", [0.4, 0.4, 0.4], "x", 0.0, cat(), 0);
    assert_eq!(s.mode_json(), "");
}

#[test]
fn only_the_latest_generation_writes_back() {
    let mut s = ruby_state();
    let first = s.pick([200, 20, 30]);
    let second = s.pick([20, 20, 200]);
    assert!(
        first.cancel.load(Ordering::SeqCst),
        "the older job is cancelled"
    );
    assert!(!second.cancel.load(Ordering::SeqCst));
    let stale = pleochroma_cut_core::material::color::solve_blocking(
        cat(),
        &s.host_id,
        first.target_lab,
        first.reference_path_mm,
        &[],
    );
    assert!(
        !s.finish_solve(first.generation, stale.clone(), cat()),
        "stale result dropped"
    );
    assert!(s.solving, "the newer job is still pending");
    let depth_before = s.history.can_undo();
    assert!(s.finish_solve(second.generation, stale, cat()));
    assert!(!s.solving);
    assert!(
        s.history.can_undo(),
        "a solver write is pushed on the undo stack (was {depth_before})"
    );
}

#[test]
fn locked_entries_travel_with_the_solve_job() {
    let mut s = ruby_state();
    let id = cat().selectable_elements(&s.host_id)[0].clone();
    s.add_item(&id, cat());
    s.toggle_lock(&id);
    let job = s.pick([200, 20, 30]);
    assert_eq!(job.locked.len(), 1);
    assert_eq!(job.locked[0].0, id);
}

#[test]
fn banner_appears_only_for_hosts_with_non_verified_coefficients() {
    for host in &cat().hosts {
        let weak = host
            .chromophores
            .iter()
            .filter(|c| c.is_offered())
            .any(|c| !matches!(c.confidence.as_str(), "verified" | "measured"));
        assert_eq!(host_banner(host).is_some(), weak, "{}", host.id);
    }
}

#[test]
fn treatments_are_only_those_valid_for_the_present_elements() {
    for host in &cat().hosts {
        if host.treatments.is_empty() {
            continue;
        }
        let none = cat().selectable_treatments(&host.id, &[]);
        assert!(none.iter().all(|t| t.requires.is_empty()), "{}", host.id);
        let all: Vec<String> = cat().selectable_elements(&host.id);
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        let every = cat().selectable_treatments(&host.id, &refs);
        assert!(every.len() >= none.len());
    }
}

#[test]
fn end_members_count_down_the_budget_and_grey_out_with_a_reason() {
    let host = garnet_host();
    let mut s = PhysicsState::open("", [0.0; 3], "x", 0.0, cat(), 0);
    s.set_mode(true, None, cat());
    s.solving = false;
    assert!(s.select_host(&host.id, cat()));
    let ems: Vec<String> = host
        .end_members
        .iter()
        .filter(|m| !m.colorless)
        .map(|m| m.id.clone())
        .filter(|id| cat().selectable_elements(&host.id).contains(id))
        .collect();
    assert!(
        ems.len() >= 2,
        "a garnet-style host offers several end members"
    );
    let (first, rest) = ems.split_first().expect("non-empty");
    // The first end member takes the whole budget.
    s.recipe_mut(cat()).set_amount(first, 1.0);
    refresh(s.recipe_mut(cat()), cat());
    let view = s.view(cat());
    let opt = view
        .add_options
        .iter()
        .find(|o| &o.id == rest.first().expect("a second end member"))
        .expect("listed");
    assert!(!opt.enabled, "no room left");
    assert!(opt.reason.contains("100"), "{}", opt.reason);
    assert!(!s.add_item(&opt.id, cat()));
}

#[test]
fn a_garnet_mix_prefills_interpolated_ri_and_sg() {
    let host = garnet_host();
    let mut s = PhysicsState::open("", [0.0; 3], "x", 0.0, cat(), 0);
    s.set_mode(true, None, cat());
    s.solving = false;
    s.select_host(&host.id, cat());
    let pure = s.take_prefill().expect("host choice prefills");
    let em = host
        .end_members
        .iter()
        .find(|m| !m.colorless && cat().selectable_elements(&host.id).contains(&m.id))
        .expect("colored end member");
    assert!(s.add_item(&em.id, cat()));
    s.set_amount_pos(&em.id, 1.0, cat());
    let mix = s.take_prefill().expect("an end-member change re-prefills");
    let expected = pleochroma::optics::chromophore::garnet_optics(&[(em.id.as_str(), 1.0)]);
    assert!((f64::from(mix.ri) - expected.0).abs() < 1e-3);
    assert!((f64::from(mix.specific_gravity) - expected.1).abs() < 1e-3);
    assert!(
        (mix.ri - pure.ri).abs() > 1e-4
            || (mix.specific_gravity - pure.specific_gravity).abs() > 1e-4
    );
}

#[test]
fn the_reference_path_defaults_to_one_and_a_half_girdles() {
    assert!((default_reference_path_mm(6.0) - 9.0).abs() < 1e-6);
    assert!((default_reference_path_mm(0.0) - DEFAULT_PATH_MM).abs() < 1e-6);
    let s = PhysicsState::open("", [0.0; 3], "Ruby", 6.0, cat(), 0);
    assert!((s.reference_path_mm() - 9.0).abs() < 1e-6);
    assert!(s.view(cat()).path_hint.contains("equivalent path"));
    let mut s = ruby_state();
    s.set_path(12.0, cat());
    assert!((s.reference_path_mm() - 12.0).abs() < 1e-6);
}

#[test]
fn swatches_come_from_the_stored_resolved_bands() {
    // A recipe whose entries say "nothing" but whose stored bands are a ruby's: rendering uses
    // the stored bands, never a silent re-resolve.
    let mut ruby = ColorRecipe::new("corundum", cat().data_version);
    ruby.set_amount("Cr", 0.3);
    refresh(&mut ruby, cat());
    let mut stored = ColorRecipe::new("corundum", cat().data_version);
    stored.resolved_bands = ruby.resolved_bands.clone();
    let json = ColorMode::physics(stored, [0.0; 3])
        .try_to_json()
        .expect("serialises");
    let s = PhysicsState::open(&json, [0.0; 3], "x", 0.0, cat(), 0);
    let swatch = s.view(cat()).d65.expect("swatches").unpol;
    let tensor = ruby.resolved_bands.to_tensor();
    let expected = body_colors(&tensor, f64::from(ruby.reference_path_mm), Illuminant::D65)
        .unpolarised
        .srgb;
    assert_eq!(swatch, expected, "the stored bands are what is shown");
    assert_ne!(
        swatch,
        [255, 255, 255],
        "a re-resolve of the empty entries would be colorless"
    );
}

#[test]
fn an_older_data_version_shows_the_badge_and_updating_is_explicit() {
    let mut recipe = ColorRecipe::new("corundum", cat().data_version.saturating_sub(1));
    recipe.set_amount("Cr", 0.3);
    refresh(&mut recipe, cat());
    recipe.data_version = cat().data_version.saturating_sub(1);
    let before = recipe.resolved_bands.clone();
    let json = ColorMode::physics(recipe, [0.0; 3])
        .try_to_json()
        .expect("serialises");
    let mut s = PhysicsState::open(&json, [0.0; 3], "x", 0.0, cat(), 0);
    let view = s.view(cat());
    assert!(view.data_updated);
    assert_eq!(
        s.recipe().unwrap().resolved_bands,
        before,
        "opening never re-resolves"
    );
    s.update_data(cat());
    assert!(!s.view(cat()).data_updated);
    assert!(s.undo(), "the update is undoable");
}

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

#[test]
fn fractions_keep_their_sum_when_one_is_dragged() {
    let mut s = ruby_state();
    // Three elements with room above their typical amounts. The first three of the host's list
    // are no such choice any more: Be holds 50 ppma at most (the next test).
    for id in ["Cr", "Fe", "V"] {
        assert!(s.add_item(id, cat()), "{id}");
    }
    let before = share_total(&s);
    s.set_fraction("Cr", 0.7, cat());
    let view = s.view(cat());
    let total: f64 = view.rows.iter().map(|r| r.fraction).sum();
    assert!((total - 1.0).abs() < 1e-6, "{total}");
    let row = view.rows.iter().find(|r| r.id == "Cr").expect("row");
    assert!((row.fraction - 0.7).abs() < 0.02, "{}", row.fraction);
    // The others filled the rest: the total amount did not move.
    let after = share_total(&s);
    assert!((after / before - 1.0).abs() < 1e-9, "{before} -> {after}");
}

/// A share stops at the item's largest amount and the total stays where it was. Beryllium holds
/// 50 ppma at most, far below 70 % of a recipe with chromium at its typical amount (1342 ppma):
/// the share stops at 3.5 %. Before, Be went to its 50 ppma while the others still shrank to
/// 30 % of the old total, which left 484 of 1447 ppma and a share of 10 %.
#[test]
fn a_dragged_share_stops_at_the_largest_amount_and_keeps_the_total() {
    let mut s = ruby_state();
    for id in ["Be", "Co", "Cr"] {
        assert!(s.add_item(id, cat()), "{id}");
    }
    let before = share_total(&s);
    let others_before = amount_of(&s, "Co") / amount_of(&s, "Cr");
    s.set_fraction("Be", 0.7, cat());
    let largest = s.max_for("Be", cat());
    let be = amount_of(&s, "Be");
    assert!((be / largest - 1.0).abs() < 1e-9, "{be} of {largest}");
    let view = s.view(cat());
    let row = view.rows.iter().find(|r| r.id == "Be").expect("row");
    assert!(row.fraction < 0.1, "{}", row.fraction);
    let after = share_total(&s);
    assert!((after / before - 1.0).abs() < 1e-9, "{before} -> {after}");
    let others_after = amount_of(&s, "Co") / amount_of(&s, "Cr");
    assert!(
        (others_after / others_before - 1.0).abs() < 1e-9,
        "the others keep their proportion: {others_before} -> {others_after}"
    );

    // On the way down the others fill the rest: Be stays at its largest amount and Co takes
    // what Be cannot.
    s.set_fraction("Cr", 0.0, cat());
    assert!(amount_of(&s, "Cr").abs() < 1e-12, "{}", amount_of(&s, "Cr"));
    let be = amount_of(&s, "Be");
    assert!((be / largest - 1.0).abs() < 1e-9, "{be} of {largest}");
    let after = share_total(&s);
    assert!((after / before - 1.0).abs() < 1e-9, "{before} -> {after}");
}

/// The rest goes to the open items in their proportions; one at its cap stays there.
#[test]
fn the_rest_is_shared_in_proportion_below_the_caps() {
    // Nothing is capped: plain proportions, the item of weight 0 gets nothing.
    assert_eq!(
        fill_rest(&[1.0, 3.0, 0.0], &[10.0, 10.0, 10.0], 8.0),
        [2.0, 6.0, 0.0]
    );
    // The second item stops at 4, the first takes the other 4.
    assert_eq!(fill_rest(&[1.0, 3.0], &[10.0, 4.0], 8.0), [4.0, 4.0]);
    // More than the caps hold: every item at its cap, the surplus is left out.
    assert_eq!(fill_rest(&[1.0, 1.0], &[1.0, 2.0], 8.0), [1.0, 2.0]);
    // Nothing to share.
    assert_eq!(fill_rest(&[1.0, 1.0], &[1.0, 2.0], 0.0), [0.0, 0.0]);
}

/// A physics state on the catalogue host `host_id`, opened the way the editor opens one.
fn state_for(host_id: &str) -> PhysicsState {
    let mut s = PhysicsState::open("", [0.0; 3], "x", 0.0, cat(), 0);
    s.set_mode(true, None, cat());
    s.solving = false;
    assert!(s.select_host(host_id, cat()), "{host_id} is a catalog host");
    s
}

#[test]
fn the_dragged_slider_stops_where_its_partner_elements_fill_the_shared_range() {
    // Andalusite's "V3+ / Cr3+" chromophore has one `conc_max` (0.5 wt% V2O3) for V + Cr.
    let mut s = state_for("andalusite");
    assert!(s.add_item("V", cat()));
    s.recipe_mut(cat()).set_amount("V", 0.4);
    refresh(s.recipe_mut(cat()), cat());
    // Cr dragged to the end of its slider stops where V + Cr reach the bound.
    s.set_amount_pos("Cr", 1.0, cat());
    s.release();
    let cr = s.recipe().unwrap().amount("Cr");
    assert!(
        (cr - 0.1).abs() < 1e-9,
        "Cr stops at the room V leaves: {cr}"
    );
    // With V at the whole range, Cr has no room: it is greyed out with a reason.
    s.remove_item("Cr", cat());
    s.recipe_mut(cat()).set_amount("V", 0.5);
    refresh(s.recipe_mut(cat()), cat());
    let host = cat().host("andalusite").expect("andalusite is a host");
    let reason = impossible_reason(host, s.recipe().unwrap(), "Cr").expect("Cr has no room");
    assert!(reason.contains("partner"), "{reason}");
    let view = s.view(cat());
    let option = view
        .add_options
        .iter()
        .find(|o| o.id == "Cr")
        .expect("Cr is offered");
    assert!(!option.enabled, "no room left");
    assert!(option.reason.contains("partner"), "{}", option.reason);
    assert!(!s.add_item("Cr", cat()));
    // Both entered above the shared bound: the refresh scales them down together.
    s.recipe_mut(cat()).set_amount("V", 0.4);
    s.recipe_mut(cat()).set_amount("Cr", 0.4);
    refresh(s.recipe_mut(cat()), cat());
    let recipe = s.recipe().unwrap();
    assert!(
        (recipe.amount("V") - 0.25).abs() < 1e-9,
        "{}",
        recipe.amount("V")
    );
    assert!(
        (recipe.amount("Cr") - 0.25).abs() < 1e-9,
        "{}",
        recipe.amount("Cr")
    );
}

#[test]
fn a_treatment_narrows_the_slider_range_to_the_treated_state() {
    let mut s = state_for("glass_silicate");
    assert!(s.add_item("Cu", cat()));
    s.recipe_mut(cat()).set_amount("Cu", 5.0);
    refresh(s.recipe_mut(cat()), cat());
    assert!(
        (s.recipe().unwrap().amount("Cu") - 5.0).abs() < 1e-9,
        "the untreated bound is 8 wt% CuO"
    );
    // The copper-ruby colloid: 10000 ppm of sites, in the wt% CuO the copper is entered in.
    let host = cat().host("glass_silicate").expect("glass is a host");
    let colloid =
        10_000.0 * host.n_site_for_unit("ppm_site") / host.n_site_for_unit("wt_pct_oxide:CuO");
    assert!(
        colloid < 5.0,
        "the colloid bound is below the amount: {colloid}"
    );
    s.toggle_treatment("reducing_strike", true, cat());
    assert!(
        (s.max_for("Cu", cat()) - colloid).abs() < 1e-9,
        "{}",
        s.max_for("Cu", cat())
    );
    assert!(
        (s.recipe().unwrap().amount("Cu") - colloid).abs() < 1e-9,
        "the struck glass holds at most the colloid: {}",
        s.recipe().unwrap().amount("Cu")
    );
    // The row's slider is on the treated range: the colloid bound is its right end.
    let view = s.view(cat());
    let row = view.rows.iter().find(|r| r.id == "Cu").expect("Cu row");
    assert!((row.slider - 1.0).abs() < 1e-9, "{}", row.slider);
    // Without the strike the untreated bound is back (the amount stays clamped).
    s.toggle_treatment("reducing_strike", false, cat());
    assert!((s.max_for("Cu", cat()) - 8.0).abs() < 1e-9);
}

#[test]
fn rows_carry_confidence_and_sources() {
    let mut s = ruby_state();
    let id = cat().selectable_elements(&s.host_id)[0].clone();
    s.add_item(&id, cat());
    let view = s.view(cat());
    let row = &view.rows[0];
    assert_ne!(row.sources.len(), 0, "the row names its sources");
    assert_ne!(row.confidence.len(), 0, "the row states its confidence");
    assert!(row.amount_text.contains(&row.unit));
}

/// A stored physics material: a ruby recipe with its stored bands and a fantasy color of its own.
fn stored_physics_mode(fantasy_rgb: [f32; 3]) -> ColorMode {
    let mut recipe = ColorRecipe::new("corundum", cat().data_version);
    recipe.set_amount("Cr", 0.3);
    refresh(&mut recipe, cat());
    ColorMode::physics(recipe, fantasy_rgb)
}

#[test]
fn the_color_area_view_follows_the_feature_and_the_mode() {
    // (feature on, physics mode) -> view, plus what each view shows.
    let fantasy = color_section_view(true, false);
    let physics = color_section_view(true, true);
    let fantasy_only = color_section_view(false, false);
    let over_recipe = color_section_view(false, true);
    assert_eq!(fantasy, ColorSectionView::Fantasy);
    assert_eq!(physics, ColorSectionView::Physics);
    assert_eq!(fantasy_only, ColorSectionView::FantasyOnly);
    assert_eq!(over_recipe, ColorSectionView::FantasyOverRecipe);

    // With the feature on: the toggle is there and exactly one of the two sections is.
    assert!(fantasy.shows_mode_toggle() && fantasy.shows_fantasy_section());
    assert!(!fantasy.shows_physics_section() && !fantasy.shows_recipe_note());
    assert!(physics.shows_mode_toggle() && physics.shows_physics_section());
    assert!(!physics.shows_fantasy_section() && !physics.shows_recipe_note());
    // With the feature off: never the toggle or the recipe section, always the Fantasy
    // controls (otherwise a physics material would have nothing editable).
    for view in [fantasy_only, over_recipe] {
        assert!(!view.shows_mode_toggle() && !view.shows_physics_section());
        assert!(view.shows_fantasy_section());
    }
    // The note appears only over a physics recipe.
    assert!(over_recipe.shows_recipe_note() && !fantasy_only.shows_recipe_note());
}

#[test]
fn this_build_decides_the_view_with_its_own_feature_flag() {
    assert_eq!(PHYSICS_COLOR_UI, cfg!(feature = "physical-color"));
    assert_eq!(
        color_section_view(PHYSICS_COLOR_UI, false).shows_mode_toggle(),
        PHYSICS_COLOR_UI
    );
}

#[test]
fn opening_a_physics_material_and_saving_without_a_color_change_keeps_the_json() {
    for fantasy_rgb in [[0.1, 0.2, 0.3], [0.0; 3]] {
        let json = stored_physics_mode(fantasy_rgb)
            .try_to_json()
            .expect("serialises");
        let s = PhysicsState::open(&json, fantasy_rgb, "Ruby", 0.0, cat(), 0);
        assert!(s.is_physics(), "the stored mode is kept as it is");
        assert!(!s.is_dirty(), "opening is no change");
        assert_eq!(
            s.mode_json(),
            json,
            "what Save hands over is what was stored"
        );
        let view = s.view(cat());
        assert!(view.active);
        assert_eq!(view.mode_json, json);
        // Hidden editor: the Fantasy controls plus the note, over the untouched recipe.
        assert_eq!(
            color_section_view(false, view.active),
            ColorSectionView::FantasyOverRecipe
        );
    }
}

#[test]
fn an_untouched_open_hands_back_the_stored_text_verbatim() {
    // Awkward 16-17 digit amounts in a text that is not what `to_json` writes: neither may
    // change while nothing was touched (a re-serialisation could move the last digit).
    for i in 1..=200_u32 {
        let mut recipe = ColorRecipe::new("corundum", cat().data_version);
        recipe.set_amount("Cr", f64::from(i).sqrt() / 7.0);
        let stored = ColorMode::physics(recipe, [0.1, 0.2, 0.3]);
        let text = serde_json::to_string_pretty(&stored).expect("serialises");
        let mut s = PhysicsState::open(&text, [0.1, 0.2, 0.3], "Ruby", 0.0, cat(), 0);
        assert_eq!(s.mode_json(), text, "amount #{i}");
        assert_eq!(s.view(cat()).mode_json, text);
        if i == 1 {
            // A real change is re-serialised; undoing it returns to the stored text.
            s.set_strength(2.0, cat());
            s.release();
            assert_ne!(s.mode_json(), text);
            assert_eq!(
                Some(s.mode_json()),
                s.mode.try_to_json(),
                "the shown text is the mode's own JSON"
            );
            assert!(s.undo());
            assert_eq!(s.mode_json(), text, "back at the opened state");
        }
    }
}

#[test]
fn choosing_a_fixed_color_over_a_recipe_switches_to_fantasy_and_keeps_the_recipe() {
    let stored = stored_physics_mode([0.1, 0.2, 0.3]);
    let json = stored.try_to_json().expect("serialises");
    // "Clear" (all zero) is an explicit pick: it is never re-seeded from the recipe.
    for pick in [[0.0; 3], [0.4, 0.5, 0.6]] {
        let mut s = PhysicsState::open(&json, [0.1, 0.2, 0.3], "Ruby", 0.0, cat(), 0);
        s.choose_fixed_color(Some(pick));
        assert!(!s.is_physics());
        assert!(s.is_dirty(), "a pick is a change");
        assert_eq!(s.mode.fantasy_rgb, pick);
        let saved = ColorMode::from_json(&s.mode_json()).expect("both payloads are saved");
        assert_eq!(saved.active, ActiveColor::Fantasy);
        assert_eq!(saved.fantasy_rgb, pick);
        assert_eq!(
            saved.last_recipe, stored.last_recipe,
            "the recipe stays saved"
        );
        // The note is gone once the color is fixed.
        assert_eq!(
            color_section_view(false, s.view(cat()).active),
            ColorSectionView::FantasyOnly
        );
    }
}

#[test]
fn choosing_keep_over_a_recipe_seeds_a_fixed_color_from_it() {
    let stored = stored_physics_mode([0.0; 3]);
    let json = stored.try_to_json().expect("serialises");
    let mut s = PhysicsState::open(&json, [0.0; 3], "Ruby", 0.0, cat(), 0);
    s.choose_fixed_color(None);
    assert!(!s.is_physics());
    assert_ne!(
        s.mode.fantasy_rgb, [0.0; 3],
        "a payload that never had a color takes the recipe's nearest legacy color"
    );
    assert_eq!(s.mode.last_recipe, stored.last_recipe);
}

#[test]
fn a_free_pick_over_a_recipe_switches_to_fantasy_and_keeps_the_recipe() {
    let stored = stored_physics_mode([0.1, 0.2, 0.3]);
    let json = stored.try_to_json().expect("serialises");
    let mut s = PhysicsState::open(&json, [0.1, 0.2, 0.3], "Ruby", 0.0, cat(), 0);
    s.set_fantasy_pick([0.2, 1.0, 2.0]);
    let saved = ColorMode::from_json(&s.mode_json()).expect("the pick is saved");
    assert_eq!(saved.active, ActiveColor::Fantasy);
    assert_eq!(saved.fantasy_rgb, [0.2, 1.0, 2.0]);
    assert_eq!(saved.last_recipe, stored.last_recipe);
}

#[test]
fn the_data_confidence_banner_carries_no_symbol_glyph() {
    // The warning sign is an icon drawn by the banner: the UI font has no glyph for it.
    for text in cat().hosts.iter().filter_map(host_banner) {
        assert!(!text.contains('\u{26a0}'), "{text}");
        assert!(text.starts_with("Strengths uncalibrated"), "{text}");
    }
}

#[test]
fn a_free_fantasy_pick_is_saved_even_without_a_recipe() {
    let mut s = PhysicsState::open("", [0.0; 3], "x", 0.0, cat(), 0);
    assert_eq!(s.mode_json(), "");
    assert!(!s.is_dirty());
    s.set_fantasy_pick([0.2, 1.0, 2.0]);
    assert!(s.is_dirty());
    let mode = ColorMode::from_json(&s.mode_json()).expect("the pick is saved");
    assert_eq!(mode.fantasy_rgb, [0.2, 1.0, 2.0]);
    assert!(mode.last_recipe.is_none());
    assert_eq!(mode.active, ActiveColor::Fantasy);
}

#[test]
fn a_new_corundum_recipe_starts_with_growth_chemistry() {
    let s = ruby_state();
    assert!(s.recipe().is_some_and(|r| r.fermi.is_some()));
    let view = s.view(cat());
    let growth = view.growth.expect("corundum has a Fermi model");
    assert!(growth.on && !growth.fixed);
    assert!(growth.verdict_text.starts_with("Crystal: "));
    // A host without a Fermi model has no section.
    let host = cat()
        .hosts
        .iter()
        .find(|h| h.fermi.is_none())
        .expect("most hosts have no Fermi model");
    let mut other = ruby_state();
    assert!(other.select_host(&host.id, cat()));
    assert!(other.view(cat()).growth.is_none());
}

#[test]
fn growth_chemistry_off_keeps_the_five_classic_elements_in_one_undo_step() {
    let mut s = ruby_state();
    assert!(s.add_item("Ni", cat()));
    assert!(s.add_item("Cr", cat()));
    s.set_growth_chemistry(false, cat());
    let r = s.recipe().expect("recipe");
    assert!(r.fermi.is_none());
    assert!(r.entries.iter().all(|e| e.id != "Ni"), "Ni needs the model");
    assert!(r.entries.iter().any(|e| e.id == "Cr"));
    let view = s.view(cat());
    assert!(view.add_options.iter().all(|o| o.id != "Ni"));
    assert!(!view.growth.expect("section").on);
    assert!(s.undo());
    let r = s.recipe().expect("recipe");
    assert!(r.fermi.is_some());
    assert!(r.entries.iter().any(|e| e.id == "Ni"));
}

#[test]
fn growth_choices_are_undoable_edits_and_fixed_starts_at_the_current_level() {
    let mut s = ruby_state();
    assert!(s.add_item("Ni", cat()));
    s.set_atmosphere(Atmosphere::Oxidizing, cat());
    s.set_growth(Growth::Flux, cat());
    let input = s.recipe().and_then(|r| r.fermi).expect("growth chemistry");
    assert_eq!(input.atmosphere, Atmosphere::Oxidizing);
    assert_eq!(input.growth, Growth::Flux);
    let natural = s.view(cat()).growth.expect("section").fermi_ev;
    s.set_fermi_fixed(true, cat());
    let growth = s.view(cat()).growth.expect("section");
    assert!(growth.fixed);
    assert!((growth.fermi_ev - natural).abs() < 0.01 + 1e-9);
    // A slider drag is one undo step, clamped into the gap.
    s.set_fermi_level(1e9, cat());
    s.set_fermi_level(2.0, cat());
    s.release();
    let growth = s.view(cat()).growth.expect("section");
    assert!((growth.fermi_ev - 2.0).abs() < 1e-9);
    assert!(s.undo());
    assert!((s.view(cat()).growth.expect("section").fermi_ev - natural).abs() < 0.01 + 1e-9);
}

#[test]
fn the_chart_has_a_column_per_element_and_the_shares_follow_the_amounts() {
    let mut s = ruby_state();
    assert!(s.add_item("Ni", cat()));
    assert!(s.add_item("Fe", cat()));
    let growth = s.view(cat()).growth.expect("section");
    let names: Vec<&str> = growth.columns.iter().map(|c| c.element.as_str()).collect();
    assert!(names.contains(&"Ni") && names.contains(&"Fe"), "{names:?}");
    assert!(
        growth
            .levels
            .iter()
            .all(|l| l.column < growth.columns.len())
    );
    assert!(growth.levels.iter().all(|l| l.label.contains('/')));
    // The shares are shares of the dopant atoms: they add up to 1 and the total moves on its own.
    let view = s.view(cat());
    let sum: f64 = view.rows.iter().map(|r| r.fraction).sum();
    assert!((sum - 1.0).abs() < 1e-9);
    let total_before = growth.total_text.clone();
    assert!(total_before.starts_with("Total "), "{total_before}");
    s.set_total_pos(0.3, cat());
    s.release();
    let moved = s.view(cat());
    let sum: f64 = moved.rows.iter().map(|r| r.fraction).sum();
    assert!((sum - 1.0).abs() < 1e-9);
    assert_ne!(moved.growth.expect("section").total_text, total_before);
}

#[test]
fn the_tier_words_follow_the_confidence_of_the_data() {
    assert_eq!(tier_label("measured"), Some("Measured"));
    assert_eq!(tier_label("derived"), Some("Estimated"));
    assert_eq!(tier_label("transferred"), Some("Estimated"));
    assert_eq!(tier_label("described"), Some("From a grower's description"));
    assert_eq!(tier_label("secondary"), None);
    assert!(confidence_rank("described") < confidence_rank("transferred"));
    assert!(confidence_rank("transferred") < confidence_rank("measured"));
}

#[test]
fn an_anneal_says_how_it_re_sets_the_charge_states() {
    let s = ruby_state();
    let view = s.view(cat());
    let anneal = view
        .treatments
        .iter()
        .find(|t| t.id == "oxidizing_anneal")
        .expect("the oxidizing anneal sets growth conditions");
    assert!(
        anneal
            .conditions
            .starts_with("Re-sets the charge states at"),
        "{}",
        anneal.conditions
    );
    assert!(anneal.conditions.contains('\u{b0}'));
}

#[test]
fn a_solve_job_carries_the_search_budget_of_the_state() {
    let mut s = ruby_state();
    assert_eq!(s.pick([200, 30, 60]).max_evals, MAX_EVALS);
    s.search_evals = usize::MAX;
    assert_eq!(s.pick([200, 30, 60]).max_evals, usize::MAX);
    // And the most elements a recipe combines.
    assert_eq!(s.pick([200, 30, 60]).max_items, DEFAULT_MAX_ITEMS);
    s.search_max_items = 6;
    assert_eq!(s.pick([200, 30, 60]).max_items, 6);
}

#[test]
fn elements_show_their_full_names_after_the_symbol() {
    let mut s = ruby_state();
    assert!(s.add_item("Cr", cat()));
    let view = s.view(cat());
    let row = view
        .rows
        .iter()
        .find(|r| r.id == "Cr")
        .expect("the chromium row");
    assert_eq!(row.label, "Cr (Chromium)");
    let label_of = |id: &str| {
        view.add_options
            .iter()
            .find(|o| o.id == id)
            .map(|o| o.label.clone())
    };
    assert_eq!(label_of("Fe").as_deref(), Some("Fe (Iron)"));
    // Growth chemistry is on for a new corundum recipe: its co-dopants say what they are.
    assert_eq!(label_of("Mg").as_deref(), Some("Mg (Magnesium, co-dopant)"));
    assert_eq!(
        label_of("Cr"),
        None,
        "an item of the recipe is not offered again"
    );
}

#[test]
fn the_progress_line_says_where_the_search_is() {
    let lead = "Solving\u{2026}";
    let mut seen = ProgressSnapshot {
        search: 0,
        with_co_dopant: false,
        stage_items: 0,
        stage_done: 0,
        stage_total: 0,
        evals: 0,
        closest_delta_e: None,
    };
    assert_eq!(progress_line(lead, &seen, false), "Solving\u{2026}");
    seen.search = 1;
    seen.stage_items = 1;
    seen.stage_done = 4;
    seen.stage_total = 11;
    seen.closest_delta_e = Some(12.44);
    assert_eq!(
        progress_line(lead, &seen, false),
        "Solving\u{2026} 1 element: 36 % \u{b7} closest \u{394}E 12.4"
    );
    seen.search = 2;
    seen.stage_items = 3;
    seen.stage_done = 165;
    seen.stage_total = 165;
    assert_eq!(
        progress_line(lead, &seen, false),
        "Solving\u{2026} round 2 \u{b7} 3 elements: 100 % \u{b7} closest \u{394}E 12.4"
    );
    seen.search = 6;
    seen.with_co_dopant = true;
    seen.stage_done = 0;
    assert_eq!(
        progress_line(lead, &seen, false),
        "Solving\u{2026} with a co-dopant \u{b7} 3 elements: 0 % \u{b7} closest \u{394}E 12.4"
    );
    // Asked to stop, the line says only that.
    assert!(progress_line(lead, &seen, true).starts_with("Stopping"));
}

#[test]
fn a_running_solve_shows_its_progress_and_can_be_stopped() {
    let mut s = ruby_state();
    assert_eq!(s.progress_text(), "");
    assert!(!s.stop_solve(), "nothing runs");
    let job = s.pick([200, 30, 60]);
    assert_eq!(s.progress_text(), "Solving\u{2026}");
    assert!(s.view(cat()).can_stop);
    assert!(!job.progress.stop_requested());
    assert!(s.stop_solve());
    assert!(job.progress.stop_requested(), "the solver sees it");
    assert!(!job.cancel.load(Ordering::SeqCst), "a stop is not a cancel");
    assert!(s.progress_text().starts_with("Stopping"));
    assert!(!s.view(cat()).can_stop);
    // The stopped solve's answer is taken like any other, and the readout says what it is.
    let found = pleochroma_cut_core::material::color::solve_blocking(
        cat(),
        &s.host_id,
        job.target_lab,
        job.reference_path_mm,
        &[],
    );
    assert!(s.finish_solve(job.generation, found, cat()));
    assert_eq!(s.progress_text(), "");
    assert_eq!(s.summary.map(|summary| summary.stopped), Some(true));
    let text = s.view(cat()).match_text;
    assert!(text.ends_with("search stopped"), "{text}");
    // The next pick starts unstopped.
    let next = s.pick([20, 20, 200]);
    assert!(!next.progress.stop_requested());
    assert!(s.view(cat()).can_stop);
}

#[test]
fn the_other_recipes_of_a_solve_can_be_chosen() {
    let mut s = ruby_state();
    assert_eq!(s.view(cat()).found, [] as [FoundView; 0]);
    let job = s.pick([200, 30, 60]);
    let mut result = pleochroma_cut_core::material::color::solve_blocking(
        cat(),
        &s.host_id,
        job.target_lab,
        job.reference_path_mm,
        &[],
    );
    // One other recipe by hand, whatever the solver listed: vanadium alone.
    let mut other = ColorRecipe::new(s.host_id.clone(), cat().data_version);
    other.set_amount("V", 300.0);
    assert!(!same_items(&other, &result.recipe));
    result.alternatives = vec![pleochroma::optics::chromophore::Alternative {
        recipe: other,
        achieved: result.achieved,
        delta_e: 9.0,
        delta_e_a: None,
        reachable: false,
    }];
    assert!(s.finish_solve(job.generation, result, cat()));
    let view = s.view(cat());
    assert_eq!(view.found.len(), 2);
    assert!(view.found[0].current && !view.found[1].current);
    assert_eq!(view.found[1].label, "V (Vanadium)");
    assert!(
        view.found
            .iter()
            .all(|f| f.delta_text.starts_with("\u{394}E ")),
        "{:?}",
        view.found
    );
    // The answer's distance is the readout's.
    assert!(
        view.match_text.starts_with(&view.found[0].delta_text),
        "{}",
        view.match_text
    );

    // Choosing the other one is an edit of its own.
    assert!(s.choose_found(1, cat()));
    assert!(
        s.recipe()
            .is_some_and(|r| r.amount("V") > 0.0 && r.entries.len() == 1)
    );
    let view = s.view(cat());
    assert!(!view.found[0].current && view.found[1].current);
    assert!(
        view.match_text.starts_with(&view.found[1].delta_text),
        "{}",
        view.match_text
    );
    assert!(!s.choose_found(1, cat()), "it is the recipe already");
    assert!(!s.choose_found(7, cat()), "no such recipe");

    // Undo brings the answer back, and the list stays to choose from again.
    assert!(s.undo());
    let view = s.view(cat());
    assert_eq!(view.found.len(), 2);
    assert!(view.found[0].current && !view.found[1].current);

    // A recipe changed by hand is none of the list: here it gets growth chemistry.
    s.set_growth_chemistry(true, cat());
    assert!(s.recipe().is_some_and(|r| r.fermi.is_some()));
    let view = s.view(cat());
    assert_eq!(view.found.len(), 2);
    assert!(view.found.iter().all(|f| !f.current), "{:?}", view.found);

    // The next pick starts a new list.
    let _next = s.pick([20, 20, 200]);
    assert_eq!(s.view(cat()).found, [] as [FoundView; 0]);
}

#[test]
fn a_recipe_without_items_is_called_the_pure_host() {
    let pure = ColorRecipe::new("corundum", cat().data_version);
    assert_eq!(recipe_label(cat(), &pure), "Pure host");
    let mut mix = pure;
    mix.set_amount("Fe", 500.0);
    mix.set_amount("Cr", 0.3);
    mix.set_amount("Ti", 0.0);
    assert_eq!(recipe_label(cat(), &mix), "Cr (Chromium) + Fe (Iron)");
    assert!(same_items(&mix, &mix.clone()));
    let mut stronger = mix.clone();
    stronger.strength = 2.0;
    assert!(!same_items(&mix, &stronger));
    let mut longer = mix.clone();
    longer.reference_path_mm = 9.0;
    assert!(same_items(&mix, &longer), "the path is not compared");
}
