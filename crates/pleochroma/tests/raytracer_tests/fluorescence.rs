//! Fluorescence tests, with the lamps that excite it.
//!
//! An empty `Fluorescence` traces bit-identically to the plain path, the transport conserves
//! energy, a ruby glows red under the 365 nm lamp (and not when quenched), the 395 nm lamp
//! lights a non-fluorescent stone only faintly, and a fluorescent trace is deterministic.
//!
//! The emitters are hand-built (a ruby-like Cr3+ emitter: excitation bands at 410 nm and
//! 556 nm of 3500 and 2800 cm^-1 FWHM, the 694 nm R line of 2 nm FWHM, `Phi = 0.9`); the
//! chromophore-recipe route to them is tested with the recipe code.

use glam::Vec3;
use pleochroma::{
    color::cie1931::CIE_1931_Y_INTEGRAL_5NM,
    geometry::{StoneGeometry, cuts::StandardGemCuts},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        chromophore::{ChromophoreCatalogue, ColorRecipe, resolve, resolve_fluorescence},
        fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, LightingPreset, Ray, TraceRay, cie_1931_cmf,
            intersect_polyhedron, trace_spectral_ray, trace_spectral_ray_geom,
        },
    },
    renderer::{
        env_map::{EnvironmentMap, rgb_to_spectral_radiance},
        gpu_backend::scene_routes_to_gpu,
    },
};

use crate::fixtures::furnace_mean_xyz;

/// Excitation bands of the ruby-like emitter (and of the ruby-like stone, so that what
/// absorbs is what glows), `peak` per mm.
fn ruby_bands(peak: f32) -> Vec<AbsorptionBand> {
    vec![
        AbsorptionBand::energy(410.0, 3500.0, peak),
        AbsorptionBand::energy(556.0, 2800.0, peak),
    ]
}

/// A corundum-like stone (n = 1.77, isotropic) with the ruby-like absorption bands.
fn ruby_stone(peak: f32) -> GemMaterial {
    GemMaterial::new_custom("Ruby-like", 1.77, 0.012, 0.0, [0.0, 0.0, 0.0])
        .with_chromophore_absorption(AbsorptionTensor::isotropic(ruby_bands(peak)))
}

/// The hand-built ruby-like emitter with quantum yield `phi`.
fn ruby_emitter(phi: f32, peak: f32) -> FluorescentEmitter {
    FluorescentEmitter {
        excitation: ruby_bands(peak),
        emission: vec![EmissionBand::new(694.0, 2.0, 1.0)],
        quantum_yield: phi,
    }
}

/// CIELAB hue angle (degrees) of an XYZ color, with the color scaled to a relative
/// luminance of 0.4 first (the image's absolute scale is arbitrary) against the D65 white.
fn lab_hue_deg(xyz: Vec3) -> f32 {
    let scale = 0.4 / xyz.y;
    let (rel_x, rel_y, rel_z) = (xyz.x * scale / 0.950_47, 0.4, xyz.z * scale / 1.088_83);
    let lab_f = |ratio: f32| {
        if ratio > 216.0 / 24_389.0 {
            ratio.cbrt()
        } else {
            (24_389.0f32 / 27.0).mul_add(ratio, 16.0) / 116.0
        }
    };
    let a_star = 500.0 * (lab_f(rel_x) - lab_f(rel_y));
    let b_star = 200.0 * (lab_f(rel_y) - lab_f(rel_z));
    b_star.atan2(a_star).to_degrees().rem_euclid(360.0)
}

/// Mean XYZ of the 12 x 12 furnace-camera image of the round brilliant, `spp` samples a
/// pixel.
fn render_mean(
    material: &GemMaterial,
    fluorescence: &Fluorescence,
    lighting: LightingPreset,
    spp: u32,
    salt: u32,
) -> Vec3 {
    let planes = StandardGemCuts::standard_round_brilliant();
    let environment = lighting.studio(1.0, 0.4, 0.35);
    furnace_mean_xyz(spp, salt, |ray, seed, hero| {
        trace_spectral_ray_geom(
            TraceRay {
                initial_ray: ray,
                max_bounces: 12,
                environment,
                rng_seed: seed,
                hero_rand: hero,
            },
            StoneGeometry::planes_only(&planes),
            material,
            fluorescence,
            None,
        )
    })
    .0
}

