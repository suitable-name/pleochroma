//! The data tables of `data/chromophores.toml` agree with the fits, formulas and sources they
//! rest on: one Mn3+ chromophore in beryl, catalogue bands that follow the measured
//! variants, the corundum Fe2+-Fe3+ band at its published position, atom densities, end-member
//! constants, a source on every band and the YAG, GGG and holmium cubic zirconia
//! coefficients per ppm of all atoms.

use super::*;

fn cat() -> &'static ChromophoreCatalogue {
    ChromophoreCatalogue::global()
}

fn chromo(host: &str, id: &str) -> &'static ChromophoreData {
    cat()
        .host(host)
        .unwrap_or_else(|| panic!("no host {host}"))
        .chromophores
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no chromophore {id} in {host}"))
}

/// The `nth` band of a chromophore. `nth` counts in ascending centre order: the catalogue
/// sorts the bands of every chromophore by `centre_nm` when it loads.
fn band(host: &str, id: &str, nth: usize) -> &'static BandData {
    chromo(host, id)
        .bands
        .get(nth)
        .unwrap_or_else(|| panic!("{host}/{id} has no band {nth}"))
}

fn weight(band: &BandData, key: &str) -> f64 {
    band.pol
        .get(key)
        .copied()
        .unwrap_or_else(|| panic!("band at {} nm has no {key} weight", band.centre_nm))
}

fn near(got: f64, want: f64, tolerance: f64, what: &str) {
    assert!(
        (got - want).abs() <= tolerance,
        "{what}: {got} against {want}"
    );
}

/// Beryl has one Mn3+ chromophore, so one Mn amount gives one band at 560 nm, not a red
/// beryl band and a second morganite band (567 nm) from the same Mn, and no band sits on a
/// `Mn2+` label that the source assigns to Mn3+.
#[test]
fn beryl_manganese_gives_one_mn3_band_not_two() {
    let beryl = cat().host("beryl").expect("beryl host");
    let manganese: Vec<_> = beryl
        .chromophores
        .iter()
        .filter(|c| c.elements.len() == 1 && c.elements.first().is_some_and(|e| e == "Mn"))
        .collect();
    assert_eq!(manganese.len(), 1, "one chromophore reads the beryl Mn");
    let mn = manganese.first().expect("one entry");
    assert_eq!(mn.valence.as_deref(), Some("Mn3+"));

    let amount = 0.1;
    let mut recipe = ColorRecipe::new("beryl", cat().data_version);
    assert!(recipe.set_amount("Mn", amount));
    let tensor = super::resolve::resolve_unbudgeted(&recipe, cat()).expect("resolves");
    let visible: Vec<_> = tensor
        .o_ray
        .iter()
        .filter(|b| (540.0..600.0).contains(&b.center_nm))
        .collect();
    assert_eq!(visible.len(), 1, "bands near 560 nm: {visible:?}");
    let share = beryl.valence_split["Mn"]["Mn3+"];
    let coeff = mn
        .bands
        .first()
        .and_then(|b| b.peak_coeff)
        .expect("the Mn3+ band has a peak");
    let want = coeff * amount * share * recipe.strength / 10.0;
    let got = visible.first().map_or(0.0, |b| f64::from(b.peak));
    near(got, want, want * 0.01, "o-ray peak per mm");
}

