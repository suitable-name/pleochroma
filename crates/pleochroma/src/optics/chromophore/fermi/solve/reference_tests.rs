use super::*;

/// Independent charge sum with explicit species populations and scaled Boltzmann weights.
fn reference_charge(model: &Model<'_>, co: &FermiElementData, extra_ppma: f64, ef: f64) -> f64 {
    let fixed = |el: &FermiElementData| {
        let mut energy = 0.0;
        let mut energies = vec![energy];
        for &level in &el.levels_ev {
            energy += ef - level;
            energies.push(energy);
        }
        let minimum = energies.iter().copied().fold(f64::INFINITY, f64::min);
        let mut total = 0.0;
        let mut charged = 0.0;
        for (energy, &q) in energies.into_iter().zip(&el.charges) {
            let weight = ((minimum - energy) / model.kt).exp();
            total += weight;
            charged = weight.mul_add(f64::from(q), charged);
        }
        charged / total
    };
    let dopants = model
        .dopants
        .iter()
        .map(|&(el, density)| density * fixed(el))
        .sum::<f64>();
    let natives = model
        .natives(ef)
        .iter()
        .flatten()
        .map(|&(charge, population)| f64::from(charge) * population)
        .sum::<f64>();
    let holes = model.nv * (-ef / model.kt).exp();
    let electrons = model.nc * ((ef - model.fermi.band_gap_ev) / model.kt).exp();
    (extra_ppma * model.per_ppma).mul_add(fixed(co), dopants + natives + holes - electrons)
}

fn bracketed_level(model: &Model<'_>, co: &FermiElementData, extra_ppma: f64) -> f64 {
    let (mut lo, mut hi) = (0.0, model.fermi.band_gap_ev);
    for _ in 0..96 {
        let mid = f64::midpoint(lo, hi);
        if reference_charge(model, co, extra_ppma, mid) > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    f64::midpoint(lo, hi)
}

#[test]
fn affine_co_dopant_reach_matches_an_independent_charge_bracket() {
    let cat = super::super::super::ChromophoreCatalogue::global();
    let host = cat.host("corundum").unwrap();
    let fermi = host.fermi.as_ref().unwrap();
    let amounts = BTreeMap::from([("Ni".to_owned(), 5.0)]);
    let mg = fermi.element("Mg").unwrap();
    let target = 3.3;
    for atmosphere in [Atmosphere::Oxidizing, Atmosphere::Neutral] {
        let input = FermiInput {
            atmosphere,
            ..FermiInput::default()
        };
        let state = setup(host, fermi, &amounts, &input, &[]);
        let model = state.ctx.model(&state.ppma);
        let room = mg.max_ppma;
        let at_bound = bracketed_level(&model, mg, room);
        let mut expected = room;
        if at_bound <= target {
            let mut low = 0.0;
            for _ in 0..64 {
                let middle = f64::midpoint(low, expected);
                if bracketed_level(&model, mg, middle) <= target {
                    expected = middle;
                } else {
                    low = middle;
                }
            }
        }
        let result =
            co_dopant_towards(host, &amounts, &input, &[], target, &|id| id == "Mg").unwrap();
        let actual = result.co_dopant.unwrap().ppma;
        assert!((actual - expected).abs() <= 1e-8 * expected.max(1.0));
        let level = bracketed_level(&model, mg, actual);
        assert!((level - result.ef_ev).abs() < 1e-10);
        let scale = model.per_ppma * actual.max(1.0);
        let charge = reference_charge(&model, mg, actual, level);
        assert!(charge.abs() <= 1e-9 * scale, "{charge} with {scale}");
    }
}

#[test]
fn nearly_charge_neutral_co_dopant_cannot_fabricate_an_interior_reach() {
    let cat = super::super::super::ChromophoreCatalogue::global();
    let host = cat.host("corundum").unwrap();
    let fermi = host.fermi.as_ref().unwrap();
    let input = FermiInput::default();
    let setup = setup(host, fermi, &BTreeMap::new(), &input, &[]);
    let model = setup.ctx.model(&setup.ppma);
    let mut weak = fermi.element("Mg").unwrap().clone();
    weak.charges = vec![-1, 0];
    weak.levels_ev = vec![100.0_f64.mul_add(model.kt, fermi.band_gap_ev)];
    let natural = model.neutral_ef();
    let target = natural - 0.5;
    let room = weak.max_ppma;
    assert!(mean_charge(&weak, target, model.kt).abs() < 1e-12);
    assert!((bracketed_level(&model, &weak, room) - natural).abs() < 1e-10);
    assert_eq!(model.addition_at(&weak, target, room, true), room);
}
