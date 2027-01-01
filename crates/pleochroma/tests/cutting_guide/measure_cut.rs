use pleochroma::{
    color::metrics::{GemOpticalMetrics, evaluate_gem_optical_metrics},
    geometry::plane::GpuFacetPlane,
    optics::{materials::GemMaterial, raytracer::EnvironmentSource},
};

pub fn measure_cut(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    let cam_yaw = 0.0;
    let cam_pitch = std::f32::consts::FRAC_PI_2;
    evaluate_gem_optical_metrics(planes, material, cam_yaw, cam_pitch, environment)
}
