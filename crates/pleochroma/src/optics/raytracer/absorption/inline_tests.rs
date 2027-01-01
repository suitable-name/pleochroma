//! Tests of `absorption.rs`, kept in a sibling file so that the source file stays under the line
//! limit.

/// A slab at `absorption_path_scale = 2.0` must attenuate exactly like a slab of twice the
/// model-unit thickness at scale `1.0`. Both products are `2.0 * d`, which is exact in IEEE
/// 754, so the results must be bit-for-bit identical.
mod absorption_path_scale_tests {
    use super::super::*;
    use crate::optics::{
        materials::GemMaterial, polarization::StokesVector,
        raytracer::refraction::build_ray_wavelength_cache,
    };

    #[test]
    fn scaled_slab_attenuates_bit_identically_to_doubled_thickness_slab() {
        let ruby_like =
            GemMaterial::new_custom("ruby-like slab probe", 1.76, 0.0, 0.0, [0.5, 1.0, 1.5]);
        assert_eq!(
            ruby_like.crystal_system,
            crate::optics::materials::CrystalSystem::Cubic,
            "test premise: birefringence_delta=0.0 must yield an isotropic material \
             (no birefringence machinery to complicate the comparison)"
        );

        let d = 0.37f32;
        let material_scale1_thickness2d = ruby_like.clone(); // absorption_path_scale == 1.0
        let material_scale2_thicknessd = ruby_like.with_absorption_path_scale(2.0);

        let lambdas: [f32; NUM_CHANNELS] = [420.0, 460.0, 500.0, 540.0, 580.0, 620.0, 660.0, 700.0];
        let ray_dir = Vec3::new(0.0, -1.0, 0.0);
        let stokes_in = [StokesVector::unpolarized(1.0); NUM_CHANNELS];

        let ctx_a = RayMaterialContext {
            material: &material_scale1_thickness2d,
            lambdas,
            hero_idx: 0,
            c_axis: Vec3::Y,
            is_anisotropic: false,
            enable_internal_mode_coupling: true,
        };
        let ctx_b = RayMaterialContext {
            material: &material_scale2_thicknessd,
            lambdas,
            hero_idx: 0,
            c_axis: Vec3::Y,
            is_anisotropic: false,
            enable_internal_mode_coupling: true,
        };
        let cache_a = build_ray_wavelength_cache(&ctx_a);
        let cache_b = build_ray_wavelength_cache(&ctx_b);

        let mut stokes_a = stokes_in;
        let mut stokes_b = stokes_in;
        apply_absorption_solved(
            &ctx_a,
            &cache_a,
            // is_extraordinary: irrelevant here (is_anisotropic == false)
            (ray_dir, false, None),
            2.0 * d, // scale=1.0: full doubled thickness in model units
            &mut stokes_a,
        );
        apply_absorption_solved(
            &ctx_b,
            &cache_b,
            // is_extraordinary: irrelevant here (is_anisotropic == false)
            (ray_dir, false, None),
            d, // scale=2.0: half the model-unit thickness
            &mut stokes_b,
        );

        for k in 0..NUM_CHANNELS {
            let a = (stokes_a[k].i, stokes_a[k].q, stokes_a[k].u, stokes_a[k].v);
            let b = (stokes_b[k].i, stokes_b[k].q, stokes_b[k].u, stokes_b[k].v);
            assert_eq!(
                a, b,
                "channel {k}: scale=1.0/thickness=2d must attenuate bit-identically to \
                 scale=2.0/thickness=d (got {a:?} vs {b:?})"
            );
        }
    }
}

/// The colorless shortcut of [`channel_absorption_alphas_solved`] against the eigen-direction
/// evaluation it replaces.
mod colorless_shortcut_tests {
    use super::super::*;
    use crate::optics::{
        materials::GemMaterial, raytracer::refraction::build_ray_wavelength_cache,
    };

