//! Tests of the forward model: input validation, treatments, end members, relations.

use super::{
    relations::named_chromophore,
    tests::{cat, data_band, fixture, peak_near},
    *,
};
use crate::color::body_color::{Illuminant, body_colors};

#[test]
fn missing_pol_key_is_weight_zero_except_isotropic() {
    let cat = fixture();
    let mut r = ColorRecipe::new("toy", cat.data_version);
    r.set_amount("Cr", 10.0);
    let (t, _) = resolve(&r, &cat).expect("resolves");
    assert!(peak_near(&t.o_ray, 550.0).is_some());
    assert!(
        peak_near(&t.e_ray, 550.0).is_none(),
        "pol = {{o}} must give weight 0 in e"
    );
    assert!(peak_near(&t.e_ray, 450.0).is_some());

    let mut r = ColorRecipe::new("iso", cat.data_version);
    r.set_amount("Cr", 10.0);
    let (t, _) = resolve(&r, &cat).expect("resolves");
    assert!(
        peak_near(&t.o_ray, 500.0).is_some(),
        "isotropic host without pol keeps weight 1"
    );
}

#[test]
fn non_finite_amounts_are_rejected_and_amounts_clamped() {
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    assert!(!r.set_amount("Cr", f64::NAN));
    assert!(!r.set_amount("Cr", f64::INFINITY));
    assert_eq!(r.entries.len(), 0, "no entries");
    r.entries.push(super::super::recipe::RecipeEntry {
        id: "Cr".into(),
        amount: f64::NAN,
    });
    assert!(matches!(
        resolve(&r, cat()),
        Err(ResolveError::NonFinite(_))
    ));
    r.entries.clear();
    r.strength = f64::INFINITY;
    assert!(matches!(
        resolve(&r, cat()),
        Err(ResolveError::NonFinite(_))
    ));

    // 1e300 is clamped to conc_max (2.0 wt% Cr2O3): U-band peak = 2.0 * k / 10 mm^-1.
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    r.set_amount("Cr", 1e300);
    let (t, w) = resolve(&r, cat()).expect("resolves");
    let (u_nm, u_k) = data_band("corundum", "Cr3+", "o");
    let p = f64::from(peak_near(&t.o_ray, u_nm).expect("band"));
    assert!((p - 2.0 * u_k / 10.0).abs() < 1e-3, "{p}");
    assert!(
        w.iter()
            .any(|w| matches!(w, ResolveWarning::AmountClamped { .. }))
    );
    assert!(t.o_ray.iter().chain(&t.e_ray).all(|b| b.peak.is_finite()));
    r.set_amount("Cr", -5.0);
    assert_eq!(r.amount("Cr"), 0.0);
}

#[test]
fn a_nan_fixed_fermi_level_is_rejected() {
    use super::super::fermi::{FermiInput, FermiMode};
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    r.fermi = Some(FermiInput {
        mode: FermiMode::Fixed { ef_ev: f64::NAN },
        ..FermiInput::default()
    });
    assert!(matches!(
        resolve(&r, cat()),
        Err(ResolveError::NonFinite(_))
    ));
}

#[test]
fn full_strength_at_maximum_amounts_keeps_every_peak_finite_and_capped() {
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    r.set_amount("Cr", 1e300);
    r.strength = MAX_STRENGTH;
    let (t, _) = resolve(&r, cat()).expect("resolves");
    for b in t.o_ray.iter().chain(&t.e_ray) {
        assert!(
            b.peak.is_finite() && f64::from(b.peak) <= MAX_PEAK_PER_MM,
            "{b:?}"
        );
    }
}

#[test]
fn duplicate_entries_that_merge_count_as_changed() {
    use super::super::recipe::RecipeEntry;
    let max = f64::MAX / 4.0;
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    r.entries = vec![
        RecipeEntry {
            id: "Cr".into(),
            amount: max,
        },
        RecipeEntry {
            id: "Cr".into(),
            amount: max,
        },
    ];
    assert!(
        r.clamp_amounts(cat()).expect("valid recipe amounts") >= 1,
        "the merged duplicate is a change"
    );
}

