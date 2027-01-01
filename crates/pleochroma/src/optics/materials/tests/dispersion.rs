//! Dispersion regression tests: Abbe numbers, `n_d` at the sodium D line, physical
//! bounds at the sampled band edges, and the wavelength-dependent extraordinary
//! index.

use crate::optics::{
    dispersion::{DispersionModel, LINE_B_NM, LINE_G_NM},
    materials::{GemMaterial, OpticalCharacter},
};

/// Ruby shares Sapphire's host curves, and Ametrine its Citrine's optics, field for field.
#[test]
fn shared_curve_entries_equal_their_source() {
    let by = |name: &str| GemMaterial::by_name(name).expect("built-in");
    let (sapphire, ruby) = (by("Sapphire"), by("Ruby"));
    assert_eq!(ruby.dispersion, sapphire.dispersion);
    assert_eq!(
        ruby.uniaxial_extraordinary_dispersion,
        sapphire.uniaxial_extraordinary_dispersion
    );
    let (citrine, ametrine) = (by("Citrine"), by("Ametrine"));
    assert_eq!(ametrine.dispersion, citrine.dispersion);
    assert_eq!(
        ametrine.birefringence_delta.to_bits(),
        citrine.birefringence_delta.to_bits()
    );
    assert_eq!(
        ametrine.uniaxial_extraordinary_dispersion,
        citrine.uniaxial_extraordinary_dispersion
    );
}

/// O3 item 4: Labradorite and Moonstone hold the F-C dispersion they state (B-G 0.012 times the
/// house ratio 0.579), and a custom material typed with the same numbers gets the same curve.
#[test]
fn the_feldspar_curves_hold_the_f_minus_c_dispersion_they_state() {
    let stated = 0.012_f32 * 0.579;
    for (name, n_d) in [("Labradorite", 1.5625_f32), ("Moonstone", 1.523)] {
        let built_in = GemMaterial::by_name(name).expect("built-in");
        let got = built_in.dispersion.n_f() - built_in.dispersion.n_c();
        assert!(
            (got - stated).abs() < 1.0e-6,
            "{name}: {got} against {stated}"
        );

        let custom = GemMaterial::new_custom("x", n_d, stated, 0.0, [0.0; 3]);
        let (
            DispersionModel::Cauchy {
                a: a_built,
                b: b_built,
                ..
            },
            DispersionModel::Cauchy {
                a: a_custom,
                b: b_custom,
                ..
            },
        ) = (&built_in.dispersion, &custom.dispersion)
        else {
            panic!("{name}: both curves are Cauchy");
        };
        assert_eq!(b_built.to_bits(), b_custom.to_bits(), "{name}");
        assert!((a_built - a_custom).abs() < 1.0e-6, "{name}");
    }
}

