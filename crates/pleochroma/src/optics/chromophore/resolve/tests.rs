//! Tests of the forward model: pairing laws, reachability, suspect data. The shared helpers
//! (`cat`, `peak_near`, `data_band`, `fixture`) are used by `resolve_treatment_tests.rs` too.

use super::*;

pub(super) fn cat() -> &'static ChromophoreCatalogue {
    ChromophoreCatalogue::global()
}

pub(super) fn peak_near(bands: &[AbsorptionBand], nm: f32) -> Option<f32> {
    bands
        .iter()
        .find(|b| (b.center_nm - nm).abs() < 1.0)
        .map(|b| b.peak)
}

#[test]
fn a_merged_pair_keeps_the_area_and_sits_between_its_inputs() {
    use crate::optics::absorption::BandShape;
    let band = |center_nm: f32, width_nm: f32, peak: f32| AbsorptionBand {
        center_nm,
        width_nm,
        peak,
        shape: BandShape::GaussianEnergy,
    };
    let a = band(500.0, 1500.0, 1.0);
    let b = band(600.0, 1200.0, 0.5);
    let m = merged_pair(&a, &b);
    assert_eq!(m.shape, BandShape::GaussianEnergy);
    let area = |x: &AbsorptionBand| f64::from(x.peak) * f64::from(x.width_nm);
    let want = area(&a) + area(&b);
    assert!(
        (area(&m) - want).abs() < 1e-4 * want,
        "area {} vs {want}",
        area(&m)
    );
    assert!(
        m.center_nm > a.center_nm && m.center_nm < b.center_nm,
        "centre {} nm",
        m.center_nm
    );
    // The pair's variance exceeds either input's: the merged band is wider than both.
    assert!(m.width_nm > a.width_nm.max(b.width_nm), "{}", m.width_nm);
}

/// `(centre nm, peak_coeff)` of the strongest band of `chromophore` in `host` that carries
/// the pol key `pol` (the catalogue data, not a hard-coded wavelength).
pub(super) fn data_band(host: &str, chromophore: &str, pol: &str) -> (f32, f64) {
    let c = cat()
        .host(host)
        .expect("host")
        .chromophores
        .iter()
        .find(|c| c.id == chromophore)
        .expect("chromophore");
    c.usable_bands()
        .filter(|b| b.pol.get(pol).copied().unwrap_or(0.0) > 0.0)
        .max_by(|a, b| a.peak_coeff.partial_cmp(&b.peak_coeff).expect("finite"))
        .map(|b| (f32_of(b.centre_nm), b.peak_coeff.expect("peak")))
        .expect("band")
}

/// Minimal uniaxial host with one random pair, one suspect chromophore and an isotropic twin.
pub(super) fn fixture() -> ChromophoreCatalogue {
    let toml = r#"
data_version = 1

[[host]]
id = "toy"
name = "Toy"
formula = "X"
optical = "uniaxial"
materials = ["Toy"]
density_g_cm3 = 4.0
formula_weight_g_mol = 100.0
sites_per_fu = 1.0
cation_site_density_cm3 = 1.0e22
total_atom_density_cm3 = 5.0e22
valence_split = { Fe = { "Fe2+" = 0.5, "Fe3+" = 0.5 } }

  [[host.chromophore]]
  id = "pair"
  kind = "ivct_pair"
  elements = ["Fe", "Ti"]
  conc_unit = "ppm_site"
  partners = ["Fe2+", "Ti4+"]
  pairing = "random"
  pair_z = 6.0
    [[host.chromophore.band]]
    centre_nm = 600.0
    fwhm_cm1 = 3000.0
    peak_coeff = 1.0
    pol = { o = 1.0 }

  [[host.chromophore]]
  id = "hidden"
  kind = "ion"
  elements = ["Cr"]
  conc_unit = "ppm_site"
  suspect = "test"
    [[host.chromophore.band]]
    centre_nm = 500.0
    fwhm_cm1 = 3000.0
    peak_coeff = 1.0
    pol = { o = 1.0, e = 1.0 }

  [[host.chromophore]]
  id = "visible"
  kind = "ion"
  elements = ["Cr"]
  conc_unit = "ppm_site"
  conc_max = 100.0
    [[host.chromophore.band]]
    centre_nm = 450.0
    fwhm_cm1 = 3000.0
    peak_coeff = 1.0
    pol = { o = 1.0, e = 1.0 }
    [[host.chromophore.band]]
    centre_nm = 700.0
    fwhm_cm1 = 3000.0
    peak_coeff = 1.0
    suspect = "band level"
    pol = { o = 1.0, e = 1.0 }
    [[host.chromophore.band]]
    centre_nm = 550.0
    fwhm_cm1 = 3000.0
    peak_coeff = 1.0
    pol = { o = 1.0 }

[[host]]
id = "iso"
name = "Iso"
formula = "Y"
optical = "isotropic"
materials = ["Iso"]
density_g_cm3 = 4.0
formula_weight_g_mol = 100.0
sites_per_fu = 1.0
cation_site_density_cm3 = 1.0e22
total_atom_density_cm3 = 5.0e22

  [[host.chromophore]]
  id = "ion"
  kind = "ion"
  elements = ["Cr"]
  conc_unit = "ppm_site"
    [[host.chromophore.band]]
    centre_nm = 500.0
    fwhm_cm1 = 3000.0
    peak_coeff = 1.0
"#;
    ChromophoreCatalogue::from_toml(toml).expect("fixture loads")
}