#[test]
fn deserialising_non_finite_amounts_fails() {
    use super::super::recipe::RecipeEntry;
    assert!(toml::from_str::<RecipeEntry>("id = \"Cr\"\namount = nan").is_err());
    assert!(toml::from_str::<RecipeEntry>("id = \"Cr\"\namount = inf").is_err());
    assert!(toml::from_str::<RecipeEntry>("id = \"Cr\"\namount = 0.5").is_ok());
}

#[test]
fn bands_are_emitted_in_centre_width_id_order() {
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    for (el, a) in [("Cr", 0.3), ("Fe", 800.0), ("Ti", 100.0), ("V", 100.0)] {
        r.set_amount(el, a);
    }
    let (t, _) = resolve(&r, cat()).expect("resolves");
    for bands in [&t.o_ray, &t.e_ray] {
        assert!(bands.len() <= 8);
        assert!(
            bands.windows(2).all(|w| w[0].center_nm <= w[1].center_nm),
            "{bands:?}"
        );
    }
}

#[test]
fn treatments_come_from_data_and_reach_every_selectable_element() {
    // Quartz: Fe and Al only color through the gamma-irradiation centres.
    let c = cat();
    assert!(c.selectable_elements("quartz").iter().any(|i| i == "Al"));
    let mut r = ColorRecipe::new("quartz", c.data_version);
    r.set_amount("Al", 50.0);
    let (t, _) = resolve(&r, c).expect("resolves");
    assert!(t.o_ray.is_empty(), "Al hole centre needs irradiation");
    r.treatments.push("gamma_irradiation".to_string());
    let (t, _) = resolve(&r, c).expect("resolves");
    assert!(
        peak_near(&t.o_ray, 470.0).is_some() || !t.o_ray.is_empty(),
        "smoky Al centre: {:?}",
        t.o_ray
    );
    let smoky_peak = t.o_ray.iter().map(|b| b.peak).fold(0.0, f32::max);
    // Fe adds the amethyst centre on top.
    r.set_amount("Fe", 100.0);
    let (t2, _) = resolve(&r, c).expect("resolves");
    assert!(
        t2.o_ray.len() > t.o_ray.len() || t2.o_ray.iter().map(|b| b.peak).sum::<f32>() > smoky_peak
    );
    // A treatment whose required element is absent is skipped with a warning.
    let mut r = ColorRecipe::new("quartz", c.data_version);
    r.set_amount("Al", 50.0);
    r.treatments.push("thermal_anneal_450".to_string());
    let (_, w) = resolve(&r, c).expect("resolves");
    assert!(
        w.iter()
            .any(|w| matches!(w, ResolveWarning::TreatmentSkipped { .. }))
    );

    // Diamond: nitrogen is aggregated by default (the Cape bands, no C centre); the isolated
    // state moves all of it to the C centre (its 270 nm band, no Cape bands).
    let mut r = ColorRecipe::new("diamond", c.data_version);
    r.set_amount("N", 100.0);
    let (t, _) = resolve(&r, c).expect("resolves");
    assert!(!t.o_ray.is_empty(), "diamond N must color");
    assert!(peak_near(&t.o_ray, 385.0).is_some(), "the N3 envelope");
    assert!(peak_near(&t.o_ray, 270.0).is_none(), "no C centre");
    r.treatments.push("isolated_nitrogen_type_ib".to_string());
    let (t, _) = resolve(&r, c).expect("resolves");
    assert!(peak_near(&t.o_ray, 270.0).is_some(), "the C centre");
    assert!(peak_near(&t.o_ray, 385.0).is_none(), "no Cape bands");

    // Corundum reducing anneal shifts Fe3+ -> Fe2+: the Fe2+-Ti4+ blue gets stronger.
    let host = c.host("corundum").expect("corundum");
    let fe2_default = host.valence_split["Fe"]["Fe2+"];
    let fe2_reduced = (1.0 - fe2_default).mul_add(0.8, fe2_default);
    let (o_nm, _) = data_band("corundum", "Fe2+-Ti4+", "o");
    let blue = |treat: bool| {
        let mut r = ColorRecipe::new("corundum", c.data_version);
        r.set_amount("Fe", 200.0);
        r.set_amount("Ti", 300.0);
        if treat {
            r.treatments.push("reducing_anneal".to_string());
        }
        let (t, _) = resolve(&r, c).expect("resolves");
        peak_near(&t.o_ray, o_nm).expect("pair band")
    };
    // Ti 300 exceeds Fe2+ either way, so the pairs follow Fe2+ = 200 x the Fe2+ share.
    assert!((f64::from(blue(true) / blue(false)) - fe2_reduced / fe2_default).abs() < 1e-3);
}

