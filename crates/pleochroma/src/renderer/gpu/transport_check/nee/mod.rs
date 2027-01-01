//! Next-event estimation (NEE), balance-heuristic MIS, and 1D/2D distribution
//! importance sampling ULP equivalence checks.
//!
//! Compares the GPU implementations against the real CPU functions in
//! `optics::raytracer::scattering` and `renderer::env_map`. Split into one
//! file per case bank: [`balance_heuristic`], [`dist1d`], [`dist2d_sample`],
//! [`dist2d_pdf`], [`hg_scatter`] and [`ground`] (the frosted arm's
//! `nee_contribution_ground`); [`synthetic_test_map`] is
//! the shared 8x4 fixture every distribution/NEE check but the balance heuristic renders
//! against.
//!
//! The distribution and NEE banks run the SHIPPED megakernel functions (`dist1d_find_bucket`,
//! `dist2d_sample`, `dist2d_pdf`, `nee_contribution_hg_scatter`, and through them `intersect_ray`
//! and `hdr_env_sample_bilinear`): `shaders/nee_probe.wgsl` is appended to the generated
//! megakernel source ([`probe_source`]), and every dispatch binds the real `params`, `material`,
//! `planes`, `facet_finishes` and HDR bindings. There is no copy of those functions in the Tier 2
//! unit to drift.

use crate::renderer::{
    buffers::{GpuTransportParams, transport_env_mode},
    env_map::{EnvRotation, EnvironmentMap},
    env_map_gpu::HdrEnvGpuData,
    gpu::compute,
};

mod balance_heuristic;
mod dist1d;
mod dist2d_pdf;
mod dist2d_sample;
mod ground;
mod hg_scatter;

pub use balance_heuristic::{BalanceHeuristicCase, run_balance_heuristic};
pub use dist1d::{Dist1dFindBucketCase, run_dist1d_find_bucket};
pub use dist2d_pdf::{Dist2dPdfCase, run_dist2d_pdf};
pub use dist2d_sample::{
    Dist2dSampleCase, run_dist2d_sample, run_dist2d_sample_zero_height,
    run_dist2d_sample_zero_width,
};
pub use ground::{NeeGroundCase, run_nee_ground};
pub use hg_scatter::{NeeHgScatterCase, run_nee_hg_scatter};

/// The generated megakernel unit the probe kernels are appended to.
const MEGAKERNEL_SRC: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/spectral_transport.generated.wgsl"
));

/// The probe kernels of the distribution and NEE banks; see the file's own header.
const NEE_PROBE_WGSL: &str = include_str!("../../../shaders/nee_probe.wgsl");

/// The megakernel source with the probe kernels appended.
fn probe_source() -> String {
    format!("{MEGAKERNEL_SRC}\n{NEE_PROBE_WGSL}")
}

/// The `params` uniform of a probe dispatch: the megakernel's defaults (exposure 1, no tools) and
/// the HDR map's yaw `rotation`, which `hdr_rot()` reads.
const fn probe_params(rotation: EnvRotation) -> GpuTransportParams {
    // HDR mode: `nee_contribution_ground` branches on `params.env_mode`; the other probes do not.
    GpuTransportParams::new(
        0,
        1,
        0,
        transport_env_mode::HDR_MAP,
        0.0,
        crate::renderer::buffers::StudioLight::NONE,
        [1.0; 3],
    )
    .with_hdr_rotation(rotation)
}

/// Uploads `params` as the uniform buffer of binding 1.
fn upload_probe_params(device: &wgpu::Device, params: &GpuTransportParams) -> wgpu::Buffer {
    compute::upload(
        device,
        "nee probe params",
        std::slice::from_ref(params),
        wgpu::BufferUsages::UNIFORM,
    )
}

/// The HDR map's five megakernel bindings: `hdr_texels` 10, `hdr_env_dims` 11, `dist_func` 12,
/// `dist_cdf` 13 and `dist_dims` 14.
const fn hdr_bindings(data: &HdrEnvGpuData) -> [(u32, &wgpu::Buffer); 5] {
    [
        (10, &data.texels),
        (11, &data.dims),
        (12, &data.dist_func),
        (13, &data.dist_cdf),
        (14, &data.dist_dims),
    ]
}

