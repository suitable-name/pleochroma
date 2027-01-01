//! The arithmetic table: one row per production file under `src` that holds a `mul_add(` call
//! (`Fused`, with the exact number of sites) or is kept plain on purpose (`Plain`), sorted by
//! path. `fused_inventory.rs` checks it against the source text.
//!
//! The reasons, in one sentence per kind:
//!
//! - a GPU twin: the WGSL function computes `fma` at the same place, so the CPU site stays
//!   fused and the bits agree;
//! - a SIMD or glam mirror: the batch kernel is bit-identical to the scalar sequence;
//! - no twin, fused for accuracy: `mul_add` is correctly rounded on every target and never
//!   less accurate than `a * b + c`;
//! - plain files: `mul_add` is a library call on the scalar release tier and on wasm32, and
//!   these files have no GPU twin whose bits they would have to match, so they write
//!   `a * b + c`;
//! - `unclassified: name the twin`: the site has no written reason and no twin found by
//!   name yet; the owner of `src/optics` states it.

/// What a production file does with `mul_add`.
pub enum Rule {
    /// `sites` fused calls, kept because of `why`.
    Fused { sites: usize, why: &'static str },
    /// No fused call, because of `why`.
    Plain { why: &'static str },
}

/// A row for a file with `sites` fused calls, kept because of `why`.
const fn fused(sites: usize, why: &'static str) -> Rule {
    Rule::Fused { sites, why }
}

/// A row for a file without a fused call, because of `why`.
const fn plain(why: &'static str) -> Rule {
    Rule::Plain { why }
}

const UNCLASSIFIED: &str = "unclassified: name the twin";
const NO_TWIN: &str = "no GPU twin: plain, so every target gives the same bits";
const METRIC_TEST_ONLY: &str = "no GPU twin; the fused sites of the file are in its test code";

/// `(path under the crate, rule)`, sorted by path.
pub const ARITHMETIC_RULES: &[(&str, Rule)] = &[
    ("src/color/body_color.rs", plain(NO_TWIN)),
    (
        "src/color/cie1931.rs",
        plain("plain-f32 transcription of the WGSL lookup; the fused sites are test-only"),
    ),
    (
        "src/color/gamut.rs",
        fused(6, "tone-map twin pinned in src/color/fma_twin_tests.rs"),
    ),
    (
        "src/color/led.rs",
        fused(
            2,
            "correctly rounded on every target; a plain rewrite would move bits",
        ),
    ),
    ("src/color/metrics/attribution.rs", plain(NO_TWIN)),
    ("src/color/metrics/frosted.rs", plain(METRIC_TEST_ONLY)),
    ("src/color/metrics/pattern.rs", fused(1, UNCLASSIFIED)),
    (
        "src/color/metrics/zone_path.rs",
        fused(
            2,
            "no GPU twin: the zoned-tone metric accumulates path shares and the weighted transmittance host-side, fused for accuracy",
        ),
    ),
    ("src/color/principal_axes.rs", plain(NO_TWIN)),
    (
        "src/color/space.rs",
        fused(
            9,
            "correctly rounded on every target; tone-map twins pinned in fma_twin_tests.rs",
        ),
    ),
    (
        "src/geometry/brep.rs",
        fused(
            1,
            "mirrors glam: the batch kernels are bit-identical to this scalar glam sequence (brep.rs header)",
        ),
    ),
    (
        "src/geometry/cuts/database_angles.rs",
        fused(
            3,
            "one rounding per statement keeps the cut angles the same on every target",
        ),
    ),
    (
        "src/geometry/cuts/emerald.rs",
        fused(
            3,
            "one rounding per statement keeps the band offsets the same on every target",
        ),
    ),
    (
        "src/geometry/meet_solver/solve/pipeline.rs",
        fused(11, UNCLASSIFIED),
    ),
    (
        "src/geometry/predicates.rs",
        fused(
            5,
            "axial intersection predicates retain the residual of each compensated product",
        ),
    ),
    (
        "src/geometry/stone_metrics/caliper.rs",
        fused(
            5,
            "no twin found: the edge length is built as sqrt(fma(ez, ez, ex*ex)) (comment at caliper.rs line 41)",
        ),
    ),
    (
        "src/geometry/stone_metrics/concave/tessellation.rs",
        fused(
            2,
            "no twin: the plane offset is apothem * k.mul_add(-z0, r0), fused inner term rounded once (comments at lines 346 and 500)",
        ),
    ),
    (
        "src/geometry/tool.rs",
        fused(
            1,
            "no GPU twin: the f64 cutter-chord bound is fused for accuracy of the near-boundary test",
        ),
    ),
    (
        "src/geometry/tool/interval.rs",
        fused(
            14,
            "local ray coordinates and compensated discriminants retain small cutter chords",
        ),
    ),
    (
        "src/geometry/tool/piece.rs",
        plain("the retained fused piece-distance reference is test-only"),
    ),
    (
        "src/geometry/tool/prepared.rs",
        fused(
            1,
            "GPU twin transport_physics/10_concave_tools.wgsl fn ct_reach: the same one fused product, the rest plain",
        ),
    ),
    (
        "src/geometry/tool/profile.rs",
        fused(
            1,
            "evaluates the supporting side distance in one rounding near a cutter boundary",
        ),
    ),
    (
        "src/optics/birefringence/absorption_tensor.rs",
        fused(1, UNCLASSIFIED),
    ),
    (
        "src/optics/birefringence/biaxial.rs",
        fused(
            10,
            "GPU twin transport_physics/02_biaxial_eigenmodes.wgsl: every CPU site is an `fma` there (radius, lin/disc, projection terms, resolve_entry_mode); the cross products and the other sums round separately in both",
        ),
    ),
    (
        "src/optics/birefringence/helpers.rs",
        fused(
            2,
            "dot_fma keeps bit parity with the GPU twin 02_biaxial_eigenmodes.wgsl dot_fma (the cross products are plain in both)",
        ),
    ),
    (
        "src/optics/birefringence/uniaxial.rs",
        fused(
            3,
            "the WGSL twin mirrors this expression (comments in uniaxial.rs); GPU twin transport_physics/01_prelude_polarization.wgsl",
        ),
    ),
    (
        "src/optics/chromophore/catalogue.rs",
        fused(
            2,
            "no GPU twin: the mixture of member refractive index and specific gravity is host-side, fused for accuracy",
        ),
    ),
    (
        "src/optics/chromophore/catalogue/chromophore.rs",
        fused(1, UNCLASSIFIED),
    ),
    (
        "src/optics/chromophore/fermi/check.rs",
        fused(1, UNCLASSIFIED),
    ),
    (
        "src/optics/chromophore/fermi/mod.rs",
        fused(2, UNCLASSIFIED),
    ),
    (
        "src/optics/chromophore/fermi/solve.rs",
        fused(
            6,
            "no GPU twin: the f64 Fermi-level charge-balance solver is host-only, fused for accuracy",
        ),
    ),
    (
        "src/optics/chromophore/fluorescence.rs",
        fused(
            2,
            "2.0 * x is exact in binary floating point, so the fused form rounds identically (comment at the site); no twin",
        ),
    ),
    (
        "src/optics/chromophore/resolve/bands.rs",
        fused(1, UNCLASSIFIED),
    ),
    ("src/optics/dispersion.rs", fused(2, UNCLASSIFIED)),
    (
        "src/optics/dispersion/bounds.rs",
        fused(
            2,
            "no GPU twin: the f64 Horner evaluation of the Cauchy index bounds is fused for accuracy",
        ),
    ),
    (
        "src/optics/fluorescence.rs",
        fused(
            4,
            "no GPU twin: the emitter tables and the camera-wavelength sampling are host-only, fused for accuracy",
        ),
    ),
    (
        "src/optics/fluorescence/excitation.rs",
        fused(
            1,
            "no GPU twin: the f64 excitation wavelength shift is host-only, fused for accuracy",
        ),
    ),
    (
        "src/optics/fresnel.rs",
        fused(
            7,
            "the shared unpolarized power average combines the channel squares in one rounding",
        ),
    ),
    ("src/optics/inclusions/bragg.rs", fused(2, UNCLASSIFIED)),
    ("src/optics/inclusions/platelet.rs", fused(1, UNCLASSIFIED)),
    ("src/optics/polarization.rs", fused(2, UNCLASSIFIED)),
    (
        "src/optics/raytracer/color.rs",
        fused(
            15,
            "GPU twin spectral_transport.wgsl matches within a ULP budget (fma and division); count read from the text being edited, lead re-counts",
        ),
    ),
    (
        "src/optics/raytracer/environment/rig.rs",
        fused(
            15,
            "GPU twins environment.wgsl, whitted/20_studio.wgsl, transport_physics/09_lighting_presets.wgsl compute the same fma sequence (smoothstep, sky, walls, rig terms, daylight_sun_effective_mis fma(light_weight, sun, rest))",
        ),
    ),
    (
        "src/optics/raytracer/environment/spectral.rs",
        fused(
            3,
            "GPU twin environment.wgsl and transport_bounce/03_rng_and_spectral_tables.wgsl compute fma(frac, v1 - v0, v0) here",
        ),
    ),
    (
        "src/optics/raytracer/environment/tray.rs",
        fused(2, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/environment/tray_plane.rs",
        fused(
            1,
            "bit for bit the Stone Shadow plane_y (sphere_radius.mul_add(-1e-5, lo.y)), comment at the site",
        ),
    ),
    (
        "src/optics/raytracer/environment/tray_shadow/build.rs",
        fused(1, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/environment/tray_shadow/lights.rs",
        fused(
            2,
            "the light-table accumulation rounds once; the inverse CDF ends at exactly one",
        ),
    ),
    ("src/optics/raytracer/intersect.rs", fused(1, UNCLASSIFIED)),
    (
        "src/optics/raytracer/refraction/boundary.rs",
        fused(
            1,
            "GPU twin transport_physics/07e_crystal_boundary.wgsl fma(v.x, v.x, -v.y * v.y) (the double-angle cosine of the azimuth)",
        ),
    ),
    (
        "src/optics/raytracer/refraction/boundary_roots.rs",
        fused(
            15,
            "GPU twin transport_physics/07b_crystal_roots.wgsl fma sites (crystal_roots, quartic value, cubic p/q/disc, factor, deflate); the cubic's trigonometric roots and the factor's r terms round separately in both",
        ),
    ),
    (
        "src/optics/raytracer/refraction/dispatch.rs",
        fused(
            1,
            "the remaining local polarized weight uses one rounding; power uses shared Fresnel",
        ),
    ),
    (
        "src/optics/raytracer/refraction/exit_split.rs",
        fused(
            3,
            "the exit split matches WGSL's fused updates; unpolarized power uses shared Fresnel",
        ),
    ),
    (
        "src/optics/raytracer/refraction/geometry.rs",
        fused(
            2,
            "GPU twin transport_bounce/08a_index_setup.wgsl fn bounce_index_setup computes fma here; snell_sin2_t is the one fused sin2_t for every CPU site (theta_c guess, hero, per channel)",
        ),
    ),
    (
        "src/optics/raytracer/refraction/reflect_refract.rs",
        fused(5, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/refraction/tir.rs",
        fused(2, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/refraction/uniaxial_entry.rs",
        fused(
            3,
            "GPU twin transport_bounce/07_camera_and_mode_selection.wgsl computes fma in the entry eigenmode selection (the closed-form entry oracle is test-only now)",
        ),
    ),
    (
        "src/optics/raytracer/sampling.rs",
        fused(
            1,
            "feeds true FMA, matching the WGSL fma() port in spectral_transport.wgsl and rng_equivalence.wgsl (comment at the site)",
        ),
    ),
    (
        "src/optics/raytracer/scattering/delta_tracking.rs",
        fused(1, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/scattering/hg.rs",
        fused(
            7,
            "GPU twin transport_physics/04_scattering.wgsl computes fma here (line-for-line WGSL translation)",
        ),
    ),
    (
        "src/optics/raytracer/scattering/hg_nee.rs",
        fused(
            6,
            "GPU twin transport_bounce/06_nee_sampling.wgsl computes fma in the shadow transmit (sin2_t, r_s, r_p, direction); the radiance accumulation rounds separately in both",
        ),
    ),
    (
        "src/optics/raytracer/surface/compensation.rs",
        fused(1, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/surface/dispatch.rs",
        fused(1, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/surface/edge.rs",
        fused(1, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/surface/facet_surface.rs",
        fused(1, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/surface/ggx.rs",
        fused(
            5,
            "GPU twin transport_physics/13_surface_ggx.wgsl is written against these expressions (comment at ggx.rs line 10)",
        ),
    ),
    (
        "src/optics/raytracer/surface/ground.rs",
        fused(2, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/surface/micro.rs",
        fused(8, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/surface/sweep.rs",
        fused(1, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/surface/tis.rs",
        fused(2, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/transport/bounce.rs",
        fused(1, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/transport/inner/bounce_body/interior.rs",
        fused(1, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/transport/mod.rs",
        fused(
            2,
            "GPU twin fma(hero_rand, SPECTRUM_SPAN, SPECTRUM_MIN) in rng_equivalence.wgsl and transport_bounce/09_finalize_and_ray_gen.wgsl",
        ),
    ),
    (
        "src/optics/raytracer/uniaxial_fresnel/complex.rs",
        fused(
            4,
            "GPU twin transport_physics/06_uniaxial_fullwave_complex.wgsl fns cplx_norm_sqr and cplx_div compute fma here",
        ),
    ),
    (
        "src/optics/raytracer/uniaxial_fresnel/frame.rs",
        fused(
            7,
            "GPU twin transport_physics/06_uniaxial_fullwave_complex.wgsl computes the frame terms with fma (module correspondence)",
        ),
    ),
    (
        "src/optics/raytracer/uniaxial_fresnel/internal.rs",
        fused(2, UNCLASSIFIED),
    ),
    (
        "src/optics/raytracer/zoned.rs",
        fused(
            1,
            "GPU twin zoning/03_zone_absorption.wgsl fma(alpha, len_z, depth) per zone (the spectral variant is test-only)",
        ),
    ),
    (
        "src/optics/raytracer/zoned/flight.rs",
        fused(
            2,
            "no GPU twin: the f64 flight-depth profile is host-only, fused for accuracy",
        ),
    ),
    (
        "src/optics/studio_rig.rs",
        fused(
            2,
            "GPU twin environment.wgsl computes fma(PI, 0.78, light_yaw) and the ring light angle here",
        ),
    ),
    (
        "src/optics/tables/exp.rs",
        fused(
            1,
            "GPU twin transport_physics/optics_tables.wgsl computes the exp table interpolation fma(t, hi - lo, lo) here",
        ),
    ),
    (
        "src/optics/tables/fresnel.rs",
        fused(
            16,
            "linear interpolation with one fused multiply-add, the form the GPU twin transport_physics/optics_tables.wgsl uses",
        ),
    ),
    (
        "src/optics/zoning/kernels.rs",
        fused(
            3,
            "no twin: the f64 reference kernel is fused for accuracy of the path length; the WGSL port copies the plain f32 twin",
        ),
    ),
    (
        "src/optics/zoning/mesh.rs",
        fused(
            10,
            "no GPU twin: the f64 mesh span scan (dot, cross, projection, signed area, solid angle) is host-only, fused for accuracy",
        ),
    ),
    (
        "src/optics/zoning/mod.rs",
        fused(
            2,
            "GPU twin zoning/03_zone_absorption.wgsl fma(alpha, len_z, depth) in optical_depth_from_lengths; the 2.0 * o + e mean is exact",
        ),
    ),
    ("src/optics/zoning/point.rs", fused(2, UNCLASSIFIED)),
    ("src/render_setup/icc_profile.rs", fused(6, UNCLASSIFIED)),
    ("src/render_setup/stone_width.rs", plain(NO_TWIN)),
    ("src/renderer/attribution_map.rs", fused(1, UNCLASSIFIED)),
    (
        "src/renderer/env_map.rs",
        fused(
            7,
            "GPU twin environment_b.wgsl computes the bilinear blend and texel offsets with fma; luminance sum fused likewise",
        ),
    ),
    (
        "src/renderer/env_map/env_map_distribution.rs",
        fused(1, UNCLASSIFIED),
    ),
    ("src/renderer/env_map/env_map_levels.rs", plain(NO_TWIN)),
    (
        "src/renderer/env_map/env_map_rotation.rs",
        fused(
            4,
            "GPU twin transport_physics/05_nee_env_sampling.wgsl fns hdr_world_to_map and hdr_map_to_world compute fma here",
        ),
    ),
    (
        "src/renderer/env_map/env_map_spectrum.rs",
        fused(
            6,
            "GPU twin transport_physics/05_nee_env_sampling.wgsl and environment.wgsl compute the same fma nesting",
        ),
    ),
    (
        "src/renderer/gpu/event_wavefront/readback.rs",
        fused(
            1,
            "no GPU twin: the host-side deadline arithmetic of the readback wait, fused for accuracy",
        ),
    ),
    ("src/renderer/gpu/frame/dispatch.rs", fused(1, UNCLASSIFIED)),
    (
        "src/renderer/path_cache/bounce.rs",
        fused(
            2,
            "mirrors fused tracer statements; the branch tree's snell_sin2_t comes from the tracer geometry",
        ),
    ),
    (
        "src/renderer/path_cache/build.rs",
        fused(1, "path-cache estimate, fused on every target"),
    ),
    (
        "src/renderer/path_cache/estimate.rs",
        fused(1, "path-cache estimate, fused on every target"),
    ),
    (
        "src/renderer/path_cache/placement.rs",
        fused(1, "position sampling, fused on every target"),
    ),
    (
        "src/renderer/path_cache/positions.rs",
        fused(5, "position sampling, fused on every target"),
    ),
    (
        "src/renderer/path_cache/record.rs",
        fused(
            5,
            "GPU twin renderer/shaders/path_cache/phase_b.wgsl fns pcb_unpack_oct, pcb_optical_depth, pcb_weight_at compute fma here (comments at the sites)",
        ),
    ),
    (
        "src/renderer/path_cache/shade.rs",
        fused(
            1,
            "GPU twin shaders/path_cache/phase_b.wgsl fn pcb_position_radiance: fma(weight, env, radiance) (comment at the site)",
        ),
    ),
    (
        "src/renderer/whitted/env.rs",
        fused(
            1,
            "operation order mirrors the GPU twin whitted/00_bindings.wgsl (comment at the site)",
        ),
    ),
    (
        "src/renderer/whitted/fresnel.rs",
        fused(
            11,
            "the fused multiply-adds are the fma calls of the GPU twin whitted/00_bindings.wgsl (comment at the site)",
        ),
    ),
    (
        "src/renderer/whitted/tint.rs",
        fused(
            6,
            "GPU twin whitted/00_bindings.wgsl computes the fused depth fma(depth_p, length, depth_q * axial) here",
        ),
    ),
    (
        "src/renderer/whitted/zoned_tint.rs",
        fused(
            2,
            "GPU twin whitted/00_bindings.wgsl: the same fused depth p * length + q * axial (comment at the site)",
        ),
    ),
    (
        "src/simd/exp_poly.rs",
        fused(
            9,
            "scalar lane mirrors the AVX2+FMA kernel; GPU twin whitted/10_exp.wgsl fn exp_poly computes fma here",
        ),
    ),
];
