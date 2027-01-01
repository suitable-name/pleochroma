//! Catalogue rules of the chromophore data: what a treatment may create, and one
//! polarization style for every band of an isotropic host.

use std::collections::BTreeSet;

use super::catalogue::ChromophoreCatalogue;

const HOST: &str = r#"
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
"#;

/// A band with a width and a coefficient: usable, so the chromophore is offered.
const USABLE_BAND: &str = "[[host.chromophore.band]]\ncentre_nm = 500.0\nfwhm_cm1 = 100.0\npeak_coeff = 1.0\npol = { o = 1.0, e = 1.0 }\n";

/// A host with one chromophore `c` (with `band` rows) and one treatment of `effect_type` on it.
fn host_with_treatment(band: &str, effect_type: &str) -> String {
    // A creation with a fraction needs a source (`from` or `precursor`), so the toy creates the
    // centre without an amount; a removal carries its factor.
    let extra = if effect_type == "remove_centre" {
        "factor = 0.5\n"
    } else {
        ""
    };
    format!(
        "{HOST}[[host.chromophore]]\nid = \"c\"\nkind = \"ion\"\nelements = [\"Cr\"]\nconc_unit = \"ppm_site\"\n{band}\
         [[host.treatment]]\nid = \"t\"\nname = \"T\"\nconditions = \"x\"\n[[host.treatment.effect]]\ntype = \"{effect_type}\"\ncentre_id = \"c\"\n{extra}"
    )
}

/// A `create_centre` treatment must target a chromophore that is offered (not suspect, with a
/// usable band): creating a hidden centre does nothing. Removing a hidden centre stays allowed.
#[test]
fn a_create_centre_target_must_be_an_offered_chromophore() {
    let offered =
        ChromophoreCatalogue::from_toml(&host_with_treatment(USABLE_BAND, "create_centre"));
    assert!(offered.is_ok(), "{:?}", offered.err());

    let error = ChromophoreCatalogue::from_toml(&host_with_treatment("", "create_centre"))
        .expect_err("a centre without a usable band cannot be created");
    assert!(error.contains("not offered"), "{error}");

    let suspect_band = format!("{USABLE_BAND}suspect = \"density mismatch\"\n");
    let error =
        ChromophoreCatalogue::from_toml(&host_with_treatment(&suspect_band, "create_centre"))
            .expect_err("a suspect centre cannot be created");
    assert!(error.contains("not offered"), "{error}");

    let removal = ChromophoreCatalogue::from_toml(&host_with_treatment("", "remove_centre"));
    assert!(removal.is_ok(), "{:?}", removal.err());
}

/// A host with one chromophore `c` of `kind` (with the fields that kind needs to validate and a
/// usable band) and one treatment that creates it.
fn host_with_created_kind(kind: &str) -> String {
    let (elements, unit, extra, end_members) = match kind {
        "end_member" => (
            "[\"Fe\"]",
            "mol_fraction",
            "end_member = \"e\"\n",
            "[[host.end_member]]\nid = \"e\"\nname = \"E\"\nri = 1.7\nsg = 3.5\n\
             [[host.end_member]]\nid = \"r\"\nname = \"R\"\nri = 1.6\nsg = 3.0\ncolorless = true\n",
        ),
        "ivct_pair" => (
            "[\"Fe\", \"Ti\"]",
            "ppm_site",
            "partners = [\"Fe2+\", \"Ti4+\"]\npairing = \"clustered\"\n",
            "",
        ),
        _ => ("[\"Cr\"]", "ppm_site", "", ""),
    };
    format!(
        "{HOST}{end_members}[[host.chromophore]]\nid = \"c\"\nkind = \"{kind}\"\nelements = {elements}\n\
         conc_unit = \"{unit}\"\n{extra}{USABLE_BAND}\
         [[host.treatment]]\nid = \"t\"\nname = \"T\"\nconditions = \"x\"\n\
         [[host.treatment.effect]]\ntype = \"create_centre\"\ncentre_id = \"c\"\n"
    )
}