/// Verifies every built-in material's computed Abbe number
/// `V_d = (n_d - 1) / (n_F - n_C)` against a trusted-source reference value, so a
/// future mistyped coefficient (Sellmeier or Cauchy) gets caught instead of
/// silently shipping -- see each material's own doc comment in `all_materials` for
/// the primary/reputable source and the derivation of its target Abbe number.
///
/// Source priority for these targets:
///   1. Primary optical measurements (Sellmeier/Cauchy fits from refractiveindex.info
///      and the papers it cites).
///   2. Reputable gemological references (GIA, Mindat, Handbook of Mineralogy,
///      International Gem Society), corroborated by 2+ sources where possible. Their
///      "dispersion" figures are Fraunhofer B-G values, never plugged into an F-C slot.
///
/// Two confidence tiers, reflected in the tolerance:
///   - TIGHT (0.5): Diamond, Sapphire, Ruby, Quartz, Spinel, Cubic Zirconia,
///     Alexandrite, Synthetic Moissanite, GGG. Dispersion coefficients come from a
///     primary optical-constants paper, and the target is computed from that formula.
///   - LOWER CONFIDENCE (2.5-4.0, roughly 5-12% relative): Zircon, Topaz,
///     Tourmaline, Tanzanite, Emerald. No primary Sellmeier/Cauchy fit exists for these
///     species, so `n_d` comes from 2+ gemological sources. The dispersion shape is a
///     2-parameter Cauchy fit from `n_d` and a Delta n(F-C) converted from the B-G figure
///     with the B-G->F-C ratio (0.579) that the primary curves give.
#[test]
fn builtin_material_abbe_numbers_match_published_values() {
    // (name, sourced Abbe number V_d, tolerance)
    let expected: &[(&str, f32, f32)] = &[
        // -- tight tier: primary Sellmeier source for both n_d and V_d --
        ("Diamond", 55.27, 0.5),
        ("Sapphire", 72.27, 0.5),
        ("Ruby", 72.27, 0.5),
        ("Quartz", 69.65, 0.5),
        ("Spinel", 60.63, 0.5),
        ("Cubic Zirconia", 33.52, 0.5),
        ("Alexandrite", 73.90, 0.5),
        ("Synthetic Moissanite", 25.94, 0.5),
        // Wood & Nassau 1990 Sellmeier: V_d = 0.97014 / 0.02546 = 38.11
        ("GGG", 38.11, 0.5),
        // -- lower-confidence tier: no primary fit exists; n_d from corroborated
        // gemological sources, dispersion shape from a gemological B-G figure
        // converted via the physically-derived 0.579 ratio -- see each entry's
        // comment in `all_materials` --
        ("Zircon", 40.96, 3.0),
        ("Topaz", 76.83, 4.0),
        ("Tourmaline", 64.58, 3.5),
        // Hurlbut's n_beta 1.6943 as the base curve: V_d = 0.6943 / 0.017422 = 39.85
        ("Tanzanite", 39.85, 3.0),
        ("Emerald", 70.93, 3.5),
    ];

    for &(name, published_abbe, tol) in expected {
        let material = GemMaterial::by_name(name)
            .unwrap_or_else(|| panic!("{name} must be a built-in material"));
        let n_f = material.dispersion.evaluate(486.1);
        let n_d = material.dispersion.evaluate(589.3);
        let n_c = material.dispersion.evaluate(656.3);
        let dn = n_f - n_c;
        assert!(
            dn > 0.0,
            "{name}: Delta n(F-C) must be positive (normal dispersion), got {dn}"
        );
        let computed_abbe = (n_d - 1.0) / dn;
        assert!(
            (computed_abbe - published_abbe).abs() <= tol,
            "{name}: computed Abbe V_d={computed_abbe:.2} (n_d={n_d:.5}, n_F={n_f:.5}, n_C={n_c:.5}) \
                 does not match published V_d={published_abbe:.2} within tolerance {tol} -- check the \
                 dispersion coefficients against the source cited in all_materials()"
        );
    }
}
/// The Abbe numbers that the comments at the materials state are those of the curves.
#[test]
fn the_abbe_numbers_in_the_comments_are_those_of_the_curves() {
    for (name, stated) in [
        ("Peridot", 57.77_f32),
        ("YAG", 52.55),
        ("Grossular Garnet (Tsavorite)", 45.28),
        ("Chrysoberyl (Yellow)", 74.36),
        ("Glass (N-BK7)", 64.13),
    ] {
        let got = GemMaterial::by_name(name)
            .expect("built-in")
            .dispersion
            .abbe_number();
        assert!(
            got.is_some_and(|abbe| (abbe - stated).abs() < 0.02),
            "{name}: {got:?} against {stated}"
        );
    }
}