/// The catalogue bands carry the centres and weights of the measured fits the variants
/// use (smoky quartz, heliodor, andalusite V/Cr, benitoite, YAG Cr3+, chrome tourmaline).
#[test]
fn catalogue_bands_follow_the_fits_of_the_measured_variants() {
    // Smoky quartz: the e-ray absorbs 1.5 to 1.75 times more than the o-ray.
    let smoky = band("quartz", "Al hole centre (smoky)", 0);
    let ratio = weight(smoky, "e") / weight(smoky, "o");
    assert!((1.5..=1.75).contains(&ratio), "smoky e/o {ratio}");

    // Heliodor: a wide UV edge, not two narrow lines at 370 and 426 nm.
    let edge = band("beryl", "Fe3+ (heliodor)", 0);
    assert!(
        edge.centre_nm < 320.0,
        "heliodor edge at {} nm",
        edge.centre_nm
    );
    assert!(edge.fwhm_cm1.is_some_and(|w| w > 5000.0));

    // Andalusite V/Cr: 418.6 and 563.5 nm, the second at 0.125 / 0.5166 of the first.
    let first = band("andalusite", "V3+ / Cr3+", 0);
    let second = band("andalusite", "V3+ / Cr3+", 1);
    near(first.centre_nm, 418.6, 0.05, "andalusite first centre");
    near(second.centre_nm, 563.5, 0.05, "andalusite second centre");
    let peaks = second.peak_coeff.unwrap_or(0.0) / first.peak_coeff.unwrap_or(1.0);
    near(peaks, 0.125 / 0.5166, 0.002, "andalusite peak ratio");
    assert!(weight(first, "b") < 0.2 && weight(first, "g") < 0.2);

    // Benitoite: the measured e-ray band at 697.87 nm.
    near(
        band("benitoite", "Fe2+-Ti4+ IVCT", 0).centre_nm,
        697.87,
        0.01,
        "benitoite centre",
    );

    // YAG Cr3+: 605 nm.
    near(
        band("yag", "Cr3+", 1).centre_nm,
        605.0,
        0.5,
        "YAG Cr3+ centre",
    );

    // Chrome tourmaline: e weight 0.4 on both bands.
    for nth in 0..2 {
        let b = band("tourmaline", "Cr3+/V3+ (chrome tourmaline)", nth);
        near(weight(b, "e"), 0.4, 1e-9, "chrome tourmaline e weight");
    }
}

/// The beryl Fe2+-Fe3+ pair and its Fe2+ band follow the fit of the measured aquamarine
/// (Caltech GRR 1488): e-ray pair band at 658.6 nm, Fe2+ in the o-ray at 825.1 nm and in the
/// e-ray at 877.2 nm, the e / o peak ratio of the Fe2+ coefficients 0.8922 / 0.7198.
#[test]
fn beryl_iron_bands_follow_the_fit_of_the_measured_aquamarine() {
    let id = "Fe2+-Fe3+ IVCT";
    let (pair, fe_o, fe_e) = (
        band("beryl", id, 0),
        band("beryl", id, 1),
        band("beryl", id, 2),
    );
    near(pair.centre_nm, 658.6, 0.05, "beryl pair centre");
    near(fe_o.centre_nm, 825.1, 0.05, "beryl Fe2+ o-ray centre");
    near(fe_e.centre_nm, 877.2, 0.05, "beryl Fe2+ e-ray centre");
    near(
        pair.fwhm_cm1.expect("pair width"),
        5770.0,
        1e-9,
        "beryl pair FWHM",
    );
    near(
        weight(pair, "o") / weight(pair, "e"),
        0.1117 / 0.6564,
        0.0005,
        "beryl pair o / e weight ratio",
    );
    assert!(
        !fe_o.pol.contains_key("e"),
        "the 825.1 nm band is o-ray only"
    );
    assert!(
        !fe_e.pol.contains_key("o"),
        "the 877.2 nm band is e-ray only"
    );
    near(
        fe_e.peak_coeff.expect("e peak") / fe_o.peak_coeff.expect("o peak"),
        0.8922 / 0.7198,
        0.001,
        "beryl Fe2+ e / o peak ratio",
    );
}

