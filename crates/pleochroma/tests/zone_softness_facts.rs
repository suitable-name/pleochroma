//! Text pins: the zone softness clamp of the CPU kernel and of
//! its WGSL twin, and the module doc of the live-tile GPU backend tests.

const ZONE_KERNEL_WGSL: &str = include_str!("../src/renderer/shaders/zoning/02_zone_kernel.wgsl");
const KERNEL_MACRO_RS: &str = include_str!("../src/optics/zoning/kernels/kernel_macro.rs");
const LIVE_TESTS_RS: &str = include_str!("../src/renderer/gpu_backend/live_tests.rs");

/// The text without whitespace, so a reflow does not change a match.
fn squeezed(source: &str) -> String {
    source.split_whitespace().collect()
}

/// The CPU `smoothstep_weight` and the WGSL `zone_smoothstep_weight` clamp the signed depth
/// to the same kilometre bound before the width product, and the WGSL kernel clamps the table's
/// softness to its validated range. Removing either clamp, or changing one bound on one side,
/// fails.
#[test]
fn the_softness_clamp_is_the_same_in_the_cpu_kernel_and_the_wgsl_twin() {
    let wgsl = squeezed(ZONE_KERNEL_WGSL);
    let cpu = squeezed(KERNEL_MACRO_RS);
    assert!(wgsl.contains("letsdc=clamp(sd,-1.0e6,1.0e6);"));
    assert!(cpu.contains("letsdc=sd.clamp(-1.0e6,1.0e6);"));
    assert!(wgsl.contains("letx=clamp(sdc*inv_width+0.5,0.0,1.0);"));
    assert!(cpu.contains("letx=(scaled+0.5).clamp(0.0,1.0);"));
    assert!(wgsl.contains(
        "letsoftness=clamp(material.zones.header.softness,ZONE_MIN_SOFTNESS,ZONE_MAX_SOFTNESS);"
    ));
}

/// The module doc of the live-tile GPU backend tests states the skip rule, the comparison
/// rules and the tolerance's status as the code has them: the adapter comes from
/// `acquire_or_skip` (which fails under `PLEOCHROMA_REQUIRE_GPU=1`), the tile-total bound is a
/// stated estimate and not a measured budget.
#[test]
fn the_live_tests_module_doc_states_the_skip_and_tolerance_rules() {
    let text = squeezed(LIVE_TESTS_RS);
    for sentence in [
        "theyskipwithareportedskipwhennoadapterispresent(`PLEOCHROMA_REQUIRE_GPU=1`turns",
        "GPU-vs-CPUcomparisonsaretiletotalswithinadeliberatelyloosebound,like`zoned_tests`.",
        "Anestimate,notameasuredbudget:",
    ] {
        assert!(text.contains(sentence), "missing: {sentence}");
    }
    assert!(text.contains("tests::{acquire_or_skip,bits}"));
    assert!(text.contains("constTILE_TOTAL_REL_TOL:f64=0.05;"));
}
