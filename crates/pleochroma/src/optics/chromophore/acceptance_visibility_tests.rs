//! The visible absorbance of every offered chromophore and treatment of the catalogue, the
//! helpers of the offered-entry acceptance test and the print that lists every row.

use super::{
    acceptance_support::{FERMI_LEVELS_EV, cat},
    resolve::{apply_treatments, clamped_amounts, effective_concentration, resolve_unbudgeted},
    *,
};
use crate::optics::absorption::AbsorptionBand;

/// 5 mm^-1 nm over 380..=780 nm of the strongest ray: a peak of 0.1 mm^-1 over about 50 nm.
pub(super) const VISIBLE_ABSORBANCE_MM_NM: f64 = 5.0;

/// A row of the print: the entry's name, its value and the recipe kind that gave the value.
type Row = (String, f64, String);

/// Integrated absorbance (mm^-1 nm) over 380..=780 nm in 0.1 nm steps of every eigenmode of
/// `recipe` resolved with `catalogue` without the band budget (o, e and, for a biaxial host,
/// beta); `None` when the recipe does not resolve.
fn ray_integrals(recipe: &ColorRecipe, catalogue: &ChromophoreCatalogue) -> Option<Vec<f64>> {
    let tensor = resolve_unbudgeted(recipe, catalogue).ok()?;
    let integral = |bands: &[AbsorptionBand]| {
        (3800_u16..=7800)
            .map(|i| {
                let nm = f32::from(i) * 0.1;
                bands.iter().map(|b| f64::from(b.evaluate(nm))).sum::<f64>()
            })
            .sum::<f64>()
            * 0.1
    };
    Some(
        [
            Some(&tensor.o_ray),
            Some(&tensor.e_ray),
            tensor.beta_ray.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(|bands| integral(bands.as_slice()))
        .collect(),
    )
}

/// The integrated absorbance of the strongest ray of a recipe that must resolve, without the
/// band budget.
pub(super) fn integrated_alpha_unbudgeted(recipe: &ColorRecipe) -> f64 {
    ray_integrals(recipe, cat())
        .and_then(|rays| rays.into_iter().reduce(f64::max))
        .expect("resolves")
}

/// The top of the `conc_typical` range of `c`.
fn top_of_typical(c: &ChromophoreData) -> Option<f64> {
    c.conc_typical.map(|[_, hi]| hi)
}

/// The recipe amount of `element` at the top of the typical ranges of the offered chromophores
/// it drives (the largest, in the element's recipe unit, within the element's `conc_max`); an
/// end member gives the top of its own range. `None` when nothing offered is driven by it.
fn top_amount(host: &HostData, element: &str) -> Option<f64> {
    let Some(unit) = host.element_unit(element) else {
        return host
            .chromophores
            .iter()
            .filter(|c| c.end_member.as_deref() == Some(element))
            .filter_map(top_of_typical)
            .reduce(f64::max);
    };
    let n_in = host.n_site_for_unit(&unit);
    let top = host
        .chromophores
        .iter()
        .filter(|c| c.is_offered() && c.elements.iter().any(|e| e == element))
        .filter_map(|c| top_of_typical(c).map(|hi| hi * host.n_site_for_unit(&c.conc_unit) / n_in))
        .reduce(f64::max)?;
    Some(top.min(host.element_conc_max(element)))
}

/// A recipe of `host` with every element of `elements` at [`top_amount`].
fn recipe_at_top(host: &HostData, elements: &[String]) -> ColorRecipe {
    let mut recipe = ColorRecipe::new(&host.id, cat().data_version);
    for element in elements {
        if let Some(amount) = top_amount(host, element) {
            recipe.set_amount(element, amount);
        }
    }
    recipe
}

/// The elements of `c` and of the partners its pairing needs.
fn driving_elements(c: &ChromophoreData) -> Vec<String> {
    let mut elements = c.elements.clone();
    elements.extend(c.pair_elements().into_iter().map(str::to_owned));
    elements.sort();
    elements.dedup();
    elements
}

/// The elements a treatment acts on: its precursors, the elements of its effects and the elements
/// (with their partners) of the centres it creates or bleaches.
fn treatment_elements(host: &HostData, treatment: &TreatmentData) -> Vec<String> {
    let mut elements = treatment.requires.clone();
    // A growth treatment names its precursors in `growth_requires` (Be of the
    // beryllium diffusion), not in `requires`.
    elements.extend(treatment.growth_requires.clone());
    for effect in &treatment.effects {
        elements.extend(effect.element.clone());
        elements.extend(effect.from.clone());
        let target = effect
            .centre_id
            .as_deref()
            .and_then(|id| host.chromophores.iter().find(|c| c.id == id));
        if let Some(centre) = target {
            elements.extend(driving_elements(centre));
        }
    }
    elements.sort();
    elements.dedup();
    elements
}

/// The treatments of `host` that must be applied before `treatment` so that the species it
/// consumes holds atoms: a treatment with a species precursor that the host's default valence
/// split leaves empty needs the `valence_shift` that fills the species (the NV anneal consumes
/// `Ns0`, which `isolated_nitrogen_type_ib` makes from the A aggregates). The
/// precursor inventory is part of the treatment model, so the walk applies the prerequisite.
fn enabling_treatments(host: &HostData, treatment: &TreatmentData) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for precursor in treatment
        .effects
        .iter()
        .filter_map(|e| e.precursor.as_ref())
    {
        let held = host
            .valence_split
            .get(&precursor.element)
            .and_then(|species| species.get(&precursor.species))
            .is_some_and(|share| *share > 0.0);
        if held {
            continue;
        }
        let shifter = host.treatments.iter().find(|candidate| {
            candidate.effects.iter().any(|effect| {
                effect.effect_type == "valence_shift"
                    && effect.element.as_deref() == Some(precursor.element.as_str())
                    && effect.to.as_deref() == Some(precursor.species.as_str())
            })
        });
        if let Some(shifter) = shifter
            && !ids.contains(&shifter.id)
        {
            ids.push(shifter.id.clone());
        }
    }
    ids
}