/// The envelopes of diamond H3 and H4 end at their zero-phonon lines
/// (503.2 and 496.0 nm): the centre lies two sigma above the line in energy, and no band lies
/// beyond the line; fails when a band moves back onto a line.
#[test]
fn the_diamond_h3_and_h4_envelopes_end_at_their_zero_phonon_lines() {
    for (id, fwhm, zpl_nm) in [
        ("H3 / H4 (N-V-N, 2N+V; 4N+2V)", 1800.0, 503.2),
        ("H4 (4N+2V)", 2000.0, 496.0),
    ] {
        let chromophore = chromo("diamond", id);
        for b in &chromophore.bands {
            assert!(b.centre_nm <= zpl_nm, "band at {} nm", b.centre_nm);
        }
        let b = chromophore
            .bands
            .iter()
            .find(|b| b.fwhm_cm1 == Some(fwhm))
            .unwrap_or_else(|| panic!("no band with FWHM {fwhm}"));
        let foot_cm1 = 1e7 / b.centre_nm - 2.0 * fwhm / 2.35482;
        near(foot_cm1, 1e7 / zpl_nm, 1.0, "foot of the envelope");
    }
}

/// The H3 / H4 treatment is named by the colors its absorption gives,
/// yellow to green-yellow; fails when the name is of another color family.
#[test]
fn the_h3_treatment_is_named_by_its_absorption_color() {
    let treatment = cat()
        .host("diamond")
        .expect("diamond")
        .treatments
        .iter()
        .find(|t| t.id == "irradiation_anneal_h3")
        .expect("treatment");
    assert_eq!(
        treatment.name,
        "Irradiation + anneal (H3/H4, yellow to green-yellow)"
    );
}

/// The diamond NV0 envelope ends at its zero-phonon line (575.0
/// nm): the centre lies two sigma above the line in energy; fails when a band moves back onto a
/// line. The NV- band keeps the Report's prose value of 560 nm, and no
/// band sits on a zero-phonon line (575.0 or 637.0 nm).
#[test]
fn the_diamond_nv0_envelope_ends_at_its_zero_phonon_line() {
    let chromophore = chromo("diamond", "NV0 / NV- (pink)");
    let nv0 = chromophore
        .bands
        .iter()
        .find(|b| b.fwhm_cm1 == Some(2500.0))
        .expect("the NV0 band");
    let foot_cm1 = 1e7 / nv0.centre_nm - 2.0 * 2500.0 / 2.35482;
    near(foot_cm1, 1e7 / 575.0, 1.0, "foot of the NV0 envelope");
    let nv_minus = chromophore
        .bands
        .iter()
        .find(|b| b.fwhm_cm1 == Some(3000.0))
        .expect("the NV- band");
    near(nv_minus.centre_nm, 560.0, 1e-9, "NV- centre");
    for b in &chromophore.bands {
        assert!(
            (b.centre_nm - 575.0).abs() >= 1.0 && (b.centre_nm - 637.0).abs() >= 1.0,
            "band on a zero-phonon line at {} nm",
            b.centre_nm
        );
    }
}

/// Beryl has one treatment, the heat treatment that removes the yellow Fe3+
/// bands; it needs iron; fails when the treatment, its effect or its requirement changes.
#[test]
fn beryl_has_a_heat_treatment_that_removes_the_fe3_yellow() {
    let beryl = cat().host("beryl").expect("beryl host");
    assert_eq!(beryl.treatments.len(), 1);
    let treatment = beryl.treatments.first().expect("one treatment");
    assert_eq!(treatment.id, "heat_treatment_400");
    assert_eq!(
        treatment.name,
        "Heat treatment (400\u{b0}C, greenish to blue)"
    );
    assert_eq!(treatment.requires, ["Fe"]);
    assert_eq!(treatment.effects.len(), 1);
    let effect = treatment.effects.first().expect("one effect");
    assert_eq!(effect.effect_type, "remove_centre");
    assert_eq!(effect.centre_id.as_deref(), Some("Fe3+ (heliodor)"));
    assert_eq!(effect.factor, Some(0.0));
    assert_eq!(
        effect.bands_nm.len(),
        0,
        "the effect takes every band of the centre"
    );
    let with_iron = cat().selectable_treatments("beryl", &["Fe"]);
    assert!(with_iron.iter().any(|t| t.id == "heat_treatment_400"));
    assert_eq!(
        cat().selectable_treatments("beryl", &["Mn"]).len(),
        0,
        "manganese alone is offered no treatment"
    );
}

