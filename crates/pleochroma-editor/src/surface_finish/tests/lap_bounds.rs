//! The Faceting Machine's mast and sweep stay on its lap.

use crate::surface_finish::{machine_figure, machine_from_values, within_lap};

#[test]
fn a_sweep_and_a_mast_beyond_the_lap_end_at_its_rim() {
    // (lap, mast, inner, outer) and the machine's (mast, inner, outer).
    let rows = [
        ([50.0, 0.0, 40.0, 80.0], [0.0, 40.0, 50.0]),
        ([50.0, 0.0, 60.0, 80.0], [0.0, 50.0, 50.0]),
        ([50.0, -150.0, 10.0, 20.0], [-50.0, 10.0, 20.0]),
        ([50.0, 150.0, 10.0, 20.0], [50.0, 10.0, 20.0]),
        ([50.0, 50.0, 20.0, 50.0], [50.0, 20.0, 50.0]),
        ([100.0, 30.0, 40.0, 80.0], [30.0, 40.0, 80.0]),
    ];
    for ([lap, mast, inner, outer], expected) in rows {
        let machine = machine_from_values(0.0, lap, mast, inner, outer);
        let got = [
            machine.mast_distance_mm,
            machine.sweep.inner_mm,
            machine.sweep.outer_mm,
        ];
        assert_eq!(
            got.map(f32::to_bits),
            expected.map(f32::to_bits),
            "lap {lap}, mast {mast}, radii {inner} and {outer}: {got:?}"
        );
    }

    let (mast, radii) = within_lap(50.0, 0.0, [80.0, 40.0]);
    assert_eq!(mast.to_bits(), 0.0f32.to_bits());
    assert_eq!(radii.map(f32::to_bits), [50.0f32, 40.0].map(f32::to_bits));

    let (mast, radii) = within_lap(50.0, f32::NAN, [f32::INFINITY, -5.0]);
    assert!(mast.is_nan());
    assert_eq!(
        radii.map(f32::to_bits),
        [f32::INFINITY, 0.0].map(f32::to_bits)
    );

    for lap in [0.0, -3.0, f32::NAN, f32::INFINITY] {
        let (mast, radii) = within_lap(lap, 80.0, [40.0, 90.0]);
        assert_eq!(mast.to_bits(), 80.0f32.to_bits(), "lap {lap}");
        assert_eq!(
            radii.map(f32::to_bits),
            [40.0f32, 90.0].map(f32::to_bits),
            "lap {lap}"
        );
    }

    let drawing = machine_figure(&machine_from_values(0.0, 50.0, 0.0, 40.0, 80.0));
    assert!(drawing.lap.starts_with("M 10.00 100"), "{}", drawing.lap);
    assert!(drawing.band.starts_with(&drawing.lap), "{}", drawing.band);
}
