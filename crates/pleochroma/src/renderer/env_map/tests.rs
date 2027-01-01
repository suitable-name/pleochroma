//! Tests of [`EnvironmentMap`]; included from `env_map.rs` as its `tests` module.

use super::*;

#[test]
fn an_origin_lives_as_long_as_the_map_and_its_clones() {
    let origin = Arc::new(7_u32);
    let held = Arc::downgrade(&origin);
    let map = EnvironmentMap::uniform(2, 2, [1.0; 3]).with_origin(origin);
    let copy = map.clone();
    let read = copy
        .origin()
        .and_then(|origin| origin.downcast_ref::<u32>())
        .copied();
    assert_eq!(read, Some(7));
    let plain = EnvironmentMap::uniform(2, 2, [1.0; 3]);
    assert!(plain.origin().is_none());
    assert!(map.bitwise_eq(&plain), "the origin is no part of the picture");

    drop(map);
    assert!(held.upgrade().is_some(), "the clone still owns it");
    drop(copy);
    assert!(held.upgrade().is_none());
}

#[test]
fn cpu_hdr_angles_match_cardinals_poles_and_scale_extremes() {
    let polar_offset = f64::from(1e-4_f32).atan() / std::f64::consts::PI;
    for (dir, (u, v)) in [
        (Vec3::ZERO, (0.0, 0.5)),
        (Vec3::splat(f32::NAN), (0.0, 0.5)),
        (Vec3::splat(f32::INFINITY), (0.0, 0.5)),
        (Vec3::Y, (0.0, 0.0)),
        (Vec3::new(0.0, -1.0, -0.0), (0.5, 1.0)),
        (Vec3::X, (0.25, 0.5)),
        (Vec3::NEG_X, (0.75, 0.5)),
        (Vec3::NEG_Z, (0.5, 0.5)),
        (Vec3::new(1e-4, 1.0, 0.0), (0.25, polar_offset)),
        (Vec3::new(1e-4, -1.0, 0.0), (0.25, 1.0 - polar_offset)),
        (Vec3::new(1e30, 1e30, 0.0), (0.25, 0.25)),
        (Vec3::new(1e-30, 1e-30, 0.0), (0.25, 0.25)),
    ] {
        let (actual_u, actual_v) = EnvironmentMap::direction_to_uv(dir);
        assert!((f64::from(actual_u) - u).abs() <= 2e-7, "azimuth of {dir}");
        assert!(
            (f64::from(actual_v) - v).abs() <= 2e-7,
            "inclination of {dir}"
        );
    }
}

#[test]
fn hdr_jacobian_matches_spherical_area_and_excludes_degenerate_poles() {
    let pi = std::f64::consts::PI;
    for v in [0.0_f32, 1e-8, 2e-6, 0.25, 0.5, 0.75, 0.999_998, 1.0] {
        let sin_theta = (pi * f64::from(v)).sin();
        let actual = f64::from(pdf_uv_to_solid_angle(1.0, v));
        if sin_theta <= 1e-6 {
            assert_eq!(actual, 0.0, "polar cutoff at v={v}");
        } else {
            // Multiplying by the area per UV unit recovers the unit UV density.
            let jacobian = std::f64::consts::TAU * pi * sin_theta;
            assert!(
                actual.mul_add(jacobian, -1.0).abs() < 5e-7,
                "v={v}: {actual}"
            );
        }
    }

    let map = EnvironmentMap::uniform(4, 2, [1.0; 3]);
    let unit_scale = map.pdf(Vec3::new(0.5, 1.0, 0.25));
    assert!(unit_scale > 0.0);
    for scale in [1e-30, 1e30] {
        let pdf = map.pdf(Vec3::new(0.5, 1.0, 0.25) * scale);
        assert!((pdf / unit_scale - 1.0).abs() < 5e-7);
    }
}

/// `EnvironmentMap::uniform` clamps its sides before multiplying, so a hostile size
/// neither overflows `width * height` nor asks for an unbounded buffer, and a size inside the
/// limits is unchanged.
#[test]
fn a_uniform_map_clamps_its_size_before_it_multiplies() {
    assert_eq!(uniform_dimensions(0, 0), (1, 1));
    assert_eq!(uniform_dimensions(4, 2), (4, 2));
    let (width, height) = uniform_dimensions(usize::MAX, usize::MAX);
    assert_eq!((width, height), (MAX_UNIFORM_WIDTH, MAX_UNIFORM_HEIGHT));
    assert!(width.checked_mul(height).is_some());
}

