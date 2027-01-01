use super::*;

#[test]
fn a_solve_job_carries_the_search_budget_of_the_state() {
    let mut s = ruby_state();
    assert_eq!(s.pick([200, 30, 60], cat()).max_evals, MAX_EVALS);
    s.search_evals = usize::MAX;
    assert_eq!(s.pick([200, 30, 60], cat()).max_evals, usize::MAX);
    // And the most elements a recipe combines.
    assert_eq!(s.pick([200, 30, 60], cat()).max_items, DEFAULT_MAX_ITEMS);
    s.search_max_items = 6;
    assert_eq!(s.pick([200, 30, 60], cat()).max_items, 6);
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
    let lead = "Solving...";
    let mut seen = ProgressSnapshot {
        search: 0,
        with_co_dopant: false,
        stage_items: 0,
        stage_done: 0,
        stage_total: 0,
        evals: 0,
        closest_delta_e: None,
    };
    assert_eq!(progress_line(lead, &seen, false), "Solving...");
    seen.search = 1;
    seen.stage_items = 1;
    seen.stage_done = 4;
    seen.stage_total = 11;
    seen.closest_delta_e = Some(12.44);
    assert_eq!(
        progress_line(lead, &seen, false),
        "Solving... 1 element: 36 % \u{b7} closest \u{394}E 12.4"
    );
    seen.search = 2;
    seen.stage_items = 3;
    seen.stage_done = 165;
    seen.stage_total = 165;
    assert_eq!(
        progress_line(lead, &seen, false),
        "Solving... round 2 \u{b7} 3 elements: 100 % \u{b7} closest \u{394}E 12.4"
    );
    seen.search = 6;
    seen.with_co_dopant = true;
    seen.stage_done = 0;
    assert_eq!(
        progress_line(lead, &seen, false),
        "Solving... with a co-dopant \u{b7} 3 elements: 0 % \u{b7} closest \u{394}E 12.4"
    );
    // Asked to stop, the line says only that.
    assert!(progress_line(lead, &seen, true).starts_with("Stopping"));
}

#[test]
fn a_running_solve_shows_its_progress_and_can_be_stopped() {
    let mut s = ruby_state();
    assert_eq!(s.progress_text(), "");
    assert!(!s.stop_solve(), "nothing runs");
    let job = s.pick([200, 30, 60], cat());
    assert_eq!(s.progress_text(), "Solving...");
    assert!(s.view(cat()).can_stop);
    assert!(!job.progress.stop_requested());
    assert!(s.stop_solve());
    assert!(job.progress.stop_requested(), "the solver sees it");
    assert!(!job.cancel.load(Ordering::SeqCst), "a stop is not a cancel");
    assert!(s.progress_text().starts_with("Stopping"));
    assert!(!s.view(cat()).can_stop);
    // The stopped solve's answer is taken like any other, and the readout says what it is.
    let found = solve_now(&s.host_id, job.target_lab, job.reference_path_mm);
    assert!(s.finish_solve(job.generation, Ok(found), cat()));
    assert_eq!(s.progress_text(), "");
    assert_eq!(s.summary.map(|summary| summary.stopped), Some(true));
    let text = s.view(cat()).match_text;
    assert!(text.ends_with("search stopped"), "{text}");
    // The next pick starts unstopped.
    let next = s.pick([20, 20, 200], cat());
    assert!(!next.progress.stop_requested());
    assert!(s.view(cat()).can_stop);
}

#[test]
fn solving_text_uses_three_dots() {
    let mut s = ruby_state();
    let _job = s.pick([200, 30, 60], cat());
    let line = s.progress_text();
    assert!(line.starts_with("Solving..."), "{line}");

    let mut first = PhysicsState::open("", [0.2, 2.8, 2.4], "Ruby", 0.0, cat(), 0);
    let _job = first
        .set_mode(true, None, cat())
        .expect("a first switch solves");
    assert_eq!(
        first.view(cat()).note_text,
        "Fitting your current fantasy color into this host..."
    );
}

#[test]
fn the_other_recipes_of_a_solve_can_be_chosen() {
    let mut s = ruby_state();
    assert_eq!(s.view(cat()).found, [] as [FoundView; 0]);
    let job = s.pick([200, 30, 60], cat());
    let mut result = solve_now(&s.host_id, job.target_lab, job.reference_path_mm);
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
    assert!(s.finish_solve(job.generation, Ok(result), cat()));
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
    assert!(s.undo(cat()));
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
    let _next = s.pick([20, 20, 200], cat());
    assert_eq!(s.view(cat()).found, [] as [FoundView; 0]);
}

