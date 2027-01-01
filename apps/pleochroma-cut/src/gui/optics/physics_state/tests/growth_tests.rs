use super::*;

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
    assert!(s.undo(cat()));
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
    assert!(s.undo(cat()));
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
fn an_element_that_growth_chemistry_dropped_comes_back_unlocked() {
    let mut s = ruby_state();
    assert!(s.add_item("Ni", cat()));
    assert!(s.add_item("Cr", cat()));
    s.toggle_lock("Ni");
    s.toggle_lock("Cr");
    s.set_growth_chemistry(false, cat());
    assert_eq!(s.locked.iter().collect::<Vec<_>>(), ["Cr"]);

    s.set_growth_chemistry(true, cat());
    assert!(s.add_item("Ni", cat()));
    let view = s.view(cat());
    let locked = |id: &str| view.rows.iter().find(|r| r.id == id).map(|r| r.locked);
    assert_eq!(locked("Ni"), Some(false));
    assert_eq!(locked("Cr"), Some(true));
    let job = s.pick([200, 30, 60], cat());
    assert_eq!(job.locked.len(), 1);
    assert_eq!(job.locked[0].0, "Cr");
}

#[test]
fn undo_brings_a_dropped_lock_back() {
    let mut s = ruby_state();
    assert!(s.add_item("Ni", cat()));
    s.toggle_lock("Ni");
    s.set_growth_chemistry(false, cat());
    assert!(!s.locked.contains("Ni"));
    assert!(s.undo(cat()));
    assert!(s.recipe().is_some_and(|r| r.amount("Ni") > 0.0));
    assert!(s.locked.contains("Ni"));
    assert!(s.redo(cat()));
    assert!(s.recipe().is_some_and(|r| r.entries.iter().all(|e| e.id != "Ni")));
    assert!(!s.locked.contains("Ni"));
}

#[test]
fn the_colorless_co_dopants_can_be_added_with_growth_chemistry() {
    for id in ["Si", "Ge"] {
        let mut s = ruby_state();
        let view = s.view(cat());
        let option = view
            .add_options
            .iter()
            .find(|o| o.id == id)
            .expect("listed");
        assert!(option.enabled, "{id}: {}", option.reason);
        assert_eq!(option.reason, "");
        assert!(s.add_item(id, cat()), "{id}");
        assert!((amount_of(&s, id) - 200.0).abs() < 1e-6);
        let growth = s.view(cat()).growth.expect("section");
        assert!(growth.columns.iter().any(|c| c.element == id), "{id}");
        let mut copy = s.recipe().expect("recipe").clone();
        refresh(&mut copy, cat()).expect("the recipe resolves");
    }
}

#[test]
fn without_growth_chemistry_silicon_is_not_offered() {
    let mut s = ruby_state();
    s.set_growth_chemistry(false, cat());
    assert!(s.view(cat()).add_options.iter().all(|o| o.id != "Si"));
    assert!(!s.add_item("Si", cat()));
    let host = cat().host("corundum").expect("corundum");
    assert_eq!(
        impossible_reason(host, s.recipe().expect("recipe"), "Si"),
        Some("no usable concentration range in the data".to_string())
    );
}

#[test]
fn an_element_without_a_usable_amount_stays_refused() {
    let s = ruby_state();
    let recipe = s.recipe().expect("recipe");
    let refused = Some("no usable concentration range in the data".to_string());
    let known = cat().host("corundum").expect("corundum");
    let mut without_unit = known.clone();
    without_unit.element_units.remove("Si");
    assert_eq!(impossible_reason(&without_unit, recipe, "Si"), refused);
    assert_eq!(impossible_reason(known, recipe, "Zz"), refused);
}

#[test]
fn a_co_dopant_names_the_source_of_its_charge_states() {
    let host = cat().host("corundum").expect("corundum");
    let (confidence, silicon) = item_sources(host, "Si");
    assert_eq!(confidence, "verified");
    assert!(
        silicon.starts_with(
            "Si - charge states: estimated\n  \u{2022} estimate: a donor about 0.5 eV below the conduction band"
        ),
        "{silicon}"
    );

    let first = host
        .chromophores
        .iter()
        .find(|c| c.is_offered() && drivers(c).iter().any(|d| d == "Cr"))
        .expect("a chromium chromophore");
    let (_, chromium) = item_sources(host, "Cr");
    assert!(
        chromium.starts_with(&format!("{} - confidence:", first.id)),
        "{chromium}"
    );
    assert!(!chromium.contains("Cr - charge states:"));

    let mut changed = host.clone();
    let element = changed
        .fermi
        .as_mut()
        .expect("a Fermi model")
        .elements
        .iter_mut()
        .find(|e| e.element == "Si")
        .expect("silicon");
    element.level_tiers = ["measured", "derived", "measured"]
        .map(str::to_owned)
        .to_vec();
    let (_, text) = item_sources(&changed, "Si");
    assert_eq!(
        text.lines().next(),
        Some("Si - charge states: measured, derived")
    );

    let mut bare = host.clone();
    bare.fermi
        .as_mut()
        .expect("a Fermi model")
        .elements
        .iter_mut()
        .find(|e| e.element == "Si")
        .expect("silicon")
        .level_source
        .clear();
    assert_eq!(item_sources(&bare, "Si").1, "Si - charge states: estimated");
    assert_eq!(item_sources(host, "Zz").1, "No sources recorded.");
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
fn a_measured_band_survives_a_verified_chromophore_in_item_sources() {
    let mut host = cat().host("corundum").unwrap().clone();
    let mut chromophore = host
        .chromophores
        .iter()
        .find(|item| {
            item.is_offered()
                && item.elements.iter().any(|id| id == "Cr")
                && item.usable_bands().next().is_some()
        })
        .expect("corundum has a chromium color band")
        .clone();
    let mut band = chromophore.usable_bands().next().unwrap().clone();
    chromophore.confidence = "verified".to_owned();
    band.confidence = Some("measured".to_owned());
    band.source = Some("Measured chromium band".to_owned());
    chromophore.bands = vec![band];
    host.chromophores = vec![chromophore];

    let (confidence, sources) = item_sources(&host, "Cr");
    assert_eq!(confidence, "measured");
    assert_eq!(tier_label(&confidence), Some("Measured"));
    assert!(sources.contains("Measured chromium band"));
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
