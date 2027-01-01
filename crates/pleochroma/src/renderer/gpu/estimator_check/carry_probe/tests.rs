//! The light-MIS carry of the megakernel against the CPU tracer, bounce by bounce.

use super::{
    CarryParity, GpuCarryLog, GpuPath, UNRECORDED, compare_logs, compare_path, cpu_carry_logs,
    gpu_carry_log,
};
use glam::Vec3;

use crate::{
    optics::raytracer::PathEvents,
    renderer::gpu::{
        estimator_check::{
            bruted_girdle_finishes, furnace_material, quartz_material, round_brilliant_planes,
        },
        test_support::context_or_skip,
    },
};

/// One-path logs for the comparator tests: CPU `(carry, inside)` pairs and the GPU's slots.
fn path(cpu: &[(f32, bool)]) -> PathEvents {
    let mut events = PathEvents::default();
    for (bounce, &(carry, inside)) in cpu.iter().enumerate() {
        let bounce = u32::try_from(bounce).expect("a few bounces");
        events.carry(bounce, carry, inside, (Vec3::X, false));
    }
    events
}

fn slots(values: &[f32]) -> [f32; 8] {
    let mut out = [UNRECORDED; 8];
    out[..values.len()].copy_from_slice(values);
    out
}

/// Compares `cpu` with GPU slots of the carries `carry` and the states `state`, every bounce
/// leaving along `x` (`direction_x` 1, packed y and z 0) unless `direction_x` says otherwise.
fn compare(
    cpu: &PathEvents,
    carry: &[f32],
    state: &[f32],
    direction_x: f32,
    tally: &mut CarryParity,
) {
    let gpu = GpuPath {
        carry: &slots(carry),
        state: &slots(state),
        direction_x: &[direction_x; 8],
        direction_yz: &[0; 8],
    };
    compare_path(0, cpu, gpu, tally);
}

/// The comparison the GPU test rests on tells the carry kinds apart: a scatter carry
/// against a ground carry (the sign) or against none is a mismatch, equal kinds with the same
/// density agree, and a log whose inside flag differs is counted as diverged without a
/// mismatch.
#[test]
fn the_carry_comparison_separates_scatter_ground_and_none() {
    let mut tally = CarryParity::default();
    let cpu = path(&[(-0.25, true), (-0.25, false), (0.0, false)]);
    compare(
        &cpu,
        &[-0.25, -0.25, 0.0],
        &[1.0, 0.0, 0.0],
        1.0,
        &mut tally,
    );
    assert!(tally.mismatches.is_empty(), "{:?}", tally.mismatches);
    assert_eq!((tally.compared, tally.scatter), (3, 2));
    assert_eq!(tally.scatter_kept_across_transmission, 1);
    assert_eq!(tally.scatter_dropped, 1);

    for gpu_first in [0.25, 0.0] {
        let mut tally = CarryParity::default();
        compare(
            &path(&[(-0.25, true)]),
            &[gpu_first],
            &[1.0],
            1.0,
            &mut tally,
        );
        assert_eq!(tally.mismatches.len(), 1, "gpu {gpu_first}");
    }

    let mut tally = CarryParity::default();
    compare(
        &path(&[(0.0, true), (0.0, false)]),
        &[0.0, 0.0],
        &[1.0, 1.0],
        1.0,
        &mut tally,
    );
    assert_eq!(tally.mismatches, [] as [String; 0]);
    assert_eq!(tally.diverged, 1);
}

/// A density error on matching arms is a mismatch at
/// its bounce; only another arm (direction, side or eigenmode) is a divergence. Fails when a
/// density difference counts as divergence.
#[test]
fn a_density_error_on_matching_arms_is_a_mismatch() {
    let cpu = path(&[(-0.25, true), (-0.25, true)]);
    let mut control = CarryParity::default();
    compare(&cpu, &[-0.25, -0.25], &[1.0, 1.0], 1.0, &mut control);
    assert_eq!(control.mismatches, [] as [String; 0]);
    assert_eq!((control.compared, control.diverged), (2, 0));

    let mut wrong = CarryParity::default();
    compare(&cpu, &[-0.25, -0.5], &[1.0, 1.0], 1.0, &mut wrong);
    assert_eq!(
        wrong.mismatches,
        ["path 0 bounce 1: cpu carry -0.25, gpu carry -0.5"]
    );
    assert_eq!((wrong.compared, wrong.diverged), (1, 0));

    // Another direction, another side and another eigenmode, each with a different density.
    for (state, direction_x) in [(1.0, -1.0), (0.0, 1.0), (3.0, 1.0)] {
        let mut other = CarryParity::default();
        compare(&cpu, &[-0.5], &[state], direction_x, &mut other);
        assert_eq!(other.mismatches, [] as [String; 0]);
        assert_eq!(
            (other.compared, other.diverged),
            (0, 1),
            "{state} {direction_x}"
        );
    }
}

