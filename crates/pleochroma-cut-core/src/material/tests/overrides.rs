//! Tests for the body-color and refractive-index overrides of a material selection.

use super::*;
use pleochroma::{
    cast::f64_to_f32,
    color::metrics::{FIRE_BLUE_NM, FIRE_RED_NM},
    optics::dispersion::DispersionModel,
};

// --- body-color override ---

#[test]
fn with_body_color_sets_only_the_override_and_none_clears_it() {
    let base = MaterialSelection {
        name: Some("Sapphire".to_string()),
        specific_gravity_override: Some(4.0),
        refractive_index_override: Some(1.77),
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    assert!(!base.has_body_color_override());
    let yellow = base.clone().with_body_color(Some([0.2, 0.4, 2.8]));
    assert!(yellow.has_body_color_override());
    assert_eq!(yellow.name, base.name);
    assert_eq!(
        yellow.specific_gravity_override,
        base.specific_gravity_override
    );
    assert_eq!(
        yellow.refractive_index_override,
        base.refractive_index_override
    );
    assert_eq!(yellow.body_color_label(), Some("Yellow"));
    assert_eq!(yellow.with_body_color(None), base);
    assert_eq!(MaterialSelection::none().body_color_label(), None);
    assert_eq!(
        MaterialSelection::none()
            .with_body_color(Some([0.5, 0.5, 0.5]))
            .body_color_label(),
        Some("custom color")
    );
}

/// `apply_overrides` with nothing set returns the material untouched; with a color
/// set only the absorption changes (name, and so every lookup keyed by it, stays).
#[test]
fn apply_overrides_changes_only_the_absorption_for_a_color() {
    let sapphire = GemMaterial::sapphire();
    let plain = MaterialSelection {
        name: Some("Sapphire".to_string()),
        ..MaterialSelection::none()
    };
    assert_eq!(plain.apply_overrides(sapphire.clone()), sapphire);

    let rgb = [0.2f32, 0.4, 2.8];
    let colored = plain
        .with_body_color(Some(rgb))
        .apply_overrides(sapphire.clone());
    assert_eq!(colored, sapphire.clone().with_body_color(rgb));
    assert_eq!(colored.name, sapphire.name);
    assert_eq!(colored.dispersion, sapphire.dispersion);
    assert_ne!(colored.absorption, sapphire.absorption);
}

/// The N-band colour wins over the triple stored next to it, sets the path scale, and an
/// empty band list falls back to the triple.
#[test]
fn apply_overrides_prefers_the_bands_and_their_path_scale() {
    let sapphire = GemMaterial::sapphire();
    let rows = vec![[460.0f32, 45.0, 0.25], [620.0, 45.0, 0.5]];
    let selection = MaterialSelection::none().with_body_color_bands(
        Some([0.2, 0.4, 2.8]),
        Some(rows.clone()),
        Some(24.5),
    );
    let banded = selection.apply_overrides(sapphire.clone());
    assert_eq!(banded, sapphire.clone().with_body_color_bands(&rows, 24.5));
    assert!((banded.absorption_path_scale - 24.5).abs() < f32::EPSILON);
    assert_ne!(banded, sapphire.clone().with_body_color([0.2, 0.4, 2.8]));

    let empty = MaterialSelection::none().with_body_color_bands(
        Some([0.2, 0.4, 2.8]),
        Some(Vec::new()),
        Some(24.5),
    );
    assert_eq!(
        empty.apply_overrides(sapphire.clone()),
        sapphire.with_body_color([0.2, 0.4, 2.8])
    );
    let text = format!("{selection:?}");
    assert!(text.contains("body_color_bands_override") && text.contains("24.5"));
}

/// A zoned material's colour is its zones: a body-colour override (triple or N-band) must not
/// touch its zoning, its absorption, its `PerMm` unit or its path scale (the zone kernel maps
/// model units to millimetres with that scale), while the refractive-index override still applies.
#[test]
fn apply_overrides_leaves_a_zoned_material_colour_alone() {
    use glam::DVec3;
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::AbsorptionUnit,
        zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
    };
    let absorber = |centre_nm: f32, peak: f32| {
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            centre_nm, 40.0, peak,
        )]))
    };
    let mut zoning = ZonedAbsorption::new(absorber(480.0, 0.05));
    zoning.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::Y,
            offset: 1.0,
        },
        absorption: absorber(600.0, 0.9),
    });
    let mut zoned = GemMaterial::sapphire().with_zoning(zoning);
    zoned.absorption_path_scale = 1.7;

    let triple = MaterialSelection::none().with_body_color(Some([0.2, 0.4, 2.8]));
    let bands = MaterialSelection::none().with_body_color_bands(
        Some([0.2, 0.4, 2.8]),
        Some(vec![[460.0f32, 45.0, 0.25]]),
        Some(24.5),
    );
    for selection in [triple, bands] {
        let out = selection.apply_overrides(zoned.clone());
        assert_eq!(out, zoned, "the colour override must be a no-op");
        assert!(out.zoning.is_some());
        assert_eq!(out.absorption, zoned.absorption);
        assert_eq!(out.absorption_unit, AbsorptionUnit::PerMm);
        assert_eq!(
            out.absorption_path_scale.to_bits(),
            zoned.absorption_path_scale.to_bits(),
            "a recolour never changes the zone path scale"
        );
    }

    // The refractive-index override still applies, and only it.
    let ri = MaterialSelection {
        refractive_index_override: Some(1.7),
        ..MaterialSelection::none()
    }
    .with_body_color(Some([0.2, 0.4, 2.8]));
    let out = ri.apply_overrides(zoned.clone());
    assert!((out.dispersion.n_d() - 1.7).abs() < 1e-6);
    assert_eq!(out.zoning, zoned.zoning);
    assert_eq!(out.absorption, zoned.absorption);
    assert_eq!(out.absorption_unit, AbsorptionUnit::PerMm);
    assert_eq!(
        out.absorption_path_scale.to_bits(),
        zoned.absorption_path_scale.to_bits()
    );
}