/// Companion to `builtin_material_abbe_numbers_match_published_values`: pins `n_d` at the
/// sodium D line (589.3nm) for the re-sourced materials. `n_d` sets the critical angle, so
/// brilliance, windowing and extinction depend on it. A change of more than about 0.002 is
/// significant downstream and must be deliberate. Zircon's 1.925 is corroborated by the
/// Handbook of Mineralogy and International Gem Society. Tests that hardcode zircon's
/// brilliance or pose behaviour must follow this value.
#[test]
fn builtin_material_n_d_matches_sourced_values() {
    // (name, sourced n_d, tolerance)
    let expected_n_d: &[(&str, f32, f32)] = &[
        ("Zircon", 1.925, 1e-4),
        ("Synthetic Moissanite", 2.647_434, 1e-4),
        ("Topaz", 1.627_178, 1e-4),
        ("Tourmaline", 1.639_405, 1e-4),
        ("Tanzanite", 1.694_3, 1e-4),
        ("Alexandrite", 1.742_73, 1e-4),
    ];

    for &(name, expected, tol) in expected_n_d {
        let material = GemMaterial::by_name(name)
            .unwrap_or_else(|| panic!("{name} must be a built-in material"));
        let n_d = material.dispersion.evaluate(589.3);
        assert!(
            (n_d - expected).abs() < tol,
            "{name}: n_d={n_d:.6} does not match the sourced value {expected:.6} -- check the \
                 dispersion coefficients against the source cited in all_materials(); if this is a \
                 deliberate re-sourcing, update this test's expected value and flag the n_d change \
                 in the task report if it moves by more than ~0.002 (critical-angle significance)"
        );
    }
}
/// Every built-in dispersion curve (Sellmeier or Cauchy) evaluates to a finite index `n >= 1.0`
/// at both ends of the sampled visible band (380nm, 780nm), not only near the D line. Most
/// Cauchy fits are verified only near 486-656nm, so this guards against an extrapolation that
/// gives `n < 1` or NaN. It also covers the `.max(1.0)` floor of `DispersionModel::Cauchy`.
#[test]
fn every_builtin_dispersion_curve_stays_physical_at_the_sampled_band_edges() {
    for material in GemMaterial::all_materials() {
        for lambda_nm in [380.0f32, 780.0] {
            let n = material.dispersion.evaluate(lambda_nm);
            assert!(
                n.is_finite(),
                "{}: dispersion.evaluate({lambda_nm}) must be finite, got {n}",
                material.name
            );
            assert!(
                n >= 1.0,
                "{}: dispersion.evaluate({lambda_nm}) = {n} must be >= 1.0 \
                     (physically-impossible index)",
                material.name
            );
            // The extraordinary ray (when a genuine independent curve is
            // present, or the constant-offset fallback otherwise) must be
            // equally well-behaved.
            if material.optical_character == OpticalCharacter::UniaxialPositive
                || material.optical_character == OpticalCharacter::UniaxialNegative
            {
                let n_e = material.extraordinary_index_at(lambda_nm, n);
                assert!(
                    n_e.is_finite() && n_e >= 1.0,
                    "{}: extraordinary_index_at({lambda_nm}, {n}) = {n_e} must be \
                         finite and >= 1.0",
                    material.name
                );
            }
        }
    }
}
/// Each target material resolves by its own exact name, and its `n(589.3nm)` matches the
/// target table below within the given tolerance.
#[test]
fn new_species_match_their_target_n_d_within_tolerance() {
    // (name, target n_D, tolerance)
    let expected: &[(&str, f32, f32)] = &[
        ("Aquamarine", 1.577, 0.002),
        ("Morganite", 1.577, 0.002),
        ("Chrysoberyl (Yellow)", 1.746, 0.002),
        ("Amethyst", 1.544, 0.001),
        ("Citrine", 1.544, 0.001),
        ("Pyrope Garnet", 1.714, 0.002),
        ("Almandine Garnet", 1.790, 0.002),
        ("Spessartine Garnet", 1.800, 0.002),
        ("Color-Change Garnet (Pyrope-Spessartine)", 1.760, 0.001),
        ("Grossular Garnet (Tsavorite)", 1.734, 0.002),
        ("Andradite Garnet (Demantoid)", 1.887, 0.002),
        // base curve = n_beta
        ("Peridot", 1.669, 0.002),
        ("YAG", 1.833, 0.002),
        ("Benitoite", 1.757, 0.002),
        ("Andalusite", 1.634, 0.002),
        ("Opal", 1.45, 0.002),
        ("Glass (N-BK7)", 1.5168, 0.002),
        ("Glass (F2)", 1.620, 0.002),
    ];

    for &(name, target_n_d, tol) in expected {
        let material =
            GemMaterial::by_name(name).unwrap_or_else(|| panic!("{name} must resolve via by_name"));
        assert_eq!(material.name, name, "{name} must resolve to itself exactly");
        let n_d = material.dispersion.evaluate(589.3);
        assert!(
            (n_d - target_n_d).abs() <= tol,
            "{name}: n_d={n_d:.5} does not match target {target_n_d} within {tol}"
        );
    }

    // GGG is checked separately and tighter: its Sellmeier is Wood & Nassau (1990)
    // Table I, whose D-line index is the paper's n_D = 1.97014.
    let ggg = GemMaterial::by_name("GGG").expect("GGG must resolve via by_name");
    let ggg_n_d = ggg.dispersion.evaluate(589.3);
    assert!(
        (ggg_n_d - 1.970_14).abs() <= 5e-4,
        "GGG: n_d={ggg_n_d:.5} does not match Wood & Nassau's 1.97014 within 5e-4"
    );
}

