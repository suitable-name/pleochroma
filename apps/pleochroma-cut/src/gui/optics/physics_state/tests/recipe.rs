use super::*;

/// Thirty coefficient texts, each one different.
fn coefficient_texts(prefix: &str) -> Vec<String> {
    (0..30).map(|n| format!("{prefix}{n}")).collect()
}

/// A form of the dialog's shape.
fn ruby_form() -> DraftOptics {
    DraftOptics::new(
        vec![1.77, 0.018, -0.008, 4.0, 0.0],
        vec![3, 2, 0, 0, 0, 2, 2, 4, 5],
        coefficient_texts("a"),
        [vec![1.77, 0.018], vec![1.77, 0.018, -0.008, 0.0, 0.0]],
    )
    .expect("the form's shape")
}

#[test]
fn a_form_of_another_length_is_not_taken() {
    let lists = |values: usize, choices: usize, texts: usize| {
        (
            vec![0.0_f32; values],
            vec![0_i32; choices],
            (0..texts).map(|i| format!("c{i}")).collect::<Vec<_>>(),
        )
    };
    for (values, choices, texts) in [
        (4, 9, 30),
        (6, 9, 30),
        (5, 7, 30),
        (5, 10, 30),
        (5, 9, 18),
        (5, 9, 31),
        (0, 0, 0),
    ] {
        let (v, c, t) = lists(values, choices, texts);
        assert!(
            DraftOptics::new(v, c, t, [Vec::new(), Vec::new()]).is_none(),
            "{values} {choices} {texts}"
        );
    }
    let (v, c, t) = lists(5, 9, 30);
    let form = DraftOptics::new(v.clone(), c.clone(), t.clone(), [Vec::new(), Vec::new()])
        .expect("the form's shape");
    let parts = form.into_parts();
    assert_eq!((parts.values, parts.choices, parts.coefficients), (v, c, t));
}

#[test]
fn the_two_comparison_lists_have_independent_lengths() {
    for (main, axes, valid) in [
        (0, 0, true),
        (0, 5, true),
        (2, 0, true),
        (2, 5, true),
        (1, 5, false),
        (3, 5, false),
        (2, 4, false),
        (2, 6, false),
    ] {
        let left_at = [vec![1.0; main], vec![2.0; axes]];
        let snapshot = DraftOptics::new(
            vec![0.0; DraftOptics::VALUES],
            vec![0; DraftOptics::CHOICES],
            coefficient_texts(""),
            left_at.clone(),
        );
        assert_eq!(snapshot.is_some(), valid, "main {main}, axes {axes}");
        if let Some(snapshot) = snapshot {
            assert_eq!(snapshot.into_parts().left_at, left_at);
        }
    }
}

#[test]
fn undo_and_redo_restore_the_shown_host_optics_and_coefficients() {
    let mut state = ruby_state();
    let original = ruby_form();
    state.note_optics(original.clone());
    let host = garnet_host();
    assert!(state.select_host(&host.id, cat()));
    let Some(OpticsProposal::Host(proposed)) = state.take_prefill() else {
        panic!("a new host proposes the whole form");
    };
    let after = DraftOptics::new(
        vec![
            proposed.ri,
            proposed.dispersion,
            proposed.birefringence,
            proposed.specific_gravity,
            proposed.biaxial_delta,
        ],
        vec![
            proposed.crystal_system_idx,
            proposed.optical_character_idx,
            1,
            1,
            0,
            3,
            1,
            2,
            4,
        ],
        coefficient_texts("b"),
        [Vec::new(), Vec::new()],
    )
    .expect("the form's shape");
    state.note_optics(after.clone());
    assert!(state.undo(cat()));
    assert_eq!(state.recipe().unwrap().host, "corundum");
    let undo = state.take_restore().unwrap();
    assert_eq!(undo, original);
    state.note_optics(undo);
    assert!(state.redo(cat()));
    assert_eq!(state.recipe().unwrap().host, host.id);
    let redo = state.take_restore().unwrap();
    assert_eq!(redo, after);
}

