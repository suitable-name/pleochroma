//! The material's own Play-of-Color section: what a stored row opens as and what a save
//! stores.

use pleochroma::optics::inclusions::bragg::{StructureKind, StructurePattern, StructureSpec};
use pleochroma_cut_core::material::{
    CustomStructure, custom_structure_from_json, custom_structure_to_json,
};

use super::super::structure::{KIND_LABRADORITE, KIND_OPAL, KIND_UNAPPLIED, StructureForm};

#[test]
fn a_structure_names_its_kind_and_one_without_a_kind_is_kept_unapplied() {
    let mut form = StructureForm::with_defaults(KIND_LABRADORITE, true);
    let stored = form.resolve().expect("usable").expect("on");
    assert_eq!(stored.kind, Some(StructureKind::Labradorite));
    let text = custom_structure_to_json(&stored).expect("serialises");
    assert!(text.contains("labradorite"));
    assert_eq!(StructureForm::from_stored(Some(&text)), form);

    form.kind = KIND_UNAPPLIED;
    let kindless = form.resolve().expect("usable").expect("on");
    assert_eq!(kindless.kind, None);
    let text = custom_structure_to_json(&kindless).expect("serialises");
    assert!(!text.contains("kind"));
    assert_eq!(StructureForm::from_stored(Some(&text)).kind, KIND_UNAPPLIED);
}

#[test]
fn a_disabled_structure_stores_nothing_and_an_inverted_color_range_is_refused() {
    assert_eq!(
        StructureForm::with_defaults(KIND_OPAL, false).resolve(),
        Ok(None)
    );
    assert!(!StructureForm::from_stored(None).controls.on);
    assert!(!StructureForm::from_stored(Some("not json")).controls.on);
    let mut backwards = StructureForm::with_defaults(KIND_OPAL, true);
    backwards.controls.low_nm = 700.0;
    backwards.controls.high_nm = 500.0;
    assert_eq!(
        backwards.resolve().err().as_deref(),
        Some("The Play-of-Color section needs its longest color to be at least its shortest.")
    );
}

/// The defaults and the size shown while "Custom Size" is off are the pattern's own, as on
/// the Stone tab's card.
#[test]
fn defaults_are_the_kinds_own_and_a_custom_size_is_kept() {
    let opal = StructureForm::with_defaults(KIND_OPAL, true);
    let labradorite = StructureForm::with_defaults(KIND_LABRADORITE, true);
    assert_eq!(opal.controls.pattern, 1, "opal defaults to Harlequin");
    assert!((opal.controls.size - 0.2).abs() < f32::EPSILON);
    assert_eq!(
        labradorite.controls.pattern, 2,
        "labradorite defaults to Broad Flash"
    );
    assert!((labradorite.controls.size - 0.5).abs() < f32::EPSILON);
    assert!(opal.controls.size_auto);
    let mut sized = opal;
    sized.controls.size_auto = false;
    sized.controls.size = 0.35;
    let spec = sized.resolve().expect("usable").expect("on").spec;
    assert_eq!(spec.size, Some(0.35));
}

/// A stored value outside the tracer's range is stored inside it on the next save, as a
/// design's choice is.
#[test]
fn a_stored_value_outside_the_range_is_brought_inside() {
    let text = custom_structure_to_json(&CustomStructure {
        kind: Some(StructureKind::Opal),
        spec: StructureSpec {
            pattern: StructurePattern::Pinfire,
            seed: 7,
            size: None,
            color_low_nm: 440.0,
            color_high_nm: 680.0,
            purity: 0.5,
            coverage: 0.8,
        },
    })
    .expect("serialises");
    let resolved = StructureForm::from_stored(Some(&text))
        .resolve()
        .expect("usable")
        .expect("on");
    let again = custom_structure_to_json(&resolved).expect("serialises");
    let spec = custom_structure_from_json(&again).expect("readable").spec;
    assert!((spec.purity - 0.3).abs() < f32::EPSILON);
    assert_eq!(spec.seed, 7);
}
