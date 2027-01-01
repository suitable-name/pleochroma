//! The GPU checks the geometry and lighting groups dispatch, behind two traits.
//!
//! [`Gpu`] is the harness's own implementation: every method is one call of the library check.
//! The tests of this module run the same group functions with a recording implementation, so
//! they show which checks a group really dispatches and what the run summary then holds.

use pleochroma::{
    geometry::{StandardGemCuts, tool::StoneGeometry},
    optics::raytracer::environment::{TrayMirror, tray_plane_y},
    renderer::gpu::{
        GpuContext, camera_check, determinism_check, environment_check, estimator_check,
        furnace_check, layout_check, polyhedron_check, rng_check, self_check_error::SelfCheck,
        tool_check,
    },
};

#[cfg(test)]
mod tests;

/// The result of one struct-layout echo.
pub type Layout = layout_check::LayoutCheckResult;

/// The result of one statistical image comparison.
pub type Image = estimator_check::ImageComparisonResult;

/// The result of one environment check over cases of type `Case`.
pub type Ulp<Case> = environment_check::UlpCheckResult<Case>;

/// The checks of the Phase 0 and Phase 1 group.
pub trait GeometryChecks {
    fn layout_material(&self) -> SelfCheck<Layout>;
    fn layout_facet_plane(&self) -> SelfCheck<Layout>;
    fn layout_camera_params(&self) -> SelfCheck<Layout>;
    fn layout_ray(&self) -> SelfCheck<Layout>;
    fn layout_facet_finish(&self) -> SelfCheck<Layout>;
    fn rng(&self, pixels: u32, samples: u32) -> SelfCheck<rng_check::RngCheckResult>;
    fn determinism(
        &self,
        pixels: u32,
        samples: u32,
    ) -> SelfCheck<determinism_check::DeterminismCheckResult>;
    fn camera(&self) -> SelfCheck<camera_check::CameraRayCheckResult>;
    fn polyhedron(&self) -> SelfCheck<polyhedron_check::PolyhedronCheckResult>;
    fn tool(&self) -> SelfCheck<tool_check::ToolCheckResult>;
    fn concave_image(&self) -> SelfCheck<Image>;
    fn cmf(&self) -> SelfCheck<Ulp<f32>>;
    fn d65(&self) -> SelfCheck<Ulp<f32>>;
    fn blackbody(&self) -> SelfCheck<Ulp<environment_check::BlackbodyCase>>;
    fn studio_env(&self) -> SelfCheck<Ulp<environment_check::StudioEnvCase>>;
    fn sun_nee(&self) -> SelfCheck<Ulp<environment_check::SunNeeCase>>;
    fn hdr_env(&self) -> SelfCheck<Ulp<environment_check::HdrEnvCase>>;
    fn hdr_env_zero_width(&self) -> SelfCheck<Ulp<environment_check::HdrEnvCase>>;
    fn mirror_floor(&self, mirror: TrayMirror)
    -> SelfCheck<Ulp<environment_check::TrayMirrorCase>>;
    fn furnace(&self) -> SelfCheck<furnace_check::FurnaceCheckResult>;
    /// The stone-shadow checks, `None` in a build that does not have them.
    fn stone_shadow(&self) -> Option<&dyn StoneShadowChecks>;
}

/// The checks of the lighting-model group.
pub trait LightingChecks {
    fn iso_hemisphere(&self) -> SelfCheck<Image>;
    fn light_tent(&self) -> SelfCheck<Image>;
    fn daylight_dome(&self) -> SelfCheck<Image>;
    fn daylight_sun(&self) -> SelfCheck<Image>;
    fn daylight_sun_frosted_girdle(&self) -> SelfCheck<Image>;
    fn aset(&self) -> SelfCheck<Image>;
    fn surface_glare(&self, glare: f32) -> SelfCheck<Image>;
    /// The tray mirror without a stone shadow, on the stone's own tray plane.
    fn tray_mirror(&self, mirror: TrayMirror) -> SelfCheck<Image>;
    /// The stone-shadow checks, `None` in a build that does not have them.
    fn stone_shadow(&self) -> Option<&dyn StoneShadowChecks>;
}

/// The three checks that need the `stone-shadow` feature.
pub trait StoneShadowChecks {
    fn lookup(&self) -> SelfCheck<Ulp<environment_check::TrayShadowCase>>;
    fn image(&self) -> SelfCheck<Image>;
    /// The tray mirror with the stone shadow, on the shadow map's plane as in production.
    fn mirror_image(&self) -> SelfCheck<Image>;
}

/// The tray plane (the culet) of the standard round brilliant, with the mirror at 4 %.
pub fn brilliant_tray_mirror() -> TrayMirror {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_y = tray_plane_y(StoneGeometry::planes_only(&planes))
        .expect("the standard round brilliant bounds a closed solid");
    TrayMirror::new(plane_y, 0.04).expect("a finite plane and a positive reflectance")
}

/// The harness's own checks, on its GPU context.
pub struct Gpu<'a>(pub &'a GpuContext);