/// The long-wave band of the corundum Fe2+-Fe3+ pair sits at the published 880.28 nm
/// (11360 cm-1), its width and weights are the refit to the S-Bas minus S-Met difference
/// (`cargo test -p pleochroma --lib the_corundum_iron_pair_band`), and no polarization
/// weight in the file is above 1 (the file's rule: the largest weight is 1).
#[test]
fn the_corundum_iron_pair_band_sits_at_its_published_position() {
    let pair = chromo("corundum", "Fe2+-Fe3+");
    let b = pair
        .bands
        .iter()
        .max_by(|a, b| a.centre_nm.total_cmp(&b.centre_nm))
        .expect("the pair has bands");
    near(
        b.centre_nm,
        1.0e7 / 11_360.0,
        0.01,
        "centre of the long-wave band",
    );
    let source = b.source.as_deref().expect("the band has a source");
    assert!(source.contains("11360 cm-1"), "{source}");
    assert!(source.contains("centre fixed"), "{source}");
    assert_eq!(
        source.contains("rests on its bounds"),
        b.confidence.as_deref() == Some("estimate"),
        "the bound text and the estimate flag go together: {source}"
    );
    for pair_band in &pair.bands {
        let largest = pair_band.pol.values().copied().fold(0.0_f64, f64::max);
        near(
            largest,
            1.0,
            0.0,
            &format!("largest weight of the band at {} nm", pair_band.centre_nm),
        );
    }
    let residual = b.fit_residual_de00.expect("the refit records its residual");
    assert!(
        residual < 7.57,
        "the refit is not worse than 7.57: {residual}"
    );
    assert!((residual - 5.06).abs() <= 0.01, "residual {residual}");
    near(weight(b, "o"), 1.0, 0.0, "o weight");
    assert!(weight(b, "e") < 1.0);
    assert!((weight(b, "e") - 0.773_080).abs() < 1e-6);
    assert!((b.peak_coeff.expect("peak") - 1.02786).abs() < 1e-5);
    near(b.fwhm_cm1.expect("width"), 5950.0, 0.0, "fwhm_cm1");
    for host in &cat().hosts {
        if host.id != "corundum" {
            continue;
        }
        for c in &host.chromophores {
            for band in &c.bands {
                assert!(
                    !(band.centre_nm == 800.0 && band.transition_class.as_deref() == Some("ivct")),
                    "{}: ivct band at exactly 800 nm",
                    c.id
                );
            }
        }
    }
    for (host, chromophore, band) in cat().hosts.iter().flat_map(|h| {
        h.chromophores
            .iter()
            .flat_map(move |c| c.bands.iter().map(move |b| (&h.id, &c.id, b)))
    }) {
        for (key, w) in &band.pol {
            assert!(
                *w <= 1.0 + 1e-9,
                "{host}/{chromophore}: weight {key} = {w} at {} nm is above 1",
                band.centre_nm
            );
        }
    }
}

/// The total atom density of the tourmaline, opal and tanzanite hosts is the atoms of
/// the formula unit (54, 3.81 for `SiO2` + 0.27 `H2O`, 22) times the formula units per cm^3.
#[test]
fn atom_density_matches_the_atoms_of_the_formula() {
    const AVOGADRO: f64 = 6.022_140_76e23;
    for (host, atoms) in [("tourmaline", 54.0), ("opal", 3.81), ("tanzanite", 22.0)] {
        let h = cat().host(host).expect("host");
        let formula_units = h.density_g_cm3 * AVOGADRO / h.formula_weight_g_mol;
        let want = atoms * formula_units;
        near(
            h.total_atom_density_cm3,
            want,
            want * 0.002,
            &format!("{host} total atom density"),
        );
    }
}

