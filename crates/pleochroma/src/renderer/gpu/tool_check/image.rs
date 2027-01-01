//! Tier 3 of the tool self-test: a frame rendered on the GPU and the CPU with and without tools.

use glam::Vec3;

use crate::{
    geometry::{cuts::StandardGemCuts, tool::ToolPrimitive},
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, build_plane_soa},
    },
    renderer::{
        cpu_frame::trace_pixels_interleaved_geom,
        frame_scene::{PixelPartition, SampleRange},
        gpu::{GpuFrameRenderer, frame::GpuFrameScene},
    },
};

/// Numbers from [`run_image_comparison`].
#[derive(Debug, Clone, Copy)]
pub struct ImageComparison {
    /// Mean Y of the planar stone, CPU.
    pub cpu_flat_mean: f64,
    /// Mean Y of the concave stone, CPU.
    pub cpu_cut_mean: f64,
    /// Mean Y of the planar stone, GPU.
    pub gpu_flat_mean: f64,
    /// Mean Y of the concave stone, GPU.
    pub gpu_cut_mean: f64,
    /// The CPU tool effect (cut minus flat mean Y) per image quadrant, in the order top-left,
    /// top-right, bottom-left, bottom-right (row 0 on top).
    pub cpu_quadrant_effect: [f64; 4],
    /// The GPU tool effect per image quadrant, same order as `cpu_quadrant_effect`.
    pub gpu_quadrant_effect: [f64; 4],
}

impl ImageComparison {
    /// The tool effect (cut minus flat) on the CPU.
    #[must_use]
    pub fn cpu_effect(&self) -> f64 {
        self.cpu_cut_mean - self.cpu_flat_mean
    }

    /// The tool effect on the GPU.
    #[must_use]
    pub fn gpu_effect(&self) -> f64 {
        self.gpu_cut_mean - self.gpu_flat_mean
    }
}

fn mean_y(sums: &[Vec3], spp: u32) -> f64 {
    let total: f64 = sums.iter().map(|v| f64::from(v.y)).sum();
    total / (sums.len() as f64 * f64::from(spp))
}

/// Mean Y per quadrant of a row-major `size` x `size` image of per-pixel sums, in the order
/// top-left, top-right, bottom-left, bottom-right.
fn quadrant_mean_y(sums: &[Vec3], size: u32, spp: u32) -> [f64; 4] {
    let size = size as usize;
    let half = size / 2;
    let mut totals = [0.0f64; 4];
    for (pixel, sum) in sums.iter().enumerate() {
        let (x, y) = (pixel % size, pixel / size);
        let quadrant = usize::from(y >= half) * 2 + usize::from(x >= half);
        totals[quadrant] += f64::from(sum.y);
    }
    let per_quadrant = (half * half) as f64 * f64::from(spp);
    totals.map(|total| total / per_quadrant)
}

/// The concave stone of the image check: a ball dimple in the table and a cylinder groove
/// across the crown.
#[must_use]
pub fn image_check_tools() -> Vec<ToolPrimitive> {
    vec![
        ToolPrimitive::ball(Vec3::new(0.25, 0.32, 0.1), 0.22),
        ToolPrimitive::cylinder(
            Vec3::new(-0.3, 0.2, -0.2),
            Vec3::new(1.0, 0.0, 0.2).normalize(),
            0.08,
            0.5,
        ),
    ]
}

/// Renders the round brilliant with and without [`image_check_tools`] on the GPU and the
/// CPU, same samples.
///
/// # Errors
///
/// Whatever the GPU renderer returns.
///
/// # Panics
///
/// Panics if the built-in Diamond material is missing.
pub fn run_image_comparison(
    renderer: &mut GpuFrameRenderer,
) -> Result<ImageComparison, crate::renderer::gpu::GpuFrameError> {
    const SIZE: u32 = 48;
    const SPP: u32 = 48;
    let planes = StandardGemCuts::standard_round_brilliant();
    let tools = image_check_tools();
    let material = GemMaterial::by_name("Diamond").expect("Diamond is a built-in material");
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let scene = GpuFrameScene {
        camera: &camera,
        width: SIZE,
        height: SIZE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::LightTent
            .studio(1.0, 0.4, 0.35)
            // The backdrop is set to 0.0 explicitly: this scene measures the tools' effect on
            // the light that leaks through the pavilion, which must meet the Light tent's own
            // dark ground. A lit tray would replace that ground with a grey close to the
            // stone's own mean radiance and wash the effect out.
            .with_backdrop(0.0),
    };
    let soa = build_plane_soa(&planes);
    let cpu = |tools: &[ToolPrimitive]| -> Result<Vec<Vec3>, crate::renderer::gpu::GpuFrameError> {
        let whole_frame = PixelPartition {
            first_pixel: 0,
            stride: 1,
        };
        let samples = SampleRange {
            offset: 0,
            count: SPP,
        };
        trace_pixels_interleaved_geom(
            &scene,
            tools,
            Fluorescence::none(),
            &soa,
            whole_frame,
            samples,
        )
        .map_err(|error| {
            crate::renderer::gpu::GpuFrameError::SceneDeclined(
                crate::renderer::gpu_backend::GpuSceneDecline::Invalid(error),
            )
        })
    };
    let pixels = (SIZE * SIZE) as usize;
    let mut gpu_flat = vec![Vec3::ZERO; pixels];
    let mut gpu_cut = vec![Vec3::ZERO; pixels];
    renderer.accumulate_with_tools(&scene, &[], 0, SPP, &mut gpu_flat)?;
    renderer.accumulate_with_tools(&scene, &tools, 0, SPP, &mut gpu_cut)?;
    let (cpu_flat, cpu_cut) = (cpu(&[])?, cpu(&tools)?);
    let effect = |cut: &[Vec3], flat: &[Vec3]| -> [f64; 4] {
        let (cut, flat) = (
            quadrant_mean_y(cut, SIZE, SPP),
            quadrant_mean_y(flat, SIZE, SPP),
        );
        std::array::from_fn(|q| cut[q] - flat[q])
    };
    Ok(ImageComparison {
        cpu_flat_mean: mean_y(&cpu_flat, SPP),
        cpu_cut_mean: mean_y(&cpu_cut, SPP),
        gpu_flat_mean: mean_y(&gpu_flat, SPP),
        gpu_cut_mean: mean_y(&gpu_cut, SPP),
        cpu_quadrant_effect: effect(&cpu_cut, &cpu_flat),
        gpu_quadrant_effect: effect(&gpu_cut, &gpu_flat),
    })
}
