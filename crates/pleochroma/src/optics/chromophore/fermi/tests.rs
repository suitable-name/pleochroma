//! The Fermi model on the corundum data: reference levels, charge states, the crystal check,
//! the fixed-level reach and the resolver path. The expected numbers come from an independent
//! Python twin of the same formulas run on the same data.

use std::collections::BTreeMap;

use super::{
    Atmosphere, CoDopantMove, FermiData, FermiInput, FermiMode, FermiState, Growth, Verdict,
    co_dopant_towards, natural_ef, shares_at, solve,
};
use crate::{
    color::body_color::{Illuminant, body_colors, delta_e_2000},
    optics::chromophore::{ChromophoreCatalogue, ColorRecipe, HostData, ResolveWarning, resolve},
};

fn corundum() -> &'static HostData {
    ChromophoreCatalogue::global()
        .host("corundum")
        .expect("corundum host")
}

fn input(atmosphere: Atmosphere) -> FermiInput {
    FermiInput {
        mode: FermiMode::FromDopants,
        atmosphere,
        growth: Growth::Melt,
    }
}

fn state(amounts: &[(&str, f64)], fermi: FermiInput, treatments: &[&str]) -> FermiState {
    let amounts: BTreeMap<String, f64> = amounts
        .iter()
        .map(|(k, v)| ((*k).to_string(), *v))
        .collect();
    let treatments: Vec<String> = treatments.iter().map(|t| (*t).to_string()).collect();
    solve(corundum(), &amounts, &fermi, &treatments).expect("corundum has a Fermi model")
}

fn share(st: &FermiState, element: &str, species: &str) -> f64 {
    st.split[element][species]
}

#[test]
fn the_corundum_fermi_block_loads_and_validates() {
    let fermi = corundum().fermi.as_ref().expect("fermi block");
    assert!((fermi.band_gap_ev - 9.31).abs() < 1e-12);
    assert_eq!(fermi.natives.len(), 2);
    for el in [
        "Mg", "Be", "Si", "Ge", "Ti", "V", "Cr", "Mn", "Fe", "Co", "Ni", "Cu", "Mo", "Ru", "Pd",
    ] {
        assert!(fermi.element(el).is_some(), "{el}");
        assert!(
            ChromophoreCatalogue::global()
                .selectable_elements("corundum")
                .iter()
                .any(|e| e == el),
            "{el} is selectable"
        );
    }
}

#[test]
fn shares_add_up_to_one_and_the_higher_valence_wins_below_its_level() {
    let fe = corundum()
        .fermi
        .as_ref()
        .and_then(|f| f.element("Fe"))
        .expect("Fe");
    let kt = super::K_B_EV * 2300.0;
    for ef in [0.0, 1.0, 2.0, 3.0, 4.0, 4.6, 5.0, 7.0, 9.31] {
        let s = shares_at(fe, ef, kt);
        assert!((s.iter().sum::<f64>() - 1.0).abs() < 1e-12, "{ef}: {s:?}");
    }
    // Fe2+ / Fe3+ / Fe4+: Fe3+ between the two levels, Fe2+ above 4.6 eV, Fe4+ below 1.97 eV.
    assert!(shares_at(fe, 3.3, kt)[1] > 0.99);
    assert!(shares_at(fe, 6.0, kt)[0] > 0.99);
    assert!(shares_at(fe, 1.0, kt)[2] > 0.99);
    // At the level itself the two neighbours are equal.
    let at = shares_at(fe, 4.6, kt);
    assert!((at[0] - at[1]).abs() < 1e-9, "{at:?}");
}

#[test]
fn shares_add_up_to_one_at_a_low_temperature_too() {
    let fe = corundum()
        .fermi
        .as_ref()
        .and_then(|f| f.element("Fe"))
        .expect("Fe");
    let kt = super::K_B_EV * 1000.0;
    for ef in [0.0, 1.0, 3.3, 4.6, 6.0, 9.31] {
        let s = shares_at(fe, ef, kt);
        assert!((s.iter().sum::<f64>() - 1.0).abs() < 1e-12, "{ef}: {s:?}");
    }
}

