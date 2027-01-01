//! Shared scene bank for event-wavefront comparison and diagnostics.

use crate::{
    geometry::GpuFacetPlane,
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, FacetFinish, LightingPreset, camera::FACE_UP_PITCH,
            surface::SurfaceScene,
        },
    },
    renderer::{
        env_map::EnvironmentMap,
        gpu::frame::{GpuFrameScene, classify_material, material_class},
        gpu_backend::{GpuSceneDecline, admission},
    },
};

pub(super) const SIDE: u32 = 32;

/// One scene of the equivalence run.
pub struct TestCase<'a> {
    pub name: &'static str,
    pub material: GemMaterial,
    pub finishes: &'a [FacetFinish],
    pub env: EnvironmentSource<'a>,
    pub max_bounces: u32,
    camera: Option<Camera>,
}

impl TestCase<'_> {
    pub(super) fn scene<'a>(
        &'a self,
        default_camera: &'a Camera,
        planes: &'a [GpuFacetPlane],
    ) -> GpuFrameScene<'a> {
        GpuFrameScene {
            camera: self.camera.as_ref().unwrap_or(default_camera),
            width: SIDE,
            height: SIDE,
            planes,
            facet_finishes: self.finishes,
            material: &self.material,
            max_bounces: self.max_bounces,
            environment: self.env,
        }
    }

    pub(super) fn material_features(&self) -> u32 {
        classify_material(&self.material) & material_class::FEATURE_MASK
    }

    pub(super) fn kernel_class(&self, class: u32) -> u32 {
        class | self.material_features()
    }
}

/// Validate the same scenes and forced classes that the two GPU runners will dispatch.
pub(super) fn preflight(
    cases: &[TestCase<'_>],
    class: u32,
    camera: &Camera,
    planes: &[GpuFacetPlane],
) -> Result<(), (&'static str, GpuSceneDecline)> {
    for case in cases {
        let scene = case.scene(camera, planes);
        admission::admit(&scene, &[], SurfaceScene::IDEAL, None)
            .and_then(|_| admission::check_material_class(scene.material, case.kernel_class(class)))
            .map_err(|why| (case.name, why))?;
    }
    Ok(())
}

const fn case<'a>(
    name: &'static str,
    material: GemMaterial,
    finishes: &'a [FacetFinish],
    env: EnvironmentSource<'a>,
) -> TestCase<'a> {
    TestCase {
        name,
        material,
        finishes,
        env,
        max_bounces: 8,
        camera: None,
    }
}

fn tilted_grading(diamond: GemMaterial) -> TestCase<'static> {
    let pitch = FACE_UP_PITCH - 40.0_f32.to_radians();
    let camera = Camera::new(0.35, pitch, 5.0, 18.0).expect("a fixed grading pose is valid");
    let environment = LightingPreset::IsoHemisphere
        .studio(1.0, 0.4, 0.35)
        .for_viewer(camera.forward);
    TestCase {
        camera: Some(camera),
        ..case("Diamond, Grading tray, tilted", diamond, &[], environment)
    }
}

/// A small deterministic 16 x 8 HDR environment with structured, uneven radiance.
#[must_use]
pub fn synthetic_hdr_map() -> EnvironmentMap {
    let cols = 16;
    let rows = 8;
    let mut pixels = Vec::with_capacity(cols * rows);
    for row in 0..rows {
        for col in 0..cols {
            let red = (((col * 3 + row * 5) % 7) as f32).mul_add(0.4, 0.1);
            let green = (((col * 2 + row * 3) % 5) as f32).mul_add(0.3, 0.1);
            let blue = (((col * 5 + row * 2) % 6) as f32).mul_add(0.5, 0.1);
            pixels.push([red, green, blue]);
        }
    }
    EnvironmentMap::from_rgb(cols, rows, pixels).expect("valid synthetic env map")
}