    /// A colorless stone is flagged, its alphas are exactly the zeros the eigen-direction path
    /// computes, and a stone with absorption bands is not flagged.
    #[test]
    fn colorless_stone_skips_the_eigen_directions_with_the_same_zero_alphas() {
        let lambdas: [f32; NUM_CHANNELS] = [420.0, 460.0, 500.0, 540.0, 580.0, 620.0, 660.0, 700.0];
        let k_hat = Vec3::new(0.3, -0.9, 0.2).normalize();
        let clear = GemMaterial::new_custom("clear probe", 1.62, 0.01, 0.0, [0.0, 0.0, 0.0]);
        let ctx = RayMaterialContext {
            material: &clear,
            lambdas,
            hero_idx: 0,
            c_axis: Vec3::Y,
            is_anisotropic: false,
            enable_internal_mode_coupling: true,
        };
        let cache = build_ray_wavelength_cache(&ctx);
        assert!(cache.colorless, "an all-zero absorption has a zero tensor");
        let alphas = channel_absorption_alphas_solved(&ctx, &cache, k_hat, false, None);
        let eigen_a = BirefringenceParams::ordinary_eigen_polarization(k_hat, ctx.c_axis);
        let eigen_b = BirefringenceParams::extraordinary_eigen_polarization(k_hat, ctx.c_axis);
        for (k, alpha) in alphas.iter().enumerate() {
            let reference = f32::midpoint(
                cache.tensor_ch[k].quadratic_form(eigen_a),
                cache.tensor_ch[k].quadratic_form(eigen_b),
            );
            assert_eq!(*alpha, reference, "channel {k}");
            assert_eq!(*alpha, 0.0, "channel {k}");
        }

        let tinted = GemMaterial::new_custom("tinted probe", 1.62, 0.01, 0.0, [0.3, 0.6, 0.9]);
        let tinted_ctx = RayMaterialContext {
            material: &tinted,
            lambdas,
            hero_idx: 0,
            c_axis: Vec3::Y,
            is_anisotropic: false,
            enable_internal_mode_coupling: true,
        };
        assert!(!build_ray_wavelength_cache(&tinted_ctx).colorless);
    }

    /// A colorless stone leaves a Stokes vector bit for bit as it was, which is what the
    /// exponential of its `+-0.0` arguments gives (exactly `1.0`); a tinted stone dims it.
    #[test]
    fn colorless_stone_leaves_the_stokes_vectors_bit_identical() {
        let lambdas: [f32; NUM_CHANNELS] = [420.0, 460.0, 500.0, 540.0, 580.0, 620.0, 660.0, 700.0];
        let k_hat = Vec3::new(0.3, -0.9, 0.2).normalize();
        let stokes_in = [StokesVector::new(0.7, 0.2, -0.1, 0.05); NUM_CHANNELS];

        let clear = GemMaterial::new_custom("clear probe", 1.62, 0.01, 0.0, [0.0, 0.0, 0.0]);
        let clear_ctx = RayMaterialContext {
            material: &clear,
            lambdas,
            hero_idx: 0,
            c_axis: Vec3::Y,
            is_anisotropic: false,
            enable_internal_mode_coupling: true,
        };
        let clear_cache = build_ray_wavelength_cache(&clear_ctx);
        let mut clear_out = stokes_in;
        apply_absorption_solved(
            &clear_ctx,
            &clear_cache,
            (k_hat, false, None),
            1.3,
            &mut clear_out,
        );
        for (k, (out, original)) in clear_out.iter().zip(&stokes_in).enumerate() {
            let bits = |s: &StokesVector| [s.i, s.q, s.u, s.v].map(f32::to_bits);
            assert_eq!(bits(out), bits(original), "channel {k}");
        }

        let tinted = GemMaterial::new_custom("tinted probe", 1.62, 0.01, 0.0, [0.3, 0.6, 0.9]);
        let tinted_ctx = RayMaterialContext {
            material: &tinted,
            lambdas,
            hero_idx: 0,
            c_axis: Vec3::Y,
            is_anisotropic: false,
            enable_internal_mode_coupling: true,
        };
        let tinted_cache = build_ray_wavelength_cache(&tinted_ctx);
        let mut tinted_out = stokes_in;
        apply_absorption_solved(
            &tinted_ctx,
            &tinted_cache,
            (k_hat, false, None),
            1.3,
            &mut tinted_out,
        );
        assert!(
            tinted_out.iter().any(|s| s.i < 0.7),
            "a stone with absorption bands must dim at least one channel"
        );
    }
}