#[test]
fn fe_alone_gives_no_fe_ti_band() {
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    r.set_amount("Fe", 1000.0);
    let (t, _) = resolve(&r, cat()).expect("resolves");
    assert!(
        peak_near(&t.o_ray, 580.0).is_none(),
        "Fe2+-Ti4+ band without Ti: {:?}",
        t.o_ray
    );
    assert!(peak_near(&t.e_ray, 580.0).is_none());
    // Ti alone is colorless too.
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    r.set_amount("Ti", 500.0);
    let (t, _) = resolve(&r, cat()).expect("resolves");
    assert!(t.o_ray.is_empty() && t.e_ray.is_empty(), "{:?}", t.o_ray);
}

#[test]
fn fe_ti_scales_by_the_clustered_pair_law() {
    // Default Fe2+ share of the host data; clustered pair = min(Fe2+, Ti_active) pairs.
    let fe2_share = cat().host("corundum").expect("corundum").valence_split["Fe"]["Fe2+"];
    let (o_nm, o_k) = data_band("corundum", "Fe2+-Ti4+", "o");
    let (e_nm, e_k) = data_band("corundum", "Fe2+-Ti4+", "e");
    let peak = |fe: f64, ti: f64, mg: f64| {
        let mut r = ColorRecipe::new("corundum", cat().data_version);
        r.set_amount("Fe", fe);
        r.set_amount("Ti", ti);
        if mg > 0.0 {
            r.set_amount("Mg", mg);
        }
        let (t, _) = resolve(&r, cat()).expect("resolves");
        (
            f64::from(peak_near(&t.o_ray, o_nm).unwrap_or(0.0)),
            f64::from(peak_near(&t.e_ray, e_nm).unwrap_or(0.0)),
        )
    };
    let fe = 1000.0;
    let fe2 = fe * fe2_share;
    let (o50, e50) = peak(fe, 50.0, 0.0);
    assert!((o50 - o_k * 50.0 / 10.0).abs() < 1e-4, "{o50}");
    assert!(
        (e50 / o50 - e_k / o_k).abs() < 1e-4,
        "e/o pair coefficient ratio: {e50}"
    );
    let fe_low = 400.0;
    let (o_cap, _) = peak(fe_low, 450.0, 0.0); // Ti beyond Fe2+: capped by min
    assert!(
        (o_cap - o_k * fe_low * fe2_share / 10.0).abs() < 1e-3,
        "{o_cap}"
    );
    let _ = fe2;
    let (o25, _) = peak(fe, 25.0, 0.0);
    assert!((o25 / o50 - 0.5).abs() < 1e-4);
    // Compensator (data): Mg binds Ti4+, [Ti]_active = max(0, Ti - Mg).
    let (o_mg, _) = peak(fe, 100.0, 30.0);
    assert!(
        (o_mg - o_k * 70.0 / 10.0).abs() < 1e-4,
        "Ti 100 - Mg 30: {o_mg}"
    );
    assert!(
        peak_near(&resolve_o(fe, 100.0, 100.0), o_nm).is_none(),
        "Mg >= Ti: no blue"
    );
    assert!(peak_near(&resolve_o(fe, 100.0, 250.0), o_nm).is_none());
}

