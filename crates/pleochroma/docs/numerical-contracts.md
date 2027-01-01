# Numerical contracts

The definitions below govern the shared operations. A CPU–GPU parity result corroborates an
independent reference. The tolerances here bound the stated fixtures and approximations.

## Angular separation

For finite nonzero directions `a,b`, the unsigned separation in radians is
`atan2(|a × b|, a · b)` in `[0,π]`. Positive scaling leaves it unchanged. Parallel directions
give zero and opposite directions give π. A zero direction has no physical angle.
Doubling receives valid exit directions from two modes that both return through the same facet.
It widens the coordinates before forming the cross and dot products and uses the factor
`10,800/π` to report arcminutes. It weights each pair by the product of both Fresnel
transmittances and both non-negative exit cosines. An empty or zero-weight sum gives zero.

The scalar CPU path is `color/metrics/doubling.rs`. There is no separate SIMD or GPU Doubling
implementation.
`doubling_arcminutes_match_the_half_angle_identity` uses the independent identity
`2 atan2(|a-b|, |a+b|)` for unit directions, including nearly coincident and nearly opposite
pairs. It allows `6e-8` relative plus `1e-10` arcminutes absolute for the stored input directions.

## HDR angles and densities

For a map-frame direction `d=(x,y,z)`, azimuth is `φ=atan2(x,z)` about +Y and inclination is
`θ=atan2(hypot(x,z),y)` down from +Y, both in radians. The map uses `u=fract(φ/(2π))` and
`v=θ/π` on a periodic unit square with polar endpoints `v=0,1`. The inverse wraps `u`, clamps
`v`, and returns `(sin(πv) sin(2πu), cos(πv), sin(πv) cos(2πu))`. The stable sine evaluation
uses `π min(v,1-v)`. At a pole, positive-zero `z` selects `u=0` and negative-zero `z`
selects `u=0.5`. A zero or non-finite direction selects `(0,0.5)` for color lookup and has zero
density. Max-component scaling keeps the angles when the raw Euclidean norm would overflow
or underflow. Shader backends may flush subnormal components.

Solid angle satisfies `dω=2π² sin(πv) du dv`, so a finite non-negative density on the unit square
divides by that Jacobian for a density in sr⁻¹. Direction lookup uses `hypot(x,z)/|d|` for the
sine after scaling. The implementation returns zero at `sin(πv)≤1e-6`. The two excluded
caps subtend at most `6.29e-12 sr`. A bounded UV density loses at most `6.37e-7` times its maximum
density over the two excluded UV strips. Texel rows carry piecewise UV densities. Exact texel
boundary ownership and the sample/PDF relationship at discrete endpoints belong to E01.

| Path | Implementation |
|---|---|
| CPU HDR radiance, sampling and PDF | `renderer/env_map.rs::EnvironmentMap` including path-tracer misses, NEE and CPU Whitted |
| GPU megakernel, staged, legacy wavefront, event wavefront and sorted wavefront | `transport_physics/05_nee_env_sampling.wgsl` for angles and Jacobian, `transport_bounce/06_nee_sampling.wgsl` for density lookup |
| Standalone GPU environment check | `environment_b.wgsl` |
| Whitted GPU | `whitted/30_environment.wgsl::wt_hdr_uv` for radiance lookup |
| Optical-table specializations | Reuse the HDR source. The specialization changes attenuation and Fresnel operations. |

`cpu_hdr_angles_match_cardinals_poles_and_scale_extremes` and
`gpu_hdr_angles_match_cardinals_poles_and_scale_extremes` allow respectively `2e-7` and
`2e-6` in UV. The cases include both poles, both azimuth signs, polar distances where the
vertical component alone loses inclination, and scales from `1e-30` to `1e30`.
The GPU check dispatches generated transport, staged, event NEE, sorted, environment check,
and Whitted units. `hdr_jacobian_matches_spherical_area_and_excludes_degenerate_poles`
enforces the cutoff and `5e-7` relative on its CPU Jacobian fixtures. `run_dist2d_pdf` and
`run_dist2d_sample` exercise the shipped GPU lookup and sampling entry points.

