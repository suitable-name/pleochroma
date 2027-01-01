use super::*;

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

fn with_chromophore(body: &str) -> String {
    format!(
        "{HOST}\n[[host.chromophore]]\nid = \"c\"\nkind = \"ion\"\nelements = [\"Cr\"]\nconc_unit = \"ppm_site\"\n{body}"
    )
}

fn band(shape: &str, extra: &str) -> String {
    format!(
        "[[host.chromophore.band]]\ncentre_nm = 400.0\nshape = \"{shape}\"\npeak_coeff = 8.0\npol = {{ o = 1.0, e = 1.0 }}\n{extra}\n"
    )
}

#[test]
fn lorentzian_and_edge_bands_become_gaussians_at_load() {
    let cat = ChromophoreCatalogue::from_toml(&with_chromophore(&format!(
        "{}{}",
        band("lorentzian", "fwhm_cm1 = 1200.0"),
        band("edge", "fwhm_cm1 = 3000.0")
    )))
    .expect("loads");
    let bands = &cat.host("toy").expect("toy").chromophores[0].bands;
    let lor = bands
        .iter()
        .find(|b| b.shape_original.as_deref() == Some("lorentzian"))
        .expect("lorentzian");
    assert_eq!(lor.shape.as_deref(), Some("gaussian_energy"));
    assert_eq!(
        (lor.centre_nm, lor.fwhm_cm1, lor.peak_coeff),
        (400.0, Some(1200.0), Some(8.0))
    );
    // Edge: onset 400 nm = 25000 cm-1; Gaussian centred 1500 cm-1 higher (shorter wavelength)
    // with twice the peak, so its half maximum sits exactly at the onset.
    let edge = bands
        .iter()
        .find(|b| b.shape_original.as_deref() == Some("edge"))
        .expect("edge");
    assert_eq!(edge.shape.as_deref(), Some("gaussian_energy"));
    assert!((edge.centre_nm - 1e7 / 26500.0).abs() < 1e-9);
    assert!(edge.centre_nm < 400.0);
    assert_eq!(edge.peak_coeff, Some(16.0));
    let sigma = edge.fwhm_cm1.expect("fwhm") / (2.0 * (2.0f64 * std::f64::consts::LN_2).sqrt());
    let at_onset = 16.0 * (-0.5 * (1500.0 / sigma).powi(2)).exp();
    assert!(
        (at_onset - 8.0).abs() < 1e-9,
        "tail must reproduce the onset value: {at_onset}"
    );
}

#[test]
fn edge_without_width_gets_the_default_and_becomes_usable() {
    let cat = ChromophoreCatalogue::from_toml(&with_chromophore(&band("edge", ""))).expect("loads");
    let c = &cat.host("toy").expect("toy").chromophores[0];
    assert_eq!(c.bands[0].fwhm_cm1, Some(EDGE_DEFAULT_FWHM_CM1));
    assert!(c.is_offered());
    assert!(unknown_shape_is_rejected());
}

fn unknown_shape_is_rejected() -> bool {
    ChromophoreCatalogue::from_toml(&with_chromophore(&band("voigt", "fwhm_cm1 = 100.0"))).is_err()
}

#[test]
fn loaded_catalogue_has_only_gaussian_bands() {
    for h in &ChromophoreCatalogue::global().hosts {
        for c in &h.chromophores {
            for b in &c.bands {
                assert!(
                    matches!(b.shape.as_deref(), None | Some("gaussian_energy")),
                    "{}/{}: {:?}",
                    h.id,
                    c.id,
                    b.shape
                );
            }
        }
    }
}

#[test]
fn units_are_validated_against_the_fixed_list() {
    for good in [
        "ppm_site",
        "ppma_all",
        "mol_fraction",
        "intensity",
        "wt_pct_oxide:Cr2O3",
        "wt_pct_oxide:UO3",
    ] {
        assert!(unit_is_valid(good), "{good}");
    }
    for bad in [
        "matrix (not a dopant)",
        "relative centre density",
        "wt_pct_oxide:generic",
        "ppm",
        "wt_pct_oxide:",
    ] {
        assert!(!unit_is_valid(bad), "{bad}");
    }
    let src = with_chromophore(&band("gaussian_energy", "fwhm_cm1 = 100.0"))
        .replace("ppm_site", "relative centre density");
    assert!(ChromophoreCatalogue::from_toml(&src).is_err());
    for h in &ChromophoreCatalogue::global().hosts {
        for c in &h.chromophores {
            assert!(
                unit_is_valid(&c.conc_unit),
                "{}/{}: {}",
                h.id,
                c.id,
                c.conc_unit
            );
        }
    }
}