#[test]
fn heated_tanzanite_reduces_coefficient_and_keeps_weights() {
    let c = cat();
    let mk = |heated: bool| {
        let mut r = ColorRecipe::new("tanzanite", c.data_version);
        r.set_amount("V", 500.0);
        if heated {
            r.treatments.push("air_anneal_550".to_string());
        }
        resolve(&r, c).expect("resolves").0
    };
    let (raw, heated) = (mk(false), mk(true));
    // The treatment bleaches the brown IVCT bands named in the data (gamma ray = e_ray): the
    // coefficient factor is applied to those bands only, the polarization weights are not.
    let eff = &c.host("tanzanite").expect("tanzanite").treatments[0].effects[0];
    let factor = eff.factor.expect("factor");
    assert_ne!(eff.bands_nm.len(), 0, "the effect names its bands");
    let brown = f32_of(eff.bands_nm[0]);
    let raw_brown = peak_near(&raw.e_ray, brown).expect("brown band in the unheated gamma ray");
    match peak_near(&heated.e_ray, brown) {
        Some(h) => assert!((h / raw_brown - f32_of(factor)).abs() < 1e-4),
        None => assert!(factor == 0.0, "a zero factor removes the band"),
    }
    // The V3+ bands are untouched.
    let (v_nm, _) = data_band("tanzanite", "V3+ (natural unheated, trichroic)", "b");
    let beta = |t: &AbsorptionTensor| peak_near(t.beta_ray.as_ref().expect("beta"), v_nm);
    assert!(beta(&raw).is_some());
    assert_eq!(beta(&heated), beta(&raw));
    // Biaxial pol keys a/b/g are honoured: the beta ray exists.
    assert!(raw.beta_ray.is_some());
}

/// The diamond N3, N2 and NV0 envelopes absorb above their zero-phonon lines (the validated
/// red edge): the summed o-ray absorption is larger at the published band than on the line.
#[test]
fn diamond_envelopes_absorb_above_their_zero_phonon_lines() {
    let c = cat();
    let alpha = |t: &AbsorptionTensor, nm: f32| -> f64 {
        t.o_ray.iter().map(|b| f64::from(b.evaluate(nm))).sum()
    };
    let mut cape = ColorRecipe::new("diamond", c.data_version);
    cape.set_amount("N", 1500.0);
    let t = resolve_unbudgeted(&cape, c).expect("resolves");
    assert!(alpha(&t, 385.0) > alpha(&t, 415.2), "N3 envelope");
    assert!(
        alpha(&t, 450.0) > alpha(&t, 478.0),
        "N2 group above its line"
    );
    assert!(alpha(&t, 478.0) > alpha(&t, 500.0), "N2 red edge, 500 nm");
    assert!(alpha(&t, 500.0) > alpha(&t, 520.0), "N2 red edge, 520 nm");

    let mut nv = ColorRecipe::new("diamond", c.data_version);
    nv.set_amount("N", 100.0);
    nv.treatments.push("isolated_nitrogen_type_ib".to_owned());
    let baseline = resolve_unbudgeted(&nv, c).expect("isolated nitrogen");
    nv.treatments.push("irradiation_anneal_nv".to_owned());
    let t = resolve_unbudgeted(&nv, c).expect("resolves");
    let nv_only = |nm| {
        // The treatment converts 1% of the isolated atoms. The rest retains the C spectrum.
        (-0.99_f64).mul_add(alpha(&baseline, nm), alpha(&t, nm))
    };
    assert!(nv_only(512.0) > nv_only(575.0), "NV0 envelope");
}