/// A selection that only carries a refractive-index override.
fn ri_override(n_d: f64) -> MaterialSelection {
    MaterialSelection {
        refractive_index_override: Some(n_d),
        ..MaterialSelection::none()
    }
}

/// The extraordinary curve moves with the ordinary one, by the same shift: at the three
/// anchors both are quartz's own (Ghosh 1999, written out here) plus 1.80 - `n_o`(589.3).
/// Fails when the curve is dropped or left unmoved.
#[test]
fn an_ri_override_moves_the_extraordinary_curve_too() {
    let quartz = GemMaterial::by_name("Quartz").expect("Quartz");
    let out = ri_override(1.80).apply_overrides(quartz.clone());
    let extraordinary = out
        .uniaxial_extraordinary_dispersion
        .expect("the curve is kept");
    let delta = 1.80 - sellmeier(QUARTZ_O, D_NM);
    for nm in [FIRE_BLUE_NM, D_NM, FIRE_RED_NM] {
        for (curve, terms) in [(out.dispersion, QUARTZ_O), (extraordinary, QUARTZ_E)] {
            let error = index(curve, nm) - (sellmeier(terms, nm) + delta);
            assert!(error.abs() < 2e-6, "{nm} nm: {error:e}");
        }
    }
    assert_eq!(out.birefringence_delta, quartz.birefringence_delta);
}

/// The same for a biaxial stone: the `n_alpha` / `n_gamma` curves stay, moved by the shift of
/// `n_beta`. Fails when the override drops them.
#[test]
fn an_ri_override_moves_the_biaxial_curves_too() {
    let species = GemMaterial::by_name("Alexandrite").expect("Alexandrite");
    let [alpha, gamma] = species.biaxial_principal_dispersion.expect("curves");
    let out = ri_override(1.75).apply_overrides(species.clone());
    let [moved_alpha, moved_gamma] = out.biaxial_principal_dispersion.expect("curves kept");
    let delta = 1.75 - index(species.dispersion, D_NM);
    for nm in [FIRE_BLUE_NM, D_NM, FIRE_RED_NM] {
        for (moved, own) in [
            (out.dispersion, species.dispersion),
            (moved_alpha, alpha),
            (moved_gamma, gamma),
        ] {
            let error = index(moved, nm) - (index(own, nm) + delta);
            assert!(error.abs() < 2e-6, "{nm} nm: {error:e}");
        }
    }
}