/// A chromophore's `sites_per_fu` is read from the data and must be finite and above 0;
/// the shipped YAG Cr3+ row states its 2 octahedral Al sites.
#[test]
fn sites_per_formula_unit_is_read_and_validated() {
    let loaded = ChromophoreCatalogue::from_toml(&with_chromophore("sites_per_fu = 2.0\n"))
        .expect("a positive count loads");
    assert_eq!(
        loaded.host("toy").unwrap().chromophores[0].sites_per_fu,
        Some(2.0)
    );
    for bad in ["0.0", "-1.0", "nan"] {
        let text = with_chromophore(&format!("sites_per_fu = {bad}\n"));
        assert!(ChromophoreCatalogue::from_toml(&text).is_err(), "{bad}");
    }
    let yag = ChromophoreCatalogue::global().host("yag").unwrap();
    let cr = yag.chromophores.iter().find(|ch| ch.id == "Cr3+").unwrap();
    assert_eq!(cr.sites_per_fu, Some(2.0));
}

#[test]
fn pol_keys_must_match_the_optical_class() {
    let src = with_chromophore(
        "[[host.chromophore.band]]\ncentre_nm = 500.0\nfwhm_cm1 = 100.0\npeak_coeff = 1.0\npol = { a = 1.0 }\n",
    );
    assert!(ChromophoreCatalogue::from_toml(&src).is_err());
}

/// Axis mappings are stored by axis length: biaxial hosts only, keys a/b/g, positive lengths.
#[test]
fn ray_axis_lengths_are_validated_and_shipped_for_the_biaxial_hosts() {
    let host_with = |optical: &str, axes: &str| {
        HOST.replace(
            "optical = \"uniaxial\"",
            &format!("optical = \"{optical}\"\nray_axis_angstrom = {axes}"),
        )
    };
    let good =
        ChromophoreCatalogue::from_toml(&host_with("biaxial", "{ a = 4.43, b = 9.40, g = 5.48 }"))
            .expect("valid axes load");
    assert_eq!(good.hosts[0].ray_axis_angstrom["b"], 9.40);
    for (optical, axes) in [
        ("uniaxial", "{ a = 4.43 }"),
        ("biaxial", "{ x = 4.43 }"),
        ("biaxial", "{ a = -1.0 }"),
        ("biaxial", "{ a = 0.0 }"),
    ] {
        assert!(
            ChromophoreCatalogue::from_toml(&host_with(optical, axes)).is_err(),
            "{optical} {axes}"
        );
    }
    let cat = ChromophoreCatalogue::global();
    for host in &cat.hosts {
        assert_eq!(
            host.ray_axis_angstrom.len(),
            if matches!(host.id.as_str(), "chrysoberyl" | "tanzanite" | "peridot") {
                3
            } else {
                0
            },
            "{}",
            host.id
        );
    }
}