/// Two entries of one id in a deserialised recipe are one amount: clamped once, as their
/// sum, so the resolved concentration never exceeds the bound.
#[test]
fn duplicate_recipe_entries_are_clamped_as_one_amount() {
    let mut single = ColorRecipe::new("corundum", cat().data_version);
    single.set_amount("Cr", 1.0e9);
    let mut doubled = single.clone();
    let copy = doubled.entries[0].clone();
    doubled.entries.push(copy);
    let single_tensor = resolve(&single, cat()).expect("resolves").0;
    assert!(!single_tensor.o_ray.is_empty(), "Cr colors corundum");
    assert_eq!(resolve(&doubled, cat()).expect("resolves").0, single_tensor);
    assert_eq!(doubled.amount("Cr"), 2.0e9);
}

fn resolve_o(fe: f64, ti: f64, mg: f64) -> Vec<AbsorptionBand> {
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    r.set_amount("Fe", fe);
    r.set_amount("Ti", ti);
    r.set_amount("Mg", mg);
    resolve(&r, cat()).expect("resolves").0.o_ray
}

#[test]
fn random_pair_law_is_z_ca_cb_in_ppm_site() {
    let cat = fixture();
    let mut r = ColorRecipe::new("toy", cat.data_version);
    r.set_amount("Fe", 100.0); // Fe2+ 50 ppm
    r.set_amount("Ti", 40.0);
    let (t, _) = resolve(&r, &cat).expect("resolves");
    let expect = 6.0 * 50.0 * 40.0 * 1e-6 * 1.0 / 10.0;
    let got = f64::from(peak_near(&t.o_ray, 600.0).expect("pair band"));
    assert!((got - expect).abs() / expect < 1e-4, "{got} vs {expect}");
    // One element alone activates nothing.
    let mut r = ColorRecipe::new("toy", cat.data_version);
    r.set_amount("Fe", 100.0);
    let (t, _) = resolve(&r, &cat).expect("resolves");
    assert!(peak_near(&t.o_ray, 600.0).is_none());
}

/// The `linear_first_partner` law counts the first partner only: the second is a constituent
/// of the host and is not a recipe input.
#[test]
fn linear_first_partner_law_needs_the_first_partner_only() {
    let toml = r#"
data_version = 1

[[host]]
id = "toy"
name = "Toy"
formula = "X"
optical = "uniaxial"
materials = ["Toy"]
density_g_cm3 = 4.0
formula_weight_g_mol = 100.0
sites_per_fu = 1.0
cation_site_density_cm3 = 1.0e22
total_atom_density_cm3 = 5.0e22
valence_split = { Fe = { "Fe2+" = 0.5, "Fe3+" = 0.5 }, Ti = { "Ti4+" = 1.0 } }

  [[host.chromophore]]
  id = "pair"
  kind = "ivct_pair"
  elements = ["Fe"]
  conc_unit = "ppm_site"
  partners = ["Fe2+", "Ti4+"]
  pairing = "linear_first_partner"
    [[host.chromophore.band]]
    centre_nm = 600.0
    fwhm_cm1 = 3000.0
    peak_coeff = 2.0
    pol = { o = 1.0 }
"#;
    let cat = ChromophoreCatalogue::from_toml(toml).expect("fixture loads");
    assert_eq!(cat.selectable_elements("toy"), vec!["Fe"], "Ti is no input");
    let peak = |fe: f64| {
        let mut r = ColorRecipe::new("toy", cat.data_version);
        r.set_amount("Fe", fe);
        let (t, _) = resolve(&r, &cat).expect("resolves");
        f64::from(peak_near(&t.o_ray, 600.0).expect("pair band"))
    };
    // c_pair = Fe2+ = half the iron: 2.0 cm^-1 x 50 / 10 at 100 ppm.
    assert!((peak(100.0) - 2.0 * 50.0 / 10.0).abs() < 1e-4);
    assert!(
        (peak(200.0) / peak(100.0) - 2.0).abs() < 1e-5,
        "linear in Fe"
    );
}