#[test]
fn undoped_sapphire_moves_up_as_the_atmosphere_gets_more_reducing() {
    let ef = |a| state(&[], input(a), &[]).ef_ev;
    let (red, neu, oxi, ox2) = (
        ef(Atmosphere::Reducing),
        ef(Atmosphere::Neutral),
        ef(Atmosphere::Oxidizing),
        ef(Atmosphere::StronglyOxidizing),
    );
    assert!(
        red > neu && neu > oxi && oxi > ox2,
        "{red} {neu} {oxi} {ox2}"
    );
    // The twin: 5.61, 4.77, 4.11, 4.03 eV at 2300 K.
    for (got, want) in [(red, 5.61), (neu, 4.77), (oxi, 4.11), (ox2, 4.03)] {
        assert!((got - want).abs() < 0.03, "{got} vs {want}");
    }
    // Undoped sapphire is a clean crystal.
    let st = state(&[], input(Atmosphere::Neutral), &[]);
    assert_eq!(st.check.verdict, Verdict::Pass, "{:?}", st.check);
    assert!(st.vacancies_ppma < 1.0, "{}", st.vacancies_ppma);
}

#[test]
fn acceptors_lower_and_donors_raise_the_fermi_level() {
    let base = state(&[("Ti", 50.0)], input(Atmosphere::Neutral), &[]).ef_ev;
    let mg = state(
        &[("Ti", 50.0), ("Mg", 200.0)],
        input(Atmosphere::Neutral),
        &[],
    )
    .ef_ev;
    let si = state(
        &[("Ti", 50.0), ("Si", 50.0)],
        input(Atmosphere::Neutral),
        &[],
    )
    .ef_ev;
    assert!(mg < base && base < si, "{mg} {base} {si}");
}

#[test]
fn the_charge_states_follow_the_known_chemistry() {
    // Ti grown in argon is mostly Ti3+ (pink Ti:sapphire); oxidized it is Ti4+.
    let ti = state(&[("Ti", 100.0)], input(Atmosphere::Neutral), &[]);
    assert!(share(&ti, "Ti", "Ti3+") > 0.8, "{:?}", ti.split["Ti"]);
    let ti_ox = state(
        &[("Ti", 100.0), ("Mg", 150.0)],
        input(Atmosphere::Oxidizing),
        &[],
    );
    assert!(share(&ti_ox, "Ti", "Ti4+") > 0.9, "{:?}", ti_ox.split["Ti"]);
    // Fe 1000 + Ti 100 ppm in argon: some Fe2+ for the blue pair, Ti mostly Ti4+.
    let blue = state(
        &[("Fe", 1000.0), ("Ti", 100.0)],
        input(Atmosphere::Neutral),
        &[],
    );
    let fe2 = share(&blue, "Fe", "Fe2+");
    assert!((0.03..0.3).contains(&fe2), "{fe2}");
    assert!(share(&blue, "Ti", "Ti4+") > 0.9);
    // Nickel: Ni2+ in argon, mostly Ni3+ after the oxygen anneal (GIA 2023).
    let ni = state(&[("Ni", 5.0)], input(Atmosphere::Neutral), &[]);
    assert!(share(&ni, "Ni", "Ni2+") > 0.95);
    let ni_ox = state(
        &[("Ni", 5.0)],
        input(Atmosphere::Neutral),
        &["oxidizing_anneal"],
    );
    assert!(ni_ox.annealed);
    assert!(share(&ni_ox, "Ni", "Ni3+") > 0.6, "{:?}", ni_ox.split["Ni"]);
    // Cobalt grown in air is Co3+ (green), reduced it is Co2+.
    let co = state(&[("Co", 100.0)], input(Atmosphere::Oxidizing), &[]);
    assert!(share(&co, "Co", "Co3+") > 0.8);
    let co_red = state(&[("Co", 100.0)], input(Atmosphere::Reducing), &[]);
    assert!(share(&co_red, "Co", "Co2+") > 0.9);
}

