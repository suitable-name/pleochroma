//! A kind a newer build wrote (the format enums are `#[non_exhaustive]`) is refused by
//! the loader, never replaced by a guess. Such a kind cannot be built outside the format
//! crate, so these tests inject the converters' "unknown" answer (`None`) into the small
//! functions that turn it into a fault and the fault into the load error.

use crate::{
    native::{
        DesignLoadError, convert::known_preform_shape, design_load::tier_fault_error,
        load::TierTableFault,
    },
    preform::PreformShape,
};
use pleochroma_formats::native::design::DesignFileError;

/// An unknown constraint, target or imported meet reads as a file error that names the
/// field and the 1-based tier, not as missing geometry.
#[test]
fn an_unknown_tier_kind_is_a_file_error_naming_its_field() {
    for field in ["tiers.constraint", "tiers.target", "tiers.imported_meet"] {
        match tier_fault_error(TierTableFault::UnknownKind(field), 2) {
            DesignLoadError::File(DesignFileError::InvalidField {
                field: named,
                reason,
            }) => {
                assert_eq!(named, field);
                assert!(reason.contains("tier 3"), "{reason}");
            }
            other => panic!("{field}: expected a file error, got {other:?}"),
        }
    }
}

/// Missing geometry keeps its own error with the tier index.
#[test]
fn missing_geometry_stays_a_missing_geometry_error() {
    assert!(matches!(
        tier_fault_error(TierTableFault::MissingGeometry, 4),
        DesignLoadError::TierMissingGeometry { index: 4 }
    ));
}

/// A preform shape this build does not know is an `InvalidField` error for
/// `preform.shape`; a known shape passes through.
#[test]
fn an_unknown_preform_shape_is_refused() {
    match known_preform_shape(None) {
        Err(DesignFileError::InvalidField { field, .. }) => assert_eq!(field, "preform.shape"),
        other => panic!("expected an InvalidField error, got {other:?}"),
    }
    assert!(matches!(
        known_preform_shape(Some(PreformShape::Block)),
        Ok(PreformShape::Block)
    ));
}
