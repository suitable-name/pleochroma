//! Tests for the body-color and refractive-index overrides of a material selection.

use super::*;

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

/// An RI override is one typed index: the extraordinary curve goes flat with the ordinary
/// one, so quartz keeps its positive D-line birefringence instead of reading `n_e` = 1.55
/// against an overridden `n_o` = 1.80.
#[test]
fn an_ri_override_flattens_the_extraordinary_curve_too() {
    let quartz = GemMaterial::by_name("Quartz").expect("Quartz");
    assert!(quartz.uniaxial_extraordinary_dispersion.is_some());
    let out = ri_override(1.80).apply_overrides(quartz.clone());
    assert!(out.uniaxial_extraordinary_dispersion.is_none());
    let ordinary_blue = out.dispersion.evaluate(450.0);
    let ordinary_red = out.dispersion.evaluate(650.0);
    assert!(
        (ordinary_blue - 1.80).abs() < 1e-6,
        "n_o(450) = {ordinary_blue}"
    );
    assert!(
        (ordinary_red - 1.80).abs() < 1e-6,
        "n_o(650) = {ordinary_red}"
    );
    let expected_e = 1.80 + quartz.birefringence_delta;
    let extraordinary_blue = out.extraordinary_index_at(450.0, ordinary_blue);
    let extraordinary_red = out.extraordinary_index_at(650.0, ordinary_red);
    assert!(
        (extraordinary_blue - expected_e).abs() < 1e-6,
        "n_e(450) = {extraordinary_blue}"
    );
    assert!(
        (extraordinary_red - expected_e).abs() < 1e-6,
        "n_e(650) = {extraordinary_red}"
    );
    assert!((extraordinary_blue - extraordinary_red).abs() < 1e-6);
    assert_eq!(out.birefringence_delta, quartz.birefringence_delta);
}

/// The same for a biaxial stone: the `n_alpha` / `n_gamma` curves are dropped with the
/// override, so the triplet is the achromatic one around the typed `n_beta`.
#[test]
fn an_ri_override_flattens_the_biaxial_curves_too() {
    let alexandrite = GemMaterial::by_name("Alexandrite").expect("Alexandrite");
    assert!(alexandrite.biaxial_principal_dispersion.is_some());
    let delta_beta_alpha = alexandrite
        .biaxial_delta_beta_alpha
        .expect("Alexandrite is biaxial");
    let out = ri_override(1.75).apply_overrides(alexandrite.clone());
    assert!(out.biaxial_principal_dispersion.is_none());
    let blue = out.biaxial_indicatrix(450.0).expect("biaxial at 450 nm");
    let red = out.biaxial_indicatrix(650.0).expect("biaxial at 650 nm");
    assert!((blue.n_alpha - red.n_alpha).abs() < 1e-6);
    assert!((blue.n_beta - red.n_beta).abs() < 1e-6);
    assert!((blue.n_gamma - red.n_gamma).abs() < 1e-6);
    for indicatrix in [&blue, &red] {
        assert!((indicatrix.n_beta - 1.75).abs() < 1e-6);
        assert!(
            (indicatrix.n_gamma - indicatrix.n_alpha - alexandrite.birefringence_delta).abs()
                < 1e-6
        );
        assert!((indicatrix.n_beta - indicatrix.n_alpha - delta_beta_alpha).abs() < 1e-6);
        assert!(indicatrix.n_alpha <= indicatrix.n_beta && indicatrix.n_beta <= indicatrix.n_gamma);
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

/// The override keeps the D-line spread, so the sign of a uniaxial stone's birefringence
/// survives it.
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