/// `EnvironmentMap::uniform` itself builds a clamped map for a hostile side, without
/// a panic: a `usize::MAX` width or height would, unclamped, ask for an impossible buffer. A
/// side is limited to its own bound, the other stays as given (the corner case of both sides
/// huge would build a 134-megatexel map, so it is covered by `uniform_dimensions` above), and
/// the constant radiance is the same at any size.
#[test]
fn a_uniform_map_with_a_hostile_side_is_built_clamped() {
    let radiance = [0.25, 0.5, 1.5];
    let wide = EnvironmentMap::uniform(usize::MAX, 1, radiance);
    assert_eq!((wide.width(), wide.height()), (MAX_UNIFORM_WIDTH, 1));
    assert_eq!(wide.texels().len(), MAX_UNIFORM_WIDTH);
    let tall = EnvironmentMap::uniform(1, usize::MAX, radiance);
    assert_eq!((tall.width(), tall.height()), (1, MAX_UNIFORM_HEIGHT));
    assert_eq!(tall.texels().len(), MAX_UNIFORM_HEIGHT);
    for map in [&wide, &tall] {
        assert!(map.texels().iter().all(|texel| *texel == radiance));
        let seen = map.radiance_rgb(Vec3::new(0.3, 0.9, -0.2).normalize());
        for (got, want) in seen.into_iter().zip(radiance) {
            assert!((got - want).abs() < 1e-5, "{seen:?}");
        }
    }
    let zero = EnvironmentMap::uniform(0, 0, radiance);
    assert_eq!((zero.width(), zero.height()), (1, 1));
}

/// [`EnvironmentMap::sample`]/[`EnvironmentMap::pdf`] consistency at the
/// SOLID-ANGLE-measure level (as opposed to [`env_map_distribution`]'s own
/// `distribution_2d_pdf_matches_sample_pdf`, which checks the same property one layer
/// down in raw `(u, v)`-measure) -- the property `optics::raytracer::scattering`'s NEE
/// balance heuristic actually depends on: the pdf `sample` reports for its own draw must
/// equal what `pdf` independently computes for that same direction, in the measure the
/// rendering-equation integral is actually taken over.
mod upper_light_tests {
    use super::EnvironmentMap;

    /// A grey map of `width` x `height` that is lit at the texels `lit` alone.
    fn map(width: usize, height: usize, lit: &[usize]) -> EnvironmentMap {
        let mut pixels = vec![[0.0_f32; 3]; width * height];
        for &index in lit {
            pixels[index] = [1.0; 3];
        }
        EnvironmentMap::from_rgb(width, height, pixels).expect("a full buffer")
    }

    /// Fails when a black map or light below the horizon counts, or one lit texel above it
    /// does not.
    #[test]
    fn only_a_texel_above_the_horizon_gives_upper_light() {
        assert!(!map(8, 4, &[]).has_upper_light());
        // The last texel of the upper half and the first of the lower one.
        assert!(map(8, 4, &[15]).has_upper_light());
        assert!(!map(8, 4, &[16]).has_upper_light());
    }

    /// Fails when the middle row of an odd-height map, half of which lies above the horizon,
    /// does not count, or the row below it does.
    #[test]
    fn the_middle_row_of_an_odd_height_gives_upper_light() {
        assert!(map(6, 3, &[11]).has_upper_light());
        assert!(!map(6, 3, &[12]).has_upper_light());
        assert!(map(6, 1, &[0]).has_upper_light());
    }
}

mod nee_sample_pdf_tests {
    use super::*;

    /// A non-uniform synthetic map (so the importance distribution is genuinely
    /// non-constant, not a degenerate case every direction would trivially agree on).
    fn synthetic_map() -> EnvironmentMap {
        let width = 12;
        let height = 6;
        let pixels: Vec<[f32; 3]> = (0..height)
            .flat_map(|y| {
                (0..width).map(move |x| {
                    let u = x as f32 / width as f32;
                    let v = y as f32 / height as f32;
                    [0.1 + u, 0.2 + v, u.mul_add(v, 0.05)]
                })
            })
            .collect();
        EnvironmentMap::from_rgb(width, height, pixels).expect("self-consistent by construction")
    }