/// The five host numbers and the treatment numbers are checked at load, so a bad file is an
/// error and never a panic in `clamp` at resolve time.
#[test]
fn host_numbers_and_treatment_numbers_are_validated() {
    assert!(
        ChromophoreCatalogue::from_toml(HOST).is_ok(),
        "the good host loads"
    );
    for bad in [
        "cation_site_density_cm3 = -1.0e22",
        "density_g_cm3 = 0.0",
        "formula_weight_g_mol = nan",
        "sites_per_fu = inf",
        "total_atom_density_cm3 = -5.0",
    ] {
        let key = bad.split(' ').next().expect("key");
        let src: String = HOST
            .lines()
            .map(|line| if line.starts_with(key) { bad } else { line })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(ChromophoreCatalogue::from_toml(&src).is_err(), "{bad}");
    }
    let with_treatment = |effect: &str| {
        format!(
            "{HOST}\n[[host.chromophore]]\nid = \"c\"\nkind = \"ion\"\nelements = [\"Cr\"]\nconc_unit = \"ppm_site\"\n\
             [[host.chromophore.band]]\ncentre_nm = 500.0\nfwhm_cm1 = 100.0\npeak_coeff = 1.0\npol = {{ o = 1.0, e = 1.0 }}\n\
             [[host.treatment]]\nid = \"t\"\nname = \"T\"\nconditions = \"x\"\n\
             [[host.treatment.effect]]\ntype = \"remove_centre\"\ncentre_id = \"c\"\n{effect}\n"
        )
    };
    assert!(ChromophoreCatalogue::from_toml(&with_treatment("factor = 0.5")).is_ok());
    for bad in [
        "factor = nan",
        "factor = -0.5",
        "factor = 1.0\nbands_nm = [nan]",
    ] {
        assert!(
            ChromophoreCatalogue::from_toml(&with_treatment(bad)).is_err(),
            "{bad}"
        );
    }
}

/// The factor of a species under growth chemistry is checked at load: above 0, at most 1,
/// and on a species of the host's Fermi model.
#[test]
fn a_growth_chemistry_scale_is_a_share_of_a_fermi_species() {
    let shipped = include_str!("../../../../data/chromophores.toml");
    let loaded = ChromophoreCatalogue::from_toml(shipped).expect("the shipped data load");
    let fe3 = loaded
        .host("corundum")
        .and_then(|h| h.chromophores.iter().find(|c| c.id == "Fe3+"))
        .expect("corundum Fe3+");
    // The Fe3+ bands were fitted with Fe3+ = 0.15 of the iron.
    assert_eq!(fe3.growth_chemistry_scale, Some(0.15));
    for bad in ["0.0", "-0.15", "1.5", "nan"] {
        let src = shipped.replace(
            "growth_chemistry_scale = 0.15",
            &format!("growth_chemistry_scale = {bad}"),
        );
        let error = ChromophoreCatalogue::from_toml(&src).expect_err(bad);
        assert!(error.contains("growth_chemistry_scale must be"), "{error}");
    }
    // A host without growth chemistry has no species the factor could belong to.
    let toy = with_chromophore(&format!(
        "valence = \"Cr3+\"\ngrowth_chemistry_scale = 0.5\n{}",
        band("gaussian_energy", "fwhm_cm1 = 100.0")
    ));
    let error = ChromophoreCatalogue::from_toml(&toy).expect_err("no growth chemistry");
    assert!(error.contains("growth_chemistry_scale needs"), "{error}");
}

#[test]
fn epsilon_ranges_follow_the_spec() {
    let check = |class: &str, eps: f64| {
        let src = with_chromophore(&format!(
            "[[host.chromophore.band]]\ncentre_nm = 500.0\nfwhm_cm1 = 100.0\npeak_coeff = 1.0\npol = {{ o = 1.0, e = 1.0 }}\nepsilon_l_mol_cm = {eps}\ntransition_class = \"{class}\"\n"
        ));
        let cat = ChromophoreCatalogue::from_toml(&src).expect("loads");
        cat.host("toy").expect("toy").chromophores[0].bands[0]
            .suspect
            .is_some()
    };
    assert!(!check("spin_allowed", 1.0) && !check("spin_allowed", 50.0));
    assert!(check("spin_allowed", 0.9) && check("spin_allowed", 60.0));
    assert!(!check("spin_forbidden", 0.05) && check("spin_forbidden", 3.0));
    assert!(
        !check("ivct", 100.0)
            && !check("ivct", 2000.0)
            && check("ivct", 2500.0)
            && check("ivct", 80.0)
    );
    // The corundum Fe2+-Ti4+ band carries epsilon ~500 and passes.
    let cor = ChromophoreCatalogue::global()
        .host("corundum")
        .expect("corundum");
    let pair = cor
        .chromophores
        .iter()
        .find(|c| c.kind == "ivct_pair" && c.partners[1] == "Ti4+")
        .expect("pair");
    assert!(pair.bands.iter().any(|b| b.epsilon_l_mol_cm == Some(500.0)));
    assert!(pair.is_offered());
}