/// Almandine takes the pure end member's specific gravity, and forsterite and fayalite
/// both hold `n_beta`, so Fo90 is not mixed from `n_alpha` and `n_beta`.
#[test]
fn end_member_constants_follow_one_convention() {
    let c = cat();
    near(
        c.end_member("almandine").expect("almandine").sg,
        4.32,
        0.01,
        "almandine sg",
    );
    near(
        c.end_member("forsterite").expect("forsterite").ri,
        1.651,
        0.001,
        "forsterite n_beta",
    );
    near(
        c.end_member("fayalite").expect("fayalite").ri,
        1.864,
        0.001,
        "fayalite n_beta",
    );
}

/// Whether `text` holds four ASCII digits in a row that start with 19 or 20 (a year).
fn has_year(text: &str) -> bool {
    text.as_bytes()
        .windows(4)
        .any(|w| w.iter().all(u8::is_ascii_digit) && (w.starts_with(b"19") || w.starts_with(b"20")))
}

/// Every band names where its numbers come from: it names a document ("Report p.",
/// "research-", "docs/", "doi", "http", "GIA", "Caltech", "GRR" or a year), or its source says
/// "estimate" and how the band was derived; no band carries a placeholder text.
#[test]
fn every_band_names_a_document_or_says_how_it_was_estimated() {
    const REFUSED: [&str; 6] = [
        "no primary source",
        "unknown",
        "placeholder",
        "not on file",
        "uncited",
        "tbd",
    ];
    const DOCUMENTS: [&str; 7] = [
        "Report p.",
        "research-",
        "docs/",
        "doi",
        "http",
        "GIA",
        "Caltech",
    ];
    let mut pinned = 0;
    let mut offered_estimates = 0;
    for (host, chromophore, offered, band) in cat().hosts.iter().flat_map(|h| {
        h.chromophores.iter().flat_map(move |c| {
            c.bands
                .iter()
                .map(move |b| (&h.id, &c.id, c.is_offered(), b))
        })
    }) {
        let source = band.source.as_deref().unwrap_or_default().trim();
        let what = format!("{host}/{chromophore} band at {} nm", band.centre_nm);
        assert!(!source.is_empty(), "{what} has no source");
        let lower = source.to_lowercase();
        for refused in REFUSED {
            assert!(
                !lower.contains(refused),
                "{what}: the source says {refused:?}: {source:?}"
            );
        }
        let estimate = band.confidence.as_deref() == Some("estimate");
        if estimate && offered {
            offered_estimates += 1;
        }
        let names_document = DOCUMENTS.iter().any(|d| source.contains(d))
            || source.contains("GRR")
            || has_year(source);
        assert!(
            names_document || lower.contains("estimate"),
            "{what}: the source names no document and does not say how it was estimated \
             ({offered_estimates} offered estimate bands so far): {source:?}"
        );
        if matches!(
            chromophore.as_str(),
            "Fe2+-Fe3+ IVCT (proposed)" | "Fe3+ / O-Fe CT edge"
        ) {
            assert!(estimate, "{what}: a band without a peak is an estimate");
            assert!(
                source.starts_with("estimate:"),
                "{what}: a former placeholder band says how it was estimated, got {source:?}"
            );
            pinned += 1;
        }
    }
    assert_eq!(pinned, 2, "both former placeholder bands were checked");
}

/// The coefficient of the `nth` band of `host` / `id` against `want`, within a relative `rel`.
fn coeff_is(host: &str, id: &str, nth: usize, want: f64, rel: f64) {
    let got = band(host, id, nth).peak_coeff.expect("a peak coefficient");
    assert!(
        (got / want - 1.0).abs() <= rel,
        "{host}/{id} band {nth}: {got} against {want}"
    );
}

