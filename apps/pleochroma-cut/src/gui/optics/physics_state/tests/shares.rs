use super::*;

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

#[test]
fn the_total_sweep_preserves_every_share_and_uses_the_first_inventory_limit() {
    let mut state = ruby_state();
    for id in ["Be", "Co", "Cr"] {
        assert!(state.add_item(id, cat()));
    }
    state.set_fraction("Be", 0.7, cat());
    state.release();
    let initial = share_total(&state);
    let caps = total_max_ppma(cat().host(&state.host_id).unwrap(), state.recipe().unwrap());
    assert!((initial / caps - 1.0).abs() < 1e-8, "{initial} of {caps}");
    let before: Vec<_> = ["Be", "Co", "Cr"]
        .map(|id| amount_of(&state, id) / initial)
        .into();
    for position in [0.0, 0.5, 1.0] {
        state.set_total_pos(position, cat());
        let total = share_total(&state);
        assert!(total > 0.0 && total <= caps * (1.0 + 1e-10));
        for (id, expected) in ["Be", "Co", "Cr"].into_iter().zip(&before) {
            assert!(
                (amount_of(&state, id) / total - expected).abs() < 1e-8,
                "{id} at {position}"
            );
        }
        let growth = state.view(cat()).growth.unwrap();
        assert!((growth.total_pos - position).abs() < 1e-8);
        assert!(growth.total_text.contains("limit"));
    }
    assert!(
        std::iter::zip(["Be", "Co", "Cr"], before)
            .all(|(id, ratio)| { (amount_of(&state, id) / caps - ratio).abs() < 1e-8 })
    );
}

#[test]
fn a_share_drag_keeps_a_garnet_mix_at_one_hundred_percent() {
    let mut s = state_for("garnet_pyralspite");
    assert!(s.add_item("almandine", cat()));
    assert!(s.add_item("spessartine", cat()));
    s.set_fraction("spessartine", 0.6, cat());
    assert!((amount_of(&s, "spessartine") - 0.6).abs() < 1e-9);
    assert!((amount_of(&s, "almandine") - 0.4).abs() < 1e-9);
    let mut copy = s.recipe().expect("recipe").clone();
    refresh(&mut copy, cat()).expect("the mix resolves");
    assert_eq!(
        copy.resolved_bands,
        s.recipe().expect("recipe").resolved_bands
    );
    assert_eq!(s.view(cat()).note_text, "");
}

#[test]
fn a_trace_element_share_stops_where_the_mix_is_full() {
    let mut s = state_for("garnet_pyralspite");
    for id in ["almandine", "spessartine", "Cr"] {
        assert!(s.add_item(id, cat()), "{id}");
    }
    s.set_fraction("Cr", 0.0, cat());
    assert!((amount_of(&s, "Cr") - 1.5).abs() < 1e-9);
    assert!((amount_of(&s, "almandine") - 0.85).abs() < 1e-9);
    assert!((amount_of(&s, "spessartine") - 0.15).abs() < 1e-9);
    assert!(amount_of(&s, "almandine") + amount_of(&s, "spessartine") <= 1.0 + 1e-9);
    let mut copy = s.recipe().expect("recipe").clone();
    refresh(&mut copy, cat()).expect("the recipe resolves");
}