#[test]
fn full_flagged_set_is_pinned() {
    let mut flagged: Vec<String> = Vec::new();
    for h in &ChromophoreCatalogue::global().hosts {
        for c in &h.chromophores {
            if let Some(why) = &c.suspect {
                flagged.push(format!(
                    "{}/{} [{}]",
                    h.id,
                    c.id,
                    why.split(';').next().unwrap_or("")
                ));
                assert!(!c.is_offered());
            }
            for b in &c.bands {
                if b.suspect.is_some() {
                    flagged.push(format!("{}/{} @{} nm", h.id, c.id, b.centre_nm));
                }
            }
        }
    }
    flagged.sort();
    let got: Vec<&str> = flagged.iter().map(String::as_str).collect();
    assert_eq!(
        got,
        vec![
            "corundum/[h•–Fe3+] @450 nm",
            "corundum/[h•–Fe3+] [10x too strong in Report]",
            "cubic_zirconia/Cu, V, Ti dopants (commercial, unverified) [no band data: commercial dopants, unverified (Report p.12)]",
            "diamond/GR1 (neutral vacancy V0) @700 nm",
            "diamond/GR1 (neutral vacancy V0) [sigma vs alpha inconsistent by 10x]",
            "garnet_pyralspite/Fe2+-Fe3+ IVCT [IVCT 20-30x below its own epsilon (plan 2.4)]",
            "tanzanite/V3+ / Ti4+ (heated 550 C, dichroic blue) [heated row reduces both coefficients and weights (double counting, plan 2.4)]",
        ]
    );
    assert!(!got.iter().any(|g| g.starts_with("corundum/Fe3+")
        || g.starts_with("corundum/V3+")
        || g.starts_with("corundum/Ti3+")));
}

#[test]
fn selectable_ids_by_kind() {
    let cat = ChromophoreCatalogue::global();
    // Without growth chemistry: the elements of the fixed split and the pair's compensator.
    assert_eq!(
        cat.fixed_split_elements("corundum"),
        vec!["Cr", "Fe", "Mg", "Ti", "V"] // Mg: compensator of the Fe2+-Ti4+ pair
    );
    // Every element of the Fermi model is selectable too, the colorless co-dopants included.
    assert_eq!(
        cat.selectable_elements("corundum"),
        vec![
            "Be", "Co", "Cr", "Cu", "Fe", "Ge", "Mg", "Mn", "Mo", "Ni", "Pd", "Ru", "Si", "Ti", "V"
        ]
    );
    assert_eq!(
        cat.selectable_elements("chrysoberyl"),
        vec!["Cr", "Fe", "V"]
    );
    assert!(cat.selectable_elements("diamond").iter().any(|i| i == "N"));
    assert!(cat.selectable_elements("quartz").iter().any(|i| i == "Al"));
    assert_eq!(
        cat.selectable_elements("nonexistent").len(),
        0,
        "an unknown host offers no elements"
    );
    assert_eq!(
        cat.selectable_treatments("corundum", &["Fe"])
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec!["oxidizing_anneal"]
    );
}

#[test]
fn an_anneal_needs_a_usable_growth_chemistry_temperature() {
    let mut host = ChromophoreCatalogue::global()
        .host("corundum")
        .expect("corundum")
        .clone();
    assert!(host.validate_fermi().is_ok());
    let conditions = host
        .treatments
        .iter_mut()
        .find_map(|t| t.fermi.as_mut())
        .expect("corundum has an anneal with growth-chemistry conditions");
    conditions.temperature_k = f64::NAN;
    assert!(host.validate_fermi().is_err());
    // The conditions make no sense on a host without a Fermi model.
    let mut bare = ChromophoreCatalogue::global()
        .host("corundum")
        .expect("corundum")
        .clone();
    bare.fermi = None;
    assert!(bare.validate_fermi().is_err());
}