#[test]
fn a_lock_stays_at_amount_zero_and_goes_with_a_chosen_recipe() {
    let mut s = ruby_state();
    assert!(s.add_item("Cr", cat()));
    s.toggle_lock("Cr");
    s.set_amount_pos("Cr", 0.0, cat());
    s.release();
    assert!(amount_of(&s, "Cr").abs() < f64::EPSILON);
    assert!(s.locked.contains("Cr"));

    let mut other = ColorRecipe::new("corundum", cat().data_version);
    other.set_amount("V", 300.0);
    s.found = vec![other];
    assert!(s.choose_found(0, cat()));
    assert!(s.locked.is_empty(), "{:?}", s.locked);

    let mut s = ruby_state();
    assert!(s.add_item("Cr", cat()));
    s.toggle_lock("Cr");
    s.remove_item("Cr", cat());
    assert!(s.locked.is_empty(), "{:?}", s.locked);
}

/// The four cases of a solved recipe: a first one and a new host propose the whole form, a
/// moved mix its index and gravity, everything else nothing.
#[test]
fn a_solved_recipe_proposes_the_form_only_for_a_new_host() {
    let resolved = |host: &str, items: &[(&str, f64)]| {
        let mut recipe = ColorRecipe::new(host, cat().data_version);
        for (id, amount) in items {
            recipe.set_amount(id, *amount);
        }
        refresh(&mut recipe, cat()).expect("the recipe resolves");
        recipe
    };
    let install = |s: &mut PhysicsState, recipe: ColorRecipe| {
        let _ = s.take_prefill();
        s.install(recipe, cat());
        s.take_prefill()
    };

    let mut first = state_without_recipe();
    let proposal = install(&mut first, resolved("corundum", &[("Cr", 0.3)]));
    assert!(matches!(proposal, Some(OpticsProposal::Host(_))));

    let proposal = install(&mut ruby_state(), resolved("corundum", &[("V", 300.0)]));
    assert_eq!(proposal, None);

    let mut garnet = state_for("garnet_pyralspite");
    assert!(garnet.add_item("almandine", cat()));
    let mixed = resolved(
        "garnet_pyralspite",
        &[("almandine", 0.4), ("spessartine", 0.3)],
    );
    let host = cat().host("garnet_pyralspite").expect("garnet");
    let expected = host_prefill(host, Some(&mixed));
    let proposal = install(&mut garnet, mixed.clone());
    assert_eq!(
        proposal,
        Some(OpticsProposal::Mix {
            ri: expected.ri,
            specific_gravity: expected.specific_gravity,
        })
    );
    assert_eq!(install(&mut garnet, mixed.clone()), None);

    let mut moved = ruby_state();
    let proposal = install(&mut moved, mixed);
    assert!(matches!(proposal, Some(OpticsProposal::Host(_))));
    assert_eq!(moved.host_id, "garnet_pyralspite");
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

/// FX33 seen: the elements an intervalence pair is driven by are those of
/// `ChromophoreData::pair_elements` (the first partner alone under the linear-first-partner
/// law), not every partner's element; `drivers` adds the compensator on top.
#[test]
fn an_intervalence_pair_is_driven_by_its_pair_elements() {
    let mut pairs = 0_usize;
    let mut first_partner_only = 0_usize;
    for chromophore in cat().hosts.iter().flat_map(|h| &h.chromophores) {
        if chromophore.kind != "ivct_pair" {
            continue;
        }
        pairs += 1;
        let expected: Vec<String> = chromophore
            .pair_elements()
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert_eq!(absorbers(chromophore), expected, "{}", chromophore.id);
        let drivers = drivers(chromophore);
        assert!(drivers.starts_with(&expected), "{}", chromophore.id);
        assert_eq!(
            drivers.len(),
            expected.len() + usize::from(chromophore.compensator.is_some()),
            "{}",
            chromophore.id
        );
        if expected.len() < chromophore.partners.len() {
            first_partner_only += 1;
        }
    }
    assert!(pairs > 0, "the chromophore catalog has intervalence pairs");
    assert!(
        first_partner_only > 0,
        "the chromophore catalog has a pair under the first-partner law"
    );
}