/// A `create_centre` on an `ion` centre loads; rejected, the shipped catalogue would not
/// load (quartz `thermal_anneal_450` creates the ion centre "Fe3+ (citrine, heated
/// amethyst)") and every test that reads `ChromophoreCatalogue::global()` would panic. A treatment
/// may create a centre of every kind that carries a concentration (`ion`, `color_centre`,
/// `colloid`) and of none of the others (`intrinsic`, `end_member`, `ivct_pair`).
#[test]
fn a_create_centre_target_may_be_any_concentration_kind() {
    for kind in ["ion", "color_centre", "colloid"] {
        let loaded = ChromophoreCatalogue::from_toml(&host_with_created_kind(kind));
        assert!(loaded.is_ok(), "{kind}: {:?}", loaded.err());
    }
    for kind in ["intrinsic", "end_member", "ivct_pair"] {
        let error = ChromophoreCatalogue::from_toml(&host_with_created_kind(kind))
            .expect_err("a centre without a concentration of its own cannot be created");
        assert!(error.contains("invalid creation effect"), "{kind}: {error}");
    }
    let shipped = ChromophoreCatalogue::from_toml(include_str!("../../../data/chromophores.toml"));
    assert!(shipped.is_ok(), "{:?}", shipped.err());
}

/// Chromophores whose `conc_typical` top is their `conc_max` by the research record:
/// `(host id, chromophore id, "docs/chromophores/<file>.md, <where>")`.
const TYPICAL_TOP_IS_THE_MAXIMUM: &[(&str, &str, &str)] = &[
    (
        "garnet_andradite",
        "Fe3+ (andradite)",
        "docs/chromophores/garnet_peridot_zircon_benitoite.md, Report p.17 x_And = 0.85-1.0 (a mole fraction ends at 1)",
    ),
    (
        "nanosital",
        "Mn (yellow to orange)",
        "docs/chromophores/calibration-records.md:620: 3.0 wt% MnO is the strongest calibrated variant (Mn Orange); the record states no larger bound, so the catalogue offers no amount beyond it",
    ),
    (
        "zircon",
        "blue centre (heat-treated)",
        "docs/chromophores/garnet_peridot_zircon_benitoite.md, blue centre: relative centre density (0-1)",
    ),
    (
        "zircon",
        "brown centre (natural / LWUV-induced)",
        "docs/chromophores/garnet_peridot_zircon_benitoite.md, brown centre: relative centre density (0-1)",
    ),
    (
        "topaz",
        "Cr3+",
        "docs/chromophores/beryl_topaz_tourmaline_andalusite.md, Topaz Cr3+ row: the only reported bound, imperial samples up to 204 ppm Cr",
    ),
];

/// A `conc_typical` range runs from a lower to a higher value and ends below `conc_max`,
/// except where the research record states the same number for both (the listed pairs, each with
/// its document). Topaz Cr3+ is listed because its one reported bound (204 ppm Cr) is both ends;
/// the listing replaces a pin that the maximum exceeds the typical top by a quarter.
#[test]
fn a_typical_range_ends_below_the_maximum() {
    let mut reaching: Vec<(String, String)> = Vec::new();
    for host in &ChromophoreCatalogue::global().hosts {
        for chromophore in &host.chromophores {
            let (Some([lo, hi]), Some(max)) = (chromophore.conc_typical, chromophore.conc_max)
            else {
                continue;
            };
            assert!(
                lo < hi,
                "{}/{}: typical range {lo}..{hi}",
                host.id,
                chromophore.id
            );
            if hi >= max {
                reaching.push((host.id.clone(), chromophore.id.clone()));
            }
        }
    }
    reaching.sort();
    let mut listed: Vec<(String, String)> = TYPICAL_TOP_IS_THE_MAXIMUM
        .iter()
        .map(|(host, chromophore, _)| ((*host).to_owned(), (*chromophore).to_owned()))
        .collect();
    listed.sort();
    assert_eq!(
        reaching, listed,
        "typical top reaches conc_max (left) against the documented list"
    );
    for (host, chromophore, reason) in TYPICAL_TOP_IS_THE_MAXIMUM {
        assert!(
            reason.starts_with("docs/chromophores/"),
            "{host}/{chromophore}: {reason}"
        );
    }
}