impl GeometryChecks for Gpu<'_> {
    fn layout_material(&self) -> SelfCheck<Layout> {
        layout_check::run(self.0)
    }
    fn layout_facet_plane(&self) -> SelfCheck<Layout> {
        layout_check::run_facet_plane(self.0)
    }
    fn layout_camera_params(&self) -> SelfCheck<Layout> {
        layout_check::run_camera_params(self.0)
    }
    fn layout_ray(&self) -> SelfCheck<Layout> {
        layout_check::run_ray(self.0)
    }
    fn layout_facet_finish(&self) -> SelfCheck<Layout> {
        layout_check::run_facet_finish(self.0)
    }
    fn rng(&self, pixels: u32, samples: u32) -> SelfCheck<rng_check::RngCheckResult> {
        rng_check::run(self.0, pixels, samples)
    }
    fn determinism(
        &self,
        pixels: u32,
        samples: u32,
    ) -> SelfCheck<determinism_check::DeterminismCheckResult> {
        determinism_check::run(self.0, pixels, samples)
    }
    fn camera(&self) -> SelfCheck<camera_check::CameraRayCheckResult> {
        camera_check::run(self.0)
    }
    fn polyhedron(&self) -> SelfCheck<polyhedron_check::PolyhedronCheckResult> {
        polyhedron_check::run(self.0)
    }
    fn tool(&self) -> SelfCheck<tool_check::ToolCheckResult> {
        tool_check::run(self.0)
    }
    fn concave_image(&self) -> SelfCheck<Image> {
        estimator_check::run_image_comparison_concave(self.0)
    }
    fn cmf(&self) -> SelfCheck<Ulp<f32>> {
        environment_check::run_cmf(self.0)
    }
    fn d65(&self) -> SelfCheck<Ulp<f32>> {
        environment_check::run_d65(self.0)
    }
    fn blackbody(&self) -> SelfCheck<Ulp<environment_check::BlackbodyCase>> {
        environment_check::run_blackbody(self.0)
    }
    fn studio_env(&self) -> SelfCheck<Ulp<environment_check::StudioEnvCase>> {
        environment_check::run_studio_env(self.0)
    }
    fn sun_nee(&self) -> SelfCheck<Ulp<environment_check::SunNeeCase>> {
        environment_check::run_sun_nee(self.0)
    }
    fn hdr_env(&self) -> SelfCheck<Ulp<environment_check::HdrEnvCase>> {
        environment_check::run_hdr_env_radiance(self.0)
    }
    fn hdr_env_zero_width(&self) -> SelfCheck<Ulp<environment_check::HdrEnvCase>> {
        environment_check::run_hdr_env_zero_width(self.0)
    }
    fn mirror_floor(
        &self,
        mirror: TrayMirror,
    ) -> SelfCheck<Ulp<environment_check::TrayMirrorCase>> {
        environment_check::run_tray_mirror_floor(self.0, mirror)
    }
    fn furnace(&self) -> SelfCheck<furnace_check::FurnaceCheckResult> {
        furnace_check::run(self.0)
    }
    fn stone_shadow(&self) -> Option<&dyn StoneShadowChecks> {
        self.built_stone_shadow()
    }
}

impl LightingChecks for Gpu<'_> {
    fn iso_hemisphere(&self) -> SelfCheck<Image> {
        estimator_check::run_image_comparison_iso_hemisphere(self.0)
    }
    fn light_tent(&self) -> SelfCheck<Image> {
        estimator_check::run_image_comparison_light_tent(self.0)
    }
    fn daylight_dome(&self) -> SelfCheck<Image> {
        estimator_check::run_image_comparison_daylight_dome(self.0)
    }
    fn daylight_sun(&self) -> SelfCheck<Image> {
        estimator_check::run_image_comparison_daylight_sun(self.0)
    }
    fn daylight_sun_frosted_girdle(&self) -> SelfCheck<Image> {
        estimator_check::run_image_comparison_daylight_sun_frosted_girdle(self.0)
    }
    fn aset(&self) -> SelfCheck<Image> {
        estimator_check::run_image_comparison_aset(self.0)
    }
    fn surface_glare(&self, glare: f32) -> SelfCheck<Image> {
        estimator_check::run_image_comparison_surface_glare(self.0, glare)
    }
    fn tray_mirror(&self, mirror: TrayMirror) -> SelfCheck<Image> {
        estimator_check::run_image_comparison_tray_mirror(self.0, mirror, None)
    }
    fn stone_shadow(&self) -> Option<&dyn StoneShadowChecks> {
        self.built_stone_shadow()
    }
}

/// The stone-shadow checks of a device, as far as this build has them.
trait BuiltStoneShadow {
    /// The checks, or `None` in a build without them.
    fn built_stone_shadow(&self) -> Option<&dyn StoneShadowChecks>;
}

impl BuiltStoneShadow for Gpu<'_> {
    #[cfg(feature = "stone-shadow")]
    fn built_stone_shadow(&self) -> Option<&dyn StoneShadowChecks> {
        Some(self)
    }

    #[cfg(not(feature = "stone-shadow"))]
    fn built_stone_shadow(&self) -> Option<&dyn StoneShadowChecks> {
        None
    }
}

#[cfg(feature = "stone-shadow")]
impl StoneShadowChecks for Gpu<'_> {
    fn lookup(&self) -> SelfCheck<Ulp<environment_check::TrayShadowCase>> {
        environment_check::run_tray_shadow_lookup(
            self.0,
            &environment_check::build_tray_shadow_check_map(),
        )
    }
    fn image(&self) -> SelfCheck<Image> {
        estimator_check::run_image_comparison_tray_shadow(
            self.0,
            &environment_check::build_tray_shadow_check_map(),
        )
    }
    fn mirror_image(&self) -> SelfCheck<Image> {
        let map = environment_check::build_tray_shadow_check_map();
        let on_map_plane = TrayMirror::new(map.plane_y(), 0.04)
            .expect("a finite plane and a positive reflectance");
        estimator_check::run_image_comparison_tray_mirror(self.0, on_map_plane, Some(&map))
    }
}
