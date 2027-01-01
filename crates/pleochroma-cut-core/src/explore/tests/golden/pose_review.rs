//! Check the reported table-up pose and the signed tilt ratings against direct pose traces.

use pleochroma::{
    cast::f64_to_f32,
    color::metrics::{
        AxisProfile, FinishedStone, Head, MetricsWanted, Sky, evaluate_pose_figures,
        pose_lightness_grid, sum_pose_figures, trace_pose_set,
    },
    optics::{materials::GemMaterial, raytracer::camera::FACE_UP_PITCH},
};

use crate::explore::{PathFigures, TableUpFigures};

pub(super) fn table_up(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    label: &str,
) -> TableUpFigures {
    let sky = Sky::standard();
    let head = Head::soft(16.0);
    let trace = trace_pose_set(stone, material, (0.0, FACE_UP_PITCH), 48, MetricsWanted::ALL);
    let observation = sum_pose_figures(&trace, &sky, head);
    let d_line = observation.d_line.measured_value()
        .unwrap_or_else(|| panic!("{label}: the table-up d-line was not measured"));
    let fire = observation.fire_and_scintillation.measured_value()
        .unwrap_or_else(|| panic!("{label}: table-up fire was not measured"));
    let grid = pose_lightness_grid(&trace, &sky, head)
        .unwrap_or_else(|| panic!("{label}: the table-up pose has no lightness grid"));
    assert_eq!(grid.grid(), 48, "{label}");
    assert_eq!(grid.lightness().len(), 48 * 48, "{label}");
    assert_eq!(
        d_line.aset.contrast.to_bits(),
        contrast(grid.lightness()).to_bits(),
        "{label}: table-up Contrast between occupied neighbors"
    );
    TableUpFigures {
        brilliance_pct: d_line.brilliance_pct,
        fire_index: fire.fire_index,
        scintillation_pct: fire.scintillation_pct
            .unwrap_or_else(|| panic!("{label}: table-up scintillation was not measured")),
        windowing_pct: d_line.windowing_pct,
        extinction_pct: d_line.extinction_pct,
        doubling_arcmin: d_line.doubling_arcmin,
        aset: Some(d_line.aset),
        fire_and_scintillation_measured: true,
        measured: true,
    }
}

fn contrast(cells: &[Option<f32>]) -> f32 {
    let differences = cells.iter().enumerate().flat_map(|(slot, &first)| {
        [
            (slot % 48 != 47).then_some(slot + 1),
            (slot < 47 * 48).then_some(slot + 48),
        ].into_iter().flatten().filter_map(move |other| {
            Some((f64::from(first?) - f64::from(cells[other]?)).abs())
        })
    });
    let (sum, samples) = differences.fold((0.0, 0), |(sum, count), diff| (sum + diff, count + 1));
    assert!(samples > 0, "Contrast has adjacent occupied cells");
    f64_to_f32(100.0 * sum / f64::from(samples))
}

fn curves(axis: &AxisProfile, slot: usize) -> [f32; 3] {
    [axis.brilliance[slot], axis.windowing[slot], axis.extinction[slot]]
}

pub(super) fn tilt(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    figures: &PathFigures,
    label: &str,
) -> bool {
    assert_eq!(figures.tilt_rating_range_deg, 30, "{label}");
    assert_eq!(figures.tilt.max_tilt_deg, 30, "{label}");
    assert_eq!(figures.tilt.axes.len(), 4, "{label}");
    let totals = figures.tilt.axes.iter().flat_map(|axis| {
        assert!(axis.measured, "{label}: missing tilt axis");
        assert!(
            axis.extras.is_none(),
            "{label}: a rating window carries only the three measured curves"
        );
        assert_eq!(
            curves(axis, 90).map(f32::to_bits),
            [
                figures.table_up.brilliance_pct,
                figures.table_up.windowing_pct,
                figures.table_up.extinction_pct,
            ].map(f32::to_bits),
            "{label}: the table-up pole of every axis"
        );
        (60..=120).map(move |slot| curves(axis, slot))
    }).fold([0.0; 3], |totals, sample| {
        assert!(sample.iter().all(|value| (0.0..=100.0).contains(value)), "{label}");
        std::array::from_fn(|metric| totals[metric] + f64::from(sample[metric]))
    });
    let means = totals.map(|total| f64_to_f32(total / 244.0));
    assert_eq!(
        [
            figures.tilt_means.brilliance,
            figures.tilt_means.windowing,
            figures.tilt_means.extinction,
        ].map(f32::to_bits),
        means.map(f32::to_bits),
        "{label}: arithmetic means of all 244 poses"
    );
    let (small, asymmetric) = signed_samples(stone, material, figures, label);
    assert_eq!(
        figures.small_tilt_windowing_pct.map(|values| values.map(f32::to_bits)),
        Some(small.map(f32::to_bits)),
        "{label}: average of eight direct signed samples at each small tilt"
    );
    asymmetric
}

fn signed_samples(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    figures: &PathFigures,
    label: &str,
) -> ([f32; 4], bool) {
    let sky = Sky::standard();
    let head = Head::soft(16.0);
    let mut asymmetric = false;
    let means = [5_u8, 10, 15, 20].map(|degrees| {
        let pitch = (90.0 - f32::from(degrees)).to_radians();
        let mut sum = 0.0;
        for (axis, yaw) in figures.tilt.axes.iter().zip([0.0_f32, 45.0, 90.0, 135.0]) {
            let [negative, positive] = [
                (yaw + 180.0, 90 - usize::from(degrees)),
                (yaw, 90 + usize::from(degrees)),
            ].map(|(yaw, slot)| {
                let read = evaluate_pose_figures(
                    stone, material, (yaw.to_radians(), pitch), 48, &sky, head,
                    MetricsWanted::CONSUMED_ONLY,
                ).d_line.measured_value()
                    .unwrap_or_else(|| panic!("{label}: unmeasured tilt at yaw {yaw}, slot {slot}"));
                let values = [read.brilliance_pct, read.windowing_pct, read.extinction_pct];
                assert_eq!(
                    curves(axis, slot).map(f32::to_bits),
                    values.map(f32::to_bits),
                    "{label}: yaw {yaw}, signed tilt slot {slot}"
                );
                values
            });
            sum += negative[1];
            sum += positive[1];
            asymmetric |= negative.map(f32::to_bits) != positive.map(f32::to_bits);
        }
        sum / 8.0
    });
    (means, asymmetric)
}