/// Heating beryl takes away the yellow Fe3+ bands and leaves every other band untouched, and the
/// treatment is skipped, with its reason, where the recipe holds no iron.
#[test]
fn heated_beryl_loses_the_fe3_yellow_and_keeps_the_blue() {
    let c = cat();
    let mk = |heated: bool| {
        let mut r = ColorRecipe::new("beryl", c.data_version);
        r.set_amount("Fe", 0.7);
        if heated {
            r.treatments.push("heat_treatment_400".to_string());
        }
        resolve(&r, c).expect("resolves").0
    };
    let (raw, heated) = (mk(false), mk(true));
    // (a) The Fe3+ bands: the 295.5 nm edge in both rays and the 403.9 nm band in the e-ray.
    assert!(peak_near(&raw.o_ray, 295.5).is_some() && peak_near(&raw.e_ray, 295.5).is_some());
    assert!(peak_near(&raw.e_ray, 403.9).is_some());
    assert!(peak_near(&heated.o_ray, 295.5).is_none());
    assert!(peak_near(&heated.e_ray, 295.5).is_none());
    assert!(peak_near(&heated.e_ray, 403.9).is_none());
    // (b) Everything else is kept, bit for bit.
    let same = |a: &[AbsorptionBand], b: &[AbsorptionBand], nm: f32| {
        let (p, q) = (peak_near(a, nm), peak_near(b, nm));
        assert!(p.is_some(), "no band near {nm} nm");
        assert_eq!(
            p.map(f32::to_bits),
            q.map(f32::to_bits),
            "band near {nm} nm"
        );
    };
    same(&raw.o_ray, &heated.o_ray, 658.6);
    same(&raw.e_ray, &heated.e_ray, 658.6);
    same(&raw.o_ray, &heated.o_ray, 825.1);
    same(&raw.e_ray, &heated.e_ray, 877.2);
    // (c) The unheated 295.5 nm peak is the catalogue coefficient times the Fe3+ share.
    let share = c.host("beryl").expect("beryl").valence_split["Fe"]["Fe3+"];
    let want = 15.0 * share * 0.7 / 10.0;
    let got = f64::from(peak_near(&raw.o_ray, 295.5).expect("edge"));
    assert!((got / want - 1.0).abs() < 1e-6, "{got} against {want}");
    // (d) Without iron the treatment is skipped and the bands are those of the plain recipe.
    let mn = |treat: bool| {
        let mut r = ColorRecipe::new("beryl", c.data_version);
        r.set_amount("Mn", 0.05);
        if treat {
            r.treatments.push("heat_treatment_400".to_string());
        }
        resolve(&r, c).expect("resolves")
    };
    let ((plain, _), (treated, warnings)) = (mn(false), mn(true));
    assert!(
        warnings.iter().any(|w| matches!(
            w,
            ResolveWarning::TreatmentSkipped { reason, .. } if reason.contains("required element Fe")
        )),
        "{warnings:?}"
    );
    assert_eq!(treated.o_ray, plain.o_ray);
    assert_eq!(treated.e_ray, plain.e_ray);
}

#[test]
fn garnet_end_members_color_with_a_colorless_remainder() {
    let c = cat();
    let sel = c.selectable_elements("garnet_pyralspite");
    assert!(sel.iter().any(|i| i == "almandine") && sel.iter().any(|i| i == "spessartine"));
    assert!(
        !sel.iter().any(|i| i == "pyrope"),
        "the remainder is not selectable"
    );

    let mut r = ColorRecipe::new("garnet_pyralspite", c.data_version);
    r.set_amount("almandine", 0.3);
    let (t, _) = resolve(&r, c).expect("resolves");
    assert_ne!(t.o_ray.len(), 0, "the ordinary ray has bands");
    let lab = body_colors(&t, 5.0, Illuminant::D65).unpolarised.lab;
    assert!(lab[0] < 90.0, "almandine must absorb: {lab:?}");

    let fr = c.end_member_fractions(&r).expect("fractions");
    let sum: f64 = fr.iter().map(|(_, x)| x).sum();
    assert!((sum - 1.0).abs() < 1e-12);
    assert!(
        fr.iter()
            .any(|(id, x)| id == "pyrope" && (x - 0.7).abs() < 1e-12)
    );

    r.set_amount("spessartine", 0.8);
    assert!(matches!(
        resolve(&r, c),
        Err(ResolveError::EndMemberSumExceeded(_))
    ));

    // RI/SG interpolate linearly: pure pyrope, 50/50 pyrope-almandine.
    let (ri, sg) = super::super::garnet_optics(&[]);
    assert!((ri - 1.714).abs() < 1e-12 && (sg - 3.58).abs() < 1e-12);
    let (ri, sg) = super::super::garnet_optics(&[("almandine", 0.5)]);
    assert!((ri - 1.772).abs() < 1e-12);
    assert!((sg - 3.95).abs() < 1e-12);
    let (ri, _) = c
        .recipe_optics(&{
            let mut r = ColorRecipe::new("garnet_pyralspite", c.data_version);
            r.set_amount("almandine", 0.5);
            r
        })
        .expect("garnet optics");
    assert!((ri - 1.772).abs() < 1e-9);
}