#[test]
fn the_crystal_check_names_its_reasons() {
    // Mg above its solubility: spinel (C1, Fails).
    let mg = state(&[("Mg", 500.0)], input(Atmosphere::Oxidizing), &[]);
    assert_eq!(mg.check.verdict, Verdict::Fails);
    assert!(
        mg.check.reasons.iter().any(|r| r.rule == "C1"),
        "{:?}",
        mg.check
    );
    // Molybdenum: estimated levels and volatility are risks only.
    let mo = state(&[("Mo", 20.0)], input(Atmosphere::Neutral), &[]);
    assert_eq!(mo.check.verdict, Verdict::Risk, "{:?}", mo.check);
    assert!(mo.check.reasons.iter().any(|r| r.rule == "C9"));
    assert!(mo.check.reasons.iter().any(|r| r.rule == "C5"));
    // Palladium is far larger than aluminium.
    let pd = state(&[("Pd", 100.0)], input(Atmosphere::Neutral), &[]);
    assert!(
        pd.check.reasons.iter().any(|r| r.rule == "C6"),
        "{:?}",
        pd.check
    );
    // The reasons come worst first.
    assert!(
        mg.check
            .reasons
            .windows(2)
            .all(|w| w[0].verdict >= w[1].verdict)
    );
}

#[test]
fn a_fixed_fermi_level_reports_the_co_dopant_that_reaches_it() {
    // Nickel grown in air sits at 3.40 eV by itself; the twin reaches 3.3 eV with 19 ppm Mg of
    // the Al sites (7.7 ppma).
    let fixed = FermiInput {
        mode: FermiMode::Fixed { ef_ev: 3.3 },
        ..input(Atmosphere::Oxidizing)
    };
    let st = state(&[("Ni", 5.0)], fixed, &[]);
    assert!((st.ef_ev - 3.3).abs() < 1e-12);
    let reach = st
        .reach
        .as_ref()
        .expect("an acceptor reaches 3.3 eV in air");
    assert!(matches!(reach.element.as_str(), "Mg" | "Be"), "{reach:?}");
    // Adding that amount brings the dopants' own level there.
    let amount = reach.amount;
    let el = reach.element.clone();
    let back = state(
        &[("Ni", 5.0), (el.as_str(), amount)],
        input(Atmosphere::Oxidizing),
        &[],
    );
    assert!(
        (back.natural_ef_ev - 3.3).abs() < 0.02,
        "{}",
        back.natural_ef_ev
    );
    assert!(st.check.reasons.iter().all(|r| r.rule != "C3"));

    // A level no co-dopant reaches fails the check.
    let far = FermiInput {
        mode: FermiMode::Fixed { ef_ev: 0.2 },
        ..input(Atmosphere::Oxidizing)
    };
    let st = state(&[("Ni", 5.0)], far, &[]);
    assert!(st.reach.is_none());
    assert!(
        st.check.reasons.iter().any(|r| r.rule == "C3"),
        "{:?}",
        st.check
    );
    assert_eq!(st.check.verdict, Verdict::Fails);

    // The atmosphere decides what can be reached. In argon the oxygen vacancies take up the
    // acceptors: the twin stops at 3.39 eV with the largest Mg amount and at 3.46 eV with the
    // largest Be amount, so 3.3 eV stays out of reach there.
    let argon = FermiInput {
        mode: FermiMode::Fixed { ef_ev: 3.3 },
        ..input(Atmosphere::Neutral)
    };
    let st = state(&[("Ni", 5.0)], argon, &[]);
    assert!(st.reach.is_none(), "{:?}", st.reach);
    assert!(
        st.check.reasons.iter().any(|r| r.rule == "C3"),
        "{:?}",
        st.check
    );
}

/// [`co_dopant_towards`] for nickel at 5 ppma from the melt in `atmosphere`.
fn nickel_towards(
    atmosphere: Atmosphere,
    target_ef_ev: f64,
    addable: &dyn Fn(&str) -> bool,
) -> CoDopantMove {
    let amounts: BTreeMap<String, f64> = std::iter::once(("Ni".to_string(), 5.0)).collect();
    co_dopant_towards(
        corundum(),
        &amounts,
        &input(atmosphere),
        &[],
        target_ef_ev,
        addable,
    )
    .expect("corundum has a Fermi model")
}