/// The Report's per-site-ppm strengths of the YAG and GGG rows times the conversion to ppm of
/// all atoms: `total / cation` on the Y and Gd site, 4 on the Al and Ga site (20 atoms per 5).
#[test]
fn yag_ggg_and_holmium_zirconia_coefficients_are_per_ppm_of_all_atoms() {
    let yag = cat().host("yag").expect("yag");
    let ggg = cat().host("ggg").expect("ggg");
    let y_site = yag.total_atom_density_cm3 / yag.cation_site_density_cm3;
    let gd_site = ggg.total_atom_density_cm3 / ggg.cation_site_density_cm3;
    for host in ["yag", "ggg", "cubic_zirconia"] {
        for c in &cat().host(host).expect("host").chromophores {
            if host != "cubic_zirconia" || c.id.starts_with("Ho3+") {
                assert_eq!(c.conc_unit, "ppma_all", "{host}/{}", c.id);
            }
        }
    }
    // Ce 460 nm: sigma 2.8e-18 cm^2 is the cross section per ion; the coefficient is that sigma
    // times the density of 1 ppm of all atoms, within the 28 % the Report's sigma and the
    // prior estimate differ by.
    let per_atom = |nth: usize, id: &str| {
        band("yag", id, nth).peak_coeff.expect("peak") / (1e-6 * yag.total_atom_density_cm3)
    };
    let ce = per_atom(1, "Ce3+");
    assert!(
        (1.9e-18..=2.9e-18).contains(&ce),
        "Ce 460 cross section {ce}"
    );
    for nth in [0, 1] {
        let cr = per_atom(nth, "Cr3+");
        assert!((3.4e-20..=3.6e-20).contains(&cr), "Cr band {nth}: {cr}");
    }
    let nd = 1500.0 * band("yag", "Nd3+", 1).peak_coeff.expect("peak");
    assert!(
        (nd / 3.0 - 1.0).abs() < 0.01,
        "Nd 586: {nd} cm-1 per at% of Y"
    );
    coeff_is("yag", "Er3+", 0, 3.0e-4 * y_site, 1e-4);
    coeff_is("yag", "Er3+", 1, 1.5e-4 * y_site, 1e-4);
    coeff_is("yag", "Ho3+", 0, 2.5e-4 * y_site, 1e-4);
    coeff_is("yag", "Ho3+", 1, 2.0e-4 * y_site, 1e-4);
    coeff_is("yag", "Ce3+", 0, 0.015 * y_site, 1e-4);
    coeff_is("ggg", "Cr3+", 0, 6.0e-4 * 4.0, 1e-4);
    coeff_is("ggg", "Cr3+", 1, 6.0e-4 * 4.0, 1e-4);
    coeff_is("ggg", "Nd3+", 0, 2.75e-4 * gd_site, 1e-4);
    let cz = cat().host("cubic_zirconia").expect("cubic zirconia");
    let ho = band("cubic_zirconia", "Ho3+ (yellow-pink color change)", 0);
    let ppma = 7780.0;
    let mol_per_litre = ppma * 1e-6 * cz.total_atom_density_cm3 / 6.022_140_76e23 * 1000.0;
    let epsilon = ppma * ho.peak_coeff.expect("peak") / (10.0_f64.ln() * mol_per_litre);
    assert!(
        (4.0..=5.0).contains(&epsilon),
        "CZ Ho 450 nm epsilon {epsilon}"
    );
}

/// The YAG Ce3+ 460 nm band carries the Report's cross section and agrees with it: the loader
/// does not mark it suspect (the coefficient is within 2x of sigma times the atom density).
#[test]
fn yag_ce_460_passes_the_cross_section_check() {
    let ce = band("yag", "Ce3+", 1);
    assert!((ce.centre_nm - 460.0).abs() < 0.01, "band order");
    assert_eq!(ce.sigma_cm2, Some(2.8e-18));
    assert!(ce.suspect.is_none(), "suspect: {:?}", ce.suspect);
}

/// YAG Er3+ and Ho3+ are offered up to tens of at% of Y (1 at% of Y = 1500 `ppma_all`).
#[test]
fn yag_erbium_and_holmium_ranges_reach_tens_of_atomic_percent() {
    for id in ["Er3+", "Ho3+"] {
        let typical = chromo("yag", id).conc_typical.expect("conc_typical");
        assert_eq!(typical, [1500.0, 45000.0], "yag/{id}");
        assert!(
            (typical[1] / 1500.0 - 30.0).abs() < 1e-9,
            "yag/{id} at% of Y"
        );
    }
}