    /// `sample(u0, u1)`'s own returned pdf must equal `pdf(dir)` evaluated independently
    /// at the direction it drew, for many `(u0, u1)` pairs -- exactly the invariant a
    /// balance-heuristic MIS weight assumes when it calls `pdf()` on a direction `sample()`
    /// produced (see `optics::raytracer::scattering::nee_contribution_hg_scatter`'s own
    /// use of the companion technique's pdf at the light-sampled direction).
    #[test]
    fn sample_pdf_matches_independently_evaluated_pdf_in_solid_angle_measure() {
        let map = synthetic_map();
        let mut checked = 0u32;
        for i in 0..37u32 {
            for j in 0..29u32 {
                let u0 = (i as f32 + 0.5) / 37.0;
                let u1 = (j as f32 + 0.5) / 29.0;
                let (dir, _rgb, pdf_sampled) = map.sample(u0, u1);
                let pdf_looked_up = map.pdf(dir);
                assert!(
                    (pdf_sampled - pdf_looked_up).abs() < 1e-3 * pdf_sampled.max(1.0),
                    "sample()'s own pdf ({pdf_sampled}) must match pdf() evaluated \
                     independently at the sampled direction ({pdf_looked_up}) for \
                     u0={u0}, u1={u1}, dir={dir:?}"
                );
                checked += 1;
            }
        }
        assert!(
            checked > 900,
            "sanity: should have checked ~1000 (u0,u1) pairs"
        );
    }
}

/// The bilinear lookup at the wrap seam, the poles and a texel centre.
mod bilinear_edge_tests {
    use super::*;

    /// A 4x2 map whose texel `(x, y)` is `[x, y, 0]`.
    fn ramp_map() -> EnvironmentMap {
        let pixels: Vec<[f32; 3]> = (0..2u8)
            .flat_map(|y| (0..4u8).map(move |x| [f32::from(x), f32::from(y), 0.0]))
            .collect();
        EnvironmentMap::from_rgb(4, 2, pixels).expect("self-consistent by construction")
    }