#[test]
fn oxide_bases_convert_through_site_density() {
    let cat = ChromophoreCatalogue::global();
    let beryl = cat.host("beryl").expect("beryl");
    let ratio =
        beryl.n_site_for_unit("wt_pct_oxide:FeO") / beryl.n_site_for_unit("wt_pct_oxide:Fe2O3");
    assert!((ratio - (1.0 / 71.84) / (2.0 / 159.69)).abs() < 1e-12);
    let cor = cat.host("corundum").expect("corundum");
    assert!((cor.n_site_for_unit("ppma_all") / cor.n_site_for_unit("ppm_site") - 2.5).abs() < 1e-3);
    assert_eq!(
        cor.element_unit("Cr").as_deref(),
        Some("wt_pct_oxide:Cr2O3")
    );
    assert_eq!(cor.element_unit("Fe").as_deref(), Some("ppm_site"));
}

/// Variety and trade names that a host lists next to its built-in materials: custom materials
/// of these names find their host, though no built-in material carries the name.
const MATERIAL_ALIASES: [&str; 33] = [
    "Chiastolite",
    "Viridine",
    "Heliodor",
    "Goshenite",
    "Red Beryl",
    "Maxixe",
    "Chrysoberyl",
    "Andradite Garnet",
    "Demantoid Garnet",
    "Topazolite",
    "Grossular Garnet",
    "Tsavorite",
    "Hessonite",
    "Rhodolite Garnet",
    "Malaya Garnet",
    "Smoky Quartz",
    "Prasiolite",
    "Rose Quartz",
    "Titanite",
    "Sphene",
    "Imperial Topaz",
    "Pink Topaz",
    "Blue Topaz",
    "Brown Topaz",
    "Rubellite",
    "Indicolite",
    "Verdelite",
    "Paraiba Tourmaline",
    "Chrome Tourmaline",
    "Schorl",
    "Dravite",
    "Nano Gem",
    "Glass-Ceramic",
];

/// Every name in a host's `materials` is a built-in material or on the alias list, and the
/// list holds no built-in and no name that no host uses.
#[test]
fn host_material_names_are_built_ins_or_listed_aliases() {
    let built_in: Vec<String> = crate::optics::materials::GemMaterial::built_in()
        .iter()
        .map(|m| m.name.to_ascii_lowercase())
        .collect();
    let is_built_in = |name: &str| built_in.contains(&name.to_ascii_lowercase());
    let hosts = &ChromophoreCatalogue::global().hosts;
    for host in hosts {
        for name in &host.materials {
            assert!(
                is_built_in(name) || MATERIAL_ALIASES.contains(&name.as_str()),
                "{}: {name:?} is neither a built-in material nor a listed alias",
                host.id
            );
        }
    }
    for alias in MATERIAL_ALIASES {
        assert!(!is_built_in(alias), "{alias:?} is a built-in material");
        assert!(
            hosts.iter().any(|h| h.materials.iter().any(|m| m == alias)),
            "{alias:?} is in no host list"
        );
    }
}

