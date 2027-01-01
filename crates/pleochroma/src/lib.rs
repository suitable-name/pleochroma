//! `pleochroma` is a physically-based spectral gemstone renderer.
//!
//! Turns GemCAD-style cutting instructions (facet angles and index positions)
//! into rendered output: spectral analytical / Monte-Carlo raytracing through
//! faceted gemstone geometry, plus brilliance / fire / scintillation metrics.
//!
//! No UI toolkit or data-source dependency: callers supply plain
//! [`FacetSpec`] rows (or hand-built [`geometry::GpuFacetPlane`] sets) and a
//! [`optics::materials::GemMaterial`], and get back pixels and/or metrics.

// `wgpu`'s type nesting can overflow the default recursion limit when proving
// `Send` for a closure that carries wgpu handles onto a thread.
// 256 clears current nesting with headroom; raise only if a future `wgpu`
// upgrade nests deeper.
#![recursion_limit = "256"]
#![cfg_attr(
    target_os = "android",
    expect(
        clippy::missing_const_for_thread_local,
        reason = "clippy false alarm on Android: the thread-local initializers are const already; the desktop steps check this lint"
    )
)]

/// Saturating float-to-integer casts for the places that may not use `as` (see the module).
#[doc(hidden)]
pub mod cast;
/// Splitting a calculation over helper threads that the system may refuse (see the module).
#[doc(hidden)]
pub mod share_out;
/// color science: CIE 1931 color matching, gamut mapping, tone mapping, and the
/// brilliance/fire/scintillation optical metrics.
pub mod color;
/// Render diagnostics shared by the apps: the tracer target, the engine and preparation-step
/// names, and the preparation progress.
pub mod diag;
/// The 64-bit FNV-1a constants shared by the crate's stable fingerprints.
pub(crate) mod fnv;
/// Faceted gemstone solid geometry: the plane-arrangement B-rep, standard cut
/// tables, girdle classification, and the meet-point solver.
pub mod geometry;
pub mod observation;
/// Physically-based optics: materials, dispersion, birefringence, polarization, and
/// the spectral raytracer itself.
pub mod optics;
/// Pure render-setup helpers shared by every renderer built on this crate.
///
/// Material resolution and overrides, the backdrop mapping, plane-set identity,
/// girdle-width measurement, ICC/PNG export encoding, and the samples-slider exponent
/// mapping -- see this module's own doc comment.
pub mod render_setup;
/// CPU and (behind the `gpu` feature) GPU rendering backends, buffer encoding,
/// denoising, and tone mapping.
pub mod renderer;
/// SIMD-accelerated plane-arena intersection kernels shared by the CPU raytracer.
pub mod simd;

pub use geometry::cuts::FacetSpec;

/// Build identity used by `pleochroma-net`'s handshake: 16 lowercase hex chars, the
/// 64-bit FNV-1a hash of this crate's version string.
///
/// Keyed on the version so a worker and a viewer built from the same release pair
/// across platforms and checkouts. The physics-parity guarantee this handshake
/// exists for (two implementations summed together render a plausible wrong image)
/// therefore depends on the release rule: bump the version whenever anything under
/// `src/` that affects a traced sample changes. Compare [`SOURCE_HASH`] when in doubt.
pub const BUILD_ID: &str = env!("PLEOCHROMA_BUILD_ID");

/// This crate's version, as the handshake identity is derived from it.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Deterministic content hash of the files this crate's build reads.
///
/// Covers every module file of the library and of `build.rs`, every file a literal
/// `include_str!` or `include_bytes!` names (the `data/` tables) and the shader sources
/// `build.rs` reads; 16 lowercase hex chars, the same on every OS, toolchain, machine, line
/// ending and `.git` state for the same source. The hash also includes the immutable
/// lock identity of the selected glam package when available. Check
/// [`NUMERICAL_DEPENDENCY_VERIFIED`] before using this hash as evidence of numerical identity.
/// Unread files and manifest text itself do not enter the hash. It reveals a physics-affecting
/// edit that didn't bump [`VERSION`] (which
/// [`BUILD_ID`] is keyed on, and [`BUILD_ID`] disagreeing is always a hard handshake
/// refusal). `pleochroma_net::handshake` sends this value in the `HELLO`/`WELCOME`, but
/// `verify_compatible` compares only the protocol version and [`BUILD_ID`]: a
/// `SOURCE_HASH` mismatch does not refuse the connection, so the value is
/// diagnostic only. See that module's own doc comment.
pub const SOURCE_HASH: &str = env!("PLEOCHROMA_SOURCE_HASH");

include!(concat!(env!("OUT_DIR"), "/shader_identity.rs"));

#[cfg(test)]
mod shader_fixtures;

/// Whether the source hash includes the immutable lock identity of the selected glam package.
///
/// Consumers qualifying numerical evidence must require this status before comparing source hashes.
/// A lock entry for a local path has a version but carries no checksum or Git revision.
pub const NUMERICAL_DEPENDENCY_VERIFIED: bool =
    env!("PLEOCHROMA_NUMERICAL_DEPENDENCY_VERIFIED").as_bytes()[0] == b'1';

#[cfg(test)]
fn verifies_simd_glam_pin(verified: bool, version: &str, requirement: &str) -> bool {
    verified && version == "0.34.1" && requirement == "=0.34.1"
}

#[cfg(test)]
#[test]
fn the_build_verifies_the_glam_version_used_by_the_simd_twins() {
    let verified = NUMERICAL_DEPENDENCY_VERIFIED;
    let version = env!("PLEOCHROMA_GLAM_VERSION");
    let requirement = env!("PLEOCHROMA_GLAM_REQUIREMENT");
    assert!(
        verifies_simd_glam_pin(verified, version, requirement),
        "the SIMD twins require verified glam =0.34.1, got {requirement:?} resolving to \
         {version:?} (verified: {verified})"
    );
}

#[cfg(test)]
#[test]
fn the_simd_glam_pin_requires_verified_exact_evidence() {
    assert!(verifies_simd_glam_pin(true, "0.34.1", "=0.34.1"));
    assert!(!verifies_simd_glam_pin(false, "0.34.1", "=0.34.1"));
    assert!(!verifies_simd_glam_pin(true, "0.34.1", "0.34"));
    assert!(!verifies_simd_glam_pin(true, "0.34.2", "=0.34.1"));
}