/// The recipe ids that set the amount of `c`: its end-member id, else its own elements.
fn own_ids(c: &ChromophoreData) -> Vec<String> {
    c.end_member
        .as_ref()
        .map_or_else(|| c.elements.clone(), |id| vec![id.clone()])
}

/// Whether `c` is a pair of one element with itself under a product or random law (its
/// concentration grows with the square of that element's amount).
fn is_square_pair(c: &ChromophoreData) -> bool {
    matches!(c.pairing.as_deref(), Some("random" | "product"))
        && c.partners.len() == 2
        && species_element(&c.partners[0]) == species_element(&c.partners[1])
}

/// The effective concentration of `c` in its own unit under `recipe`.
fn effective_in_own_unit(host: &HostData, c: &ChromophoreData, recipe: &ColorRecipe) -> f64 {
    let mut warnings = Vec::new();
    let amounts = clamped_amounts(host, recipe, &mut warnings).expect("valid recipe amounts");
    let treated = apply_treatments(host, recipe, &amounts, &mut warnings);
    effective_concentration(host, c, &amounts, &treated)
}

/// Scales the amounts of the own elements of `c` down until its effective concentration lies at
/// the top of its `conc_typical` (at most 8 rounds); a recipe already inside the range stays.
fn scale_into_range(host: &HostData, c: &ChromophoreData, recipe: &mut ColorRecipe) {
    let Some(top) = top_of_typical(c) else {
        return;
    };
    for _ in 0..8 {
        let c_eff = effective_in_own_unit(host, c, recipe);
        if !(c_eff.is_finite() && c_eff > top * 1.001) {
            return;
        }
        let ratio = top / c_eff;
        let factor = if is_square_pair(c) {
            ratio.sqrt()
        } else {
            ratio
        };
        for id in own_ids(c) {
            let amount = recipe.amount(&id);
            recipe.set_amount(&id, amount * factor);
        }
    }
}