/// Without an RI override nothing about the optics changes: the curves stay exactly the
/// catalogue's.
#[test]
fn no_override_leaves_every_curve_untouched() {
    for name in ["Quartz", "Alexandrite"] {
        let catalogue = GemMaterial::by_name(name).expect(name);
        let out = MaterialSelection::none().apply_overrides(catalogue.clone());
        assert_eq!(out, catalogue, "{name}");
        assert_eq!(
            out.uniaxial_extraordinary_dispersion,
            catalogue.uniaxial_extraordinary_dispersion
        );
        assert_eq!(
            out.biaxial_principal_dispersion,
            catalogue.biaxial_principal_dispersion
        );
    }
}

/// The override moves every curve by one shift, so the sign of a uniaxial stone's
/// birefringence survives it.
#[test]
fn an_ri_override_keeps_the_birefringence_sign() {
    let tourmaline =
        ri_override(1.70).apply_overrides(GemMaterial::by_name("Tourmaline").expect("Tourmaline"));
    let n_o = tourmaline.dispersion.evaluate(550.0);
    let n_e = tourmaline.extraordinary_index_at(550.0, n_o);
    assert!(n_e - n_o < 0.0, "tourmaline stays optically negative");

    let quartz = ri_override(1.70).apply_overrides(GemMaterial::by_name("Quartz").expect("Quartz"));
    let n_o = quartz.dispersion.evaluate(550.0);
    let n_e = quartz.extraordinary_index_at(550.0, n_o);
    assert!(n_e - n_o > 0.0, "quartz stays optically positive");
}

// --- the moved curve ---

/// The sodium D line.
const D_NM: f32 = 589.3;

/// `(B, C)` of `n^2 = 1 + sum B l^2 / (l^2 - C)`, `l` in micrometres.
type Terms = ([f64; 3], [f64; 3]);

/// Quartz, ordinary and extraordinary: Ghosh, Opt. Commun. 163 (1999).
const QUARTZ_O: Terms = (
    [0.286_041_4, 1.070_440_8, 1.102_022_4],
    [0.0, 0.010_058_6, 100.0],
);
const QUARTZ_E: Terms = (
    [0.288_518_04, 1.095_099_2, 1.156_624_8],
    [0.0, 0.010_210_186, 100.0],
);
/// Rutile: `DeVore`, J. Opt. Soc. Am. 41 (1951), in the three-term form.
const RUTILE_O: Terms = ([3.039_851, 1.873_149, 0.0], [0.0803, 0.0, 0.0]);
const RUTILE_E: Terms = ([3.940_688, 2.256_312, 0.0], [0.0843, 0.0, 0.0]);

/// The Sellmeier index, written out apart from the core's evaluator.
fn sellmeier((b, c): Terms, nm: f32) -> f64 {
    let l2 = (f64::from(nm) * 1.0e-3).powi(2);
    let sum: f64 = b.iter().zip(c).map(|(b, c)| b * l2 / (l2 - c)).sum();
    (1.0 + sum).sqrt()
}

fn index(curve: DispersionModel, nm: f32) -> f64 {
    f64::from(curve.evaluate(nm))
}

/// Every curve of `gem`: base, extraordinary, alpha and gamma, as far as it has them.
fn curves(gem: &GemMaterial) -> Vec<(&'static str, DispersionModel)> {
    let mut out = vec![("base", gem.dispersion)];
    out.extend(
        gem.uniaxial_extraordinary_dispersion
            .map(|curve| ("extraordinary", curve)),
    );
    if let Some([alpha, gamma]) = gem.biaxial_principal_dispersion {
        out.extend([("alpha", alpha), ("gamma", gamma)]);
    }
    out
}

/// Every built-in curve keeps its species' index, shifted by one amount, at 420, 589.3 and
/// 620 nm, and the typed index is the base index at 589.3 nm. Fails on the flat override.
#[test]
fn an_index_override_keeps_the_species_dispersion() {
    let materials = GemMaterial::all_materials();
    assert!(materials.len() >= 40, "{}", materials.len());
    for species in &materials {
        let typed = index(species.dispersion, D_NM) + 0.05;
        let out = ri_override(typed).apply_overrides(species.clone());
        assert!((index(out.dispersion, D_NM) - typed).abs() < 2e-6);
        let (own, moved) = (curves(species), curves(&out));
        assert_eq!(moved.len(), own.len(), "{}: no curve dropped", species.name);
        let delta = typed - index(species.dispersion, D_NM);
        for nm in [FIRE_BLUE_NM, D_NM, FIRE_RED_NM] {
            let errors: Vec<f64> = own
                .iter()
                .zip(&moved)
                .map(|(&(_, own), &(_, moved))| index(moved, nm) - (index(own, nm) + delta))
                .collect();
            for error in &errors {
                assert!(error.abs() <= 2e-6, "{} {nm} nm: {error:e}", species.name);
                // The principal differences against the base curve.
                assert!(
                    (error - errors[0]).abs() <= 4e-6,
                    "{} {nm} nm",
                    species.name
                );
            }
        }
    }
}