/// A valence or partner label must be a species of the split of its element (an unsplit
/// element accepts any label), treatment ids are unique and a polarization weight is at
/// most 1.
#[test]
fn labels_treatment_ids_and_weights_are_validated() {
    const SPLIT: &str = "valence_split = { Fe = { \"Fe2+\" = 0.5, \"Fe3+\" = 0.5 } }\n";
    const BAND: &str = "[[host.chromophore.band]]\ncentre_nm = 500.0\nfwhm_cm1 = 100.0\npeak_coeff = 1.0\npol = { o = 1.0, e = 1.0 }\n";
    let ion = |valence: &str| {
        format!(
            "{HOST}{SPLIT}[[host.chromophore]]\nid = \"c\"\nkind = \"ion\"\nelements = [\"Fe\"]\nconc_unit = \"ppm_site\"\nvalence = \"{valence}\"\n{BAND}"
        )
    };
    assert!(ChromophoreCatalogue::from_toml(&ion("Fe3+")).is_ok());
    let err = ChromophoreCatalogue::from_toml(&ion("Fe4+")).expect_err("a label not in the split");
    assert!(err.contains("Fe4+"), "{err}");

    let pair = |partners: &str| {
        format!(
            "{HOST}{SPLIT}[[host.chromophore]]\nid = \"p\"\nkind = \"ivct_pair\"\nelements = [\"Fe\", \"Ti\"]\nconc_unit = \"ppm_site\"\npartners = {partners}\npairing = \"clustered_min\"\n{BAND}"
        )
    };
    // Ti has no split in the host, so its label is free; Fe's must be a key.
    assert!(ChromophoreCatalogue::from_toml(&pair("[\"Fe2+\", \"Ti4+\"]")).is_ok());
    assert!(ChromophoreCatalogue::from_toml(&pair("[\"Fe5+\", \"Ti4+\"]")).is_err());

    let with_treatments = |count: usize| {
        let mut src = ion("Fe3+");
        for _ in 0..count {
            src.push_str(
                "[[host.treatment]]\nid = \"t\"\nname = \"T\"\nconditions = \"x\"\n[[host.treatment.effect]]\ntype = \"remove_centre\"\ncentre_id = \"c\"\nfactor = 0.5\n",
            );
        }
        src
    };
    assert!(ChromophoreCatalogue::from_toml(&with_treatments(1)).is_ok());
    let err =
        ChromophoreCatalogue::from_toml(&with_treatments(2)).expect_err("duplicate treatment id");
    assert!(err.contains("Duplicate treatment id"), "{err}");

    let weight = |e: &str| {
        format!(
            "{HOST}[[host.chromophore]]\nid = \"c\"\nkind = \"ion\"\nelements = [\"Cr\"]\nconc_unit = \"ppm_site\"\n[[host.chromophore.band]]\ncentre_nm = 500.0\nfwhm_cm1 = 100.0\npeak_coeff = 1.0\npol = {{ o = 1.0, e = {e} }}\n"
        )
    };
    assert!(ChromophoreCatalogue::from_toml(&weight("1.0")).is_ok());
    assert!(ChromophoreCatalogue::from_toml(&weight("1.5")).is_err());

    // The shipped data meets all three rules.
    for host in &ChromophoreCatalogue::global().hosts {
        for band in host.chromophores.iter().flat_map(|c| &c.bands) {
            assert!(band.pol.values().all(|w| (0.0..=1.0).contains(w)));
        }
    }
}

/// One invalid-treatment control: host id, treatment id, the message fragment the loader must
/// name, and the mutation that breaks the shipped treatment.
type TreatmentControl = (
    &'static str,
    &'static str,
    &'static str,
    fn(&mut TreatmentData),
);

/// The twelve mutations of shipped treatments that the loader must reject.
fn invalid_treatment_controls() -> [TreatmentControl; 12] {
    [
        (
            "corundum",
            "reducing_anneal",
            "invalid valence_shift species",
            |t| {
                t.effects[0].from = Some("Fe33+".to_owned());
            },
        ),
        (
            "corundum",
            "reducing_anneal",
            "invalid valence_shift species",
            |t| {
                t.effects[0].to = Some("Ti4+".to_owned());
            },
        ),
        (
            "corundum",
            "oxidizing_anneal",
            "invalid fixed precursor",
            |t| {
                t.requires.push("Unlisted".to_owned());
            },
        ),
        ("corundum", "oxidizing_anneal", "fraction", |t| {
            t.effects[0].fraction = Some(f64::NAN);
        }),
        (
            "corundum",
            "beryllium_diffusion",
            "invalid growth precursor",
            |t| {
                t.growth_requires.push("Unlisted".to_owned());
            },
        ),
        (
            "corundum",
            "beryllium_diffusion",
            "fixed prerequisites need fixed effects",
            |t| {
                t.requires.push("Be".to_owned());
            },
        ),
        (
            "diamond",
            "irradiation_anneal_h3",
            "species precursor or stoichiometry",
            |t| {
                t.effects[0].precursor.as_mut().unwrap().atoms_per_centre = 0;
            },
        ),
        (
            "diamond",
            "irradiation_anneal_nv",
            "species precursor or stoichiometry",
            |t| {
                t.effects[0].precursor.as_mut().unwrap().species = "Unmeasured".to_owned();
            },
        ),
        (
            "quartz",
            "gamma_irradiation",
            "invalid precursor element",
            |t| {
                t.effects[0].from = Some("Al".to_owned());
            },
        ),
        ("topaz", "irradiation_250", "unknown chromophore", |t| {
            t.effects[0].centre_id = Some("Missing".to_owned());
        }),
        ("tanzanite", "air_anneal_550", "no usable band", |t| {
            t.effects[0].bands_nm = vec![900.0];
        }),
        ("beryl", "heat_treatment_400", "factor", |t| {
            t.effects[0].factor = Some(1.25);
        }),
    ]
}