/// How much the index of the colorless garnet end member is raised in the changed color data.
const RAISED_RI: f32 = 0.125;

/// The color data with the index of the garnet host's colorless end member raised.
fn raised_garnet_data() -> ChromophoreCatalogue {
    let mut own = cat().clone();
    let end_member = own
        .hosts
        .iter_mut()
        .find(|h| h.id == "garnet_pyralspite")
        .expect("garnet")
        .end_members
        .iter_mut()
        .find(|member| member.colorless)
        .expect("a colorless end member");
    end_member.ri += f64::from(RAISED_RI);
    own
}

/// A state over `own` with a garnet recipe and, above it on the history, a corundum one.
fn garnet_then_corundum(own: &ChromophoreCatalogue) -> PhysicsState {
    let mut s = PhysicsState::open("", [0.0; 3], "Ruby", 0.0, own, 0);
    s.set_mode(true, None, own);
    s.solving = false;
    assert!(s.select_host("garnet_pyralspite", own));
    assert!(s.select_host("corundum", own));
    let _ = s.take_prefill();
    s
}

#[test]
fn undo_proposes_the_optics_of_the_supplied_color_data() {
    let own = raised_garnet_data();
    let mut s = garnet_then_corundum(&own);
    assert!(s.undo(&own));
    let Some(OpticsProposal::Host(proposed)) = s.take_prefill() else {
        panic!("the restored host proposes the whole form");
    };
    let garnet = own.host("garnet_pyralspite").unwrap();
    assert_eq!(proposed.ri, host_prefill(garnet, s.recipe()).ri);
    let global = host_prefill(cat().host("garnet_pyralspite").unwrap(), s.recipe());
    assert!((proposed.ri - global.ri - RAISED_RI).abs() < 1e-6);

    assert!(s.redo(&own));
    let corundum = host_prefill(own.host("corundum").unwrap(), s.recipe());
    assert_eq!(s.take_prefill(), Some(OpticsProposal::Host(corundum)));
}

#[test]
fn undo_without_the_host_in_the_color_data_proposes_nothing() {
    let own = raised_garnet_data();
    let mut s = garnet_then_corundum(&own);
    let mut without = own;
    without.hosts.retain(|h| h.id != "garnet_pyralspite");
    assert!(s.undo(&without));
    assert_eq!(s.recipe().unwrap().host, "garnet_pyralspite");
    assert_eq!(s.take_prefill(), None);

    // With stored optics they are restored and nothing is proposed.
    let mut s = ruby_state();
    s.note_optics(ruby_form());
    assert!(s.add_item("Cr", cat()));
    let _ = s.take_prefill();
    assert!(s.undo(cat()));
    assert_eq!(s.take_prefill(), None);
    assert!(s.take_restore().is_some());

    // No step.
    let mut s = ruby_state();
    assert!(!s.undo(cat()));
    assert!(!s.redo(cat()));

    // No recipe.
    let mut s = PhysicsState::open("", [0.0; 3], "Ruby", 0.0, cat(), 0);
    assert!(!s.undo(cat()));
}