/// The name of a growth method in the print.
const fn growth_name(growth: Growth) -> &'static str {
    match growth {
        Growth::Melt => "melt",
        Growth::Flux => "flux",
    }
}

/// Every growth chemistry the UI offers: the Fermi level from the dopants for every atmosphere
/// and growth method, then the fixed levels of [`FERMI_LEVELS_EV`]; each with its print label.
fn fermi_inputs() -> Vec<(FermiInput, String)> {
    let mut inputs = Vec::new();
    for atmosphere in Atmosphere::ALL {
        for growth in [Growth::Melt, Growth::Flux] {
            let input = FermiInput {
                mode: FermiMode::FromDopants,
                atmosphere,
                growth,
            };
            let label = format!(
                "fermi from_dopants {} {}",
                atmosphere.id(),
                growth_name(growth)
            );
            inputs.push((input, label));
        }
    }
    for ef_ev in FERMI_LEVELS_EV {
        let input = FermiInput {
            mode: FermiMode::Fixed { ef_ev },
            ..Default::default()
        };
        inputs.push((input, format!("fermi fixed {ef_ev}")));
    }
    inputs
}

/// Whether `treatment` can switch `c` on: it creates the centre, or shifts its element to the
/// valence of `c`.
fn switches_on(treatment: &TreatmentData, c: &ChromophoreData) -> bool {
    treatment
        .effects
        .iter()
        .any(|effect| match effect.effect_type.as_str() {
            "create_centre" => effect.centre_id.as_deref() == Some(c.id.as_str()),
            "valence_shift" => {
                effect.to.is_some()
                    && effect.to == c.valence
                    && effect
                        .element
                        .as_ref()
                        .is_some_and(|element| c.elements.contains(element))
            }
            _ => false,
        })
}

/// The recipes that can hold `c` inside its `conc_typical`, each with the kind that names it in
/// the print: the plain recipe, one per treatment that switches `c` on and one per growth
/// chemistry of a host with a Fermi model.
fn candidates(host: &HostData, c: &ChromophoreData) -> Vec<(ColorRecipe, String)> {
    let own = c
        .end_member
        .as_ref()
        .map_or_else(|| driving_elements(c), |id| vec![id.clone()]);
    let plain = recipe_at_top(host, &own);
    let mut out = vec![(plain.clone(), "plain".to_owned())];
    for treatment in host.treatments.iter().filter(|t| switches_on(t, c)) {
        let mut elements = own.clone();
        elements.extend(treatment_elements(host, treatment));
        let mut recipe = recipe_at_top(host, &elements);
        recipe.treatments = enabling_treatments(host, treatment);
        recipe.treatments.push(treatment.id.clone());
        out.push((recipe, format!("+{}", treatment.id)));
    }
    if host.fermi.is_some() {
        for (input, label) in fermi_inputs() {
            let mut recipe = plain.clone();
            recipe.fermi = Some(input);
            out.push((recipe, label));
        }
    }
    for (recipe, _) in &mut out {
        scale_into_range(host, c, recipe);
    }
    out
}

/// The catalogue with every band of the chromophore silenced: peak coefficients that are set
/// become 0 and the quadratic terms go. The entry stays offered, so units, bounds and treatments
/// of the recipe are unchanged and only its own absorbance is missing.
fn silenced_catalogue(host_id: &str, chromophore_id: &str) -> ChromophoreCatalogue {
    let mut silenced = cat().clone();
    let target = silenced
        .hosts
        .iter_mut()
        .find(|h| h.id == host_id)
        .and_then(|h| h.chromophores.iter_mut().find(|c| c.id == chromophore_id));
    if let Some(c) = target {
        for band in &mut c.bands {
            if band.peak_coeff.is_some() {
                band.peak_coeff = Some(0.0);
            }
            band.quadratic_coeff = None;
        }
    }
    silenced
}

