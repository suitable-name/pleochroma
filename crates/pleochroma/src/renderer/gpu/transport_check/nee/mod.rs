//! Next-event estimation (NEE), balance-heuristic MIS, and 1D/2D distribution
//! importance sampling ULP equivalence checks.
//!
//! Compares `transport_functions.wgsl`'s GPU implementations against the real CPU
//! functions in `optics::raytracer::scattering` and `renderer::env_map`. Split into one
//! file per case bank: [`balance_heuristic`], [`dist1d`], [`dist2d_sample`],
//! [`dist2d_pdf`], and [`hg_scatter`]; [`synthetic_test_map`] is
//! the shared 8x4 fixture every distribution/NEE check but the balance heuristic renders
//! against.

use crate::renderer::env_map::EnvironmentMap;

mod balance_heuristic;
mod dist1d;
mod dist2d_pdf;
mod dist2d_sample;
mod hg_scatter;

pub use balance_heuristic::{BalanceHeuristicCase, run_balance_heuristic};
pub use dist1d::{Dist1dFindBucketCase, run_dist1d_find_bucket};
pub use dist2d_pdf::{Dist2dPdfCase, run_dist2d_pdf};
pub use dist2d_sample::{Dist2dSampleCase, run_dist2d_sample};
pub use hg_scatter::{NeeHgScatterCase, run_nee_hg_scatter};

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

/// Pins each `tf_*` twin to its production function.
///
/// The distribution checks run the `tf_*` functions of
/// `shaders/transport_functions/07_env_distribution_sampling.wgsl`, `08_nee_and_intersect.wgsl`
/// and `11_surface.wgsl`, which read their own test bindings. Each has the statements of its
/// production function (`transport_bounce/06_nee_sampling.wgsl`, `04_studio_and_hdr_environment.wgsl`
/// and `08c_surface.wgsl`) after the binding and function names are renamed, and this test holds
/// the two texts together: an edit of one without the other fails here instead of passing every
/// bank.
///
/// `tf_nee_contribution_hg_scatter` cannot take the production shape: the production function
/// reads `rc` (anisotropic shadow alphas), the oriented medium, the concave-stone exit walk
/// (`hg_walk_exits`), the abraded edge band and the scene `material`, none of which the Tier 2
/// unit has. Its shared statements are pinned (the draws, the exit Fresnel block, the phase and
/// MIS weight, the refracted direction and its map lookup). What stays unpinned: its signature
/// (pointer arguments, explicit `sigma_s`, `absorption_path_scale` and `frosted_exit`), the exit
/// facet test, the transmittance loop and the deposit.
#[cfg(test)]
mod twin_text_tests {
    const PRODUCTION: &str = include_str!("../../../shaders/transport_bounce/06_nee_sampling.wgsl");
    const HDR_PRODUCTION: &str =
        include_str!("../../../shaders/transport_bounce/04_studio_and_hdr_environment.wgsl");
    const SURFACE_PRODUCTION: &str =
        include_str!("../../../shaders/transport_bounce/08c_surface.wgsl");
    const TWINS: &str =
        include_str!("../../../shaders/transport_functions/07_env_distribution_sampling.wgsl");
    const NEE_TWINS: &str =
        include_str!("../../../shaders/transport_functions/08_nee_and_intersect.wgsl");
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

    /// The renames from a twin's identifiers to the production names, applied to every pair.
    /// `rot` is the twin's parameter for what the production functions read through `hdr_rot()`.
    const RENAMES: &[(&str, &str)] = &[
        ("dist_test_cdf", "dist_cdf"),
        ("dist_test_func", "dist_func"),
        ("dist_test_dims", "dist_dims"),
        ("dist_test_hdr_dims", "hdr_env_dims"),
        ("dist_test_hdr_texels", "hdr_texels"),
        ("surf_ground_table", "dist_func"),
        ("tf_dist1d_find_bucket", "dist1d_find_bucket"),
        ("tf_dist1d_bucket_pdf", "dist1d_bucket_pdf"),
        ("tf_dist1d_sample_continuous", "dist1d_sample_continuous"),
        ("tf_dist1d_pdf", "dist1d_pdf"),
        ("tf_dist2d_sample", "dist2d_sample"),
        ("tf_dist2d_pdf_uv", "dist2d_pdf_uv"),
        ("tf_hdr_texel", "hdr_texel"),
        ("tf_hdr_env_sample_bilinear", "hdr_env_sample_bilinear"),
        ("tf_intersect_ray", "intersect_ray"),
        ("rot", "hdr_rot ( )"),
        ("TF_HDR_IDENTITY_ROT", "hdr_rot ( )"),
    ];

