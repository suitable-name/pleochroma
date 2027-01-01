use glam::Vec3;
use pleochroma::{
    geometry::plane::GpuFacetPlane,
    optics::{
        materials::GemMaterial,
        raytracer::{
            EnvironmentSource, Ray, TraceRay, hash_u32, trace_spectral_ray, unit_from_u32,
            xyz_to_srgb_gamma,
        },
    },
};

pub fn render_sample(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> (Vec3, [u8; 4]) {
    let seed = 12_345;
    let trace = TraceRay {
        initial_ray: Ray {
            origin: Vec3::new(0.0, 2.5, 0.0),
            dir: Vec3::new(0.18, -1.0, 0.07).normalize(),
        },
        max_bounces: 12,
        environment,
        rng_seed: seed,
        hero_rand: unit_from_u32(hash_u32(seed)),
    };
    let xyz = trace_spectral_ray(trace, planes, material, None);
    (xyz, xyz_to_srgb_gamma(xyz))
}