/// Benitoite: an iron-only recipe is blue, linear in the iron, with the band of the
/// measured fit (e-ray at 697.87 nm); titanium is not an input.
#[test]
fn benitoite_iron_alone_colors_linearly() {
    let c = cat();
    assert_eq!(c.selectable_elements("benitoite"), vec!["Fe"]);
    let (nm, k) = data_band("benitoite", "Fe2+-Ti4+ IVCT", "e");
    assert!((nm - 697.87).abs() < 0.01, "{nm}");
    let fe2_share = c.host("benitoite").expect("benitoite").valence_split["Fe"]["Fe2+"];
    let peak = |fe: f64| {
        let mut r = ColorRecipe::new("benitoite", c.data_version);
        r.set_amount("Fe", fe);
        let (t, _) = resolve(&r, c).expect("resolves");
        f64::from(peak_near(&t.e_ray, nm).expect("pair band"))
    };
    let (low, high) = (peak(0.1), peak(0.2));
    // The amount is in wt% FeO, the pair's own unit: c_pair = the Fe2+ share of it.
    assert!((low - k * 0.1 * fe2_share / 10.0).abs() < 1e-4, "{low}");
    assert!((high / low - 2.0).abs() < 1e-5, "linear in Fe");
}

/// Beryl: the Fe2+-Fe3+ pair follows the clustered law, so its e-ray band reaches 0.3 cm^-1
/// at 0.1 wt% of iron oxide; the product law gave about 0.005 cm^-1 there. The color this
/// gives is checked in `materials/tests/built_in_hue_rows.rs`.
#[test]
fn beryl_iron_pair_is_visible_at_the_low_end_of_its_range() {
    let c = cat();
    let host = c.host("beryl").expect("beryl");
    // The pair band is chosen by place: the e band whose centre lies in 600..=700 nm.
    let pair_bands: Vec<_> = host
        .chromophores
        .iter()
        .find(|c| c.id == "Fe2+-Fe3+ IVCT")
        .expect("chromophore")
        .usable_bands()
        .filter(|b| b.pol.get("e").copied().unwrap_or(0.0) > 0.0)
        .filter(|b| (600.0..=700.0).contains(&b.centre_nm))
        .collect();
    assert_eq!(pair_bands.len(), 1, "exactly one e band in 600..=700 nm");
    let (nm, k) = (
        f32_of(pair_bands[0].centre_nm),
        pair_bands[0].peak_coeff.expect("peak"),
    );
    let fe3_share = host.valence_split["Fe"]["Fe3+"];
    // Beryl takes its iron as wt% Fe2O3; the pair counts in wt% FeO.
    let to_pair_unit =
        host.n_site_for_unit("wt_pct_oxide:Fe2O3") / host.n_site_for_unit("wt_pct_oxide:FeO");
    let peak_cm = |fe: f64| {
        let mut r = ColorRecipe::new("beryl", c.data_version);
        r.set_amount("Fe", fe);
        let (t, _) = resolve(&r, c).expect("resolves");
        f64::from(peak_near(&t.e_ray, nm).expect("pair band")) * 10.0
    };
    let low = peak_cm(0.1);
    assert!(
        (k * fe3_share * 0.1).mul_add(-to_pair_unit, low).abs() < 1e-3,
        "{low}"
    );
    assert!(low > 0.3, "0.1 wt% iron oxide gives {low} cm^-1");
    assert!((peak_cm(0.2) / low - 2.0).abs() < 1e-5, "linear in Fe");
}