#[test]
fn a_co_dopant_moves_the_fermi_level_towards_a_wanted_one() {
    // The same reach as a fixed Fermi level reports: 3.3 eV for nickel grown in air.
    let fixed = FermiInput {
        mode: FermiMode::Fixed { ef_ev: 3.3 },
        ..input(Atmosphere::Oxidizing)
    };
    let st = state(&[("Ni", 5.0)], fixed, &[]);
    let reach = st
        .reach
        .as_ref()
        .expect("an acceptor reaches 3.3 eV in air");
    let moved = nickel_towards(Atmosphere::Oxidizing, 3.3, &|_| true);
    assert!((moved.natural_ef_ev - st.natural_ef_ev).abs() < 1e-12);
    assert_eq!(moved.co_dopant.as_ref(), Some(reach));
    assert!((moved.ef_ev - 3.3).abs() < 1e-12);
    let amounts: BTreeMap<String, f64> = std::iter::once(("Ni".to_string(), 5.0)).collect();
    let own = natural_ef(corundum(), &amounts, &input(Atmosphere::Oxidizing), &[]);
    assert_eq!(own, Some(st.natural_ef_ev));

    // An acceptor that may not be added leaves the other one.
    let taken = reach.element.clone();
    let other = nickel_towards(Atmosphere::Oxidizing, 3.3, &|id| id != taken);
    let second = other.co_dopant.expect("the other acceptor reaches it too");
    assert!(matches!(second.element.as_str(), "Mg" | "Be"), "{second:?}");
    assert_ne!(second.element, taken);
    assert!(second.ppma >= reach.ppma, "{second:?} against {reach:?}");

    // A level the amounts have by themselves needs no co-dopant.
    let stay = nickel_towards(Atmosphere::Oxidizing, st.natural_ef_ev + 0.01, &|_| true);
    assert_eq!(stay.co_dopant, None);
    assert!((stay.ef_ev - stay.natural_ef_ev).abs() < 1e-12);

    // A higher level takes a donor.
    let up = nickel_towards(Atmosphere::Oxidizing, st.natural_ef_ev + 0.5, &|_| true);
    let donor = up.co_dopant.as_ref().expect("a donor raises the level");
    assert!(matches!(donor.element.as_str(), "Si" | "Ge"), "{donor:?}");
    assert!(up.ef_ev > up.natural_ef_ev, "{up:?}");

    // With nothing to add the level stays where it is.
    let none = nickel_towards(Atmosphere::Oxidizing, 3.3, &|_| false);
    assert_eq!(none.co_dopant, None);
    assert!((none.ef_ev - none.natural_ef_ev).abs() < 1e-12);
}

#[test]
fn a_co_dopant_at_its_bound_comes_as_near_as_it_can() {
    // In argon the oxygen vacancies take up the acceptors: the twin stops at 3.39 eV with the
    // largest Mg amount and at 3.46 eV with the largest Be amount, so 3.3 eV stays out of reach
    // and magnesium at its bound is the nearest.
    let moved = nickel_towards(Atmosphere::Neutral, 3.3, &|_| true);
    let co = moved
        .co_dopant
        .as_ref()
        .expect("an acceptor moves the level");
    assert_eq!(co.element, "Mg");
    let bound = corundum()
        .fermi
        .as_ref()
        .and_then(|f| f.element("Mg"))
        .map(|e| e.max_ppma)
        .expect("Mg is in the model");
    assert!((co.ppma - bound).abs() < 1e-9, "{co:?}");
    assert!((moved.ef_ev - 3.39).abs() < 0.03, "{}", moved.ef_ev);
    assert!(
        3.3 < moved.ef_ev && moved.ef_ev < moved.natural_ef_ev,
        "{moved:?}"
    );
    // The recipe with that amount has that level.
    let back = state(
        &[("Ni", 5.0), ("Mg", co.amount)],
        input(Atmosphere::Neutral),
        &[],
    );
    assert!(
        (back.natural_ef_ev - moved.ef_ev).abs() < 1e-9,
        "{} against {}",
        back.natural_ef_ev,
        moved.ef_ev
    );
}