/// GGG's stored dispersion is Wood & Nassau's (Appl. Opt. 29, 3704, 1990) three-term
/// Sellmeier from their Table I (average of four crystals). The F-line value is the
/// formula's 1.98833: the paper's printed Table II `n_F` (1.98337) is inconsistent with
/// its own coefficients, `n_D` and `n_C` by exactly 0.005 (a digit slip), so the coefficients
/// are the reference. The He-Ne value 1.96515 is the paper's own printed one.
#[test]
fn ggg_dispersion_is_wood_and_nassaus() {
    let ggg = GemMaterial::by_name("GGG").expect("GGG must resolve via by_name");
    for (lambda_nm, expected) in [(486.13, 1.988_33), (656.27, 1.962_87), (632.8, 1.965_15)] {
        let n = ggg.dispersion.evaluate(lambda_nm);
        assert!(
            (n - expected).abs() <= 2e-4,
            "GGG: n({lambda_nm}) = {n:.5}, Wood & Nassau give {expected:.5}"
        );
    }
}
/// Peridot's base Cauchy curve is `n_beta` (the biaxial convention), so its principal triplet
/// at the D line must be the tabulated Deer, Howie & Zussman one for Fo~90 olivine:
/// alpha 1.654, beta 1.669, gamma 1.690.
#[test]
fn peridot_principal_triplet_is_the_tabulated_one() {
    let peridot = GemMaterial::by_name("Peridot").expect("Peridot must be a built-in material");
    let indicatrix = peridot
        .biaxial_indicatrix(589.3)
        .expect("Peridot must expose a biaxial indicatrix");
    assert!(
        (indicatrix.n_alpha - 1.654).abs() <= 1e-3,
        "Peridot n_alpha = {}",
        indicatrix.n_alpha
    );
    assert!(
        (indicatrix.n_beta - 1.669).abs() <= 1e-3,
        "Peridot n_beta = {}",
        indicatrix.n_beta
    );
    assert!(
        (indicatrix.n_gamma - 1.690).abs() <= 1e-3,
        "Peridot n_gamma = {}",
        indicatrix.n_gamma
    );
    assert_eq!(
        peridot.optical_character,
        OpticalCharacter::BiaxialPositive,
        "Peridot stays optically positive"
    );
}