/// [`channel_absorption_alphas_solved`] checked against the test-only DOP-blended
/// [`channel_absorption_alphas`].
mod assigned_mode_alpha_tests {
    use super::super::*;
    use crate::optics::{
        materials::{CrystalSystem, GemMaterial},
        raytracer::{refraction::build_ray_wavelength_cache, spectral_absorption},
    };

    /// (i) for an isotropic material the assigned-mode alphas equal the reference's
    /// output bit for bit when the reference gets an unpolarized Stokes vector. At `p == 0.0`
    /// the reference collapses exactly to its unpolarized term, which the isotropic branch
    /// computes directly.
    #[test]
    fn isotropic_material_assigned_alphas_match_reference_unpolarized_output_bit_for_bit() {
        let material = GemMaterial::new_custom("isotropic probe", 1.62, 0.01, 0.0, [0.3, 0.6, 0.9]);
        assert_eq!(
            material.crystal_system,
            CrystalSystem::Cubic,
            "test premise: birefringence_delta=0.0 must yield an isotropic material"
        );
        let lambdas: [f32; NUM_CHANNELS] = [420.0, 460.0, 500.0, 540.0, 580.0, 620.0, 660.0, 700.0];
        let ctx = RayMaterialContext {
            material: &material,
            lambdas,
            hero_idx: 0,
            c_axis: Vec3::Y,
            is_anisotropic: false,
            enable_internal_mode_coupling: true,
        };
        let cache = build_ray_wavelength_cache(&ctx);
        let k_hat = Vec3::new(0.3, -0.9, 0.2).normalize();
        let stokes_unpolarized = [StokesVector::unpolarized(1.0); NUM_CHANNELS];

        let reference_alphas =
            channel_absorption_alphas(&ctx, &cache, Vec3::ZERO, k_hat, &stokes_unpolarized);
        for is_extraordinary in [false, true] {
            let assigned_alphas =
                channel_absorption_alphas_solved(&ctx, &cache, k_hat, is_extraordinary, None);
            for k in 0..NUM_CHANNELS {
                assert_eq!(
                    reference_alphas[k].to_bits(),
                    assigned_alphas[k].to_bits(),
                    "channel {k} (is_extraordinary={is_extraordinary}): isotropic assigned alpha \
                     must equal the reference's unpolarized output bit-for-bit (reference={}, \
                     assigned={})",
                    reference_alphas[k],
                    assigned_alphas[k]
                );
            }
        }
    }

