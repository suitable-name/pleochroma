use super::*;

#[test]
fn the_dragged_slider_stops_where_its_partner_elements_fill_the_shared_range() {
    // Andalusite's "V3+ / Cr3+" chromophore has one `conc_max` (0.5 wt% V2O3) for V + Cr.
    let mut s = state_for("andalusite");
    assert!(s.add_item("V", cat()));
    force(&mut s, |recipe| {
        recipe.set_amount("V", 0.4);
    });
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
    force(&mut s, |recipe| {
        recipe.set_amount("V", 0.5);
    });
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
    force(&mut s, |recipe| {
        recipe.set_amount("V", 0.4);
        recipe.set_amount("Cr", 0.4);
    });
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
    force(&mut s, |recipe| {
        recipe.set_amount("Cu", 5.0);
    });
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
    assert_ne!(row.unit.len(), 0, "the row has a unit");
    assert_eq!(
        row.amount_text.trim_end(),
        row.amount_text,
        "no blank at the end"
    );
}