/// The own absorbance of the silenced chromophore under `recipe`: the largest over the rays of
/// the integral with the catalogue minus the integral with `silenced`; `None` when the recipe
/// does not resolve.
fn own_visibility(recipe: &ColorRecipe, silenced: &ChromophoreCatalogue) -> Option<f64> {
    let with = ray_integrals(recipe, cat())?;
    let without = ray_integrals(recipe, silenced)?;
    with.into_iter()
        .zip(without)
        .map(|(a, b)| a - b)
        .reduce(f64::max)
}

/// The largest change over the rays of the integral between two recipes; `None` when either
/// does not resolve.
fn largest_change(before: &ColorRecipe, after: &ColorRecipe) -> Option<f64> {
    let before = ray_integrals(before, cat())?;
    let after = ray_integrals(after, cat())?;
    before
        .into_iter()
        .zip(after)
        .map(|(a, b)| (b - a).abs())
        .reduce(f64::max)
}

/// A row; a recipe that does not resolve gives `NaN`, a suffixed name and the kind `none`.
fn visibility_row(name: String, best: Option<(f64, String)>) -> Row {
    match best {
        Some((value, via)) => (name, value, via),
        None => (
            format!("{name} (does not resolve)"),
            f64::NAN,
            "none".to_owned(),
        ),
    }
}

/// The larger of two `(value, via)` pairs; the first one on a tie.
fn larger(a: (f64, String), b: (f64, String)) -> (f64, String) {
    if b.0 > a.0 { b } else { a }
}

/// The change a treatment makes: on the recipe of the elements it acts on and, for a treatment
/// with Fermi conditions on a host with a Fermi model, on the recipe of every offered chromophore
/// with a valence (and the treatment's precursors) under every growth chemistry from the
/// dopants; the largest change found, with the recipe kind that gave it.
fn treatment_best(
    host: &HostData,
    treatment: &TreatmentData,
    dopant_inputs: &[(FermiInput, String)],
) -> Option<(f64, String)> {
    let mut plain = recipe_at_top(host, &treatment_elements(host, treatment));
    plain.treatments = enabling_treatments(host, treatment);
    let mut treated = plain.clone();
    treated.treatments.push(treatment.id.clone());
    let mut best = largest_change(&plain, &treated).map(|v| (v, "plain".to_owned()));
    if treatment.fermi.is_none() || host.fermi.is_none() {
        return best;
    }
    for c in host
        .chromophores
        .iter()
        .filter(|c| c.is_offered() && c.valence.is_some())
    {
        let mut elements = treatment.requires.clone();
        elements.extend(treatment.growth_requires.clone());
        elements.extend(driving_elements(c));
        let base = recipe_at_top(host, &elements);
        for (input, label) in dopant_inputs {
            let mut before = base.clone();
            before.fermi = Some(*input);
            let mut after = before.clone();
            after.treatments.push(treatment.id.clone());
            if let Some(change) = largest_change(&before, &after) {
                let found = (change, label.clone());
                best = Some(match best {
                    Some(current) => larger(current, found),
                    None => found,
                });
            }
        }
    }
    best
}

/// The visible absorbance every offered entry of the catalogue adds inside its own `conc_typical`
/// (`<host>/<chromophore id>`: the largest over the rays of the integrated absorbance of the
/// recipe with the entry's bands minus the same recipe with them silenced, for the best recipe
/// that can hold the entry: plain, with a treatment that switches it on, or with a growth
/// chemistry; end members by their end-member id) and the change of every treatment
/// (`<host>/+<treatment id>`: the largest change over the rays when the treatment is applied to
/// the recipe of the elements it acts on, or under a growth chemistry).
fn visibility_rows() -> Vec<Row> {
    let dopant_inputs: Vec<(FermiInput, String)> = fermi_inputs()
        .into_iter()
        .filter(|(input, _)| input.mode == FermiMode::FromDopants)
        .collect();
    let mut rows = Vec::new();
    for host in &cat().hosts {
        let offered = host
            .chromophores
            .iter()
            .filter(|c| c.is_offered() && c.conc_typical.is_some());
        for c in offered {
            let silenced = silenced_catalogue(&host.id, &c.id);
            let best = candidates(host, c)
                .into_iter()
                .filter_map(|(recipe, via)| own_visibility(&recipe, &silenced).map(|v| (v, via)))
                .reduce(larger);
            rows.push(visibility_row(format!("{}/{}", host.id, c.id), best));
        }
        for treatment in &host.treatments {
            let best = treatment_best(host, treatment, &dopant_inputs);
            rows.push(visibility_row(
                format!("{}/+{}", host.id, treatment.id),
                best,
            ));
        }
    }
    rows
}