/// A small, deterministic 8x4 synthetic environment map shared by every
/// distribution/NEE check below except the balance heuristic (which needs no
/// environment at all).
fn synthetic_test_map() -> EnvironmentMap {
    let width = 8;
    let height = 4;
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let r = (((x * 3 + y * 5) % 7) as f32).mul_add(0.4, 0.1);
            let g = (((x * 2 + y * 3) % 5) as f32).mul_add(0.3, 0.1);
            let b = (((x * 5 + y * 2) % 6) as f32).mul_add(0.5, 0.1);
            pixels.push([r, g, b]);
        }
    }
    EnvironmentMap::from_rgb(width, height, pixels).expect("valid synthetic env map")
}

/// Pins the one remaining `tf_*` twin of this module to its production function.
///
/// The ground-albedo bank runs `tf_ground_albedo` of
/// `shaders/transport_functions/11_surface.wgsl`, which reads its own test binding. It has the
/// statements of its production function (`transport_bounce/08c_surface.wgsl`) after the binding
/// and function names are renamed, and this test holds the two texts together: an edit of one
/// without the other fails here instead of passing every bank. The distribution and NEE banks
/// have no twin: they call the production functions (see the module doc).
#[cfg(test)]
mod twin_text_tests {
    const SURFACE_PRODUCTION: &str =
        include_str!("../../../shaders/transport_bounce/08c_surface.wgsl");
    const SURFACE_TWINS: &str =
        include_str!("../../../shaders/transport_functions/11_surface.wgsl");

    /// Splits WGSL into identifier-or-number tokens and single punctuation characters, dropping
    /// `//` comments and whitespace.
    fn tokens(source: &str) -> Vec<String> {
        let mut out = Vec::new();
        for line in source.lines() {
            let code = line.split("//").next().unwrap_or("");
            let mut word = String::new();
            for ch in code.chars() {
                if ch.is_ascii_alphanumeric() || ch == '_' {
                    word.push(ch);
                } else {
                    if !word.is_empty() {
                        out.push(std::mem::take(&mut word));
                    }
                    if !ch.is_whitespace() {
                        out.push(ch.to_string());
                    }
                }
            }
            if !word.is_empty() {
                out.push(word);
            }
        }
        out
    }

    /// The tokens of the body of `fn name(`: from its opening brace to the matching one.
    fn body_tokens(source: &str, name: &str) -> Vec<String> {
        let header = format!("fn {name}(");
        let start = source
            .find(&header)
            .unwrap_or_else(|| panic!("{name} is not defined in the unit"));
        let all = tokens(&source[start..]);
        let open = all
            .iter()
            .position(|t| t == "{")
            .unwrap_or_else(|| panic!("{name} has no body"));
        let mut depth = 0usize;
        for (i, token) in all.iter().enumerate().skip(open) {
            match token.as_str() {
                "{" => depth += 1,
                "}" => {
                    depth -= 1;
                    if depth == 0 {
                        return all[open..=i].to_vec();
                    }
                }
                _ => {}
            }
        }
        panic!("{name} has an unbalanced body");
    }

    /// The renames from the twin's identifiers to the production names.
    const RENAMES: &[(&str, &str)] = &[("surf_ground_table", "dist_func")];

    /// Applies the token renames of a twin.
    fn normalised(tokens: &[String]) -> Vec<String> {
        tokens
            .iter()
            .map(|token| {
                RENAMES
                    .iter()
                    .find(|(from, _)| *from == token.as_str())
                    .map_or_else(|| token.clone(), |(_, to)| (*to).to_owned())
            })
            .collect()
    }

    /// The one `tf_*` twin left (`tf_ground_albedo`) has the statements of the
    /// shipped `ground_albedo`, so an edit of one without the other fails here.
    #[test]
    fn the_twin_holds_the_production_statements() {
        let production_body = body_tokens(SURFACE_PRODUCTION, "ground_albedo");
        let twin_body = normalised(&body_tokens(SURFACE_TWINS, "tf_ground_albedo"));
        assert_eq!(
            production_body, twin_body,
            "tf_ground_albedo no longer has the statements of ground_albedo"
        );
    }
}
