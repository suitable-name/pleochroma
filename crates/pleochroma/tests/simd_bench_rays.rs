//! The ray set and the checksum comparison of the `simd_bench` example.

use glam::Vec3;
use pleochroma_example_support::simd_bench_rays as rays;

/// X and z of the ray directions are drawn independently, so the set is not on one line
/// across the stone (one shared jitter puts every ray on a line in the x-z plane).
#[test]
fn the_fixed_ray_set_covers_a_patch_not_a_line() {
    // With one shared jitter, z = 0.05 + (x + 0.15) * 25 / 30 for every ray (per unit of -y);
    // the largest distance from that line must be far from zero with two draws.
    let mut worst = 0.0f32;
    for s in 0..2_000u32 {
        let dir = rays::sample_ray(s).dir;
        let (x, z) = (dir.x / -dir.y, dir.z / -dir.y);
        let on_line = 0.05 + (x + 0.15) * 25.0 / 30.0;
        worst = worst.max((z - on_line).abs());
    }
    assert!(worst > 0.05, "rays lie on one line: worst offset {worst}");
}

/// A checksum mismatch makes `simd_bench` exit 1; matching checksums and a
/// `--rebaseline` run exit 0.
#[test]
fn a_checksum_mismatch_exits_one_and_a_rebaseline_run_exits_zero() {
    assert_eq!(rays::exit_code_for(false, &[true, true]), 0);
    assert_eq!(rays::exit_code_for(false, &[true, false]), 1);
    assert_eq!(rays::exit_code_for(false, &[false]), 1);
    assert_eq!(rays::exit_code_for(true, &[false, false]), 0);
}

/// The checksum comparison accepts the pinned value and rejects a shifted one, so a
/// numerics change cannot pass as a match.
#[test]
fn a_shifted_tracer_checksum_does_not_match_the_pin() {
    let pin = rays::TRACER_CHECKSUM;
    let tolerance = rays::TRACER_TOLERANCE;
    assert!(rays::checksum_matches(pin, pin, tolerance));
    assert!(!rays::checksum_matches(pin * 1.001, pin, tolerance));
    assert!(!rays::checksum_matches(
        Vec3::new(pin.x, pin.y, pin.z * 0.999),
        pin,
        tolerance
    ));
}

/// The pinned tracer checksum is what the tracer computes. The test traces the ray set
/// of `simd_bench` with the code the example runs and compares it with the example's own pin,
/// so a stale pin fails the plain `cargo test` run (`scripts/run_all_checks.sh`) instead of only
/// the tool.
#[test]
fn the_pinned_tracer_checksum_is_what_the_tracer_computes() {
    let got = rays::tracer_checksum(rays::TRACER_SAMPLES);
    assert!(
        rays::checksum_matches(got, rays::TRACER_CHECKSUM, rays::TRACER_TOLERANCE),
        "tracer checksum Vec3::new({}, {}, {}) against the pin {:?}",
        got.x,
        got.y,
        got.z,
        rays::TRACER_CHECKSUM
    );
}