/// From 400 to 700 nm the stored curve stays within 5 % of the species' own 420-620 nm
/// index difference of the shifted species curve.
#[test]
fn the_moved_curve_stays_within_its_bound_between_400_and_700_nm() {
    let mut checked = 0;
    for species in &GemMaterial::all_materials() {
        let typed = index(species.dispersion, D_NM) + 0.05;
        let out = ri_override(typed).apply_overrides(species.clone());
        let delta = typed - index(species.dispersion, D_NM);
        let (own, moved) = (curves(species), curves(&out));
        assert_eq!(moved.len(), own.len(), "{}", species.name);
        for (&(label, own), &(_, moved)) in own.iter().zip(&moved) {
            let span = (index(own, FIRE_BLUE_NM) - index(own, FIRE_RED_NM)).abs();
            let bound = if span == 0.0 { 2e-6 } else { 0.05 * span };
            let largest = (400..=700_u16)
                .map(f32::from)
                .map(|nm| (index(moved, nm) - (index(own, nm) + delta)).abs())
                .fold(0.0, f64::max);
            println!(
                "{} {label}: largest deviation {largest:.2e}, {:.2} % of the species difference",
                species.name,
                100.0 * largest / span.max(f64::MIN_POSITIVE)
            );
            assert!(
                largest <= bound,
                "{} {label}: {largest:e} > {bound:e}",
                species.name
            );
            checked += 1;
        }
    }
    assert!(checked >= 40, "{checked} curves");
}

/// Rutile at 400 nm, outside the fit's anchors. The species' `n_e - n_o` there is 0.407776
/// (Sellmeier). The Cauchy curve through the three anchors is Lagrange interpolation in
/// `x = 1/l^2`: weights 1.437205, -2.732740, 2.295535 on the differences 0.379522, 0.295735,
/// 0.290194 give 0.403431. The result is close to the species, not equal to it.
#[test]
fn rutile_at_400_nm_has_the_three_anchor_difference() {
    let rutile = GemMaterial::by_name("Rutile").expect("Rutile");
    let out = ri_override(2.66).apply_overrides(rutile);
    let extraordinary = out.uniaxial_extraordinary_dispersion.expect("kept");
    let raw = sellmeier(RUTILE_E, 400.0) - sellmeier(RUTILE_O, 400.0);
    assert!((raw - 0.407_776).abs() < 2e-5, "{raw}");
    let moved = index(extraordinary, 400.0) - index(out.dispersion, 400.0);
    assert!((moved - 0.403_431).abs() < 3e-5, "{moved}");
    assert!((moved - raw).abs() > 3e-3, "the fit is an approximation");
}

/// The fit is exact at the two Fire wavelengths and not a little off them (the
/// interpolation error of rutile's `n_e` is about 5e-3 at 410 nm and 3.6e-3 at 500 nm).
#[test]
fn the_fit_anchors_are_the_fire_wavelengths() {
    let rutile = GemMaterial::by_name("Rutile").expect("Rutile");
    let typed = sellmeier(RUTILE_O, D_NM) + 0.05;
    let out = ri_override(typed).apply_overrides(rutile);
    let extraordinary = out.uniaxial_extraordinary_dispersion.expect("kept");
    let error = |nm| (index(extraordinary, nm) - (sellmeier(RUTILE_E, nm) + 0.05)).abs();
    for nm in [FIRE_BLUE_NM, D_NM, FIRE_RED_NM] {
        assert!(error(nm) < 2e-6, "{nm}: {:e}", error(nm));
    }
    for nm in [410.0, 500.0] {
        assert!(error(nm) > 2e-4, "{nm}: {:e}", error(nm));
    }
}