    #[test]
    fn a_texel_centre_returns_that_texel() {
        assert_eq!(ramp_map().sample_bilinear(0.125, 0.25), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn the_u_seam_blends_the_last_and_the_first_column() {
        // u = 0 sits between column 3 and column 0: half of each.
        assert_eq!(ramp_map().sample_bilinear(0.0, 0.25)[0], 1.5);
    }

    #[test]
    fn the_poles_clamp_to_the_first_and_the_last_row() {
        let map = ramp_map();
        assert_eq!(map.sample_bilinear(0.3, 0.0)[1], 0.0);
        assert_eq!(map.sample_bilinear(0.3, 1.0)[1], 1.0);
    }
}

/// The process-unique id the GPU upload caches key on.
mod identity_tests {
    use super::*;

    #[test]
    fn every_constructed_map_has_its_own_id_and_a_clone_keeps_it() {
        let first = EnvironmentMap::uniform(4, 2, [1.0, 1.0, 1.0]);
        let second = EnvironmentMap::uniform(4, 2, [1.0, 1.0, 1.0]);
        assert_ne!(first.id(), second.id());
        assert!(first.bitwise_eq(&second), "equal texels, still two maps");
        assert_eq!(first.clone().id(), first.id());
    }
}

/// Non-finite texels and an overflowing size product at construction.
mod construction_guard_tests {
    use super::*;

    /// One texel of `inf`, NaN and `-inf` in an otherwise ordinary map must leave a map whose
    /// texels are finite and whose importance sampling still reports a finite, positive pdf.
    #[test]
    fn a_non_finite_texel_is_bounded_and_sampling_stays_finite() {
        let (width, height) = (8usize, 4usize);
        let mut pixels = vec![[1.0f32, 0.5, 0.25]; width * height];
        pixels[11] = [f32::INFINITY, f32::NAN, f32::NEG_INFINITY];
        let map = EnvironmentMap::from_rgb(width, height, pixels).expect("sizes match");
        assert_eq!(
            map.texels()[11],
            [MAX_TEXEL_RADIANCE, 0.0, -MAX_TEXEL_RADIANCE]
        );
        assert!(map.texels().iter().flatten().all(|c| c.is_finite()));
        assert_eq!(map.texels()[0], [1.0, 0.5, 0.25]);
        for i in 0..16u16 {
            for j in 0..16u16 {
                let (u0, u1) = ((f32::from(i) + 0.5) / 16.0, (f32::from(j) + 0.5) / 16.0);
                let (dir, _rgb, pdf) = map.sample(u0, u1);
                assert!(pdf.is_finite() && pdf > 0.0, "pdf {pdf} at ({u0}, {u1})");
                let evaluated = map.pdf(dir);
                assert!(
                    evaluated.is_finite(),
                    "pdf(dir) {evaluated} at ({u0}, {u1})"
                );
            }
        }
    }

    /// A `width * height` that overflows `usize` is a dimension error, not a wrapped size.
    #[test]
    fn an_overflowing_size_product_is_a_dimension_error() {
        let err = EnvironmentMap::from_rgb(usize::MAX, 2, Vec::new()).unwrap_err();
        assert!(
            matches!(err, EnvMapError::DimensionMismatch { .. }),
            "{err:?}"
        );
        assert!(err.to_string().contains("expected"));
    }
}

/// Pole numerics of `pdf_uv_to_solid_angle`, `uv_to_direction` and `EnvironmentMap::pdf` (the
/// `sin(min(v, 1 - v) * PI)` and `hypot` forms), checked against an independent `f64` reference.
///
/// The reference is a closed-form re-derivation of [`Distribution2D`]'s density in `f64`. For
/// row-major weights `w` (the same `luminance(texel) * sin(theta_row_center)` that
/// [`build_distribution`] feeds in), the two-stage construction reduces to
/// `pdf_uv(row, col) = w[row][col] * width * height / sum(w)`. That form needs no iteration and
/// no `f32`, so it is an exact ground truth for the bucket lookup. See `pdf_uv_f64`.
mod pole_numerics_tests {
    use super::*;

    const PI64: f64 = std::f64::consts::PI;

    /// A non-uniform synthetic map (distinct pixel data from
    /// `nee_sample_pdf_tests::synthetic_map`, since that helper is private to its own
    /// module) with a texel resolution fine enough to give the poles' bucket rows
    /// (`row == 0` and `row == height - 1`) genuinely different weights from their
    /// neighbours, so this module's pole-focused checks aren't accidentally trivial.
    fn synthetic_map() -> EnvironmentMap {
        let width = 16;
        let height = 8;
        let pixels: Vec<[f32; 3]> = (0..height)
            .flat_map(|y| {
                (0..width).map(move |x| {
                    let u = x as f32 / width as f32;
                    let v = y as f32 / height as f32;
                    [
                        0.9f32.mul_add(u, 0.05),
                        0.6f32.mul_add(v, 0.3),
                        (u * 3.0).sin().mul_add(0.2, 0.4f32.mul_add(v, 0.15)),
                    ]
                })
            })
            .collect();
        EnvironmentMap::from_rgb(width, height, pixels).expect("self-consistent by construction")
    }

    /// `f64` replica of [`luminance`] (Rec.709 relative luminance).
    fn luminance64(rgb: [f32; 3]) -> f64 {
        0.0722f64.mul_add(
            f64::from(rgb[2]),
            0.7152f64.mul_add(f64::from(rgb[1]), 0.2126 * f64::from(rgb[0])),
        )
    }

    /// The `f64` row-major weighted texels (`luminance64(texel) * sin(theta_row_center)`, as
    /// [`build_distribution`] weights them in `f32`) and their total. Reads `map`'s private
    /// fields directly, since this module lives in the same module as [`EnvironmentMap`].
    fn weighted_texels_f64(map: &EnvironmentMap) -> (Vec<f64>, f64) {
        let mut weighted = vec![0.0f64; map.width * map.height];
        for y in 0..map.height {
            let theta = (y as f64 + 0.5) / map.height as f64 * PI64;
            let sin_theta = theta.sin().max(0.0);
            for x in 0..map.width {
                weighted[y * map.width + x] =
                    luminance64(map.pixels[y * map.width + x]) * sin_theta;
            }
        }
        let total: f64 = weighted.iter().sum();
        (weighted, total)
    }

    /// The `f64`-exact `pdf_uv` (unit-square measure) [`Distribution2D::pdf`] computes,
    /// at arbitrary continuous `(u, v)`.
    ///
    /// Derivation of the closed form: `Distribution1D::bucket_pdf(i) = func[i] /
    /// mean(func)`. The marginal's own `func` is each row's mean weight
    /// (`mean(row_y) = sum(row_y) / width`), so `marginal.pdf(v) = mean(row_row) /
    /// mean_y(mean(row_y)) = sum(row_row) * height / sum_all`. The conditional row's
    /// `pdf(u) = w[row][col] / mean(row_row) = w[row][col] * width / sum(row_row)`.
    /// `Distribution2D::pdf` multiplies the two, and `sum(row_row)` cancels exactly:
    /// `pdf_uv(row, col) = w[row][col] * width * height / sum_all`. The bucket indices
    /// themselves (`row`/`col`) use the same `floor(x.clamp(0, 0.999_999_94) * n)` rule
    /// [`Distribution1D::pdf`]/[`Distribution2D::pdf`] use, just evaluated in `f64`.
    fn pdf_uv_f64(map: &EnvironmentMap, weighted: &[f64], total: f64, u: f64, v: f64) -> f64 {
        let width = map.width;
        let height = map.height;
        // The clamped fraction times the height is non-negative and below the height.
        let row = crate::cast::f64_to_usize(v.clamp(0.0, 0.999_999_94) * height as f64);
        let row = row.min(height - 1);
        // The clamped fraction times the width is non-negative and below the width.
        let col = crate::cast::f64_to_usize(u.clamp(0.0, 0.999_999_94) * width as f64);
        let col = col.min(width - 1);
        weighted[row * width + col] * width as f64 * height as f64 / total
    }

    /// The `f64`-exact solid-angle-measure pdf at continuous `(u, v)`, mirroring
    /// [`pdf_uv_to_solid_angle`]'s Jacobian division (`pdf_uv / (2 * PI^2 *
    /// sin(theta))`) but with `theta = v * PI` and `sin(theta)` both computed directly
    /// in `f64` -- exactly the computation the `f32` production code's `sin(min(v, 1 -
    /// v) * PI)` reflection trick approximates near the poles (see that function's own
    /// doc comment for why the naive `sin(v * PI)` loses precision in `f32` there;
    /// `f64` has ~9 extra decimal digits of headroom, so the naive form needs no
    /// reflection to stay accurate at the `v` values this module's checks use).
    fn pdf_solid_angle_f64(
        map: &EnvironmentMap,
        weighted: &[f64],
        total: f64,
        u: f64,
        v: f64,
    ) -> f64 {
        let theta = v * PI64;
        let sin_theta = theta.sin();
        pdf_uv_f64(map, weighted, total, u, v) / (2.0 * PI64 * PI64 * sin_theta)
    }

    /// (a) [`EnvironmentMap::sample`]'s own returned pdf against the `f64` reference,
    /// for `u1` pushing the marginal (row/`v`) draw from the north pole (`u1` near
    /// `0.0`) to the south pole (`u1` near `1.0`) and through the middle.
    #[test]
    fn sample_pdf_matches_f64_reference_across_the_v_range() {
        let map = synthetic_map();
        let (weighted, total) = weighted_texels_f64(&map);
        for u1 in [0.999_999f32, 0.9999, 0.999, 0.5, 0.001, 1e-6] {
            for u0 in [0.13f32, 0.68] {
                let (u, v, pdf_uv) = map.distribution.sample(u0, u1);
                let (_dir, _rgb, pdf_sampled) = map.sample(u0, u1);
                // Sanity: `map.sample`'s internal `distribution.sample` call is a pure
                // function of `(u0, u1)`, so calling it again here must reproduce the
                // exact same `(u, v)` this assertion's reference is built from.
                let pdf_uv_recomputed = map.distribution.pdf(u, v);
                assert!(
                    (pdf_uv - pdf_uv_recomputed).abs() < 1e-4 * pdf_uv.max(1.0),
                    "test premise: distribution.sample/pdf must agree at (u={u}, v={v})"
                );

                let reference =
                    pdf_solid_angle_f64(&map, &weighted, total, f64::from(u), f64::from(v));
                let rel_err = (f64::from(pdf_sampled) - reference).abs() / reference;
                assert!(
                    rel_err < 1e-5,
                    "u0={u0}, u1={u1}: sample()'s pdf ({pdf_sampled}) must match the f64 \
                     reference ({reference}) to within 1e-5 relative (got {rel_err:e}), \
                     u={u}, v={v}"
                );
            }
        }
    }

    /// (b) [`EnvironmentMap::pdf`] at directions built directly from an exact `(theta,
    /// phi)` a known angular distance off each pole -- `phi` deliberately not a
    /// multiple of `PI/8` so these directions never land exactly on a texel-column
    /// edge, which would make the reference's bucket lookup degenerate/ambiguous.
    #[test]
    fn pdf_at_direction_matches_f64_reference_near_both_poles() {
        let map = synthetic_map();
        let (weighted, total) = weighted_texels_f64(&map);
        let phis_deg = [10.0f64, 61.0, 137.0];
        let angles_deg = [0.05f64, 0.5, 5.0];
        for &angle_deg in &angles_deg {
            for &phi_deg in &phis_deg {
                for north_pole in [true, false] {
                    let angle_rad = angle_deg.to_radians();
                    let theta = if north_pole {
                        angle_rad
                    } else {
                        PI64 - angle_rad
                    };
                    let phi = phi_deg.to_radians();
                    let (sin_theta, cos_theta) = theta.sin_cos();
                    let (sin_phi, cos_phi) = phi.sin_cos();
                    let dir_f64 = (sin_theta * sin_phi, cos_theta, sin_theta * cos_phi);
                    // The production pdf takes an f32 direction; components are within -1..=1.
                    let dir_f32 = Vec3::new(
                        crate::cast::f64_to_f32(dir_f64.0),
                        crate::cast::f64_to_f32(dir_f64.1),
                        crate::cast::f64_to_f32(dir_f64.2),
                    );

                    let u_exact = (phi / (2.0 * PI64)).rem_euclid(1.0);
                    let v_exact = theta / PI64;
                    let reference = pdf_solid_angle_f64(&map, &weighted, total, u_exact, v_exact);

                    let actual = map.pdf(dir_f32);
                    let rel_err = (f64::from(actual) - reference).abs() / reference;
                    assert!(
                        rel_err < 1e-5,
                        "angle_deg={angle_deg} off the {} pole, phi_deg={phi_deg}: \
                         pdf() ({actual}) must match the f64 reference ({reference}) to \
                         within 1e-5 relative (got {rel_err:e}), dir={dir_f32:?}",
                        if north_pole { "north" } else { "south" }
                    );
                }
            }
        }
    }

    /// (c) [`EnvironmentMap::sample`]/[`EnvironmentMap::pdf`] self-consistency
    /// (production-vs-production, no `f64` reference needed) specifically for `(u0,
    /// u1)` pairs that push the sampled direction to within a texel or so of either
    /// pole -- the general `nee_sample_pdf_tests` check sweeps `u1 in [0, 1)` on a
    /// coarse 29-point grid, which does not specifically probe `u1` within `1e-6` of
    /// either end.
    #[test]
    fn sample_and_pdf_agree_at_sampled_direction_within_texel_of_either_pole() {
        let map = synthetic_map();
        for u1 in [1e-7f32, 1e-6, 1e-5, 1.0 - 1e-6, 1.0 - 1e-7] {
            for u0 in [0.21f32, 0.77] {
                let (dir, _rgb, pdf_sampled) = map.sample(u0, u1);
                let pdf_looked_up = map.pdf(dir);
                let rel_err =
                    (pdf_sampled - pdf_looked_up).abs() / pdf_sampled.max(pdf_looked_up).max(1e-8);
                assert!(
                    rel_err < 1e-4,
                    "u0={u0}, u1={u1}: sample()'s pdf ({pdf_sampled}) and pdf() at the \
                     sampled direction ({pdf_looked_up}) must agree to within 1e-4 \
                     relative near the poles (got {rel_err:e}), dir={dir:?}"
                );
            }
        }
    }
}
