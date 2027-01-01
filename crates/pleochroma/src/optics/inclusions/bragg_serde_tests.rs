//! Tests of the serde limits of the Bragg structure and the inclusion set.
//!
//! A deserialised value must obey the same limits as the constructors.

use super::{
    FamilyKind, InclusionSet, MAX_FAMILIES, ResolvedFamily,
    bragg::{BraggParams, BraggStructure},
};
use glam::Vec3;

#[derive(serde::Serialize, serde::Deserialize)]
struct Holder<T> {
    value: T,
}

fn through_toml<T: serde::Serialize + serde::de::DeserializeOwned>(
    value: T,
) -> Result<T, toml::de::Error> {
    let text = toml::to_string(&Holder { value }).expect("serialises");
    toml::from_str::<Holder<T>>(&text).map(|holder| holder.value)
}

fn opal_structure(seed: u32) -> BraggStructure {
    BraggStructure::new(BraggParams {
        seed,
        cell_size: 0.2,
        lambda_range_nm: (440.0, 680.0),
        purity: 0.05,
        coverage: 0.8,
        peak_reflectance: 0.6,
        mosaic: 0.03,
        normal: Vec3::ZERO,
    })
}

const fn needle() -> ResolvedFamily {
    ResolvedFamily {
        kind: FamilyKind::Needle,
        dir: Vec3::Z,
        sigma: 1.0,
        p: 2,
        lobe: 0.1,
        rho: 0.2,
    }
}

/// A valid structure and a valid set come back unchanged from a serde round trip.
#[test]
fn a_valid_structure_and_set_survive_the_round_trip_unchanged() {
    let structure = opal_structure(7);
    assert_eq!(through_toml(structure).expect("valid"), structure);
    let set = InclusionSet::new(&[needle()]).with_structure(structure);
    assert_eq!(through_toml(set).expect("valid"), set);
}

/// A structure past the constructor limits is refused on deserialisation.
#[test]
fn a_structure_past_the_constructor_limits_is_refused() {
    let base = opal_structure(1);
    let bad = [
        BraggStructure {
            lambda_low_nm: 700.0,
            lambda_high_nm: 500.0,
            ..base
        },
        BraggStructure {
            lambda_low_nm: f32::NAN,
            ..base
        },
        BraggStructure {
            cell_size: 0.0,
            ..base
        },
        BraggStructure {
            peak_reflectance: 1.0,
            ..base
        },
        BraggStructure {
            purity: 0.0,
            ..base
        },
        BraggStructure {
            normal: Vec3::new(0.0, 0.0, 3.0),
            ..base
        },
    ];
    for structure in bad {
        assert!(through_toml(structure).is_err(), "{structure:?}");
    }
}

/// Every stored `len` past `MAX_FAMILIES` is refused, up to the largest a
/// `u8` holds, so no read set can make `families()` slice past its array and panic; a full set
/// of `MAX_FAMILIES` families is read back unchanged and `families()` returns all of them.
#[test]
fn no_stored_length_past_the_family_limit_is_read_and_a_full_set_is() {
    for len in (MAX_FAMILIES + 1)..=usize::from(u8::MAX) {
        let set = InclusionSet {
            len: u8::try_from(len).expect("at most u8::MAX"),
            ..InclusionSet::EMPTY
        };
        assert!(through_toml(set).is_err(), "len {len}");
    }
    let full = InclusionSet::new(&[needle(); MAX_FAMILIES + 3]);
    assert_eq!(full.families().len(), MAX_FAMILIES);
    let back = through_toml(full).expect("a full set is valid");
    assert_eq!(back, full);
    assert_eq!(back.families().len(), MAX_FAMILIES);
}

/// A set past the constructor limits is refused on deserialisation, so a read set
/// never has `len > MAX_FAMILIES` and `families()` cannot panic at the GPU upload.
#[test]
fn a_set_past_the_constructor_limits_is_refused() {
    let too_many = InclusionSet {
        len: u8::try_from(MAX_FAMILIES + 1).expect("small"),
        ..InclusionSet::EMPTY
    };
    assert!(through_toml(too_many).is_err());
    let with_family = |family: ResolvedFamily| {
        let mut set = InclusionSet::EMPTY;
        set.families[0] = family;
        set.len = 1;
        set
    };
    let bad = [
        ResolvedFamily {
            dir: Vec3::new(0.0, 0.0, 2.0),
            ..needle()
        },
        ResolvedFamily {
            dir: Vec3::new(f32::NAN, 0.0, 1.0),
            ..needle()
        },
        ResolvedFamily {
            lobe: 0.0,
            ..needle()
        },
        ResolvedFamily {
            rho: 1.0,
            ..needle()
        },
        ResolvedFamily { p: 3, ..needle() },
    ];
    for family in bad {
        assert!(through_toml(with_family(family)).is_err(), "{family:?}");
    }
}
