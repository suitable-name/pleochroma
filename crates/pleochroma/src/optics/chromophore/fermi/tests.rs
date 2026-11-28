//! The Fermi model on the corundum data: reference levels, charge states, the crystal check,
//! the fixed-level reach and the resolver path. The expected numbers come from an independent
//! Python twin of the same formulas run on the same data (2026-11-27).

use std::collections::BTreeMap;

use super::{Atmosphere, FermiInput, FermiMode, FermiState, Growth, Verdict, shares_at, solve};
use crate::{
    color::body_color::{Illuminant, body_colors},
    optics::chromophore::{ChromophoreCatalogue, ColorRecipe, HostData, resolve},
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
    // Molybdenum: estimated levels (C9) and volatility (C5) are risks only.
    let mo = state(&[("Mo", 20.0)], input(Atmosphere::Neutral), &[]);
    assert_eq!(mo.check.verdict, Verdict::Risk, "{:?}", mo.check);
    assert!(mo.check.reasons.iter().any(|r| r.rule == "C9"));
    assert!(mo.check.reasons.iter().any(|r| r.rule == "C5"));
    // Palladium is far larger than aluminium (C6).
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
    let fixed = FermiInput {
        mode: FermiMode::Fixed { ef_ev: 3.3 },
        ..input(Atmosphere::Neutral)
    };
    let st = state(&[("Ni", 5.0)], fixed, &[]);
    assert!((st.ef_ev - 3.3).abs() < 1e-12);
    let reach = st.reach.as_ref().expect("an acceptor reaches 3.3 eV");
    assert!(matches!(reach.element.as_str(), "Mg" | "Be"), "{reach:?}");
    // Adding that amount brings the dopants' own level there.
    let amount = reach.amount;
    let el = reach.element.clone();
    let back = state(
        &[("Ni", 5.0), (el.as_str(), amount)],
        input(Atmosphere::Neutral),
        &[],
    );
    assert!(
        (back.natural_ef_ev - 3.3).abs() < 0.02,
        "{}",
        back.natural_ef_ev
    );
    assert!(st.check.reasons.iter().all(|r| r.rule != "C3"));

    // A level no co-dopant reaches fails the check (C3).
    let far = FermiInput {
        mode: FermiMode::Fixed { ef_ev: 0.2 },
        ..input(Atmosphere::Neutral)
    };
    let st = state(&[("Ni", 5.0)], far, &[]);
    assert!(st.reach.is_none());
    assert!(
        st.check.reasons.iter().any(|r| r.rule == "C3"),
        "{:?}",
        st.check
    );
    assert_eq!(st.check.verdict, Verdict::Fails);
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
    // Nickel after the oxygen anneal: strong yellow.
    let yellow = lab_of(&recipe(
        &[("Ni", 5.0)],
        Some(input(Atmosphere::Neutral)),
        &["oxidizing_anneal"],
    ));
    assert!(yellow[2] > 20.0, "{yellow:?}");
    // Ti grown in argon is pink (Ti3+), now reachable.
    let pink = lab_of(&recipe(
        &[("Ti", 150.0)],
        Some(input(Atmosphere::Neutral)),
        &[],
    ));
    assert!(pink[1] > 0.5, "{pink:?}");
    // Without growth chemistry a Ti-only stone stays colorless (Ti4+), as before.
    let legacy = lab_of(&recipe(&[("Ti", 150.0)], None, &[]));
    assert!(legacy[1].abs() < 0.5 && legacy[2].abs() < 0.5, "{legacy:?}");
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