/// Tanzanite's principal triplet at the D line is Hurlbut's measured one (Am. Min. 54,
/// 702, 1969: 1.6925 / 1.6943 / 1.7015 +-0.0001, minimum deviation, Na light), and the
/// optic axial angle computed from it, `tan^2 V_z = (1/a^2 - 1/b^2) / (1/b^2 - 1/g^2)`
/// = 0.00074 / 0.00294, is Hurlbut's 2V = 53 degrees (accepted here: 50 to 56).
#[test]
fn tanzanite_principal_triplet_is_hurlbuts() {
    let tanzanite =
        GemMaterial::by_name("Tanzanite").expect("Tanzanite must be a built-in material");
    let indicatrix = tanzanite
        .biaxial_indicatrix(589.3)
        .expect("Tanzanite must expose a biaxial indicatrix");
    for (name, got, expected) in [
        ("alpha", indicatrix.n_alpha, 1.6925),
        ("beta", indicatrix.n_beta, 1.6943),
        ("gamma", indicatrix.n_gamma, 1.7015),
    ] {
        assert!(
            (got - expected).abs() <= 2e-4,
            "Tanzanite n_{name} = {got:.5}, Hurlbut gives {expected:.4}"
        );
    }
    let inv_sq = |n: f32| 1.0 / f64::from(n).powi(2);
    let tan_sq_vz = (inv_sq(indicatrix.n_alpha) - inv_sq(indicatrix.n_beta))
        / (inv_sq(indicatrix.n_beta) - inv_sq(indicatrix.n_gamma));
    let two_v = 2.0 * tan_sq_vz.sqrt().atan().to_degrees();
    assert!(
        (50.0..=56.0).contains(&two_v),
        "Tanzanite 2V = {two_v:.1} degrees, Hurlbut measured 53"
    );
}

/// Quartz's own (Ghosh o/e) dispersion makes its extraordinary-ray index vary with wavelength.
/// The constant offset `n_o(lambda) + birefringence_delta` cannot do that, since `n_e - n_o`
/// stays constant. A material without `uniaxial_extraordinary_dispersion` (e.g. Zircon) keeps
/// the constant-delta behaviour bit for bit.
#[test]
fn quartz_extraordinary_index_has_wavelength_dependent_birefringence_while_legacy_entries_stay_constant()
 {
    let quartz = GemMaterial::by_name("Quartz").expect("Quartz must resolve");
    assert!(
        quartz.uniaxial_extraordinary_dispersion.is_some(),
        "test premise: Quartz must carry a genuine per-axis e-ray dispersion curve"
    );

    let delta_at = |lambda_nm: f32| {
        let n_o = quartz.dispersion.evaluate(lambda_nm);
        let n_e = quartz.extraordinary_index_at(lambda_nm, n_o);
        n_e - n_o
    };
    let delta_380 = delta_at(380.0);
    let delta_780 = delta_at(780.0);
    assert!(
        (delta_380 - delta_780).abs() > 1e-4,
        "Quartz's n_e - n_o must genuinely vary across the visible band: \
             delta(380nm)={delta_380:.6}, delta(780nm)={delta_780:.6}"
    );

    // A legacy entry (no per-axis curve) must keep the OLD constant-delta
    // behaviour exactly: n_e - n_o == birefringence_delta at every wavelength.
    // (Zircon has no published per-ray dispersion, so it keeps the constant offset.)
    let zircon = GemMaterial::by_name("Zircon").expect("Zircon must resolve");
    assert!(
        zircon.uniaxial_extraordinary_dispersion.is_none(),
        "test premise: Zircon must NOT carry a per-axis e-ray dispersion curve"
    );
    for lambda_nm in [380.0f32, 589.3, 780.0] {
        let n_o = zircon.dispersion.evaluate(lambda_nm);
        let n_e = zircon.extraordinary_index_at(lambda_nm, n_o);
        assert!(
            (n_e - n_o - zircon.birefringence_delta).abs() < 1e-6,
            "Zircon (legacy entry) at {lambda_nm}nm: n_e - n_o must equal the \
                 constant birefringence_delta exactly"
        );
    }
}