    /// (ii) With real Tourmaline data (strongly dichroic at 430 nm), a path perpendicular to
    /// `c_axis` reads the o-ray band sum in ordinary mode and the e-ray band sum in
    /// extraordinary mode.
    #[test]
    fn tourmaline_assigned_mode_alphas_read_o_and_e_ray_band_sums_perpendicular_to_c_axis() {
        const LAMBDA_NM: f32 = 430.0; // Fe2+-Ti4+ IVCT band, strongly dichroic at this wavelength
        let tourmaline =
            GemMaterial::by_name("Tourmaline").expect("Tourmaline must be a built-in material");
        let c_axis = tourmaline.c_axis; // Vec3::X, the documented cut-orientation override
        let alpha_o = spectral_absorption(&tourmaline.absorption.o_ray, LAMBDA_NM);
        let alpha_e = spectral_absorption(&tourmaline.absorption.e_ray, LAMBDA_NM);
        assert!(
            alpha_o > alpha_e * 2.0,
            "test premise: Tourmaline's o-ray must be substantially stronger than its e-ray at \
             430nm (o={alpha_o}, e={alpha_e})"
        );

        let propagation_dir = if c_axis.x.abs() > 0.9 {
            Vec3::Y
        } else {
            Vec3::X
        };
        assert!(
            propagation_dir.dot(c_axis).abs() < 1e-6,
            "test premise: propagation_dir must be exactly perpendicular to c_axis"
        );

        let lambdas = [LAMBDA_NM; NUM_CHANNELS];
        let ctx = RayMaterialContext {
            material: &tourmaline,
            lambdas,
            hero_idx: 0,
            c_axis,
            is_anisotropic: true,
            enable_internal_mode_coupling: true,
        };
        let cache = build_ray_wavelength_cache(&ctx);

        let ordinary_alphas =
            channel_absorption_alphas_solved(&ctx, &cache, propagation_dir, false, None);
        let extraordinary_alphas =
            channel_absorption_alphas_solved(&ctx, &cache, propagation_dir, true, None);
        for k in 0..NUM_CHANNELS {
            assert!(
                (ordinary_alphas[k] - alpha_o).abs() < 1e-4,
                "channel {k}: ordinary-mode alpha ({}) must equal the o-ray band sum ({alpha_o})",
                ordinary_alphas[k]
            );
            assert!(
                (extraordinary_alphas[k] - alpha_e).abs() < 1e-4,
                "channel {k}: extraordinary-mode alpha ({}) must equal the e-ray band sum \
                 ({alpha_e})",
                extraordinary_alphas[k]
            );
        }
    }

    /// (iii) the assigned-mode driver takes no Stokes parameter, so it cannot depend on
    /// the light's polarization. The test-only DOP blend does: two Stokes vectors with the same
    /// (Q, U) azimuth but different V give different alphas for a strongly dichroic
    /// extraordinary-mode path. A camera path's Stokes vector is importance, not the light's
    /// true state, and drifts in azimuth after internal reflections, so the blend is unsound.
    #[test]
    fn assigned_mode_alphas_have_no_stokes_dependence_unlike_the_test_only_dop_blend() {
        const LAMBDA_NM: f32 = 430.0;
        let tourmaline =
            GemMaterial::by_name("Tourmaline").expect("Tourmaline must be a built-in material");
        let c_axis = tourmaline.c_axis;
        let lambdas = [LAMBDA_NM; NUM_CHANNELS];
        let ctx = RayMaterialContext {
            material: &tourmaline,
            lambdas,
            hero_idx: 0,
            c_axis,
            is_anisotropic: true,
            enable_internal_mode_coupling: true,
        };
        let cache = build_ray_wavelength_cache(&ctx);
        // Oblique to c_axis, so `electric_field_direction`'s azimuth is well-defined and
        // the extraordinary mode is genuinely dichroic here.
        let k_hat = Vec3::new(0.4, 0.5, 0.767_2).normalize();
        let s_axis = k_hat.cross(c_axis).normalize();

        // Same (Q, U) -- same azimuth, same electric_field_direction -- different V.
        let stokes_low_dop = [StokesVector::new(1.0, 0.6, 0.3, 0.0); NUM_CHANNELS];
        let stokes_high_dop = [StokesVector::new(1.0, 0.6, 0.3, 0.7); NUM_CHANNELS];
        let blend_low = channel_absorption_alphas(&ctx, &cache, s_axis, k_hat, &stokes_low_dop);
        let blend_high = channel_absorption_alphas(&ctx, &cache, s_axis, k_hat, &stokes_high_dop);
        assert!(
            (blend_low[0] - blend_high[0]).abs() > 1e-4,
            "test premise: the test-only DOP-blended formula must actually be sensitive to a \
             Stokes V component that leaves the azimuth (Q, U) unchanged (low={}, high={})",
            blend_low[0],
            blend_high[0]
        );

        // The assigned-mode driver takes no Stokes parameter, so there is nothing to vary. Its
        // alpha is the quadratic form `alpha_o (1 - (e . c)^2) + alpha_e (e . c)^2` of a unit
        // E-field direction `e`, so it lies between the two principal coefficients. The
        // extraordinary mode's E-field lies in the `(k, c)` plane, close to the
        // projection of `c` perpendicular to `k` (`(e . c)^2` is about 0.84 here, the walk-off of
        // Tourmaline being a degree or so), so its alpha is nearer `alpha_e` than `alpha_o`.
        let alpha_o = spectral_absorption(&tourmaline.absorption.o_ray, LAMBDA_NM);
        let alpha_e = spectral_absorption(&tourmaline.absorption.e_ray, LAMBDA_NM);
        assert!(
            alpha_o > alpha_e * 2.0,
            "test premise: o-ray stronger than e-ray (o={alpha_o}, e={alpha_e})"
        );
        let assigned_alphas = channel_absorption_alphas_solved(&ctx, &cache, k_hat, true, None);
        let (low, high) = (alpha_e.min(alpha_o), alpha_e.max(alpha_o));
        for (k, &alpha) in assigned_alphas.iter().enumerate() {
            assert!(
                alpha >= low - 1e-4 && alpha <= high + 1e-4,
                "channel {k}: alpha {alpha} must lie between the principal coefficients \
                 {low} and {high}"
            );
            assert!(
                (alpha - alpha_e).abs() < (alpha - alpha_o).abs(),
                "channel {k}: the extraordinary mode's alpha {alpha} must be nearer alpha_e \
                 ({alpha_e}) than alpha_o ({alpha_o})"
            );
        }
    }
}