fn lab_of(recipe: &ColorRecipe) -> [f64; 3] {
    let (tensor, _) = resolve(recipe, ChromophoreCatalogue::global()).expect("resolves");
    body_colors(&tensor, 5.0, Illuminant::D65).unpolarised.lab
}

fn recipe(amounts: &[(&str, f64)], fermi: Option<FermiInput>, treatments: &[&str]) -> ColorRecipe {
    let mut r = ColorRecipe::new("corundum", ChromophoreCatalogue::global().data_version);
    for (id, v) in amounts {
        r.set_amount(id, *v);
    }
    r.treatments = treatments.iter().map(|t| (*t).to_string()).collect();
    r.fermi = fermi;
    r
}

#[test]
fn growth_chemistry_colors_the_stone_through_the_resolver() {
    // Blue sapphire grown in argon.
    let blue = lab_of(&recipe(
        &[("Fe", 1000.0), ("Ti", 100.0)],
        Some(input(Atmosphere::Neutral)),
        &[],
    ));
    assert!(blue[2] < -5.0, "{blue:?}");
    // It is the blue of the same recipe without growth chemistry. The Fe3+ bands were fitted for
    // 0.15 of the iron, and `growth_chemistry_scale` keeps them at that strength now that nearly
    // all of the iron is Fe3+. The twin: dE00 2.0 between the two colors, and 36 without the
    // factor (a dark green stone, b* +23).
    let fixed_split_blue = lab_of(&recipe(&[("Fe", 1000.0), ("Ti", 100.0)], None, &[]));
    let apart = delta_e_2000(blue, fixed_split_blue);
    assert!(
        apart < 5.0,
        "{blue:?} against {fixed_split_blue:?}: dE00 {apart}"
    );
    // Nickel after the oxygen anneal: strong yellow.
    let yellow = lab_of(&recipe(
        &[("Ni", 5.0)],
        Some(input(Atmosphere::Neutral)),
        &["oxidizing_anneal"],
    ));
    assert!(yellow[2] > 20.0, "{yellow:?}");
    // Ti grown in argon is pink (Ti3+).
    let pink = lab_of(&recipe(
        &[("Ti", 150.0)],
        Some(input(Atmosphere::Neutral)),
        &[],
    ));
    assert!(pink[1] > 0.5, "{pink:?}");
    // Without growth chemistry a Ti-only stone is colorless (Ti4+).
    let no_chemistry = lab_of(&recipe(&[("Ti", 150.0)], None, &[]));
    assert!(
        no_chemistry[1].abs() < 0.5 && no_chemistry[2].abs() < 0.5,
        "{no_chemistry:?}"
    );
}

#[test]
fn the_growth_chemistry_field_is_optional_in_saved_recipes() {
    let plain = recipe(&[("Cr", 0.3)], None, &[]);
    let text = toml::to_string(&plain).expect("serializes");
    assert!(!text.contains("fermi"), "{text}");
    let with = recipe(
        &[("Cr", 0.3)],
        Some(FermiInput {
            mode: FermiMode::Fixed { ef_ev: 3.0 },
            atmosphere: Atmosphere::Oxidizing,
            growth: Growth::Flux,
        }),
        &[],
    );
    let text = toml::to_string(&with).expect("serializes");
    let back: ColorRecipe = toml::from_str(&text).expect("parses");
    assert_eq!(back.fermi, with.fermi);
}