/// Scales one scatter density of a path whose arms match and requires exactly that mismatch.
fn assert_a_scaled_density_is_reported(cpu: &[PathEvents], mut gpu: GpuCarryLog) {
    let (tuple, bounce) = cpu
        .iter()
        .enumerate()
        .find_map(|(tuple, events)| {
            let mut tally = CarryParity::default();
            compare_path(tuple, events, gpu.path(tuple), &mut tally);
            let bounce = gpu
                .path(tuple)
                .carry
                .iter()
                .position(|&carry| carry < 0.0)?;
            (tally.scatter > 0 && tally.mismatches.is_empty()).then_some((tuple, bounce))
        })
        .expect("a matching path with a scatter carry");
    gpu.scale_carry(tuple, bounce, 1.5);
    let mut tally = CarryParity::default();
    compare_path(tuple, &cpu[tuple], gpu.path(tuple), &mut tally);
    assert_eq!(tally.mismatches.len(), 1, "{tally:?}");
    assert!(
        tally.mismatches[0].starts_with(&format!("path {tuple} bounce {bounce}:")),
        "{tally:?}"
    );
}

/// M14, the scatter and ground carries of an isotropic scattering stone with a frosted girdle:
/// for the same camera rays the megakernel's `pending_light_mis` after every bounce has the CPU's
/// kind (scatter chain, ground lobe, none) and, where the paths agree, its density. The scene
/// must exercise the rules: scatter carries kept across a transmission, scatter carries dropped,
/// and ground carries all occur. The GPU test fails instead of skipping under
/// `PLEOCHROMA_REQUIRE_GPU=1`.
#[test]
fn the_megakernel_light_mis_carry_matches_the_cpu_for_scatter_and_ground() {
    let Some(ctx) =
        context_or_skip("the_megakernel_light_mis_carry_matches_the_cpu_for_scatter_and_ground")
    else {
        return;
    };
    let material = furnace_material().with_scattering(1.2, 0.4);
    let finishes = bruted_girdle_finishes(round_brilliant_planes().len());
    let gpu = gpu_carry_log(&ctx, &material, &finishes).expect("the probe dispatch");
    let cpu = cpu_carry_logs(&material, &finishes);
    let tally = compare_logs(&cpu, &gpu);
    assert!(
        tally.mismatches.is_empty(),
        "{:?}",
        &tally.mismatches[..tally.mismatches.len().min(8)]
    );
    assert!(tally.compared >= 500, "{tally:?}");
    assert!(tally.scatter >= 20, "{tally:?}");
    assert!(tally.ground >= 5, "{tally:?}");
    assert!(tally.scatter_kept_across_transmission >= 3, "{tally:?}");
    assert!(tally.scatter_dropped >= 3, "{tally:?}");
    assert!(tally.diverged * 20 <= cpu.len(), "{tally:?}");
    assert_a_scaled_density_is_reported(&cpu, gpu);
}

/// M14, the anisotropic rule: in a uniaxial scattering stone no scatter chain is carried across a
/// transmission, on either side, and the carry kinds still agree bounce by bounce.
#[test]
fn the_megakernel_light_mis_carry_matches_the_cpu_in_an_anisotropic_stone() {
    let Some(ctx) =
        context_or_skip("the_megakernel_light_mis_carry_matches_the_cpu_in_an_anisotropic_stone")
    else {
        return;
    };
    let material = quartz_material().with_scattering(1.2, 0.4);
    let gpu = gpu_carry_log(&ctx, &material, &[]).expect("the probe dispatch");
    let cpu = cpu_carry_logs(&material, &[]);
    let tally = compare_logs(&cpu, &gpu);
    assert!(
        tally.mismatches.is_empty(),
        "{:?}",
        &tally.mismatches[..tally.mismatches.len().min(8)]
    );
    assert!(tally.compared >= 200, "{tally:?}");
    assert_eq!(tally.scatter_kept_across_transmission, 0, "{tally:?}");
    assert!(tally.diverged * 20 <= cpu.len(), "{tally:?}");
}