#[test]
fn shared_out_holds_every_cap_and_the_common_budget() {
    const M: bool = true;
    const N: bool = false;
    type Row = (
        &'static [f64],
        &'static [f64],
        &'static [bool],
        usize,
        f64,
        &'static [f64],
    );
    let rows: [Row; 11] = [
        (&[0.85, 0.15], &[1.0, 1.0], &[M, M], 1, 0.6, &[0.4, 0.6]),
        (
            &[0.5, 0.3, 0.2],
            &[1.0, 1.0, 2.0],
            &[M, M, N],
            2,
            0.0,
            &[0.625, 0.375, 0.0],
        ),
        (
            &[0.6, 0.4, 1.0],
            &[1.0, 1.0, 2.0],
            &[M, M, N],
            2,
            0.0,
            &[0.6, 0.4, 1.0],
        ),
        (
            &[0.5, 0.3, 0.2],
            &[1.0, 1.0, 0.25],
            &[M, M, N],
            0,
            0.0,
            &[0.0, 0.75, 0.25],
        ),
        (
            &[0.5, 0.3, 0.2],
            &[1.0, 1.0, 0.25],
            &[M, M, N],
            0,
            1.0,
            &[1.0, 0.0, 0.0],
        ),
        (
            &[1.0, 0.0, 0.0],
            &[2.0, 2.0, 2.0],
            &[N, N, N],
            0,
            0.5,
            &[0.5, 0.25, 0.25],
        ),
        (&[1.0, 1.0], &[1.2, 5.0], &[N, N], 0, 1.0, &[1.2, 0.8]),
        (&[1.0, 1.0], &[0.5, 0.5], &[N, N], 0, 0.0, &[0.5, 0.5]),
        (&[1.0, 1.0], &[2.0, 2.0], &[N, N], 0, 7.0, &[2.0, 0.0]),
        (&[1.0, 1.0], &[2.0, 2.0], &[N, N], 0, -3.0, &[0.0, 2.0]),
        (&[1.0, 1.0], &[2.0, 2.0], &[N, N], 0, f64::NAN, &[0.0, 2.0]),
    ];
    for (units, caps, member, own, fraction, expected) in rows {
        let got = shared_out(units, caps, member, own, fraction);
        assert_eq!(got.len(), expected.len());
        for ((value, want), cap) in got.iter().zip(expected).zip(caps) {
            assert!(
                (value - want).abs() < 1e-9 && *value <= cap + 1e-9,
                "{units:?} own {own} to {fraction}: {got:?}, wanted {expected:?}"
            );
        }
    }
}

#[test]
fn a_share_drag_with_nothing_to_share_changes_nothing() {
    fn unchanged(name: &str, mut s: PhysicsState, run: impl FnOnce(&mut PhysicsState)) {
        let before = s.mode.clone();
        run(&mut s);
        assert_eq!(s.mode, before, "{name}");
        assert!(s.drag_origin.is_none(), "{name}");
    }
    fn ruby_with(ids: &[&str]) -> PhysicsState {
        let mut s = ruby_state();
        for id in ids {
            assert!(s.add_item(id, cat()), "{id}");
        }
        s
    }
    unchanged("one item", ruby_with(&["Cr"]), |s| {
        s.set_fraction("Cr", 0.5, cat());
    });
    unchanged("unknown id", ruby_with(&["Cr", "V"]), |s| {
        s.set_fraction("Fe", 0.5, cat());
    });
    let mut empty_amounts = ruby_with(&["Cr", "V"]);
    force(&mut empty_amounts, |recipe| {
        recipe.set_amount("Cr", 0.0);
        recipe.set_amount("V", 0.0);
    });
    unchanged("no amounts", empty_amounts, |s| {
        s.set_fraction("Cr", 0.5, cat());
    });
    unchanged("no recipe", state_without_recipe(), |s| {
        s.set_fraction("Cr", 0.5, cat());
    });
    unchanged("unknown host", ruby_with(&["Cr", "V"]), |s| {
        let mut empty = cat().clone();
        empty.hosts.retain(|h| h.id != "corundum");
        s.set_fraction("Cr", 0.5, &empty);
    });
    unchanged("strength", ruby_with(&["Cr"]), |s| {
        s.set_strength(f64::NAN, cat());
    });
    unchanged("path", ruby_with(&["Cr"]), |s| {
        s.set_path(f32::INFINITY, cat());
    });
}

#[test]
fn an_end_member_counts_in_mole_fractions() {
    let garnet = cat().host("garnet_pyralspite").expect("garnet");
    let corundum = cat().host("corundum").expect("corundum");
    for (host, id, growth, expected) in [
        (garnet, "almandine", false, 1.0),
        (garnet, "Cr", false, 1.5),
        (corundum, "Ni", true, 1.0),
        (corundum, "Cr", false, typical_amount(corundum, "Cr")),
    ] {
        let size = share_unit_size(host, id, growth);
        assert!((size - expected).abs() < 1e-9, "{id}: {size}");
    }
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