/// The entries below [`VISIBLE_ABSORBANCE_MM_NM`] that are faint by nature and the reference-only
/// entries: (row name, measured value rounded up to 3 decimals, reason naming the source line of
/// `chromophores.toml`). An entry that rises to the limit must leave the list.
const FAINT_BY_NATURE: &[(&str, f64, &str)] = &[
    (
        "spinel/Mn2+",
        0.260,
        "one spin-forbidden line of tetrahedral Mn2+, 400 cm^-1 wide, 0.001 cm^-1 per ppm \
         (chromophores.toml:5130-5135)",
    ),
    (
        "garnet_grossular/Mn2+ (grossular trace)",
        0.985,
        "spin-forbidden Mn2+ trace, one 500 cm^-1 line at 430 nm, marked estimate \
         (chromophores.toml:3564-3570)",
    ),
    (
        "feldspar/Fe3+",
        2.345,
        "one weak estimated Fe3+ band as a pale tint, the color of these stones is structure \
         (chromophores.toml:6172, 6180-6186)",
    ),
    (
        "zircon/U4+",
        3.189,
        "two Lorentzian lines 20 and 40 cm^-1 wide: spectroscope lines, no body color \
         (chromophores.toml:6009-6022)",
    ),
    (
        "corundum/Pd2+",
        3.793,
        "one 400 nm band with the weak anchor, described as \"weak yellow\" \
         (chromophores.toml:2133-2142)",
    ),
    (
        "diamond/550 nm plastic-deformation band (pink/brown)",
        0.0,
        "reference only: no recipe switches the entry on (resolve_tests.rs REFERENCE_ONLY; \
         chromophores.toml:3114)",
    ),
    (
        "diamond/Hydrogen-related 480 nm band (chameleon, olive)",
        0.0,
        "reference only: no recipe switches the entry on (resolve_tests.rs REFERENCE_ONLY; \
         chromophores.toml:3147)",
    ),
    (
        "zircon/brown centre (natural / LWUV-induced)",
        0.0,
        "reference only: no recipe switches the entry on (resolve_tests.rs REFERENCE_ONLY; \
         chromophores.toml:6063)",
    ),
];

/// The number of rows of the catalogue walk.
const EXPECTED_ROWS: usize = 131;

/// Rows whose helper fixes the walk must show: they exist and reach the limit.
const MUST_BE_VISIBLE: [&str; 5] = [
    "benitoite/Fe2+-Ti4+ IVCT",
    "tanzanite/+air_anneal_550",
    "quartz/Fe4+ (amethyst centre)",
    "zircon/blue centre (heat-treated)",
    "garnet_andradite/Fe3+ (andradite)",
];

/// The violations of the list itself: duplicates and empty reasons.
fn list_violations() -> Vec<String> {
    let mut problems = Vec::new();
    for (i, (name, _, reason)) in FAINT_BY_NATURE.iter().enumerate() {
        if FAINT_BY_NATURE[..i]
            .iter()
            .any(|(other, _, _)| other == name)
        {
            problems.push(format!("{name}: listed twice"));
        }
        if reason.trim().is_empty() {
            problems.push(format!("{name}: empty reason"));
        }
    }
    problems
}