/// [`spectral_absorption_x8`] against [`spectral_absorption`].
mod eight_channel_sum_tests {
    use super::super::*;
    use crate::optics::{
        absorption::{AbsorptionBand, BandShape},
        materials::GemMaterial,
    };

    /// The eight-channel sum is the scalar sum per channel up to the few ULP of the vector
    /// exponential, for wavelength-shaped and energy-shaped band lists, and exactly zero for an
    /// empty list.
    #[test]
    fn the_eight_channel_sum_matches_the_scalar_sum() {
        let energy_shaped = GemMaterial::all_materials()
            .into_iter()
            .find(|m| {
                m.absorption
                    .o_ray
                    .iter()
                    .any(|band| band.shape == BandShape::GaussianEnergy)
            })
            .expect("some built-in material has energy-shaped bands");
        let materials = [
            GemMaterial::by_name("Zircon").expect("Zircon is built in"),
            GemMaterial::by_name("Sapphire").expect("Sapphire is built in"),
            energy_shaped,
        ];
        let mut state = 0x2545_F491_u32;
        let mut unit = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            f32::from(u16::try_from(state >> 16).expect("sixteen bits")) / 65_536.0
        };
        let sets: Vec<[f32; NUM_CHANNELS]> = (0..500)
            .map(|_| std::array::from_fn(|_| unit().mul_add(400.0, 380.0)))
            .collect();
        for material in &materials {
            let tensor = &material.absorption;
            for bands in [&tensor.o_ray, &tensor.e_ray] {
                for lambdas in &sets {
                    let wide = spectral_absorption_x8(bands, lambdas);
                    for (k, &lambda) in lambdas.iter().enumerate() {
                        let scalar = spectral_absorption(bands, lambda);
                        let tolerance = if scalar < 1e-6 { 1e-12 } else { 4e-6 * scalar };
                        assert!(
                            (wide[k] - scalar).abs() <= tolerance,
                            "{} channel {k} at {lambda} nm: {} vs {scalar}",
                            material.name,
                            wide[k]
                        );
                    }
                }
            }
        }
        assert_eq!(spectral_absorption_x8(&[], &sets[0]), [0.0; NUM_CHANNELS]);
    }

    /// Far bands add exact zeros and no value is a denormal number.
    #[test]
    fn far_bands_contribute_exactly_zero() {
        let zircon = GemMaterial::by_name("Zircon").expect("Zircon is built in");
        let mut state = 0x9E37_79B9_u32;
        let mut unit = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            f32::from(u16::try_from(state >> 16).expect("sixteen bits")) / 65_536.0
        };
        let sets: Vec<[f32; NUM_CHANNELS]> = (0..500)
            .map(|_| std::array::from_fn(|_| unit().mul_add(400.0, 380.0)))
            .collect();
        for bands in [&zircon.absorption.o_ray, &zircon.absorption.e_ray] {
            for lambdas in &sets {
                for value in spectral_absorption_x8(bands, lambdas) {
                    assert!(
                        value == 0.0 || value >= f32::MIN_POSITIVE,
                        "{value} is a denormal number"
                    );
                }
            }
        }
        let line = [AbsorptionBand::energy(600.0, 100.0, 0.5)];
        let far = [380.0, 400.0, 420.0, 440.0, 460.0, 480.0, 490.0, 495.0];
        assert_eq!(spectral_absorption_x8(&line, &far), [0.0; NUM_CHANNELS]);
    }
}