/// The representative scenes for material `class` (1 = isotropic, 2 = uniaxial,
/// 3 = biaxial; anything else falls back to a single diamond scene).
///
/// # Panics
///
/// Panics if a representative material is missing from the built-in catalogue.
#[must_use]
pub fn equivalence_cases<'a>(
    class: u32,
    studio_env: EnvironmentSource<'a>,
    frosted_finishes: &'a [FacetFinish],
    synthetic_hdr: &'a EnvironmentMap,
) -> Vec<TestCase<'a>> {
    let diamond = GemMaterial::by_name("Diamond").expect("Diamond is built-in");
    let spinel = GemMaterial::by_name("Spinel").expect("Spinel is built-in");
    let zircon = GemMaterial::by_name("Zircon").expect("Zircon is built-in");
    let quartz = GemMaterial::by_name("Quartz").expect("Quartz is built-in");
    let rutile = GemMaterial::by_name("Rutile").expect("Rutile is built-in");
    let tanzanite = GemMaterial::by_name("Tanzanite").expect("Tanzanite is built-in");
    let ruby = GemMaterial::by_name("Ruby").expect("Ruby is built-in");
    let spinel_scattering = spinel.clone().with_scattering(1.0, 0.3);
    // Only an HDR environment schedules the HG next-event kernel (see `needs_nee_hg`), so
    // only this case covers NEE and MIS in the scattering deposit.
    let ruby_scattering = ruby.with_scattering(1.0, 0.3);
    let hdr = EnvironmentSource::hdr(synthetic_hdr);

    match class {
        1 => vec![
            case("Diamond, daylight", diamond.clone(), &[], studio_env),
            case("Spinel, daylight", spinel, &[], studio_env),
            case(
                "Diamond, frosted girdle",
                diamond.clone(),
                frosted_finishes,
                studio_env,
            ),
            case(
                "Spinel, scattering",
                spinel_scattering.clone(),
                &[],
                studio_env,
            ),
            case("Diamond, synthetic HDR", diamond.clone(), &[], hdr),
            // Lighting models the Daylight studio bank does not reach (code coverage only).
            case(
                "Diamond, light tent",
                diamond.clone(),
                &[],
                LightingPreset::LightTent.studio(1.0, 0.4, 0.35),
            ),
            tilted_grading(diamond.clone()),
            case(
                "Spinel, scattering, synthetic HDR",
                spinel_scattering,
                &[],
                hdr,
            ),
            TestCase {
                max_bounces: 3,
                ..case(
                    "Diamond, max bounces 3 (survivors)",
                    diamond,
                    &[],
                    studio_env,
                )
            },
        ],
        2 => vec![
            case("Zircon, daylight", zircon.clone(), &[], studio_env),
            case(
                "Zircon, frosted girdle",
                zircon.clone(),
                frosted_finishes,
                studio_env,
            ),
            case("Zircon, synthetic HDR", zircon, &[], hdr),
            case("Ruby, scattering, synthetic HDR", ruby_scattering, &[], hdr),
            case("Quartz, daylight", quartz.clone(), &[], studio_env),
            case("Quartz, synthetic HDR", quartz, &[], hdr),
            case("Rutile, daylight", rutile.clone(), &[], studio_env),
            case("Rutile, synthetic HDR", rutile, &[], hdr),
        ],
        3 => vec![
            case("Tanzanite, daylight", tanzanite.clone(), &[], studio_env),
            case(
                "Tanzanite, frosted girdle",
                tanzanite.clone(),
                frosted_finishes,
                studio_env,
            ),
            case(
                "Tanzanite, scattering",
                tanzanite.clone().with_scattering(1.0, 0.3),
                &[],
                studio_env,
            ),
            TestCase {
                max_bounces: 3,
                ..case(
                    "Tanzanite, max bounces 3 (survivors)",
                    tanzanite.clone(),
                    &[],
                    studio_env,
                )
            },
            case("Tanzanite, synthetic HDR", tanzanite, &[], hdr),
        ],
        _ => vec![case("Diamond, daylight", diamond, &[], studio_env)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::cuts::{STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS, StandardGemCuts};

    fn cpu_only_lighting() -> TestCase<'static> {
        case(
            "Diamond, UV lamp 365",
            GemMaterial::diamond(),
            &[],
            LightingPreset::UvLamp365.studio(1.0, 0.4, 0.35),
        )
    }

    #[test]
    fn every_scene_uses_its_real_material_class() {
        let hdr = synthetic_hdr_map();
        let studio = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
        for class in 1..=3 {
            for case in equivalence_cases(class, studio, &[], &hdr) {
                assert_eq!(
                    classify_material(&case.material) & material_class::KIND_MASK,
                    class,
                    "{}",
                    case.name
                );
            }
        }
    }

    #[test]
    fn the_event_wavefront_bank_preflights_every_scene_and_rejects_an_invalid_rig() {
        let hdr = synthetic_hdr_map();
        let studio = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is valid");
        let planes = StandardGemCuts::standard_round_brilliant();
        let mut finishes = vec![FacetFinish::Polished; planes.len()];
        for index in STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS {
            finishes[index] = FacetFinish::Frosted;
        }
        for (class, expected_count) in [(1, 9), (2, 8), (3, 5)] {
            let scenes = equivalence_cases(class, studio, &finishes, &hdr);
            assert_eq!(scenes.len(), expected_count);
            assert_eq!(preflight(&scenes, class, &camera, &planes), Ok(()));
            if class == 1 {
                let mut grading = scenes
                    .iter()
                    .filter(|case| case.env.lighting_preset() == Some(LightingPreset::IsoHemisphere));
                let scene = grading.next().expect("a grading case replaces the CPU-only row")
                    .scene(&camera, &planes);
                assert!(grading.next().is_none(), "one new grading scene");
                let off_table_y = 40.0_f32.to_radians().cos();
                assert!((-scene.camera.forward.y - off_table_y).abs() < 1e-6);
                assert!((scene.environment.sky_axis() + scene.camera.forward).length() < 1e-6);
            }
        }
        let unsupported = cpu_only_lighting();
        let poisoned = equivalence_cases(1, unsupported.env, &finishes, &hdr);
        assert_eq!(
            preflight(&poisoned, 1, &camera, &planes),
            Err(("Diamond, daylight", GpuSceneDecline::UvLamp))
        );
    }

    #[test]
    fn the_event_wavefront_and_megakernel_decline_cpu_only_lighting_before_dispatch() {
        use super::super::EnginePins;
        use crate::renderer::gpu::{
            event_wavefront::{
                EventWavefrontRenderer, EwError, chunk_pixels_for, next_chunk_pixels,
            },
            frame::{AccumulateOutcome, GpuFrameError, GpuFrameRenderer, GpuPipelineKind},
            test_support::context_or_skip,
        };
        use glam::Vec3;

        const PIXELS: usize = (SIDE * SIDE) as usize;
        const SPP: u32 = 2;
        const FIRST_OFFSET: u32 = 3;

        let Some(context) = context_or_skip(
            "the_event_wavefront_and_megakernel_decline_cpu_only_lighting_before_dispatch",
        ) else {
            return;
        };
        let mut renderer = GpuFrameRenderer::with_context(context.clone()).expect("megakernel");
        renderer.set_pipeline_kind(GpuPipelineKind::Megakernel);
        let mut megakernel = EnginePins::plain_megakernel(&mut renderer);
        let mut event = EventWavefrontRenderer::new_diagnostic(context);
        // Diagnostics adds a readback but uses the ordinary chunk sizing. Check both device
        // limits used for the chunk and the cold-session cap before testing warm-up timing.
        let limits = event.context().device.limits();
        let byte_budget_pixels = chunk_pixels_for(
            event.chunk_budget_bytes(),
            SPP,
            PIXELS,
            limits.max_storage_buffer_binding_size.min(limits.max_buffer_size),
        );
        assert!(limits.max_compute_workgroups_per_dimension >= (SIDE * SIDE * SPP).div_ceil(64));
        assert_eq!(next_chunk_pixels(None, byte_budget_pixels, SPP, PIXELS), PIXELS);
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is valid");
        let planes = StandardGemCuts::standard_round_brilliant();
        let unsupported = cpu_only_lighting();
        let supported = tilted_grading(GemMaterial::diamond());
        let good = supported.scene(&camera, &planes);
        let bad = unsupported.scene(good.camera, &planes);
        let class = unsupported.kernel_class(material_class::ISOTROPIC);
        assert_eq!(class, supported.kernel_class(material_class::ISOTROPIC));

        let mega_sentinel = Vec3::new(1.0, 2.0, 3.0);
        let event_sentinel = Vec3::new(4.0, 5.0, 6.0);
        let mut mega_sum = [mega_sentinel; PIXELS];
        let mut event_sum = [event_sentinel; PIXELS];
        let before = megakernel.chunks_dispatched();

        let regular =
            megakernel.accumulate_via_pipeline(&bad, class, FIRST_OFFSET, SPP, &mut mega_sum, None);
        let diagnostic = pollster::block_on(event.accumulate_via_class(
            &bad, class, FIRST_OFFSET, SPP, &mut event_sum,
        ));
        assert!(
            matches!(regular, Err(GpuFrameError::SceneDeclined(GpuSceneDecline::UvLamp))),
            "{}: {regular:?}", unsupported.name
        );
        assert!(
            matches!(diagnostic, Err(EwError::SceneDeclined(GpuSceneDecline::UvLamp))),
            "{}: {diagnostic:?}", unsupported.name
        );
        assert_eq!(mega_sum, [mega_sentinel; PIXELS]);
        assert_eq!(event_sum, [event_sentinel; PIXELS]);
        assert_eq!(megakernel.chunks_dispatched(), before);
        assert_eq!(event.compiled_pipelines().count(), 0);
        assert_eq!(event.ns_per_tuple_ema(), None);

        assert!(matches!(
            megakernel.accumulate_via_pipeline(&good, class, FIRST_OFFSET, SPP, &mut mega_sum, None),
            Ok(AccumulateOutcome::Done)
        ));
        pollster::block_on(event.accumulate_via_class(
            &good, class, FIRST_OFFSET, SPP, &mut event_sum,
        ))
        .expect("the same stone renders under the viewer lighting");
        assert!(megakernel.chunks_dispatched() > before);
        assert!(event.compiled_pipelines().next().is_some());
        assert_eq!(event.ns_per_tuple_ema(), None, "the refused scene did not count as warm-up");
        assert_ne!(mega_sum, [mega_sentinel; PIXELS]);
        assert_ne!(event_sum, [event_sentinel; PIXELS]);
        assert!(mega_sum.iter().chain(&event_sum).all(|pixel| pixel.is_finite()));

        let warm_output = event_sum;
        pollster::block_on(event.accumulate_via_class(
            &good, class, FIRST_OFFSET + SPP, SPP, &mut event_sum,
        ))
        .expect("the next disjoint samples render under the same viewer lighting");
        assert!(event.ns_per_tuple_ema().is_some_and(|ns| ns.is_finite() && ns > 0.0));
        assert_ne!(event_sum, warm_output);
        assert!(event_sum.iter().all(|pixel| pixel.is_finite()));
    }
}