/// One way to break a growth chemistry block: what is wrong, and the change that makes it so.
type Breakage = (&'static str, fn(&mut FermiData));

#[test]
fn the_load_check_rejects_numbers_the_model_cannot_use() {
    let good = corundum().fermi.clone().expect("fermi block");
    assert!(good.validate("corundum").is_ok());
    let broken: [Breakage; 8] = [
        ("an oxygen floor above the reference", |f| {
            f.oxygen.min_ev = 1.0;
        }),
        ("a NaN oxygen slope", |f| {
            f.oxygen.slope_ev_per_k = f64::NAN;
        }),
        ("a reference pressure of zero", |f| {
            f.oxygen.ref_po2_atm = 0.0;
        }),
        ("no conduction-band states", |f| {
            f.carriers.nc_300k_cm3 = 0.0;
        }),
        ("a reference level outside the gap", |f| {
            f.reference_ef_ev = -1.0;
        }),
        ("two solubility points at one temperature", |f| {
            f.elements[0].solubility = vec![[1500.0, 10.0], [1500.0, 20.0]];
        }),
        ("a host radius of zero", |f| {
            f.check.host_radius_angstrom = 0.0;
        }),
        ("a native defect without a site density", |f| {
            f.natives[0].sites_cm3 = f64::INFINITY;
        }),
    ];
    for (what, breaker) in broken {
        let mut data = good.clone();
        breaker(&mut data);
        assert!(
            data.validate("corundum").is_err(),
            "{what} must be rejected"
        );
    }
}

#[test]
fn charge_ladder_checks_agree_with_widened_reference_at_integer_extrema() {
    let source = corundum().fermi.as_ref().unwrap();
    for pair in [
        [i32::MIN, i32::MIN + 1],
        [i32::MAX - 1, i32::MAX],
        [i32::MAX, i32::MIN],
        [i32::MIN, i32::MAX],
        [0, 0],
        [1, 0],
        [-1, 1],
        [-1, 0],
    ] {
        let expected = i64::from(pair[1]) - i64::from(pair[0]) == 1;
        let mut data = source.clone();
        data.natives[0].charges = pair.to_vec();
        data.natives[0].levels_ev = vec![1.0];
        data.natives[0].anchor_charge = pair[0];
        assert_eq!(
            data.validate("corundum").is_ok(),
            expected,
            "native {pair:?}"
        );

        let mut data = source.clone();
        data.elements[0].charges = pair.to_vec();
        data.elements[0].levels_ev = vec![1.0];
        data.elements[0].level_tiers = vec!["estimated".to_owned()];
        data.elements[0].species = vec!["first".to_owned(), "second".to_owned()];
        data.elements[0].co_dopant = false;
        assert_eq!(
            data.validate("corundum").is_ok(),
            expected,
            "dopant {pair:?}"
        );
    }
}

#[test]
fn the_oxygen_potential_takes_zero_when_its_floor_lies_above_zero() {
    let mut oxygen = corundum()
        .fermi
        .as_ref()
        .expect("fermi block")
        .oxygen
        .clone();
    oxygen.min_ev = 0.5;
    let mu = oxygen.at(2000.0, 1e-6);
    assert!(mu.abs() < 1e-12, "{mu}");
}

#[test]
fn a_solubility_far_outside_its_measurements_only_warns() {
    // A flux settles at 1500 K, 493 K below magnesium's lowest measured point. The continued
    // line gives under 1 ppma there, which no source backs: the rule warns and does not fail.
    let flux = FermiInput {
        growth: Growth::Flux,
        ..input(Atmosphere::Oxidizing)
    };
    let st = state(&[("Mg", 20.0)], flux, &[]);
    let c1 = st
        .check
        .reasons
        .iter()
        .find(|r| r.rule == "C1")
        .expect("magnesium is over its extrapolated solubility");
    assert_eq!(c1.verdict, Verdict::Risk, "{c1:?}");
    assert!(c1.text.contains("extrapolated"), "{}", c1.text);
}

#[test]
fn an_anneal_sets_the_conditions_whatever_the_recipe_holds() {
    // The reducing anneal names Fe and Ti for its fixed effects. With growth chemistry its
    // atmosphere and temperature act on a nickel stone too, and nothing is skipped.
    let amounts = [("Ni", 20.0)];
    let grown = input(Atmosphere::Oxidizing);
    let nickel = recipe(&amounts, Some(grown), &["reducing_anneal"]);
    let (_, warnings) = resolve(&nickel, ChromophoreCatalogue::global()).expect("resolves");
    assert!(
        !warnings
            .iter()
            .any(|w| matches!(w, ResolveWarning::TreatmentSkipped { .. })),
        "{warnings:?}"
    );
    let st = state(&amounts, grown, &["reducing_anneal"]);
    assert!(st.annealed);
    assert_eq!(st.atmosphere, Atmosphere::Reducing);
}