mod frame_rotation_sign_tests {
    use super::super::*;
    use crate::optics::polarization::StokesVector;

    /// Two bounces with the same plane of incidence (parallel normals) must give psi ~= 0:
    /// no Q/U mixing when the frame has not turned.
    #[test]
    fn same_plane_of_incidence_gives_zero_psi() {
        let prev_normal = Vec3::new(0.0, 0.0, 1.0);
        let current_normal = Vec3::new(0.0, 0.0, 1.0);
        let axis = Vec3::new(1.0, 0.0, 0.0);
        let psi = signed_frame_rotation_psi(prev_normal, current_normal, axis);
        assert!(
            psi.abs() < 1e-5,
            "psi should be ~0 for identical plane-of-incidence normals (got {psi})"
        );
    }

    /// Swapping the previous and current normals must flip the sign of psi, which an
    /// unsigned angle cannot represent.
    #[test]
    fn reversing_plane_normal_order_flips_psi_sign() {
        // Two plane-of-incidence normals at a genuine angle to each other, and a
        // propagation axis with a nonzero component along their cross product so the
        // sign is well-defined (not a degenerate coplanar case).
        let normal_a = Vec3::new(1.0, 0.0, 0.0);
        let normal_b = Vec3::new(0.0, 1.0, 0.0).normalize();
        let axis = Vec3::new(0.0, 0.0, 1.0);

        let psi_forward = signed_frame_rotation_psi(normal_a, normal_b, axis);
        let psi_reversed = signed_frame_rotation_psi(normal_b, normal_a, axis);

        assert!(
            psi_forward.abs() > 0.1,
            "psi_forward should be a genuine nonzero rotation (got {psi_forward})"
        );
        assert!(
            (psi_forward + psi_reversed).abs() < 1e-4,
            "reversing the normal order should flip the sign of psi (forward={psi_forward}, reversed={psi_reversed})"
        );
    }

    /// A surface normal that is oblique to `k` and whose plane-of-incidence normal
    /// (`k x normal`, normalised) is `plane`, which must be perpendicular to `k`.
    fn oblique_normal_with_plane(plane: Vec3, k: Vec3) -> Vec3 {
        plane.cross(k) * 0.8 + k * 0.6
    }

    #[test]
    fn normal_incidence_rotates_the_previous_stokes_reference_into_the_pole_basis() {
        let (q, u, v) = (0.6f32, 0.3f32, 0.1f32);
        for angle in [0.0f32, 0.35, 2.0] {
            let previous = Vec3::new(angle.cos(), angle.sin(), 0.0);
            let mut stokes = [StokesVector::new(1.0, q, u, v); NUM_CHANNELS];
            let plane =
                rotate_stokes_to_plane_of_incidence(Vec3::Z, -Vec3::Z, Some(previous), &mut stokes);
            assert_eq!(plane, Vec3::Y);
            let (sin, cos) = (2.0 * (std::f32::consts::FRAC_PI_2 - angle)).sin_cos();
            for s in stokes {
                assert_eq!(s.i, 1.0);
                assert!((s.q - cos.mul_add(q, sin * u)).abs() < 1e-6);
                assert!((s.u - cos.mul_add(u, -(sin * q))).abs() < 1e-6);
                assert_eq!(s.v, v);
                assert!((s.q.mul_add(s.q, s.u * s.u) - q.mul_add(q, u * u)).abs() < 1e-6);
            }
        }
    }