/// Rutile's principal indices follow `DeVore` (1951): `n_o(D) = 2.6129`, `n_e(D) = 2.9086`,
/// with Fraunhofer `Delta n(F-C)` of 0.1636 (o) and 0.2072 (e). The stored
/// `birefringence_delta` equals `n_e(D) - n_o(D)`.
#[test]
fn rutile_matches_devore_indices_and_dispersion() {
    let rutile = GemMaterial::by_name("Rutile").expect("Rutile must be a built-in material");
    let e_ray = rutile
        .uniaxial_extraordinary_dispersion
        .expect("Rutile must carry its own e-ray dispersion curve");

    let n_o = rutile.dispersion.evaluate(589.3);
    let n_e = e_ray.evaluate(589.3);
    assert!((n_o - 2.613).abs() <= 0.002, "n_o(D) = {n_o}");
    assert!((n_e - 2.909).abs() <= 0.002, "n_e(D) = {n_e}");

    let fc_o = rutile.dispersion.evaluate(486.1) - rutile.dispersion.evaluate(656.3);
    let fc_e = e_ray.evaluate(486.1) - e_ray.evaluate(656.3);
    assert!((fc_o - 0.164).abs() <= 0.003, "o-ray F-C = {fc_o}");
    assert!((fc_e - 0.207).abs() <= 0.003, "e-ray F-C = {fc_e}");

    assert!(
        (rutile.birefringence_delta - (n_e - n_o)).abs() <= 1e-3,
        "birefringence_delta {} must equal n_e(D) - n_o(D) = {}",
        rutile.birefringence_delta,
        n_e - n_o
    );
}

/// The B-G dispersion `n(430.8 nm) - n(686.7 nm)` of the Sapphire curve equals the same
/// difference computed in double precision straight from Malitson & Dodge's Sellmeier
/// coefficients as stored.
#[test]
fn delta_b_g_of_sapphire_is_the_sellmeier_difference_at_the_b_and_g_lines() {
    let sapphire = GemMaterial::by_name("Sapphire").expect("Sapphire is a built-in");
    let DispersionModel::Sellmeier3 { b, c } = sapphire.dispersion else {
        panic!("test premise: Sapphire's curve is a three-term Sellmeier");
    };
    let index = |lambda_nm: f64| {
        let l2 = (lambda_nm * 1e-3).powi(2);
        let n2 = (0..3).fold(1.0, |acc, i| {
            acc + f64::from(b[i]) * l2 / (l2 - f64::from(c[i]))
        });
        n2.sqrt()
    };
    let by_hand = index(430.8) - index(686.7);
    let delta = f64::from(sapphire.dispersion.delta_b_g());
    assert!(
        (delta - by_hand).abs() < 1e-6,
        "delta_b_g {delta:.8} against {by_hand:.8}"
    );
    assert_eq!(
        sapphire.dispersion.delta_b_g().to_bits(),
        (sapphire.dispersion.evaluate(LINE_G_NM) - sapphire.dispersion.evaluate(LINE_B_NM))
            .to_bits()
    );
    // The B and G lines are the gemological pair 686.7 and 430.8 nm.
    assert_eq!((LINE_B_NM, LINE_G_NM), (686.7, 430.8));
}

/// Diamond's B-G dispersion is the 0.044 every gemological reference prints.
#[test]
fn diamond_delta_b_g_is_the_published_0_044() {
    let delta = GemMaterial::diamond().dispersion.delta_b_g();
    assert!((delta - 0.044).abs() < 0.002, "{delta}");
}