/// An empty `Fluorescence` (the shared one, a default one, or a `new` of no emitters) traces
/// bit-identically to the plain entry point, for the comb and a lamp alike. The GPU route
/// is taken for every non-UV preset the material supports.
#[test]
fn empty_fluorescence_is_bit_identical_and_routes_as_before() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::ruby();
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let default = Fluorescence::default();
    let none = [
        Fluorescence::none(),
        &default,
        &Fluorescence::new(Vec::new()),
    ];
    for lighting in [
        LightingPreset::Daylight,
        LightingPreset::LightTent,
        LightingPreset::UvLamp365,
    ] {
        let environment = lighting.studio(1.0, 0.4, 0.35);
        let mut compared = 0;
        for (i, (ix, iy)) in [(5.0, 5.0), (6.0, 7.0), (3.0, 9.0), (8.0, 4.0)]
            .into_iter()
            .enumerate()
        {
            let ray = camera.generate_ray(ix, iy, 12.0, 12.0, 0.5, 0.5);
            for s in 0..32u32 {
                let seed = pleochroma::optics::raytracer::hash_u32(
                    s ^ (u32::try_from(i).expect("a loop index fits in u32") << 8),
                );
                let hero = pleochroma::optics::raytracer::unit_from_u32(
                    pleochroma::optics::raytracer::hash_u32(seed),
                );
                let trace_ray = TraceRay {
                    initial_ray: ray,
                    max_bounces: 12,
                    environment,
                    rng_seed: seed,
                    hero_rand: hero,
                };
                let plain = trace_spectral_ray(trace_ray, &planes, &material, None);
                for fl in none {
                    let with = trace_spectral_ray_geom(
                        trace_ray,
                        StoneGeometry::planes_only(&planes),
                        &material,
                        fl,
                        None,
                    );
                    assert_eq!(
                        [plain.x.to_bits(), plain.y.to_bits(), plain.z.to_bits()],
                        [with.x.to_bits(), with.y.to_bits(), with.z.to_bits()],
                        "{lighting:?} seed {seed}"
                    );
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, 4 * 32 * 3);
    }

    // Routing: unchanged for every existing preset, and false for the UV lamps.
    let stone = StoneGeometry::planes_only(&planes);
    for preset in LightingPreset::ALL {
        assert_eq!(
            scene_routes_to_gpu(&material, stone, Fluorescence::none(), preset),
            material.gpu_supported() && !preset.is_uv_lamp(),
            "{preset:?}"
        );
    }
}

/// Energy balance: the emitted light matches the absorbed energy times the Stokes factor.
///
/// A colorless n = 1 stone absorbs through a 450 nm band in a uniform furnace. It has no
/// refraction or Fresnel losses, so the camera ray goes straight through. Its `Phi = 1` emitter
/// has an emission spectrum equal to its excitation. In the optically thin limit the excess
/// radiance over the non-fluorescent render is
/// `chord * Phi f(l_em) Int_{300}^{l_em} alpha(l) (l / l_em) L(l) dl`, the absorbed energy times
/// the `lambda_ex / lambda_em` Stokes factor. The measured sum must match that to 12 % (sampling
/// noise about 4 %, thin-limit bias about 3 %). A transport that doubled the vertex weight would
/// measure about twice the expectation and fail this test.
///
/// The expectation is built from the analytic bands and the environment's spectral
/// reconstruction, with no crate band table.
#[test]
fn furnace_emission_energy_matches_absorbed_energy_times_the_stokes_factor() {
    const ALPHA_PEAK: f32 = 0.02;
    const SIGMA_NM: f32 = 25.0;
    const SAMPLES_PER_WAVELENGTH: u32 = 4000;
    let band = AbsorptionBand::new(450.0, SIGMA_NM, ALPHA_PEAK);
    let stone = GemMaterial::new_custom("n = 1 absorber", 1.0, 0.0, 0.0, [0.0, 0.0, 0.0])
        .with_chromophore_absorption(AbsorptionTensor::isotropic(vec![band]));
    let emitter = |phi: f32| FluorescentEmitter {
        excitation: vec![band],
        emission: vec![EmissionBand::new(450.0, SIGMA_NM * 2.354_82, 1.0)],
        quantum_yield: phi,
    };
    let glowing = Fluorescence::new(vec![emitter(1.0)]);
    let dark = Fluorescence::new(vec![emitter(0.0)]);
    let env_map = EnvironmentMap::uniform(1, 1, [1.0, 1.0, 1.0]);
    let environment = EnvironmentSource::hdr(&env_map);
    let planes = StandardGemCuts::standard_round_brilliant();
    let geom = StoneGeometry::planes_only(&planes);

    // The central camera ray of the near-profile furnace view (it enters a crown facet near the
    // girdle), and its chord through the stone, from the real intersections.
    let ray = Camera::new(0.35, 0.28, 5.0, 18.0)
        .expect("a fixed pose is a valid camera")
        .generate_ray(6.0, 6.0, 12.0, 12.0, 0.5, 0.5);
    let entry = intersect_polyhedron(ray, &planes).expect("the central ray hits the stone");
    let inside = Ray {
        origin: ray.origin + (entry.t + 1e-4) * ray.dir,
        dir: ray.dir,
    };
    let exit = intersect_polyhedron(inside, &planes).expect("and leaves it");
    let chord = exit.t + 1e-4;
    assert!(chord > 0.5, "chord {chord}");

    // Spectral radiance at `lambda`, one estimate per seed, from the traced XYZ: with every
    // channel at one wavelength, Y = Y-bar(l) * L(l) * 400 / CIE_1931_Y_INTEGRAL_5NM
    // (106.85546875; times the sample weight). The same seeds drive the glowing and the dark
    // render, so a stochastic event shared by both (the small Fresnel reflection at the entry
    // facet, which sends a path straight back out) cancels in their difference.
    let radiance_samples = |fluorescence: &Fluorescence, lambda: f32, samples: u32| -> Vec<f64> {
        let hero = if fluorescence.emitters()[0].quantum_yield > 0.0 {
            // First half of the mixture: the uniform branch, `lambda = 380 + 800 hero`.
            (lambda - 380.0) / 800.0
        } else {
            (lambda - 380.0) / 400.0
        };
        let (check, weight) = fluorescence.camera_wavelength(hero);
        assert!((check - lambda).abs() < 1e-3, "{check} vs {lambda}");
        let y_bar = f64::from(cie_1931_cmf(lambda).y);
        (0..samples)
            .map(|s| {
                let seed = pleochroma::optics::raytracer::hash_u32(s ^ 0x464C_5543);
                let xyz = trace_spectral_ray_geom(
                    TraceRay {
                        initial_ray: ray,
                        max_bounces: 8,
                        environment,
                        rng_seed: seed,
                        hero_rand: hero,
                    },
                    geom,
                    &stone,
                    fluorescence,
                    None,
                );
                f64::from(xyz.y)
                    / (f64::from(weight) * y_bar * 400.0 / f64::from(CIE_1931_Y_INTEGRAL_5NM))
            })
            .collect()
    };

    let alpha = |l: f32| band.evaluate(l);
    let sigma_em = SIGMA_NM;
    let f_em = |l: f32| {
        (-0.5 * ((l - 450.0) / sigma_em).powi(2)).exp()
            / (sigma_em * (2.0 * std::f32::consts::PI).sqrt())
    };

    let mut measured = 0.0f64;
    let mut expected = 0.0f64;
    for lambda_nm in (400u16..=520).step_by(10) {
        let lambda = f32::from(lambda_nm);
        let with_glow = radiance_samples(&glowing, lambda, SAMPLES_PER_WAVELENGTH);
        let baseline = radiance_samples(&dark, lambda, SAMPLES_PER_WAVELENGTH);
        measured += with_glow
            .iter()
            .zip(&baseline)
            .map(|(g, d)| g - d)
            .sum::<f64>()
            / f64::from(SAMPLES_PER_WAVELENGTH);

        // Independent of the crate's band tables: the analytic bands in 0.1 nm steps, weighted
        // by the environment's own spectral reconstruction (`rgb_to_spectral_radiance`).
        let steps = (lambda_nm - 300) * 10;
        let inner: f64 = (0..steps)
            .map(|i| {
                let l = (f32::from(i) + 0.5).mul_add(0.1, 300.0);
                f64::from(alpha(l))
                    * f64::from(l / lambda)
                    * f64::from(rgb_to_spectral_radiance([1.0, 1.0, 1.0], l))
                    * 0.1
            })
            .sum();
        expected = (f64::from(chord) * f64::from(f_em(lambda))).mul_add(inner, expected);
    }
    let rel = (measured - expected) / expected;
    eprintln!("furnace emission: measured {measured:.5e}, expected {expected:.5e}, rel {rel:+.4}");
    assert!(
        rel.abs() < 0.12,
        "measured emitted radiance {measured:.5e} vs the analytic {expected:.5e} ({rel:+.3})"
    );
}

/// Ruby under the 365 nm lamp. The ruby-like stone with its emitter renders with hue `h_ab`
/// in [0, 40] degrees (the red R line) and more than ten times the luminance of the same stone
/// with `Phi = 0`. Quenching by Fe follows `Phi_eff = Phi_0 / (1 + (c / c_half)^n)`: 1.0 wt%
/// `FeO` against `c_half = 0.2`, `n = 2` leaves 3.5 % of the yield, and the luminance falls
/// below 10 % of the unquenched render. The quench law is evaluated in this test and only its
/// effect on the render is checked; the recipe test below covers the real route.
#[test]
fn ruby_glows_red_under_the_365nm_lamp_and_quenching_dims_it() {
    const SPP: u32 = 640;
    let stone = ruby_stone(2.0);
    let lamp = LightingPreset::UvLamp365;
    let glowing = Fluorescence::new(vec![ruby_emitter(0.9, 2.0)]);
    let zero_yield = Fluorescence::new(vec![ruby_emitter(0.0, 2.0)]);
    let fe_over_half = 1.0f32 / 0.2;
    let quenched_phi = 0.9 / fe_over_half.mul_add(fe_over_half, 1.0);
    let quenched = Fluorescence::new(vec![ruby_emitter(quenched_phi, 2.0)]);

    let with = render_mean(&stone, &glowing, lamp, SPP, 0x5255_4259);
    let without = render_mean(&stone, &zero_yield, lamp, SPP, 0x5255_4259);
    let dimmed = render_mean(&stone, &quenched, lamp, SPP, 0x5255_4259);
    let hue = lab_hue_deg(with);
    eprintln!(
        "ruby under UV 365: with Phi=0.9 XYZ {with:?} (Y {:.4e}), hue {hue:.1} deg; \
         Phi=0 Y {:.4e}; quenched (Phi {quenched_phi:.4}) Y {:.4e}; ratios {:.1}x and {:.4}",
        with.y,
        without.y,
        dimmed.y,
        with.y / without.y.max(1e-30),
        dimmed.y / with.y
    );
    assert!(with.y > 0.0 && with.is_finite(), "{with:?}");
    assert!((0.0..=40.0).contains(&hue), "hue {hue}");
    assert!(
        with.y > 10.0 * without.y,
        "luminance {} must exceed ten times the Phi = 0 render {}",
        with.y,
        without.y
    );
    assert!(
        dimmed.y < 0.1 * with.y,
        "the quenched render {} must be under 10 % of the unquenched {}",
        dimmed.y,
        with.y
    );
}

/// `host_material` with the absorption of `recipe` (resolved from the catalogue, per mm) at
/// the 3.5 mm per model unit scale of a 7 mm stone, and the fluorescence the same recipe
/// resolves to: what a physics-mode custom material renders with.
fn recipe_stone(host_material: GemMaterial, recipe: &ColorRecipe) -> (GemMaterial, Fluorescence) {
    let catalogue = ChromophoreCatalogue::global();
    let (tensor, _) = resolve(recipe, catalogue).expect("the recipe resolves");
    (
        host_material
            .with_chromophore_absorption(tensor)
            .with_absorption_path_scale(3.5),
        resolve_fluorescence(catalogue, recipe),
    )
}

/// `fluorescence` with every emitter's quantum yield set to zero (the same stone, not glowing).
fn without_yield(fluorescence: &Fluorescence) -> Fluorescence {
    Fluorescence::new(
        fluorescence
            .emitters()
            .iter()
            .cloned()
            .map(|e| FluorescentEmitter {
                quantum_yield: 0.0,
                ..e
            })
            .collect(),
    )
}

/// Ruby through the recipe route: corundum + 0.5 wt% `Cr2O3`, resolved by
/// `resolve_fluorescence`, glows red under the 365 nm lamp (hue `h_ab` in [0, 40] degrees,
/// more than ten times the luminance of the `Phi = 0` render), and 1.0 wt% `FeO` added to
/// the recipe takes the glow below 10 % of the unquenched render.
#[test]
fn recipe_ruby_glows_red_under_the_365nm_lamp_and_iron_quenches_it() {
    const SPP: u32 = 320;
    let catalogue = ChromophoreCatalogue::global();
    let host = catalogue.host("corundum").expect("corundum");
    let fe_per_wt_pct_feo = host.n_site_for_unit("wt_pct_oxide:FeO")
        / host.n_site_for_unit(&host.element_unit("Fe").expect("Fe unit"));
    let mut ruby = ColorRecipe::new("corundum", catalogue.data_version);
    ruby.set_amount("Cr", 0.5);
    let mut iron = ruby.clone();
    iron.set_amount("Fe", fe_per_wt_pct_feo);

    let lamp = LightingPreset::UvLamp365;
    let (stone, glowing) = recipe_stone(GemMaterial::ruby(), &ruby);
    let (iron_stone, quenched) = recipe_stone(GemMaterial::ruby(), &iron);
    assert_eq!(glowing.emitters().len(), 1);
    let with = render_mean(&stone, &glowing, lamp, SPP, 0x5255_5243);
    let without = render_mean(&stone, &without_yield(&glowing), lamp, SPP, 0x5255_5243);
    let dimmed = render_mean(&iron_stone, &quenched, lamp, SPP, 0x5255_5243);
    let hue = lab_hue_deg(with);
    eprintln!(
        "recipe ruby under UV 365: hue {hue:.1}, Y {:.4e}, Phi=0 Y {:.4e}, with FeO 1 wt% Y {:.4e}",
        with.y, without.y, dimmed.y
    );
    assert!(with.y > 0.0 && with.is_finite(), "{with:?}");
    assert!((0.0..=40.0).contains(&hue), "hue {hue}");
    assert!(with.y > 10.0 * without.y, "{} vs {}", with.y, without.y);
    assert!(dimmed.y < 0.1 * with.y, "{} vs {}", dimmed.y, with.y);
}

/// The light a diamond's N3 centre (nitrogen aggregates, the recipe's `N`) emits under the
/// 365 nm lamp is blue: hue `h_ab` in [230, 290] degrees.
///
/// The hue is taken from the emitted light alone: the render with the emitter less the render
/// of the same stone with the yield set to zero. The whole image also holds the lamp's own
/// violet tail on the facets, which is no part of the glow.
#[test]
#[ignore = "slow in debug: two renders of 12 x 12 pixels x 1024 samples of a faintly glowing stone"]
fn recipe_diamond_n3_glows_blue_under_the_365nm_lamp() {
    const SPP: u32 = 1024;
    const SALT: u32 = 0x4433_4e33;
    let catalogue = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("diamond", catalogue.data_version);
    recipe.set_amount("N", 1500.0);
    let (stone, glowing) = recipe_stone(GemMaterial::diamond(), &recipe);
    assert_eq!(glowing.emitters().len(), 1, "the N3 centre");
    let lamp = LightingPreset::UvLamp365;
    let with = render_mean(&stone, &glowing, lamp, SPP, SALT);
    let without = render_mean(&stone, &without_yield(&glowing), lamp, SPP, SALT);
    let emitted = with - without;
    let hue = lab_hue_deg(emitted);
    eprintln!(
        "recipe diamond N3 under UV 365: XYZ {with:?}, Phi=0 XYZ {without:?}, emitted {emitted:?}, \
         hue of the emitted light {hue:.1}, hue of the image {:.1}",
        lab_hue_deg(with)
    );
    assert!(with.y > 0.0 && with.is_finite(), "{with:?}");
    assert!(
        emitted.y > 0.0 && emitted.is_finite(),
        "the emitter adds no light: {emitted:?}"
    );
    assert!((230.0..=290.0).contains(&hue), "hue {hue}");
}

/// The 395 nm LED lights a non-fluorescent stone faintly (its tail reaches
/// 380-420 nm): the mean luminance is positive, below 5 % of Daylight's, and violet.
#[test]
fn uv395_lamp_lights_a_non_fluorescent_stone_only_faintly() {
    let diamond = GemMaterial::diamond();
    let none = Fluorescence::none();
    let uv = render_mean(&diamond, none, LightingPreset::UvLamp395, 96, 0x5556_3935);
    let day = render_mean(&diamond, none, LightingPreset::Daylight, 96, 0x5556_3935);
    eprintln!(
        "UV 395 Y {:.4e}, Daylight Y {:.4e}, ratio {:.2e}",
        uv.y,
        day.y,
        uv.y / day.y
    );
    assert!(uv.is_finite() && uv.y > 0.0, "{uv:?}");
    assert!(uv.y < 0.05 * day.y, "{} vs {}", uv.y, day.y);
    assert!(uv.z > uv.y && uv.z > uv.x, "violet, not white: {uv:?}");
}

#[test]
fn non_zero_fluorescence_changes_the_output() {
    // The same stone, rays and seeds with the emitter's yield at 0.9 and
    // at 0. Every path with the yield at 0 equals the plain trace, so any difference is the
    // emitter; the mean over the paths that differ is positive.
    let planes = StandardGemCuts::standard_round_brilliant();
    let stone = ruby_stone(2.0);
    let glowing = Fluorescence::new(vec![ruby_emitter(0.9, 2.0)]);
    let dark = Fluorescence::new(vec![ruby_emitter(0.0, 2.0)]);
    let environment = LightingPreset::UvLamp365.studio(1.0, 0.4, 0.35);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let ray = camera.generate_ray(6.0, 6.0, 12.0, 12.0, 0.5, 0.5);
    let trace = |fl: &Fluorescence, seed: u32, hero: f32| {
        trace_spectral_ray_geom(
            TraceRay {
                initial_ray: ray,
                max_bounces: 12,
                environment,
                rng_seed: seed,
                hero_rand: hero,
            },
            StoneGeometry::planes_only(&planes),
            &stone,
            fl,
            None,
        )
    };
    let mut glow = 0.0f64;
    let mut changed = 0usize;
    for s in 0..4000u32 {
        let seed = pleochroma::optics::raytracer::hash_u32(s);
        let hero = 0.5 + (s as f32 + 0.5) / 8000.0;
        let (with, without) = (trace(&glowing, seed, hero), trace(&dark, seed, hero));
        if with != without {
            changed += 1;
            glow += f64::from(with.y - without.y);
        }
    }
    assert!(changed > 0, "a non-zero yield changes no path");
    assert!(
        glow > 0.0,
        "the emitter must add light, not remove it: {glow}"
    );
}

/// The same seed gives the same bits, fluorescent or not; another seed does not.
#[test]
fn fluorescent_traces_are_deterministic() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let stone = ruby_stone(2.0);
    let fluorescence = Fluorescence::new(vec![ruby_emitter(0.9, 2.0)]);
    let again = fluorescence.clone();
    let environment = LightingPreset::UvLamp365.studio(1.0, 0.4, 0.35);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let ray = camera.generate_ray(6.0, 6.0, 12.0, 12.0, 0.5, 0.5);
    let trace = |fl: &Fluorescence, seed: u32, hero: f32| {
        trace_spectral_ray_geom(
            TraceRay {
                initial_ray: ray,
                max_bounces: 12,
                environment,
                rng_seed: seed,
                hero_rand: hero,
            },
            StoneGeometry::planes_only(&planes),
            &stone,
            fl,
            None,
        )
    };
    let mut any_signal = false;
    let mut any_difference = false;
    for s in 0..4000u32 {
        let seed = pleochroma::optics::raytracer::hash_u32(s);
        // Heroes in the mixture's second half, which lands on the emission line.
        let hero = 0.5 + (s as f32 + 0.5) / 8000.0;
        let a = trace(&fluorescence, seed, hero);
        let b = trace(&again, seed, hero);
        assert_eq!(
            [a.x.to_bits(), a.y.to_bits(), a.z.to_bits()],
            [b.x.to_bits(), b.y.to_bits(), b.z.to_bits()]
        );
        any_signal |= a.y > 0.0;
        any_difference |= trace(&fluorescence, seed ^ 0x9E37, hero) != a;
    }
    assert!(any_signal, "some of the 4000 paths must carry light");
    assert!(any_difference, "another seed must give another result");
}