#[test]
fn corundum_ppma_basis_is_restored() {
    let c = cat();
    let host = c.host("corundum").expect("corundum");
    for id in ["Fe3+", "V3+", "Ti3+"] {
        let ch = host
            .chromophores
            .iter()
            .find(|ch| ch.id == id)
            .expect("chromophore");
        assert_eq!(ch.conc_unit, "ppma_all", "{id}");
        assert!(
            ch.bands.iter().all(|b| b.suspect.is_none()),
            "{id} must pass the 2x sigma check"
        );
    }
    // 1000 ppm_site of V = 400 ppma_all: the V3+ visible band is k * 400 / 10 mm^-1.
    let (v_nm, v_k) = data_band("corundum", "V3+", "o");
    let mut r = ColorRecipe::new("corundum", c.data_version);
    r.set_amount("V", 1000.0);
    let (t, _) = resolve(&r, c).expect("resolves");
    let p = f64::from(peak_near(&t.o_ray, v_nm).expect("band"));
    assert!((p - v_k * 400.0 / 10.0).abs() / p < 1e-3, "{p}");
}

#[test]
fn violated_requires_and_excludes_are_reported_without_changing_the_bands() {
    let c = cat();
    let mut both = ColorRecipe::new("diamond", c.data_version);
    both.set_amount("N", 200.0);
    both.set_amount("B", 0.5);
    // The isolated state puts the nitrogen into the C centre, which boron excludes.
    both.treatments
        .push("isolated_nitrogen_type_ib".to_string());
    let (tensor, warnings) = resolve(&both, c).expect("resolves");
    assert!(
        warnings.iter().any(|w| matches!(
            w,
            ResolveWarning::Relation { relation: "excludes", other, .. }
                if other.starts_with("C centre")
        )),
        "{warnings:?}"
    );
    assert_ne!(tensor.o_ray.len(), 0, "the ordinary ray has bands");
    // Nitrogen alone violates nothing.
    let mut n_only = ColorRecipe::new("diamond", c.data_version);
    n_only.set_amount("N", 200.0);
    let (_, warnings) = resolve(&n_only, c).expect("resolves");
    assert!(
        !warnings
            .iter()
            .any(|w| matches!(w, ResolveWarning::Relation { .. })),
        "{warnings:?}"
    );
}

