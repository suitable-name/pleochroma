//! What tests that need a graphics card ask first.

/// Whether `PLEOCHROMA_REQUIRE_GPU=1` asks for a graphics card.
pub(in crate::bridge) fn gpu_required() -> bool {
    std::env::var("PLEOCHROMA_REQUIRE_GPU").is_ok_and(|value| value == "1")
}

/// Whether a graphics-card test has an adapter. Without one the skip is reported, and with
/// `PLEOCHROMA_REQUIRE_GPU=1` the test fails.
#[cfg(feature = "gpu")]
pub(in crate::bridge) fn adapter_or_skip(
    gpu: &pleochroma::renderer::gpu_backend::GpuBackend,
) -> bool {
    if gpu.adapter_label().is_some() {
        return true;
    }
    assert!(
        !gpu_required(),
        "PLEOCHROMA_REQUIRE_GPU=1 but there is no GPU adapter"
    );
    // The runner names the thread after the test.
    pleochroma_cut_test_support::skip::report(
        std::thread::current().name().unwrap_or("a GPU test"),
        "no GPU adapter",
    );
    false
}

#[cfg(test)]
mod tests {
    /// Fails when a second place reads the switch by itself.
    #[test]
    fn only_one_place_reads_the_gpu_switch() {
        let read = concat!("env::var(\"PLEOCHROMA_REQUIRE", "_GPU\")");
        let readers: Vec<String> = pleochroma_cut_test_support::app_source::sources("src", "rs")
            .iter()
            .filter(|source| source.code_and_strings().contains(read))
            .map(|source| source.path().to_owned())
            .collect();
        assert_eq!(readers, ["src/bridge/gpu_test_support.rs"]);
    }
}