    /// Two oblique planes of incidence whose normals differ by the known angle `psi`
    /// rotate (Q, U) analytically: `Q' = cos 2psi Q + sin 2psi U`,
    /// `U' = -sin 2psi Q + cos 2psi U`, with `I` and `V` untouched. The bound 1e-6 is about
    /// eight ULP at these magnitudes (all components are at most 1).
    #[test]
    fn oblique_planes_rotate_q_and_u_by_twice_the_plane_angle() {
        let k = Vec3::new(0.0, 0.0, 1.0);
        let prev = Vec3::X;
        let (q, u) = (0.6f32, 0.3f32);
        for psi in [0.4f32, -0.4, 1.1, -0.9] {
            let current = Vec3::new(psi.cos(), psi.sin(), 0.0);
            let normal = oblique_normal_with_plane(current, k);
            let mut stokes = [StokesVector::new(1.0, q, u, 0.1); NUM_CHANNELS];
            let returned = rotate_stokes_to_plane_of_incidence(k, normal, Some(prev), &mut stokes);
            assert!(
                (returned - current).length() < 1e-6,
                "psi {psi}: plane normal {returned:?}, want {current:?}"
            );
            let (s2, c2) = (2.0 * psi).sin_cos();
            let want = StokesVector::new(1.0, c2.mul_add(q, s2 * u), c2.mul_add(u, -s2 * q), 0.1);
            for s in stokes {
                assert!(
                    (s.i - want.i).abs() < 1e-6
                        && (s.q - want.q).abs() < 1e-6
                        && (s.u - want.u).abs() < 1e-6
                        && (s.v - want.v).abs() < 1e-6,
                    "psi {psi}: got {s:?}, want {want:?}"
                );
            }
        }
    }

    /// Mirroring the sign of psi (the plane turned the other way about `k`) keeps `Q'`
    /// and flips `U'` for a vector with `U = 0`: a frame rotation that was transposed (R(-psi))
    /// would swap the two results.
    #[test]
    fn mirroring_the_plane_angle_flips_the_rotated_u() {
        let k = Vec3::new(0.0, 0.0, 1.0);
        let rotated = |psi: f32| {
            let current = Vec3::new(psi.cos(), psi.sin(), 0.0);
            let normal = oblique_normal_with_plane(current, k);
            let mut stokes = [StokesVector::new(1.0, 0.6, 0.0, 0.0); NUM_CHANNELS];
            rotate_stokes_to_plane_of_incidence(k, normal, Some(Vec3::X), &mut stokes);
            stokes[0]
        };
        let (forward, mirrored) = (rotated(0.4), rotated(-0.4));
        assert!((forward.q - mirrored.q).abs() < 1e-6);
        assert!(
            forward.u < -0.1 && mirrored.u > 0.1,
            "U' must flip with the sign of psi: forward {forward:?}, mirrored {mirrored:?}"
        );
        assert!((forward.u + mirrored.u).abs() < 1e-6);
    }

    /// Sanity check that the recovered angle actually matches the geometric angle
    /// between the two normals (90 degrees here), not just that it's nonzero.
    #[test]
    fn psi_magnitude_matches_geometric_angle_between_normals() {
        let normal_a = Vec3::new(1.0, 0.0, 0.0);
        let normal_b = Vec3::new(0.0, 1.0, 0.0);
        let axis = Vec3::new(0.0, 0.0, 1.0);
        let psi = signed_frame_rotation_psi(normal_a, normal_b, axis);
        assert!(
            (psi.abs() - std::f32::consts::FRAC_PI_2).abs() < 1e-4,
            "psi magnitude should match the 90 degree angle between the normals (got {})",
            psi.to_degrees()
        );
    }
}