/// The violations of the rows against the limit and the list.
fn row_violations(rows: &[Row]) -> Vec<String> {
    let mut problems = Vec::new();
    for (name, value, _) in rows {
        let listed = FAINT_BY_NATURE.iter().find(|(n, _, _)| n == name);
        match listed {
            None if !(value.is_finite() && *value >= VISIBLE_ABSORBANCE_MM_NM) => {
                problems.push(format!(
                    "{name}: {value:.3} is below {VISIBLE_ABSORBANCE_MM_NM} and not listed"
                ));
            }
            Some((_, expected, _))
                if !(*value < VISIBLE_ABSORBANCE_MM_NM
                    && *value <= *expected
                    && (value - expected).abs() <= 0.002) =>
            {
                problems.push(format!(
                    "{name}: {value:.3} does not match the listed {expected:.3} below the limit"
                ));
            }
            _ => {}
        }
    }
    for (name, _, _) in FAINT_BY_NATURE {
        if !rows.iter().any(|(n, _, _)| n == name) {
            problems.push(format!("{name}: listed but no row of that name"));
        }
    }
    problems
}

/// The violations of the rows that prove the helper fixes.
fn helper_violations(rows: &[Row]) -> Vec<String> {
    let mut problems = Vec::new();
    for name in MUST_BE_VISIBLE {
        match rows.iter().find(|(n, _, _)| n == name) {
            Some((_, value, _)) if *value >= VISIBLE_ABSORBANCE_MM_NM => {}
            Some((_, value, _)) => problems.push(format!("{name}: {value:.3} is below the limit")),
            None => problems.push(format!("{name}: no row")),
        }
    }
    let brown = "zircon/brown centre (natural / LWUV-induced)";
    match rows.iter().find(|(n, _, _)| n == brown) {
        Some((_, value, _)) if *value == 0.0 => {}
        Some((_, value, _)) => problems.push(format!("{brown}: {value:.3} is not 0")),
        None => problems.push(format!("{brown}: no row")),
    }
    problems
}

/// Every offered chromophore and treatment of the catalogue adds at least
/// [`VISIBLE_ABSORBANCE_MM_NM`] inside its own `conc_typical`, or is listed in
/// [`FAINT_BY_NATURE`] with its measured value. The rare-earth rows of YAG, GGG and cubic zirconia
/// (`ggg/Nd3+`, `yag/Ho3+`, `yag/Nd3+`, `yag/Er3+`, `cubic_zirconia/Ho3+`) are not listed: their
/// coefficients are stated per ppm of all atoms and they pass the floor like every other row.
#[test]
fn every_offered_chromophore_and_treatment_is_visible_inside_conc_typical_or_listed_as_faint() {
    let rows = visibility_rows();
    let mut problems = Vec::new();
    if rows.len() != EXPECTED_ROWS {
        problems.push(format!("{} rows, expected {EXPECTED_ROWS}", rows.len()));
    }
    for required in [
        "diamond/+irradiation_anneal_h3",
        "diamond/+isolated_nitrogen_type_ib",
    ] {
        if !rows.iter().any(|(n, _, _)| n == required) {
            problems.push(format!("{required}: no row"));
        }
    }
    if !rows
        .iter()
        .any(|(n, _, _)| n.starts_with("quartz/") && n.contains("Ti4+"))
    {
        problems.push("quartz Fe-Ti pair: no row".to_owned());
    }
    problems.extend(list_violations());
    problems.extend(row_violations(&rows));
    problems.extend(helper_violations(&rows));
    assert!(
        problems.is_empty(),
        "visibility violations:\n{}",
        problems.join("\n")
    );
}

/// Prints the visible absorbance of every offered chromophore and treatment, sorted
/// by value, each with the recipe kind that gave it.
#[test]
#[ignore = "visibility print; run on request"]
fn print_the_visible_absorbance_of_every_offered_entry() {
    let mut rows = visibility_rows();
    rows.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    println!("visibility rows {}", rows.len());
    for (name, value, via) in &rows {
        println!("visibility {name} {value:.3} via {via}");
    }
}