/// A Cauchy species moves in `a` alone: tourmaline at 1.70 keeps `b` and `c` bit for bit,
/// and `a` is 1.70 - 0.005183 / 0.5893^2 = 1.685075.
#[test]
fn a_cauchy_curve_is_moved_in_its_first_coefficient() {
    let tourmaline = GemMaterial::by_name("Tourmaline").expect("Tourmaline");
    let out = ri_override(1.70).apply_overrides(tourmaline);
    let DispersionModel::Cauchy { a, b, c } = out.dispersion else {
        panic!("{:?}", out.dispersion);
    };
    assert_eq!(b.to_bits(), 0.005_183_f32.to_bits());
    assert_eq!(c.to_bits(), 0.0_f32.to_bits());
    assert!((a - 1.685_075).abs() < 1e-6, "{a}");
}

/// A flat species stays exactly flat, whether stored as Cauchy or as a Sellmeier term with
/// its resonance at zero (`n^2 = 1 + B`).
#[test]
fn a_flat_curve_stays_flat() {
    for model in [
        DispersionModel::Cauchy {
            a: 1.5,
            b: 0.0,
            c: 0.0,
        },
        DispersionModel::Sellmeier1 { b1: 1.25, c1: 0.0 },
    ] {
        let custom = GemMaterial::new_custom_with_dispersion("Flat", model, 0.0, [0.0; 3]);
        let out = ri_override(1.6).apply_overrides(custom);
        let DispersionModel::Cauchy { a, b, c } = out.dispersion else {
            panic!("{:?}", out.dispersion);
        };
        assert_eq!((b.to_bits(), c.to_bits()), (0, 0), "{model:?}");
        assert!((a - 1.6).abs() < 1e-6, "{a}");
    }
}

/// The same selection resolves to the same material again, and applying it to its own
/// result does not drift.
#[test]
fn a_repeated_index_override_does_not_drift() {
    let quartz = GemMaterial::by_name("Quartz").expect("Quartz");
    let selection = ri_override(1.66);
    let once = selection.apply_overrides(quartz.clone());
    assert_eq!(selection.apply_overrides(quartz), once);
    let twice = selection.apply_overrides(once.clone());
    for nm in [400.0, D_NM, 700.0] {
        assert!((index(twice.dispersion, nm) - index(once.dispersion, nm)).abs() < 1e-6);
    }
}

/// Rutile at 1.05 would put the moved ordinary index near 0.96 at 780 nm (2.525 there,
/// 2.613 at 589.3 nm), so every curve is flat; at 1.20 the species' 420-620 nm differences
/// stay.
#[test]
fn a_typed_index_too_low_for_the_species_curve_stays_flat() {
    let rutile = GemMaterial::by_name("Rutile").expect("Rutile");
    let low = ri_override(1.05).apply_overrides(rutile.clone());
    let flat = DispersionModel::Cauchy {
        a: 1.05,
        b: 0.0,
        c: 0.0,
    };
    assert_eq!(low.dispersion, flat);
    assert_eq!(low.uniaxial_extraordinary_dispersion, None);
    assert_eq!(low.birefringence_delta, rutile.birefringence_delta);

    let out = ri_override(1.20).apply_overrides(rutile);
    let extraordinary = out.uniaxial_extraordinary_dispersion.expect("kept");
    for (curve, terms) in [(out.dispersion, RUTILE_O), (extraordinary, RUTILE_E)] {
        let moved = index(curve, FIRE_BLUE_NM) - index(curve, FIRE_RED_NM);
        let own = sellmeier(terms, FIRE_BLUE_NM) - sellmeier(terms, FIRE_RED_NM);
        assert!((moved - own).abs() < 4e-6, "{moved} against {own}");
    }
}