#[test]
fn a_manual_edit_supersedes_a_pending_solve() {
    let mut state = ruby_state();
    assert!(state.add_item("Cr", cat()));
    let job = state.pick([180, 90, 40], cat());
    state.set_strength(0.35, cat());
    let edited = state.mode.clone();
    assert!(!state.solving);
    assert!(job.cancel.load(Ordering::SeqCst));
    assert!(!state.finish_solve(
        job.generation,
        Err(PhysicsSolveError::UnknownHost.into()),
        cat()
    ));
    assert_eq!(state.mode, edited);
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
fn the_selected_host_index_follows_the_state() {
    let s = ruby_state();
    let view = s.view(cat());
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
    let job = s.pick([200, 20, 30], cat());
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
    assert!(s.undo(cat()));
    assert_eq!(s.recipe().cloned(), before);
    assert!(s.redo(cat()));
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
    assert!(s.undo(cat()));
    assert_eq!(
        s.recipe().cloned().unwrap(),
        before_drag,
        "one step back undoes the whole drag"
    );
    // Undoing again goes back before the add, not into the middle of the drag.
    assert!(s.undo(cat()));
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
    while s.undo(cat()) {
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
    let host = s.host_id.clone();
    assert!(s.select_host(&host, cat()));
    let id = cat().selectable_elements(&s.host_id)[0].clone();
    s.add_item(&id, cat());
    s.set_mode(false, None, cat());
    assert!(
        s.is_dirty(),
        "an edited recipe keeps the dialog dirty even in fantasy mode"
    );
    s.set_mode(true, None, cat());
    assert!(s.undo(cat()));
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
    assert!(s.recipe().is_none(), "the job has yet to produce a recipe");
    let result = solve_now(&job.host, job.target_lab, job.reference_path_mm);
    assert!(s.finish_solve(job.generation, Ok(result), cat()));
    assert!(s.recipe().is_some());
    assert!(!s.history.can_undo(), "the initial fit has no prior recipe");
    // A second switch keeps the completed recipe and does not solve again.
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
    let first = s.pick([200, 20, 30], cat());
    let second = s.pick([20, 20, 200], cat());
    assert!(
        first.cancel.load(Ordering::SeqCst),
        "the older job is cancelled"
    );
    assert!(!second.cancel.load(Ordering::SeqCst));
    let stale = solve_now(&s.host_id, first.target_lab, first.reference_path_mm);
    assert!(
        !s.finish_solve(first.generation, Ok(stale.clone()), cat()),
        "stale result dropped"
    );
    assert!(!s.finish_solve(
        first.generation,
        Err(PhysicsSolveError::UnknownHost.into()),
        cat()
    ));
    assert!(s.solving, "the newer job is still pending");
    assert!(s.can_stop());
    assert_eq!(s.view(cat()).note_text, "");
    let depth_before = s.history.can_undo();
    assert!(s.finish_solve(second.generation, Ok(stale), cat()));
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
    let job = s.pick([200, 20, 30], cat());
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
        let none = cat().selectable_treatments(&host.id, &[]);
        assert!(none.iter().all(|t| t.requires.is_empty()), "{}", host.id);
        let all = cat().selectable_elements(&host.id);
        let present: Vec<&str> = all.iter().map(String::as_str).collect();
        let every = cat().selectable_treatments(&host.id, &present);
        assert!(every.len() >= none.len(), "{}", host.id);
    }
    let mut state = ruby_state();
    let anneal = "oxidizing_anneal";
    let diffusion = "beryllium_diffusion";
    let available =
        |state: &PhysicsState, id: &str| state.view(cat()).treatments.iter().any(|t| t.id == id);
    force(&mut state, |recipe| {
        recipe.fermi = None;
        recipe.set_amount("Ni", 3.0);
    });
    assert!(!available(&state, anneal));
    force(&mut state, |recipe| {
        recipe.fermi = Some(pleochroma::optics::chromophore::FermiInput::default());
    });
    assert!(available(&state, anneal));
    assert!(!available(&state, diffusion));
    force(&mut state, |recipe| {
        recipe.set_amount("Be", 3.0);
    });
    assert!(available(&state, diffusion));
    state.toggle_treatment(diffusion, true, cat());
    assert!(
        state
            .view(cat())
            .treatments
            .iter()
            .any(|t| t.id == diffusion && t.active)
    );
    state.remove_item("Be", cat());
    assert!(!available(&state, diffusion));
    assert!(
        !state
            .recipe()
            .unwrap()
            .treatments
            .iter()
            .any(|t| t == diffusion)
    );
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
    force(&mut s, |recipe| {
        recipe.set_amount(first, 1.0);
    });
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
fn garnet_prefill_uses_the_supplied_host_end_member_data() {
    // The first name of the list that is a built-in material gives the form, in any case.
    let named = |names: &[&str]| {
        let mut garnet = cat().host("garnet_pyralspite").expect("garnet").clone();
        garnet.materials = names.iter().map(|n| (*n).to_string()).collect();
        host_prefill(&garnet, None)
    };
    assert_eq!(
        named(&["Nobody Gem", "pyrope garnet"]),
        named(&["Pyrope Garnet"])
    );
    assert_eq!(named(&["Nobody Gem"]).dispersion, 0.015);

    let host = garnet_host();
    let original = host_prefill(host, None);
    let mut custom = host.clone();
    let end_member = custom
        .end_members
        .iter_mut()
        .find(|member| member.colorless)
        .unwrap();
    end_member.ri += 0.125;
    end_member.sg += 0.25;
    let actual = host_prefill(&custom, None);
    assert!((actual.ri - original.ri - 0.125).abs() < 1e-6);
    assert!((actual.specific_gravity - original.specific_gravity - 0.25).abs() < 1e-6);
    assert_eq!(host_prefill(host, None).ri, original.ri);
}

#[test]
fn a_garnet_mix_prefills_interpolated_ri_and_sg() {
    let host = garnet_host();
    let mut s = PhysicsState::open("", [0.0; 3], "x", 0.0, cat(), 0);
    s.set_mode(true, None, cat());
    s.solving = false;
    s.select_host(&host.id, cat());
    let Some(OpticsProposal::Host(pure)) = s.take_prefill() else {
        panic!("a host choice proposes the whole form");
    };
    let em = host
        .end_members
        .iter()
        .find(|m| !m.colorless && cat().selectable_elements(&host.id).contains(&m.id))
        .expect("colored end member");
    assert!(s.add_item(&em.id, cat()));
    s.set_amount_pos(&em.id, 1.0, cat());
    let Some(OpticsProposal::Mix {
        ri,
        specific_gravity,
    }) = s.take_prefill()
    else {
        panic!("an end-member change proposes the mix");
    };
    let expected = pleochroma::optics::chromophore::garnet_optics(&[(em.id.as_str(), 1.0)]);
    assert!((f64::from(ri) - expected.0).abs() < 1e-3);
    assert!((f64::from(specific_gravity) - expected.1).abs() < 1e-3);
    assert!((ri - pure.ri).abs() > 1e-4 || (specific_gravity - pure.specific_gravity).abs() > 1e-4);
}

/// The index and gravity of the mix the state's recipe holds, as the form takes them.
fn mix_of(s: &PhysicsState, host: &HostData) -> (f32, f32) {
    let recipe = s.recipe().expect("recipe");
    let (ri, sg) = host
        .end_member_optics(|id| recipe.amount(id))
        .expect("a host with end members");
    (
        pleochroma::cast::f64_to_f32(ri),
        pleochroma::cast::f64_to_f32(sg),
    )
}

#[test]
fn a_mix_step_proposes_only_the_index_and_the_gravity() {
    let host = cat().host("garnet_pyralspite").expect("garnet");
    let mut s = PhysicsState::open("", [0.0; 3], "Ruby", 0.0, cat(), 0);
    s.set_mode(true, None, cat());
    s.solving = false;

    assert!(s.select_host("garnet_pyralspite", cat()));
    let whole = host_prefill(host, s.recipe());
    assert_eq!(s.take_prefill(), Some(OpticsProposal::Host(whole)));

    let mix = |s: &PhysicsState| {
        let (ri, specific_gravity) = mix_of(s, host);
        Some(OpticsProposal::Mix {
            ri,
            specific_gravity,
        })
    };
    assert!(s.add_item("almandine", cat()));
    assert_eq!(s.take_prefill(), mix(&s));
    s.set_amount_pos("almandine", 0.9, cat());
    assert_eq!(s.take_prefill(), mix(&s));
    s.set_strength(2.0, cat());
    assert_eq!(s.take_prefill(), None);
    assert!(s.add_item("Cr", cat()));
    assert_eq!(s.take_prefill(), None);
    s.set_amount_pos("almandine", 0.9, cat());
    assert_eq!(s.take_prefill(), None);
    assert!(s.select_host("corundum", cat()));
    let _ = s.take_prefill();
    assert!(s.add_item("Cr", cat()));
    assert_eq!(s.take_prefill(), None);
}

#[test]
fn a_mix_step_completes_a_host_proposal_that_still_waits() {
    let host = cat().host("garnet_pyralspite").expect("garnet");
    let mut s = PhysicsState::open("", [0.0; 3], "Ruby", 0.0, cat(), 0);
    s.set_mode(true, None, cat());
    s.solving = false;
    assert!(s.select_host("garnet_pyralspite", cat()));
    let host_only = host_prefill(host, None);
    assert!(s.add_item("almandine", cat()));

    let Some(OpticsProposal::Host(p)) = s.take_prefill() else {
        panic!("the whole form still waits");
    };
    let (ri, sg) = mix_of(&s, host);
    assert_eq!((p.ri, p.specific_gravity), (ri, sg));
    assert!((amount_of(&s, "almandine") - 0.85).abs() < 1e-9);
    assert_eq!(
        p,
        Prefill {
            ri,
            specific_gravity: sg,
            ..host_only
        }
    );
    assert_eq!(s.take_prefill(), None);
}

#[test]
fn an_undo_without_stored_optics_proposes_the_whole_form() {
    let mut s = ruby_state();
    assert!(s.select_host("garnet_pyralspite", cat()));
    let _ = s.take_prefill();
    assert!(s.undo(cat()));
    assert!(matches!(s.take_prefill(), Some(OpticsProposal::Host(_))));
}

#[test]
fn a_host_the_color_data_do_not_know_changes_nothing() {
    let mut s = ruby_state();
    assert!(s.add_item("Cr", cat()));
    s.toggle_lock("Cr");
    let host = s.host_id.clone();
    let recipe = s.recipe().cloned();
    let locked = s.locked.clone();
    let undo = s.history.can_undo();

    assert!(!s.select_host("no-such-host", cat()));
    assert_eq!(s.host_id, host);
    assert_eq!(s.recipe().cloned(), recipe);
    assert_eq!(s.locked, locked);
    assert_eq!(s.history.can_undo(), undo);

    let mut empty = cat().clone();
    empty.hosts.retain(|h| h.id != "corundum");
    assert_eq!(s.view(&empty).add_options.len(), 0);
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
    refresh(&mut ruby, cat()).expect("the ruby resolves");
    let mut stored = ColorRecipe::new("corundum", cat().data_version);
    stored.resolved_bands = ruby.resolved_bands.clone();
    let json = ColorMode::physics(stored, [0.0; 3])
        .try_to_json()
        .expect("serializes");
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
    refresh(&mut recipe, cat()).expect("the ruby resolves");
    recipe.data_version = cat().data_version.saturating_sub(1);
    let before = recipe.resolved_bands.clone();
    let json = ColorMode::physics(recipe, [0.0; 3])
        .try_to_json()
        .expect("serializes");
    let mut s = PhysicsState::open(&json, [0.0; 3], "x", 0.0, cat(), 0);
    let view = s.view(cat());
    assert!(view.host.data_updated);
    assert_eq!(
        s.recipe().unwrap().resolved_bands,
        before,
        "opening never re-resolves"
    );
    s.update_data(cat());
    assert!(!s.view(cat()).host.data_updated);
    assert!(s.undo(cat()), "the update is undoable");
}