/// The B-G dispersion of every built-in, read off its own curve (the base curve: `n_o`, or
/// `n_beta` for a biaxial material). Labradorite and Moonstone are built from a B-G figure of
/// 0.012, so they land on it.
const BUILT_IN_DELTA_B_G: [(&str, f32); 40] = [
    ("Diamond", 0.0444),
    ("Sapphire", 0.0181),
    ("Ruby", 0.0181),
    ("Emerald", 0.0140),
    ("Zircon", 0.0386),
    ("Alexandrite", 0.0171),
    ("Topaz", 0.0140),
    ("Spinel", 0.0202),
    ("Quartz", 0.0133),
    ("Tourmaline", 0.0169),
    ("Tanzanite", 0.0298),
    ("Synthetic Moissanite", 0.1117),
    ("Cubic Zirconia", 0.0604),
    ("Aquamarine", 0.0140),
    ("Morganite", 0.0140),
    ("Chrysoberyl (Yellow)", 0.0171),
    ("Amethyst", 0.0133),
    ("Citrine", 0.0133),
    ("Ametrine", 0.0133),
    ("Pyrope Garnet", 0.0218),
    ("Almandine Garnet", 0.0238),
    ("Spessartine Garnet", 0.0267),
    ("Color-Change Garnet (Pyrope-Spessartine)", 0.0248),
    ("Grossular Garnet (Tsavorite)", 0.0277),
    ("Andradite Garnet (Demantoid)", 0.0565),
    ("Peridot", 0.0198),
    ("YAG", 0.0272),
    ("GGG", 0.0445),
    ("Benitoite", 0.0390),
    ("Andalusite", 0.0158),
    ("Opal", 0.0017),
    ("Glass (N-BK7)", 0.0138),
    ("Glass (F2)", 0.0300),
    ("Rutile", 0.3123),
    ("Precious Opal (White)", 0.0017),
    ("Precious Opal (Black)", 0.0017),
    ("Labradorite", 0.012),
    ("Moonstone", 0.012),
    ("Titanite (Sphene)", 0.0577),
    // The manufacturer's 0.015 through the house ratio 0.579 (see the Nanosital entry).
    ("Nanosital", 0.0149),
];

/// Every built-in's B-G dispersion matches the table to 0.0005, and the table covers the
/// 40 built-ins exactly once each. Against the handbook figures (GG97 Table 1)
/// Diamond, Cubic Zirconia, YAG, GGG, Sapphire and Spinel lie within 0.003; Synthetic Moissanite
/// and Rutile are the known differences, because their curves are the measured ones and the
/// handbook prints a rounder figure.
#[test]
fn builtin_delta_b_g_matches_the_table_and_the_handbook_figures() {
    let materials = GemMaterial::all_materials();
    assert_eq!(materials.len(), BUILT_IN_DELTA_B_G.len());
    for (name, expected) in BUILT_IN_DELTA_B_G {
        let material = materials
            .iter()
            .find(|material| material.name == name)
            .unwrap_or_else(|| panic!("{name} must be a built-in material"));
        let delta = material.dispersion.delta_b_g();
        assert!(
            (delta - expected).abs() <= 0.0005,
            "{name}: delta_b_g {delta:.5} against the table's {expected:.4}"
        );
    }

    let delta_of = |name: &str| {
        GemMaterial::by_name(name)
            .unwrap_or_else(|| panic!("{name} must be a built-in material"))
            .dispersion
            .delta_b_g()
    };
    // (name, handbook figure or the nearest end of its printed range)
    for (name, handbook) in [
        ("Diamond", 0.044),
        ("Cubic Zirconia", 0.058),
        ("YAG", 0.028),
        ("GGG", 0.045),
        ("Sapphire", 0.018),
        ("Spinel", 0.020),
    ] {
        let delta = delta_of(name);
        assert!(
            (delta - handbook).abs() <= 0.003,
            "{name}: delta_b_g {delta:.4} against the handbook {handbook}"
        );
    }

    // Known differences: the curve's value, not the handbook's rounder figure.
    for (name, handbook, gap) in [
        ("Synthetic Moissanite", 0.104, 0.0077),
        ("Rutile", 0.330, 0.0177),
    ] {
        let delta = delta_of(name);
        assert!(
            ((delta - handbook).abs() - gap).abs() <= 0.001,
            "{name}: delta_b_g {delta:.4} against the handbook {handbook}"
        );
    }
}