/// Offered chromophores no recipe can switch on: an `intensity` centre that no treatment
/// creates, and an ion whose valence species is empty under every treatment and, for a host
/// with a Fermi model, at every Fermi level. They document measured or published spectra and
/// are listed here; a new one fails the test.
const REFERENCE_ONLY: [(&str, &str); 6] = [
    ("beryl", "Maxixe centre (NO3 / CO3-)"),
    // The global inventory carries no measured B aggregate population. The custom
    // inventory control in chemistry_tests reaches H4 with independently assigned B.
    ("diamond", "H4 (4N+2V)"),
    ("diamond", "550 nm plastic-deformation band (pink/brown)"),
    ("diamond", "Hydrogen-related 480 nm band (chameleon, olive)"),
    ("topaz", "Brown centre (topaz)"),
    ("zircon", "brown centre (natural / LWUV-induced)"),
];

#[test]
fn every_offered_chromophore_is_reachable_except_the_listed_reference_entries() {
    let c = cat();
    let mut unreachable: Vec<(String, String)> = Vec::new();
    for host in &c.hosts {
        assert!(host.treatments.len() <= 10, "{}", host.id);
        let elements = c.selectable_elements(&host.id);
        let compensators: Vec<&str> = host
            .chromophores
            .iter()
            .filter_map(|ch| ch.compensator.as_ref())
            .map(|k| k.element.as_str())
            .collect();
        let mut reached: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
        // A host with a Fermi model also reaches every charge state at some Fermi level.
        let fermi_levels: Vec<Option<f64>> = std::iter::once(None)
            .chain(host.fermi.iter().flat_map(|_| {
                crate::optics::chromophore::acceptance_support::FERMI_LEVELS_EV.map(Some)
            }))
            .collect();
        // Every subset of the host's treatments, with and without the compensating elements.
        for (mask, ef) in (0_usize..(1 << host.treatments.len()))
            .flat_map(|m| fermi_levels.iter().map(move |ef| (m, *ef)))
        {
            for with_compensators in [false, true] {
                let mut recipe = ColorRecipe::new(&host.id, c.data_version);
                recipe.fermi = ef.map(|ef_ev| crate::optics::chromophore::fermi::FermiInput {
                    mode: crate::optics::chromophore::fermi::FermiMode::Fixed { ef_ev },
                    ..Default::default()
                });
                for element in &elements {
                    if with_compensators || !compensators.contains(&element.as_str()) {
                        recipe.set_amount(element, 1.0);
                    }
                }
                recipe.treatments = host
                    .treatments
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| (mask >> i) & 1 == 1)
                    .map(|(_, t)| t.id.clone())
                    .collect();
                let mut warnings = Vec::new();
                let amounts =
                    clamped_amounts(host, &recipe, &mut warnings).expect("valid recipe amounts");
                let treated = apply_treatments(host, &recipe, &amounts, &mut warnings);
                for chromo in host.chromophores.iter().filter(|ch| ch.is_offered()) {
                    let c_eff = effective_concentration(host, chromo, &amounts, &treated);
                    if c_eff.is_finite() && c_eff > 1e-12 {
                        reached.insert(chromo.id.as_str());
                    }
                }
            }
        }
        for chromo in host.chromophores.iter().filter(|ch| ch.is_offered()) {
            if !reached.contains(chromo.id.as_str()) {
                unreachable.push((host.id.clone(), chromo.id.clone()));
            }
        }
    }
    unreachable.sort();
    let mut listed: Vec<(String, String)> = REFERENCE_ONLY
        .iter()
        .map(|(host, id)| ((*host).to_string(), (*id).to_string()))
        .collect();
    listed.sort();
    assert_eq!(
        unreachable, listed,
        "offered chromophores no recipe switches on (left), against the reference-only list"
    );
}

#[test]
fn suspect_chromophores_and_bands_are_skipped_and_not_offered() {
    let cat = fixture();
    assert_eq!(cat.selectable_elements("toy"), vec!["Cr", "Fe", "Ti"]);
    let mut r = ColorRecipe::new("toy", cat.data_version);
    r.set_amount("Cr", 10.0);
    let (t, _) = resolve(&r, &cat).expect("resolves");
    assert!(
        peak_near(&t.o_ray, 500.0).is_none(),
        "chromophore-level suspect used"
    );
    assert!(
        peak_near(&t.o_ray, 700.0).is_none(),
        "band-level suspect used"
    );
    assert!(peak_near(&t.o_ray, 450.0).is_some());
}
