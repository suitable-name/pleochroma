//! The side records of whole cells, traced by the chain.

use pleochroma_formats::asc::parse_asc;
use pleochroma_vault::test_designs::{self, TestDesign};

use crate::{
    color::metrics::ledger::{
        pose::trace_pose_ledger,
        record::{LeafKind, LeafPaths, Ledger},
        test_stones::{AnalyticStone, plate, roof},
    },
    geometry::cuts::StandardGemCuts,
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::GemMaterial,
        raytracer::camera::FACE_UP_PITCH,
    },
};

fn view(stone: &AnalyticStone, pitch: f32) -> Ledger {
    trace_pose_ledger(&stone.prepare(), 0.0, pitch, 48, None, true).expect("a solid")
}

/// Fails when a segment is added to the record of one mode only, to the wrong one of the two
/// or not at all: a record then does not sum to the path of its leaf.
///
/// Tourmaline is uniaxial and pleochroic.
#[test]
fn every_record_of_a_birefringent_cell_sums_to_its_len() {
    let material = GemMaterial::by_name("Tourmaline").expect("a built-in material");
    let mut stones = vec![(
        "standard round brilliant",
        AnalyticStone {
            planes: StandardGemCuts::standard_round_brilliant(),
            material: material.clone(),
        },
    )];
    if let Some(text) = test_designs::asc(TestDesign::RoundTrichecker12) {
        let schedule = parse_asc(&text).expect("the library design parses");
        stones.push((
            "trichecker12",
            AnalyticStone {
                planes: StandardGemCuts::from_asc_schedule(&schedule),
                material,
            },
        ));
    }
    for (name, stone) in &stones {
        let (mut checked, mut second, mut guests) = (0, 0, 0);
        for pitch in [FACE_UP_PITCH, FACE_UP_PITCH - 30.0_f32.to_radians()] {
            let ledger = view(stone, pitch);
            assert_eq!(ledger.paths.len(), ledger.leaves.len(), "{name}");
            for (leaf, record) in ledger.leaves.iter().zip(&ledger.paths) {
                if leaf.kind == LeafKind::Glare {
                    assert_eq!(*record, LeafPaths::NONE, "{name}");
                    continue;
                }
                checked += 1;
                second += usize::from(leaf.ray == 1);
                guests += usize::from(leaf.guest);
                let split: f32 = record.principal.iter().sum();
                assert!(
                    (split - leaf.len).abs() <= 1.0e-4 * leaf.len,
                    "{name}: {split} against {}",
                    leaf.len
                );
            }
        }
        assert!(
            checked > 500 && second > 0 && guests > 0,
            "{name}: {checked} {second} {guests}"
        );
    }
}

/// Quartz with its optic axis on Y and bands that differ along and across it.
fn pleochroic_quartz() -> GemMaterial {
    let mut material = GemMaterial::by_name("Quartz").expect("a built-in material");
    material.absorption = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(580.0, 60.0, 0.5)],
        vec![AbsorptionBand::new(450.0, 50.0, 0.5)],
    );
    material.c_axis = glam::Vec3::Y;
    material
}

/// Fails when a coherent ray adds one mode's weights instead of the mean of the two.
///
/// Along the optic axis the two modes have their fields on the two axes across it, one each,
/// so the mean puts half of a path on each and nothing along the axis; one mode alone would
/// put the whole path on one. In a Plate seen table-up the light never leaves the axis. In the
/// Roof it does at the first slope, and there the axis gets its share.
#[test]
fn a_coherent_ray_takes_the_mean_of_the_two_modes() {
    let mut stone = plate(1.5);
    stone.material = pleochroic_quartz();
    let ledger = view(&stone, FACE_UP_PITCH);
    let mut checked = 0;
    for (leaf, record) in ledger.leaves.iter().zip(&ledger.paths) {
        assert!(leaf.ray == 0 && !leaf.guest, "{leaf:?}");
        if leaf.kind == LeafKind::Glare {
            continue;
        }
        let half = 0.5 * leaf.len;
        let slack = 1.0e-5 * leaf.len;
        assert!(
            (record.principal[0] - half).abs() < slack
                && (record.principal[1] - half).abs() < slack
                && record.principal[2].abs() < slack,
            "{record:?} of {}",
            leaf.len
        );
        checked += 1;
    }
    assert!(checked > 500, "{checked}");

    let mut stone = roof(1.5);
    stone.material = pleochroic_quartz();
    let ledger = view(&stone, FACE_UP_PITCH);
    assert!(
        ledger
            .leaves
            .iter()
            .zip(&ledger.paths)
            .any(|(leaf, record)| record.principal[2] > 0.1 * leaf.len.max(1.0))
    );
}
