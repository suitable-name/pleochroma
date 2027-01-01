//! The halo draw of a rough surface draws the across-scratches direction only for an
//! anisotropic lobe, in the CPU twin and in both WGSL sites.

const SURFACE_WGSL: &str =
    include_str!("../src/renderer/shaders/transport_bounce/08c_surface.wgsl");
const DISPATCH_RS: &str = include_str!("../src/optics/raytracer/surface/dispatch.rs");

/// Whitespace-free text of `source`, so a reflow does not change a match.
fn squeezed(source: &str) -> String {
    source.split_whitespace().collect()
}

/// Both WGSL sites (`surface_begin`, `surface_finish_event`) compute `has_across` from
/// `surf_anisotropy(..) > 1.0`, call `surf_across_scratches` only inside `if (has_across)` and
/// pass `has_across` to `ground_frame_new`. A site that draws the scratch direction for a round
/// lobe, or passes a constant flag, fails the counts or the shape below.
#[test]
fn the_halo_frame_draws_the_scratch_direction_only_for_an_anisotropic_lobe_in_both_twins() {
    let text = squeezed(SURFACE_WGSL);
    let gate = "lethas_across=surf_anisotropy(";
    let guarded = "if(has_across){across=surf_across_scratches(";
    let framed = "ground_frame_new(n_side,across,has_across)";
    assert_eq!(
        text.matches(gate).count(),
        2,
        "the two halo sites gate on anisotropy"
    );
    assert_eq!(text.matches(">1.0;if(has_across)").count(), 2);
    assert_eq!(
        text.matches(guarded).count(),
        2,
        "the draw sits inside the gate"
    );
    assert_eq!(
        text.matches(framed).count(),
        2,
        "the gate reaches the frame"
    );
}

/// The CPU twin `roughness_event` draws the across direction under the same condition,
/// `anisotropy() > 1.0`, at both of its sites.
#[test]
fn the_cpu_halo_draw_has_the_same_anisotropy_gate_as_the_shader() {
    let text = squeezed(DISPATCH_RS);
    assert_eq!(
        text.matches("(surface.anisotropy()>1.0).then(||across_scratches(")
            .count(),
        2
    );
}