## Optical depth and transmission

For uniform material, `τ=αL` with `α` in mm⁻¹ and `L` in mm, so optical depth is
dimensionless. Model distances first multiply by the material's physical path scale.
Piecewise homogeneous paths add depths `Σ α_j L_j`. Extinction includes the scattering
coefficient when computing no-collision likelihood. For `τ≥0`, transmittance `exp(-τ)` lies
in `[0,1]`, with `T(0)=1` and `T(+∞)=0`. Eigenmode transmittances are averaged after
exponentiation. A projection of exactly zero contributes no coefficient. The body-color API
treats a negative coefficient or path as transparent and propagates an unknown value to the color
integrator, which counts that sample as opaque. An infinite coefficient over zero distance is clear.

| Path | Implementation and numerical limits |
|---|---|
| Scalar body color and principal-axis swatches | `optics/absorption.rs::body_transmittance` in `f64`. `homogeneous_body_transmittance_matches_half_life_and_optical_depth_limits` uses exact powers of one half and `2 f64::EPSILON` absolute. `face_up_transmittance_obeys_depth_limits_for_each_mode` checks supported and zero-weight infinite/unknown coefficients and zero/unknown lengths. |
| CPU path tracer | `optics/raytracer/absorption.rs`, `zoned.rs`, and scattering clients use `optics/tables/mod.rs::beer_lambert_factors` or the scalar lane exponential. `simd/exp_poly.rs` has the scalar and AVX2/FMA lane arithmetic. AVX-512 dispatch uses the AVX2 body for eight lanes. Below argument `-87.33654` the polynomial returns the cutoff's value, within about `1.18e-38` absolute of physical transmittance. Its positive cap is `88.02875`. A NaN argument is treated as above the cap at the exponential primitive, so callers must validate inputs before forming depth. `exp8_is_level_identical_and_accurate` compares dispatch levels and an independent `f64` exponential. |
| GPU transport and Whitted | Shared `transport_physics/04_scattering.wgsl::exp_poly` for megakernel, legacy wavefront, staged, sorted and event wavefront. `transport_bounce/08c_surface.wgsl`, `event_wavefront/ew_surface.wgsl`, and `zoning/03_zone_absorption.wgsl` are absorption sites. Whitted uses `whitted/10_exp.wgsl`. NEE extinction and ratio-tracking likelihood factors use the same exponential with their own signed arguments. |
| Optional optical tables | `optics/tables/exp.rs` serves `[-87,0]` with 128 interpolation cells. Interpolation contributes at most about `3.7e-6` relative before argument rounding. `exp_table_relative_error_is_below_the_bound` enforces `2.5e-5` relative on its sweep. CPU batch fallback and GPU per-lane fallback can use different implementations for otherwise in-range lanes in a mixed group. `the_gpu_exponential_matches_the_cpu_table` checks the specialization. |
| Cached paths | `renderer/path_cache` accumulates depth coefficients and evaluates their spectral dot product. GPU cached shading uses `path_cache/phase_b.wgsl` and the backend exponential. |

K01 owns attenuation policy beyond the body-color paths. Absorption band shapes and signed
tracking likelihoods use the exponential in different physical domains.

## Fresnel branch and path probabilities

At a scalar dielectric interface the indices are finite, positive and dimensionless. The incident
and transmitted cosines use their respective side-facing normals and lie in `[0,1]`.
With `η=n_i/n_t`, Snell's law gives `sin²θ_t=η²(1-cos²θ_i)`. A supercritical interface
reflects with probability one. For a propagating transmitted ray the signed field coefficients
follow from the boundary conditions, with unpolarized physical reflectance
`R=(r_s²+r_p²)/2`. At normal incidence it is `[(n_i-n_t)/(n_i+n_t)]²`. It is zero at
equal indices and tends to one at grazing for unequal indices.

- Scalar branching draws against `p=clamp(R_hero,0.02,0.98)` away from forced TIR. Reflected
  and transmitted contributions divide by `p` and `1-p` respectively. The reciprocal is at
  most 50. Per-channel path factors clamp within `[1e-4,1-1e-4]`, by at most `1e-4` per
  partial event before products, compatibility filtering and normalisation.
