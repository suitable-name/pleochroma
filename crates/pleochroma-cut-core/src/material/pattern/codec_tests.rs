//! Tests of the pattern format version, the codec causes and the zone problems.

use super::{
    PATTERN_BASE_FORMAT_VERSION, PatternAxis, PatternCodecError, PatternColor, PatternError,
    PatternInvalid, PatternTensorRows, TemplateId, ZoneProblem, apply_color_pattern,
    convert::pattern_color, decode_pattern, encode_pattern, template, test_support::filled,
};
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor, BandShape},
    materials::{GemMaterial, variants::MAX_VARIANT_BANDS},
    zoning::ZoneAbsorption,
};

fn energy_band(center_nm: f32) -> AbsorptionBand {
    AbsorptionBand {
        center_nm,
        width_nm: 300.0,
        peak: 0.2,
        shape: BandShape::GaussianEnergy,
    }
}

/// A tensor the row form cannot carry (a narrow energy band) is kept as an exact variant
/// while its rows are usable; when they are not (more bands per ray than a variant holds), the
/// pattern color is the picked color of its rows, of the form the tensor has.
#[test]
fn a_tensor_with_unusable_exact_rows_becomes_a_picked_color() {
    let lch_of = |_: &[[f32; 3]]| [50.0, 10.0, 10.0];
    let plain = || vec![energy_band(480.0)];
    let crowded = || {
        let mut bands: Vec<AbsorptionBand> = (0_u8..)
            .take(MAX_VARIANT_BANDS)
            .map(|i| AbsorptionBand::new(f32::from(i).mul_add(10.0, 400.0), 30.0, 0.1))
            .collect();
        bands.push(energy_band(480.0));
        bands
    };
    let color_of =
        |tensor: AbsorptionTensor| pattern_color(&ZoneAbsorption::per_mm(tensor), &lch_of);

    // Reachable: with few bands the exact rows are usable and the color is a variant.
    let exact = AbsorptionTensor::isotropic(plain());
    assert!(PatternTensorRows::from_tensor(&exact).is_usable());
    assert!(matches!(color_of(exact), PatternColor::Variant { .. }));

    let single = AbsorptionTensor::isotropic(crowded());
    assert!(!PatternTensorRows::from_tensor(&single).is_usable());
    assert!(matches!(color_of(single), PatternColor::Single(_)));

    let dichroic = AbsorptionTensor::uniaxial(crowded(), plain());
    assert!(matches!(color_of(dichroic), PatternColor::Dichroic { .. }));

    let trichroic = AbsorptionTensor::biaxial(crowded(), plain(), plain());
    assert!(matches!(
        color_of(trichroic),
        PatternColor::Trichroic { .. }
    ));
}

/// A pattern of version 0 is refused by the reader (`decode_pattern`) and by the builder
/// (`apply_color_pattern`) alike, with the version named, so no pattern is accepted at one door
/// and refused at the other.
#[test]
fn version_zero_is_refused_at_decode_and_at_apply() {
    let mut pattern = filled(template(TemplateId::Split, PatternAxis::TABLE_NORMAL));
    let text = encode_pattern(&pattern).expect("encodes");
    let zero = text.replacen("\"version\":1", "\"version\":0", 1);
    assert_ne!(zero, text, "the text holds the version it is changed from");
    assert_eq!(
        decode_pattern(&zero),
        Err(PatternCodecError::Invalid(PatternInvalid::FormatVersion(0)))
    );
    pattern.version = 0;
    assert_eq!(
        apply_color_pattern(GemMaterial::sapphire(), &pattern, 7.0),
        Err(PatternError::UnsupportedVersion(0))
    );
}

/// Every released file holds "follows crystal axis" or the typical
/// templates, so a pattern that holds only them is still a version 1 file, and every other
/// pattern of the base version reads back with the base version.
#[test]
fn a_pattern_with_the_crystal_axis_or_a_typical_template_is_written_as_version_one() {
    let mut ids = TemplateId::ALL.to_vec();
    ids.extend(TemplateId::TYPICAL_ONLY);
    for id in ids {
        let pattern = filled(template(id, PatternAxis::FollowsCrystalAxis));
        assert_eq!(
            pattern.required_format_version(),
            PATTERN_BASE_FORMAT_VERSION,
            "{id:?}"
        );
        let text = encode_pattern(&pattern).expect("encodes");
        assert!(text.contains("\"version\":1"), "{id:?}: {text}");
        let back = decode_pattern(&text).expect("decodes");
        assert_eq!(back.format_version(), PATTERN_BASE_FORMAT_VERSION, "{id:?}");
    }
}

/// The three causes of an unusable pattern are three values of [`PatternInvalid`], not
/// one text, so a caller can tell them apart.
#[test]
fn the_codec_names_each_cause_of_an_unusable_pattern() {
    let mut soft = filled(template(TemplateId::Split, PatternAxis::TABLE_NORMAL));
    soft.softness = f32::NAN;
    assert_eq!(
        encode_pattern(&soft),
        Err(PatternCodecError::Invalid(PatternInvalid::Softness))
    );

    let mut unsolved = template(TemplateId::Split, PatternAxis::TABLE_NORMAL);
    let first = unsolved.unsolved_colors()[0];
    assert!(unsolved.set_color_bands(first, vec![[f32::NAN, 45.0, 0.2]]));
    assert_eq!(
        encode_pattern(&unsolved),
        Err(PatternCodecError::Invalid(PatternInvalid::NotANumber))
    );

    let mut crowded = filled(template(TemplateId::Banded, PatternAxis::TABLE_NORMAL));
    crowded.zones.push(crowded.zones[0].clone());
    assert_eq!(
        encode_pattern(&crowded),
        Err(PatternCodecError::Invalid(PatternInvalid::TooManyZones))
    );
}

/// A relative pattern whose softness is fine as stored but leaves the allowed range once
/// scaled to the stone reports the softness, not "a value that is not a number".
#[test]
fn a_softness_that_scales_out_of_range_is_reported_as_the_softness() {
    let mut pattern = filled(template(TemplateId::Split, PatternAxis::TABLE_NORMAL));
    pattern.relative_to_stone = true;
    pattern.softness = 200.0;
    assert!(apply_color_pattern(GemMaterial::sapphire(), &pattern, 1.0).is_ok());
    let error = apply_color_pattern(GemMaterial::sapphire(), &pattern, 14.0)
        .expect_err("2800 mm of softness is out of range");
    assert_eq!(
        error,
        PatternError::BadZone {
            zone: None,
            problem: ZoneProblem::BadSoftness
        }
    );
}
