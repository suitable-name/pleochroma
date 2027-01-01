//! Hostile stored text: the zone flag that follows the crystal axis, and the refusals of
//! `RoughColour::new` and `RoughColour::fit` beyond the version path.

use super::*;

/// A hostile `follows_axis` (a value that is not a boolean) is refused as unreadable text,
/// the flag round-trips when it is a boolean, and the flag does not excuse a bad frame.
#[test]
fn a_hostile_follows_axis_zone_text_is_refused() {
    let mut value = serde_json::to_value(watermelon()).unwrap();
    value["follows_axis"] = serde_json::json!("yes");
    assert!(matches!(
        decode_zoned(&value.to_string()),
        Err(CodecError::Json(_))
    ));
    let mut value = serde_json::to_value(watermelon()).unwrap();
    value["follows_axis"] = serde_json::json!(7);
    assert!(matches!(
        decode_zoned(&value.to_string()),
        Err(CodecError::Json(_))
    ));

    // The control: a boolean flag is kept.
    let mut followed = watermelon();
    followed.follows_axis = true;
    let text = encode_zoned(&followed).expect("valid zones");
    assert!(text.contains("follows_axis"));
    assert!(decode_zoned(&text).expect("reads back").follows_axis);

    // The flag with a frame that is not a rotation is still refused by the kernels.
    let mut value = serde_json::to_value(&followed).unwrap();
    value["frame"]["rotation"] = serde_json::json!([0.0, 0.0, 0.0, 2.0]);
    assert_eq!(
        decode_zoned(&value.to_string()),
        Err(CodecError::Zoning(ZoningError::BadFrame))
    );
}

/// `RoughColour::new` refuses zones the kernels must not receive and a fit report too
/// large to read back, and `RoughColour::fit` refuses text that does not parse and text over the
/// limit, each with its own cause (the version path has a test of its own).
#[test]
fn a_rough_colour_is_refused_for_its_zones_its_size_and_its_text() {
    let fit = minimal_fit(2);
    let record = RoughColour::new(layered(), &fit, 5).expect("a consistent record");
    assert_eq!(record.version, ZONING_FORMAT_VERSION);
    assert!(record.fit().is_ok());

    let mut soft = layered();
    soft.boundary_softness_mm = -1.0;
    assert_eq!(
        RoughColour::new(soft, &fit, 5),
        Err(CodecError::Zoning(ZoningError::BadSoftness))
    );

    let mut huge = minimal_fit(2);
    huge.fits[0].param_names = vec!["x".repeat(MAX_TEXT_BYTES + 1)];
    assert!(matches!(
        RoughColour::new(layered(), &huge, 5),
        Err(CodecError::TooLarge(_))
    ));

    let mut broken = record.clone();
    broken.fit_json = "{\"not\":\"a fit\"}".to_owned();
    assert!(matches!(broken.fit(), Err(CodecError::Json(_))));
    let mut long = record;
    long.fit_json = " ".repeat(MAX_TEXT_BYTES + 1);
    assert_eq!(long.fit(), Err(CodecError::TooLarge(MAX_TEXT_BYTES + 1)));
}