- `refraction/dispatch.rs` uses the ordinary index for the scalar uniaxial ordinary entry
  proposal and keeps `geo.n2` for other proposals. Near the optic axis the full uniaxial solve
  is gated at squared sine `1e-6`, about one milliradian from either axis direction.
  Closed-form uniaxial paths use their solved flux probabilities. For current anisotropic
  energy-accounting particulars see physics sections 2.3–2.5. O02 owns changes to that model.
- Exit collection follows its chain with probability one and deposits the deterministic leaves
  with physical weights. A temporary branch factor in a reused operation is undone for
  still-alive techniques. The producer mask determines the leaf family.
- CPU implementations are in `optics/fresnel.rs`, `optics/tables`,
  `refraction/{dispatch,reflect_refract,exit_split,tir,uniaxial_entry,uniaxial_internal}.rs`
  and the frost and ground paths. The transport WGSL paths use
  `08d_arms_frosted_tir_uni_entry.wgsl`, `08e_arms_uni_internal_generic.wgsl` and
  `08_exit_splitting.wgsl`. Mega, staged, legacy, event and sorted kernels reuse the relevant
  bounce arms. Whitted follows physical energy
  through separate reflection and transmission branches.
- `scalar_entry_selection_uses_the_expected_index_and_exact_clamp_limits` checks the scalar
  proposal at normal incidence within `2e-7` absolute and exact limits at transparent and
  grazing interfaces. `agrees_with_the_tracers_own_f32_expression` binds production amplitudes
  and reflectance to an independent `f64` reference at `2e-5` absolute on its sweep excluding
  `sin²θ_t≥0.999`. `fresnel_tables_meet_the_error_bounds_for_builtin_and_custom_materials`
  tests the optional table independently. Its construction targets `2e-5` relative for
  transmission amplitudes and about `4e-5` absolute for reflectance.

## MIS denominators

Light, phase and BSDF proposals use densities in the same measure, typically sr⁻¹.
For finite non-negative densities with finite sum `s=p_a+p_b>1e-12`, the balance weight
is `p_a/s` in `[0,1]`. The two weights sum to one up to rounding. Both weights are zero at
and below the cutoff. Over a sphere the integral of each discarded proposal density on that
support is at most `4π×1e-12`. This is a bound on proposal mass. A radiance bound would also
require a bounded integrand. The source is `scattering/mod.rs::balance_heuristic` and
`transport_physics/05_nee_env_sampling.wgsl`. The checks
`cpu_balance_heuristic_matches_analytic_probability_boundaries` and
`gpu_balance_heuristic_oracle_detects_a_limit_mutation_in_the_wgsl_twin` allow `2e-7`
absolute. The GPU check recompiles a one-site cutoff change, requires that two threshold
cases detect it, and requires that other cases still agree.

Spectral MIS uses `N p_h / Σ p_j` with `N=8` equal-prior techniques. The sum uses all
techniques or the given channel's compatible family. Normalizing every density by a finite,
positive hero density preserves the ratios. A zero, negative or non-finite hero leaves the
array alone. A finite, non-negative family containing the hero has weight in `[0,8]`.
The comb uses a neutral weight of one for an unordered sum or for a sum at or below
`1e-12`. A dead or unsupported leaf contributes zero. The fallbacks carry no physical claim
for invalid states. `spectral_balance_weights_match_exact_family_sums_and_cutoff` tests the
real scalar comb. `the_densities_are_rescaled_to_a_hero_of_one` covers rescaling and degenerate
heroes. The CPU sources are `optics/raytracer/color.rs` and `refraction/exit_split.rs`, with
WGSL twins in `05_nee_env_sampling.wgsl` and `08_exit_splitting.wgsl`. Those are shared by
megakernel, legacy wavefront, staged, sorted and event wavefront. Exit collection uses the plain
comb for its already weighted leaves. Cached and Whitted paths have their own integration
measures.

These checks use fixed inputs and analytical expected values. They do not judge the stochastic
precision of an estimator.