    /// Applies the token renames of a twin (`to` holds the replacement tokens, separated by
    /// spaces).
    fn normalised(tokens: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::with_capacity(tokens.len());
        for token in tokens {
            match RENAMES.iter().find(|(from, _)| *from == token.as_str()) {
                Some((_, to)) => out.extend(to.split_whitespace().map(str::to_owned)),
                None => out.push(token.clone()),
            }
        }
        out
    }

    /// The pairs held statement for statement: (production unit, production function, twin unit,
    /// twin function).
    const PAIRS: [(&str, &str, &str, &str); 10] = [
        (
            PRODUCTION,
            "dist1d_find_bucket",
            TWINS,
            "tf_dist1d_find_bucket",
        ),
        (
            PRODUCTION,
            "dist1d_bucket_pdf",
            TWINS,
            "tf_dist1d_bucket_pdf",
        ),
        (
            PRODUCTION,
            "dist1d_sample_continuous",
            TWINS,
            "tf_dist1d_sample_continuous",
        ),
        (PRODUCTION, "dist1d_pdf", TWINS, "tf_dist1d_pdf"),
        (PRODUCTION, "dist2d_sample", TWINS, "tf_dist2d_sample"),
        (PRODUCTION, "dist2d_pdf_uv", TWINS, "tf_dist2d_pdf_uv"),
        (PRODUCTION, "dist2d_pdf", TWINS, "tf_dist2d_pdf"),
        (HDR_PRODUCTION, "hdr_texel", TWINS, "tf_hdr_texel"),
        (
            HDR_PRODUCTION,
            "hdr_env_sample_bilinear",
            TWINS,
            "tf_hdr_env_sample_bilinear",
        ),
        (
            SURFACE_PRODUCTION,
            "ground_albedo",
            SURFACE_TWINS,
            "tf_ground_albedo",
        ),
    ];

    #[test]
    fn the_twins_hold_the_production_statements() {
        for (production_unit, production, twin_unit, twin) in PAIRS {
            let production_body = body_tokens(production_unit, production);
            let twin_body = normalised(&body_tokens(twin_unit, twin));
            assert_eq!(
                production_body, twin_body,
                "{twin} no longer has the statements of {production}"
            );
        }
    }

    /// The statements `tf_nee_contribution_hg_scatter` shares with `nee_contribution_hg_scatter`,
    /// as space-joined tokens that both bodies contain.
    const HG_SHARED_STATEMENTS: [&str; 13] = [
        "let u0 = f32(hash_u32(rng_seed ^ hash_u32(bounce ^ NEE_ENV_DIR_U_STREAM))) / 4294967295.0;",
        "let u1 = f32(hash_u32(rng_seed ^ hash_u32(bounce ^ NEE_ENV_DIR_V_STREAM))) / 4294967295.0;",
        "let sample = dist2d_sample(u0, u1",
        "let probe_origin = scatter_point + sample.dir * HG_SHADOW_PROBE_OFFSET;",
        "let sin2_t = min(n_inside_hero * n_inside_hero * fma(-cos_i, cos_i, 1.0), 1.0);",
        "cos_t = sqrt(max(1.0 - sin2_t, 0.0));",
        "r_s = fma(n_inside_hero, cos_i, -cos_t) / fma(n_inside_hero, cos_i, cos_t);",
        "r_p = fma(n_inside_hero, -cos_t, cos_i) / fma(n_inside_hero, cos_t, cos_i);",
        "let r_unpol = clamp(0.5 * fma(r_p, r_p, r_s * r_s), 0.0, 1.0);",
        "t_unpol = 1.0 - r_unpol;",
        "let phase_cos = dot(sample.dir, scatter_dir_in);",
        "let refracted_dir = normalize_or_zero(n_inside_hero * sample.dir - fma(n_inside_hero, cos_i, -cos_t) *",
        "let refracted_uv = hdr_direction_to_uv(hdr_world_to_map(refracted_dir, hdr_rot()));",
    ];

    #[test]
    fn the_hg_scatter_twin_holds_the_shared_statements() {
        let joined = |tokens: &[String]| tokens.join(" ");
        let production = joined(&body_tokens(PRODUCTION, "nee_contribution_hg_scatter"));
        let twin = joined(&normalised(&body_tokens(
            NEE_TWINS,
            "tf_nee_contribution_hg_scatter",
        )));
        for statement in HG_SHARED_STATEMENTS {
            let wanted = joined(&tokens(statement));
            assert!(
                production.contains(&wanted),
                "production lacks `{statement}`"
            );
            assert!(twin.contains(&wanted), "the twin lacks `{statement}`");
        }
    }
}
