//! The tests that read the golden files. The figures come from the platform math library, so
//! they are read on x86_64 Linux with glibc only.

use super::{Fixture, check_golden};

#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu", target_arch = "x86_64")),
    ignore = "pinned on x86_64 Linux with glibc: scripts/run_pins.sh"
)]
fn golden_pentalume() {
    check_golden(Fixture::Pentalume);
}

#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu", target_arch = "x86_64")),
    ignore = "pinned on x86_64 Linux with glibc: scripts/run_pins.sh"
)]
fn golden_round_brilliant() {
    check_golden(Fixture::RoundBrilliant);
}

#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu", target_arch = "x86_64")),
    ignore = "pinned on x86_64 Linux with glibc: scripts/run_pins.sh"
)]
fn golden_step_cut_emerald() {
    check_golden(Fixture::StepEmerald);
}

#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu", target_arch = "x86_64")),
    ignore = "pinned on x86_64 Linux with glibc: scripts/run_pins.sh"
)]
fn golden_step_cut_sapphire() {
    check_golden(Fixture::StepSapphire);
}

#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu", target_arch = "x86_64")),
    ignore = "pinned on x86_64 Linux with glibc: scripts/run_pins.sh"
)]
fn golden_floating_tier() {
    check_golden(Fixture::FloatingTier);
}

#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu", target_arch = "x86_64")),
    ignore = "pinned on x86_64 Linux with glibc: scripts/run_pins.sh"
)]
fn golden_floating_tier_steps() {
    check_golden(Fixture::FloatingTierSteps);
}