#[test]
fn treatment_loader_checks_species_precursors_modes_and_band_targets() {
    let controls = invalid_treatment_controls();
    let catalogue = ChromophoreCatalogue::global();
    assert!(ChromophoreCatalogue::from_toml(&toml::to_string(catalogue).unwrap()).is_ok());
    for (host_id, treatment_id, why, mutate) in controls {
        let mut candidate = catalogue.clone();
        let host = candidate
            .hosts
            .iter_mut()
            .find(|host| host.id == host_id)
            .unwrap();
        let treatment = host
            .treatments
            .iter_mut()
            .find(|t| t.id == treatment_id)
            .unwrap();
        mutate(treatment);
        let source = toml::to_string(&candidate).unwrap();
        let err =
            ChromophoreCatalogue::from_toml(&source).expect_err("invalid executable reference");
        assert!(
            err.contains(&format!("{host_id}/treatment/{treatment_id}")) && err.contains(why),
            "expected {why:?} for {treatment_id}: {err}",
        );
    }

    let mut invalid_growth_unit = catalogue.clone();
    let host = invalid_growth_unit
        .hosts
        .iter_mut()
        .find(|host| host.id == "corundum")
        .unwrap();
    host.element_units
        .insert("Be".to_owned(), "intensity".to_owned());
    let source = toml::to_string(&invalid_growth_unit).unwrap();
    // The host rejects an `intensity` element unit (no site density) before any
    // treatment is read, and says which host, unit and element.
    let err =
        ChromophoreCatalogue::from_toml(&source).expect_err("an element unit needs a site density");
    assert!(
        err.contains("Host corundum") && err.contains("invalid element unit intensity for Be"),
        "{err}"
    );
}

#[test]
fn end_member_data_is_complete() {
    let cat = ChromophoreCatalogue::global();
    for h in cat.hosts.iter().filter(|h| !h.end_members.is_empty()) {
        assert_eq!(
            h.end_members.iter().filter(|m| m.colorless).count(),
            1,
            "{}",
            h.id
        );
        for c in h.chromophores.iter().filter(|c| c.kind == "end_member") {
            assert!(
                h.end_members
                    .iter()
                    .any(|m| Some(&m.id) == c.end_member.as_ref())
            );
        }
    }
    assert!(cat.end_member("almandine").is_some());
}

#[test]
fn concurrent_custom_garnet_optics_use_their_own_end_members() {
    use std::{sync::Barrier, thread};

    let global = ChromophoreCatalogue::global();
    let host = global
        .hosts
        .iter()
        .find(|host| {
            host.end_members
                .iter()
                .any(|member| member.id == "almandine")
        })
        .unwrap();
    let mut recipe = crate::optics::chromophore::ColorRecipe::new(&host.id, global.data_version);
    assert!(recipe.set_amount("almandine", 0.25));
    let original = global.recipe_optics(&recipe).unwrap();
    let custom = |offset: f64| {
        let mut catalogue = global.clone();
        let host = catalogue
            .hosts
            .iter_mut()
            .find(|other| other.id == host.id)
            .unwrap();
        let almandine = host
            .end_members
            .iter_mut()
            .find(|member| member.id == "almandine")
            .unwrap();
        almandine.ri += offset;
        ChromophoreCatalogue::from_toml(&toml::to_string(&catalogue).unwrap()).unwrap()
    };
    let first = custom(0.08);
    let second = custom(-0.04);
    let assert_optics = |catalogue: &ChromophoreCatalogue, offset: f64| {
        let got = catalogue.recipe_optics(&recipe).unwrap();
        assert!((got.0 - (original.0 + offset)).abs() < 1e-12);
        assert_eq!(got.1, original.1);
    };
    assert_optics(&second, -0.01);
    assert_optics(&first, 0.02);
    let barrier = Barrier::new(2);
    thread::scope(|scope| {
        scope.spawn(|| {
            barrier.wait();
            assert_optics(&first, 0.02);
        });
        scope.spawn(|| {
            barrier.wait();
            assert_optics(&second, -0.01);
        });
    });
    assert_optics(global, 0.0);
}