/// Relations bind by exact id only: a qualified note (`"Mn3+ for violet hues (optional)"`)
/// is documentation and must not warn, although a chromophore id is its prefix; the
/// Boron acceptor's exclusions are written as exact ids and do bind.
#[test]
fn relations_bind_by_exact_id_and_qualified_notes_are_documentation() {
    let c = cat();
    let tourmaline = c.host("tourmaline").expect("tourmaline");
    let cu = tourmaline
        .chromophores
        .iter()
        .find(|ch| ch.id == "Cu2+")
        .expect("Cu2+");
    assert!(
        cu.requires
            .iter()
            .any(|r| r.starts_with("Mn3+") && r != "Mn3+"),
        "the data keeps the qualified note: {:?}",
        cu.requires
    );
    assert!(
        named_chromophore(tourmaline, "Mn3+ for violet hues (optional)").is_none(),
        "a qualified note names no chromophore"
    );
    assert_eq!(
        named_chromophore(tourmaline, "Mn3+").map(|ch| ch.id.as_str()),
        Some("Mn3+")
    );
    let mut paraiba = ColorRecipe::new("tourmaline", c.data_version);
    paraiba.set_amount("Cu", 1.0);
    let (_, warnings) = resolve(&paraiba, c).expect("resolves");
    assert!(
        !warnings
            .iter()
            .any(|w| matches!(w, ResolveWarning::Relation { .. })),
        "Cu alone must not 'require' Mn3+: {warnings:?}"
    );

    let diamond = c.host("diamond").expect("diamond");
    let boron = diamond
        .chromophores
        .iter()
        .find(|ch| ch.id.starts_with("Boron"))
        .expect("Boron acceptor");
    for text in &boron.excludes {
        let other = named_chromophore(diamond, text)
            .unwrap_or_else(|| panic!("Boron acceptor excludes {text:?}, no diamond id"));
        assert!(
            other
                .excludes
                .iter()
                .any(|t| named_chromophore(diamond, t).is_some_and(|x| x.id == boron.id)),
            "{} does not list the Boron acceptor back",
            other.id
        );
    }
}

/// An exclusion listed on one side only is reported from that side whatever the ids sort
/// like; a mutual one is reported once, from the smaller id.
#[test]
fn one_sided_exclusions_are_reported_and_mutual_ones_once() {
    let toml = r#"
data_version = 1

[[host]]
id = "toy"
name = "Toy"
formula = "X"
optical = "isotropic"
materials = ["Toy"]
density_g_cm3 = 4.0
formula_weight_g_mol = 100.0
sites_per_fu = 1.0
cation_site_density_cm3 = 1.0e22
total_atom_density_cm3 = 5.0e22

  [[host.chromophore]]
  id = "alpha"
  kind = "ion"
  elements = ["Cr"]
  conc_unit = "ppm_site"
    [[host.chromophore.band]]
    centre_nm = 450.0
    fwhm_cm1 = 3000.0
    peak_coeff = 1.0

  [[host.chromophore]]
  id = "beta"
  kind = "ion"
  elements = ["Fe"]
  conc_unit = "ppm_site"
  excludes = ["alpha"]
    [[host.chromophore.band]]
    centre_nm = 550.0
    fwhm_cm1 = 3000.0
    peak_coeff = 1.0

  [[host.chromophore]]
  id = "gamma"
  kind = "ion"
  elements = ["Ni"]
  conc_unit = "ppm_site"
  excludes = ["delta"]
    [[host.chromophore.band]]
    centre_nm = 600.0
    fwhm_cm1 = 3000.0
    peak_coeff = 1.0

  [[host.chromophore]]
  id = "delta"
  kind = "ion"
  elements = ["Co"]
  conc_unit = "ppm_site"
  excludes = ["gamma"]
    [[host.chromophore.band]]
    centre_nm = 650.0
    fwhm_cm1 = 3000.0
    peak_coeff = 1.0
"#;
    let cat = ChromophoreCatalogue::from_toml(toml).expect("fixture loads");
    let relations = |ids: &[(&str, f64)]| -> Vec<(String, String)> {
        let mut r = ColorRecipe::new("toy", cat.data_version);
        for (id, a) in ids {
            r.set_amount(id, *a);
        }
        let (_, warnings) = resolve(&r, &cat).expect("resolves");
        warnings
            .into_iter()
            .filter_map(|w| match w {
                ResolveWarning::Relation {
                    id,
                    relation: "excludes",
                    other,
                } => Some((id, other)),
                _ => None,
            })
            .collect()
    };
    // "beta" excludes "alpha" and sorts after it: reported once, from beta.
    assert_eq!(
        relations(&[("Cr", 10.0), ("Fe", 10.0)]),
        vec![("beta".to_string(), "alpha".to_string())]
    );
    // Mutual: once, from the smaller id.
    assert_eq!(
        relations(&[("Ni", 10.0), ("Co", 10.0)]),
        vec![("delta".to_string(), "gamma".to_string())]
    );
    // Nothing when the partner is absent.
    assert_eq!(relations(&[("Fe", 10.0)]).len(), 0);
}