/// The loader's consistency marking (a sigma, epsilon or density edit that makes a band
/// disagree with its own numbers) hides a band from every recipe, so the shipped catalogue holds
/// no band the loader marked by itself. A toy band with a 3x disagreement is marked, so the
/// first check cannot pass because the loader stopped marking.
#[test]
fn the_loader_marks_no_shipped_band_suspect_by_itself() {
    let mut hidden = Vec::new();
    for host in &ChromophoreCatalogue::global().hosts {
        for chromophore in &host.chromophores {
            for band in &chromophore.bands {
                if band
                    .suspect
                    .as_deref()
                    .is_some_and(|s| s.starts_with("consistency discrepancy"))
                {
                    hidden.push(format!("{}/{}/{}", host.id, chromophore.id, band.centre_nm));
                }
            }
        }
    }
    assert!(
        hidden.is_empty(),
        "the loader hid these shipped bands (a density, sigma or epsilon edit): {hidden:?}"
    );

    let n_site = ChromophoreCatalogue::from_toml(HOST)
        .expect("the toy host loads")
        .host("toy")
        .expect("toy host")
        .n_site_for_unit("ppm_site");
    let band_suspect = |sigma: f64, note: &str| {
        let band = format!(
            "[[host.chromophore.band]]\ncentre_nm = 500.0\nfwhm_cm1 = 100.0\npeak_coeff = 1.0\n\
             sigma_cm2 = {sigma:e}\npol = {{ o = 1.0, e = 1.0 }}\n{note}"
        );
        let src = format!(
            "{HOST}[[host.chromophore]]\nid = \"c\"\nkind = \"ion\"\nelements = [\"Cr\"]\n\
             conc_unit = \"ppm_site\"\n{band}"
        );
        let toy = ChromophoreCatalogue::from_toml(&src).expect("the toy catalogue loads");
        toy.host("toy")
            .expect("toy host")
            .chromophores
            .iter()
            .flat_map(|c| c.bands.iter())
            .find_map(|b| b.suspect.clone())
    };
    assert!(
        band_suspect(3.0 / n_site, "").is_some(),
        "a band whose sigma * N_site is 3 times its peak is marked"
    );
    assert_eq!(
        band_suspect(1.0 / n_site, ""),
        None,
        "a band whose sigma * N_site equals its peak is not marked"
    );
    // A band the data already marks keeps the author's note: the loader does not replace it.
    assert_eq!(
        band_suspect(
            3.0 / n_site,
            "suspect = \"sigma vs alpha inconsistent by 3x\"\n"
        )
        .as_deref(),
        Some("sigma vs alpha inconsistent by 3x")
    );
}

/// Every band of every isotropic host writes its polarization weights the same way (only
/// `o`: an isotropic host has no extraordinary ray), so a host is not written one way and its
/// neighbour another.
#[test]
fn every_band_of_an_isotropic_host_uses_one_pol_style() {
    let mut styles: BTreeSet<Vec<String>> = BTreeSet::new();
    let mut bands = 0_usize;
    for host in ChromophoreCatalogue::global()
        .hosts
        .iter()
        .filter(|h| h.optical == "isotropic")
    {
        for band in host.chromophores.iter().flat_map(|c| &c.bands) {
            bands += 1;
            styles.insert(band.pol.keys().cloned().collect());
        }
    }
    assert!(bands > 100, "the isotropic hosts hold their bands: {bands}");
    assert_eq!(
        styles,
        BTreeSet::from([vec!["o".to_owned()]]),
        "isotropic bands mix polarization styles"
    );
}
