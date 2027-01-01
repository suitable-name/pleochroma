//! Tests of the P3 leaves F20 to F24 of the formats review: the header fallback, the side
//! count type, the stored `f32` decision and the path helpers.

use super::{tests::sample, *};
use crate::native::NativePreformShape;

/// A top-level array of arrays before the first table defeats the cut at the first `[`
/// line, so the header must still be read by the whole-file fallback, and a file that is not
/// UTF-8 is Unknown whatever its prefix says.
#[test]
fn the_header_is_found_when_an_array_of_arrays_precedes_the_first_table() {
    let text = "format = \"pleochroma-design\"\nversion = 1\nextra = [\n[1, 2],\n[3],\n]\n";
    assert_eq!(detect_kind(text.as_bytes()), FileKind::Design);
    assert!(matches!(check_header(text), Ok(1)));

    let mut damaged = text.as_bytes().to_vec();
    damaged.push(0xff);
    assert_eq!(detect_kind(&damaged), FileKind::Unknown);
}

/// The side count is a `u32`, the same range on every target, so a count that does not
/// fit is a parse error everywhere (not a value only 64-bit targets can hold).
#[test]
fn a_cylinder_side_count_is_a_u32_on_every_target() {
    let mut file = sample();
    file.preform.shape = NativePreformShape::Cylinder { sides: 96 };
    let typed: Option<u32> = match file.preform.shape {
        NativePreformShape::Cylinder { sides } => Some(sides),
        _ => None,
    };
    assert_eq!(typed, Some(96));

    let text = to_string(&file).expect("serializes");
    let wide = text.replacen("sides = 96", "sides = 4294967296", 1);
    assert_ne!(
        wide, text,
        "the writer spells the side count as `sides = 96`"
    );
    assert!(matches!(parse(&wide), Err(DesignFileError::Parse(_))));
}

/// The shortest decimal is stored only when narrowing it returns the same `f32`; any
/// other result (a double rounding, an unreadable decimal) stores the exact widening.
#[test]
fn the_stored_f32_decision_falls_back_to_the_exact_widening() {
    use crate::native::custom_material::choose_stored;
    let v = 0.1_f32;
    assert_eq!(choose_stored(v, Some(0.1)).to_bits(), 0.1_f64.to_bits());
    assert_eq!(
        choose_stored(v, Some(0.100_000_1)).to_bits(),
        f64::from(v).to_bits()
    );
    assert_eq!(choose_stored(v, None).to_bits(), f64::from(v).to_bits());
}

/// The decision follows round-to-nearest-even without a cast: the midpoint to a
/// neighbour is accepted for an even mantissa and refused for an odd one.
#[test]
fn the_stored_f32_decision_follows_ties_to_even() {
    use crate::native::custom_material::choose_stored;
    let even = 1.0_f32;
    let mid = 1.0_f64 + 2.0_f64.powi(-24);
    assert_eq!(choose_stored(even, Some(mid)).to_bits(), mid.to_bits());
    let odd = f32::from_bits(even.to_bits() + 1);
    let odd_mid = f64::from(odd) + 2.0_f64.powi(-24);
    assert_eq!(
        choose_stored(odd, Some(odd_mid)).to_bits(),
        f64::from(odd).to_bits()
    );
    let max = f32::MAX;
    assert_eq!(
        choose_stored(max, Some(f64::from(max) * 1.000_000_1)).to_bits(),
        f64::from(max).to_bits()
    );
}

/// The sibling path keeps a file name that is not valid UTF-8 text, and has none
/// without a stem.
#[cfg(unix)]
#[test]
fn a_sibling_design_path_keeps_a_name_that_is_not_utf8() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt, path::Path};
    let odd = Path::new(OsStr::from_bytes(b"d/caf\xe9.asc"));
    let sibling = design_path_for_sibling(odd).expect("the name has a stem");
    assert_eq!(sibling.as_os_str().as_bytes(), b"d/caf\xe9.psdd");
    assert_eq!(design_path_for_sibling(Path::new("")), None);
}

/// On Windows a file name that is not valid UTF-16 text keeps its units in the sibling
/// path.
#[cfg(windows)]
#[test]
fn a_sibling_design_path_keeps_a_name_that_is_not_unicode_on_windows() {
    use std::{
        ffi::OsString,
        os::windows::ffi::{OsStrExt, OsStringExt},
        path::Path,
    };
    // "r", an unpaired surrogate, "b.asc"
    let name = OsString::from_wide(&[0x0072, 0xD800, 0x0062, 0x002E, 0x0061, 0x0073, 0x0063]);
    let sibling = design_path_for_sibling(Path::new(&name)).expect("the name has a stem");
    let units: Vec<u16> = sibling.as_os_str().encode_wide().collect();
    // "r", the same surrogate, "b.psdd"
    assert_eq!(
        units,
        [
            0x0072, 0xD800, 0x0062, 0x002E, 0x0070, 0x0073, 0x0064, 0x0064
        ]
    );
}

/// A document built by its constructor is at the version its content needs, and the
/// writer refuses a stale version instead of writing it.
#[test]
fn a_constructed_document_holds_the_version_invariant() {
    let file = sample();
    assert_eq!(file.version(), file.needed_version());
    let mut stale = file;
    stale.version = 0;
    assert!(matches!(
        to_string(&stale),
        Err(DesignFileError::InvalidField {
            field: "version",
            ..
        })
    ));
}

/// The version is not a public field (the struct is `#[non_exhaustive]` too), so code
/// outside the crate cannot store a stale one. After it changes the content through the
/// public fields it brings the version up with `raise_version_to_needed`, which the writer
/// accepts, and which never lowers a version that is already higher.
#[test]
fn the_public_api_brings_the_version_up_but_never_down() {
    use crate::native::NativeTierTarget;
    let mut file = sample();
    assert_eq!(file.version(), DESIGN_VERSION);
    file.tiers[0].target = Some(NativeTierTarget::CenterPoint);
    assert!(
        to_string(&file).is_err(),
        "the content outgrew the version and the writer refuses"
    );
    file.raise_version_to_needed();
    assert_eq!(file.version(), DESIGN_VERSION_TARGET_KINDS);
    let text = to_string(&file).expect("the raised version is written");
    assert_eq!(parse(&text).expect("reads back").version(), file.version());

    file.tiers[0].target = None;
    file.raise_version_to_needed();
    assert_eq!(
        file.version(),
        DESIGN_VERSION_TARGET_KINDS,
        "a higher version is kept"
    );
}
