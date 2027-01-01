use super::{base_word, rough_to_dto};
use crate::rough_plan::{Axis, RoughBase, RoughModel, import_hull};
use glam::DVec3;

/// A 10 mm cube as an imported hull.
fn hull() -> RoughBase {
    let corners: Vec<DVec3> = (0..8_u32)
        .map(|i| DVec3::new(f64::from(i & 1), f64::from((i >> 1) & 1), f64::from(i >> 2)) * 10.0)
        .collect();
    import_hull(&corners).expect("the cube imports")
}

#[test]
fn the_word_of_a_base_is_the_one_in_the_file() {
    let rows = [
        (
            RoughBase::Block {
                x_mm: 20.0,
                y_mm: 12.0,
                z_mm: 10.0,
            },
            "block",
        ),
        (
            RoughBase::Cylinder {
                diameter_mm: 14.0,
                length_mm: 20.0,
                axis: Axis::Z,
            },
            "cylinder",
        ),
        (
            RoughBase::Pebble {
                x_mm: 18.4,
                y_mm: 11.0,
                z_mm: 9.6,
            },
            "pebble",
        ),
        (hull(), "hull"),
    ];
    for (base, word) in rows {
        let model = RoughModel::new(base, Vec::new());
        assert_eq!(base_word(&model.base), word);
        assert_eq!(rough_to_dto(&model, "Quartz", 2.65, None).base, word);
    }
}