/// Tourmaline (`n_e - n_o` = -0.021, about 0.0064 of fall from 589.3 to 780 nm). At 1.025
/// the moved `n_e` would be 0.998 at 780 nm, the flat one is 1.004: the flat curves are used.
/// At 1.01 both fail (flat `n_e` = 0.989): the override is refused and nothing changes.
#[test]
fn an_override_near_one_falls_back_to_flat_and_then_to_none() {
    let tourmaline = GemMaterial::by_name("Tourmaline").expect("Tourmaline");
    let near = ri_override(1.025);
    assert!(near.index_override_fits(&tourmaline));
    let out = near.apply_overrides(tourmaline.clone());
    let flat = DispersionModel::Cauchy {
        a: 1.025,
        b: 0.0,
        c: 0.0,
    };
    assert_eq!(out.dispersion, flat);
    assert!(out.principal_indices_exceed_one());

    let hopeless = MaterialSelection {
        name: Some("Tourmaline".to_string()),
        ..ri_override(1.01)
    };
    assert!(!hopeless.index_override_fits(&tourmaline));
    assert_eq!(hopeless.apply_overrides(tourmaline.clone()), tourmaline);
    let own = index(tourmaline.dispersion, D_NM);
    assert!((hopeless.resolve(&BuiltinMaterials).n_d - own).abs() < 1e-9);
}

/// Two curves that cross only between two 5 nm samples (`n_e - n_o` = 0.05 (x - x0)^2 -
/// 2e-5 with `x = 1/l^2` and `x0` at 502.5 nm). Each curve alone and every 5 nm sample pass;
/// the material does not, so the override leaves no curve moved.
#[test]
fn a_crossing_between_samples_invalidates_every_curve() {
    let x0 = (1.0 / 0.5025_f64).powi(2);
    let ordinary = DispersionModel::Cauchy {
        a: 1.5,
        b: 0.01,
        c: 0.0,
    };
    let extraordinary = DispersionModel::Cauchy {
        a: f64_to_f32(0.05_f64.mul_add(x0 * x0, 1.5) - 2e-5),
        b: f64_to_f32((-0.1_f64).mul_add(x0, 0.01)),
        c: 0.05,
    };
    let mut custom = GemMaterial::new_custom_with_dispersion("Cross", ordinary, 0.058, [0.0; 3]);
    custom.uniaxial_extraordinary_dispersion = Some(extraordinary);
    assert_eq!(extraordinary.validate(), Ok(()));
    for step in 0..=80_u16 {
        let nm = f32::from(step).mul_add(5.0, 380.0);
        assert!(index(extraordinary, nm) > index(ordinary, nm), "{nm}");
    }
    assert!(index(extraordinary, 502.5) < index(ordinary, 502.5));
    assert!(!custom.principal_indices_exceed_one());

    let out = ri_override(1.6).apply_overrides(custom);
    assert_eq!(out.uniaxial_extraordinary_dispersion, None);
    let DispersionModel::Cauchy { b, c, .. } = out.dispersion else {
        panic!("{:?}", out.dispersion);
    };
    assert_eq!((b.to_bits(), c.to_bits()), (0, 0));
}

/// Every built-in biaxial material with principal curves keeps `n_alpha <= n_beta <=
/// n_gamma` from 380 to 780 nm after an override, read off the curves before any sorting.
#[test]
fn a_biaxial_triplet_keeps_its_order() {
    let mut checked = 0;
    for species in &GemMaterial::all_materials() {
        if species.biaxial_principal_dispersion.is_none() {
            continue;
        }
        for shift in [0.05, -0.2] {
            let typed = index(species.dispersion, D_NM) + shift;
            let out = ri_override(typed).apply_overrides(species.clone());
            let [alpha, gamma] = out.biaxial_principal_dispersion.expect("kept");
            for step in 0..=80_u16 {
                let nm = f32::from(step).mul_add(5.0, 380.0);
                let beta = index(out.dispersion, nm);
                assert!(
                    index(alpha, nm) <= beta && beta <= index(gamma, nm),
                    "{} {nm} nm",
                    species.name
                );
            }
        }
        checked += 1;
    }
    assert!(checked >= 3, "{checked} biaxial materials with curves");
}

/// A moved curve composes with a body color.
#[test]
fn a_moved_curve_composes_with_a_body_color() {
    let quartz = GemMaterial::by_name("Quartz").expect("Quartz");
    let color = [2.8, 1.2, 0.1];
    let selection = ri_override(1.66).with_body_color(Some(color));
    let moved = selection.apply_overrides(quartz.clone());
    assert!(moved.uniaxial_extraordinary_dispersion.is_some());
    assert!(index(moved.dispersion, FIRE_BLUE_NM) > index(moved.dispersion, FIRE_RED_NM));
    let colored = quartz.with_body_color(color);
    assert_eq!(moved.absorption, colored.absorption);
}
