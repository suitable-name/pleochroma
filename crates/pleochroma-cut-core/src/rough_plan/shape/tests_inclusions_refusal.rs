//! Inclusions of a block, cylinder or pebble: what is refused when one is added, the imported
//! mesh that keeps its inclusions in its own mesh, and the fit to the crystal length. The rest
//! is in `tests_inclusions_analytic.rs`, whose helpers these tests share.

use super::{
    HullError, InclusionFault, InclusionSet, MeshError, RoughBase, RoughModel, ShapeError,
    hull::{add_inclusion_mesh, import_hull, inclusion_list, remove_inclusion},
    mesh_fixture::{CUBE_OBJ, parse_obj},
    tests_inclusions_analytic::{kinds, plain, shell, with_box},
};
use crate::rough_plan::orientation::fit_to_crystal_length_of;

#[test]
fn an_inclusion_that_does_not_fit_is_refused_as_for_a_mesh_rough() {
    let (_, block) = kinds()[0];
    let model = plain(block);
    // Through the surface.
    assert_eq!(
        model.with_inclusions_added(&[shell([18.0, 10.0, 10.0], 8.0)], 0.0),
        Err(HullError::Inclusion(MeshError::InclusionReachesSurface(0)))
    );
    // Wholly outside.
    assert_eq!(
        model.with_inclusions_added(&[shell([40.0, 10.0, 10.0], 8.0)], 0.0),
        Err(HullError::Inclusion(MeshError::InclusionOutside(0)))
    );
    // 0.1 mm from the surface: fine as it is, too close for 0.3 mm of margin.
    let near = shell([4.1, 10.0, 10.0], 8.0);
    assert!(
        model
            .with_inclusions_added(std::slice::from_ref(&near), 0.0)
            .is_ok()
    );
    assert_eq!(
        model.with_inclusions_added(std::slice::from_ref(&near), 0.3),
        Err(HullError::InclusionTooClose)
    );
    // The margin pads it, and the weight is still the whole.
    let padded = model
        .with_inclusions_added(&[shell([10.0; 3], 4.0)], 0.3)
        .expect("fits with its margin");
    let measure = padded.measure().expect("measures");
    assert!((measure.volume_mm3 - 8000.0).abs() < 1e-6);
    assert!((measure.inclusion_mm3 - 4.6_f64.powi(3)).abs() < 1e-5);
    // One that crosses an inclusion the rough already has.
    let one = with_box(block);
    assert_eq!(
        one.with_inclusions_added(&[shell([12.0, 10.0, 10.0], 8.0)], 0.0),
        Err(HullError::Inclusion(MeshError::InclusionsOverlap))
    );
    // Wrapping an existing inclusion is refused on add, not when the model is built (the
    // 8 mm cube of `with_box` lies inside this 12 mm one).
    assert_eq!(
        one.with_inclusions_added(&[shell([10.0; 3], 12.0)], 0.0),
        Err(HullError::Inclusion(MeshError::InclusionsOverlap))
    );
    // Whatever Add accepts, the model builds.
    assert!(one.solid().is_ok());
    // Too many.
    let many = vec![shell([10.0; 3], 1.0); 65];
    assert_eq!(
        model.with_inclusions_added(&many, 0.0),
        Err(HullError::TooManyInclusions)
    );
    // A model whose inclusions no longer fit takes no more, and names the inclusion and the
    // fault: the cube [6, 14] lies outside a block 4 mm wide.
    let mut edited = one;
    edited.base = RoughBase::Block {
        x_mm: 4.0,
        y_mm: 20.0,
        z_mm: 20.0,
    };
    let held_error = HullError::ExistingInclusion {
        index: 0,
        reason: InclusionFault::Outside,
    };
    assert_eq!(
        edited.with_inclusions_added(&[shell([2.0, 10.0, 10.0], 1.0)], 0.0),
        Err(held_error)
    );
    assert!(
        held_error.to_string().contains("inclusion 1"),
        "{held_error}"
    );
}

#[test]
fn a_model_whose_base_is_invalid_takes_no_inclusion_and_says_so() {
    let (_, block) = kinds()[0];
    let mut edited = with_box(block);
    edited.base = RoughBase::Block {
        x_mm: -1.0,
        y_mm: 20.0,
        z_mm: 20.0,
    };
    // The base's size is the fault, not an inclusion and not a mesh.
    assert_eq!(
        edited.with_inclusions_added(&[shell([2.0, 10.0, 10.0], 1.0)], 0.0),
        Err(HullError::BaseInvalid)
    );
}

#[test]
fn an_imported_mesh_keeps_its_inclusions_in_its_own_mesh() {
    let (points, _) = parse_obj(CUBE_OBJ);
    let base = import_hull(&points).expect("a cube");
    let model = RoughModel::new(base, Vec::new());
    let body = shell([10.0; 3], 4.0);
    let with = model
        .with_inclusions_added(std::slice::from_ref(&body), 0.0)
        .expect("fits");
    // The same base the hull route gives, and the set stays empty.
    assert_eq!(Ok(with.base), add_inclusion_mesh(&base, &body, 0.0));
    assert!(with.inclusions.is_empty());
    assert_eq!(with.inclusion_count(), 1);
    let RoughBase::Hull { id, .. } = with.base else {
        panic!("not a hull");
    };
    assert_eq!(with.inclusion_infos(), inclusion_list(id));
    assert!(with.mesh().is_some());
    assert_eq!(with.with_inclusion_removed(0).map(|m| m.base), Ok(base));
    assert_eq!(remove_inclusion(&with.base, 0), Ok(base));
    // A set beside a hull is not a thing: it is an error, not a silent drop.
    let both = with.with_inclusion_set(InclusionSet::from_meshes(vec![body]).expect("a set"));
    assert_eq!(
        both.mesh_checked().map(|_| ()),
        Err(ShapeError::Inclusion {
            index: 0,
            reason: InclusionFault::NotForBase,
        })
    );
    assert!(both.solid().is_err());
}

#[test]
fn the_crystal_length_fit_ignores_inclusions() {
    let base = RoughBase::Block {
        x_mm: 24.0,
        y_mm: 12.0,
        z_mm: 8.0,
    };
    let before = plain(base);
    let after = before
        .with_inclusions_added(&[shell([12.0, 6.0, 4.0], 2.0)], 0.0)
        .expect("fits");
    let fit = fit_to_crystal_length_of(&before, None);
    assert!(fit.is_some());
    assert_eq!(fit_to_crystal_length_of(&after, None), fit);
}
