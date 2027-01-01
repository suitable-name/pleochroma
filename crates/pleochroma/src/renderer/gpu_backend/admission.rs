//! Backend-independent GPU admission shared by every transport kernel family.

use crate::{
    geometry::{
        GpuFacetPlane,
        tool::{GPU_MAX_TOOL_PRIMITIVES, TOOL_RECORD_VECS, ToolPrimitive},
    },
    optics::{
        fluorescence::Fluorescence,
        raytracer::{LightingPreset, surface::SurfaceScene},
    },
    renderer::{
        buffers::{GpuZoneDecline, gpu_material_decline},
        frame_scene::{FrameScene, SceneError, StoneExtras},
        scene_admission::{FrameLayout, ValidatedScene},
    },
};

use super::{DECLINE_BRAGG_TOO_DENSE, InteriorExtent, bragg_exceeds_gpu_cap};

/// The constraint that stops a frame reaching a GPU transport kernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuSceneDecline {
    /// A shared frame invariant failed.
    Invalid(SceneError),
    /// An empty binding cannot represent background-only transport.
    EmptyGeometry,
    /// The shader cannot address this many tools.
    TooManyTools(usize),
    /// The packed plane binding exceeds an index or storage bound.
    GeometryBytes,
    /// A single pixel's samples exceed dispatch index limits.
    SampleCount,
    /// Absolute sample indices would wrap in GPU transport.
    SampleRange,
    /// A single pixel's samples cannot fit the device's bindings.
    SampleBinding,
    /// A caller-selected kernel class would omit active physics.
    MaterialClass,
    /// Bounded Bragg tracking cannot preserve the CPU transport.
    BraggDensity,
    /// The Bragg segment length cannot be bounded with the available planes.
    BraggExtent,
    /// The material cannot be encoded for the GPU.
    Zone(GpuZoneDecline),
    /// The studio preset needs CPU spectral transport.
    UvLamp,
}

impl GpuSceneDecline {
    /// A stable reason for routing results that only hold a static status message.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Invalid(error) => error.message(),
            Self::EmptyGeometry => "The GPU scene has no facet planes or tools",
            Self::TooManyTools(_) => "The stone has more concave tools than the GPU holds",
            Self::SampleBinding => "One pixel's samples exceed the GPU storage binding limit",
            Self::SampleCount => "Samples per pixel exceed the GPU dispatch limit",
            Self::SampleRange => "The sample range exceeds the GPU sample index limit",
            Self::MaterialClass => {
                "The requested GPU kernel class does not represent the scene material"
            }
            Self::GeometryBytes => "The geometry exceeds the GPU plane binding limit",
            Self::BraggDensity => DECLINE_BRAGG_TOO_DENSE,
            Self::BraggExtent => {
                "The GPU needs a bounded interior extent for the play-of-color structure"
            }
            Self::Zone(reason) => reason.message(),
            Self::UvLamp => "The lighting preset needs CPU spectral transport",
        }
    }
}

impl std::fmt::Display for GpuSceneDecline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(error) => write!(f, "{error}"),
            Self::TooManyTools(count) => {
                write!(
                    f,
                    "{count} tools exceed the limit of {GPU_MAX_TOOL_PRIMITIVES}"
                )
            }
            _ => f.write_str(self.message()),
        }
    }
}

impl std::error::Error for GpuSceneDecline {}

pub struct GpuSceneAdmission {
    pub(crate) layout: FrameLayout,
    pub(crate) bounce_budget: u32,
    pub(crate) extent: Option<InteriorExtent>,
}

fn geometry_bytes(planes: usize, tools: usize) -> Result<u64, GpuSceneDecline> {
    let records = tools
        .checked_mul(TOOL_RECORD_VECS)
        .and_then(|tools| planes.checked_add(tools))
        .and_then(|size| u32::try_from(size).ok())
        .ok_or(GpuSceneDecline::GeometryBytes)?;
    if records == 0 {
        return Err(GpuSceneDecline::EmptyGeometry);
    }
    let bytes = u64::from(records) * size_of::<GpuFacetPlane>() as u64;
    if isize::try_from(bytes).is_err() {
        return Err(GpuSceneDecline::GeometryBytes);
    }
    Ok(bytes)
}

pub fn check_geometry_binding(
    scene: &FrameScene<'_>,
    tools: &[ToolPrimitive],
    limits: &wgpu::Limits,
) -> Result<(), GpuSceneDecline> {
    let bytes = geometry_bytes(scene.planes.len(), tools.len())?;
    if bytes
        > limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size)
    {
        return Err(GpuSceneDecline::GeometryBytes);
    }
    Ok(())
}

pub const fn check_sample_range(offset: u32, spp: u32) -> Result<(), GpuSceneDecline> {
    if offset.checked_add(spp.saturating_sub(1)).is_none() {
        return Err(GpuSceneDecline::SampleRange);
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn absolute_sample_indices_are_checked_in_wide_arithmetic() {
    for offset in [0, 1, u32::MAX - 64, u32::MAX - 1, u32::MAX] {
        for spp in [0, 1, 2, 64, 65, 66, u32::MAX] {
            let end = u64::from(offset) + u64::from(spp);
            let fits = end <= u64::from(u32::MAX) + 1;
            let expected = if fits {
                Ok(())
            } else {
                Err(GpuSceneDecline::SampleRange)
            };
            assert_eq!(
                check_sample_range(offset, spp),
                expected,
                "{offset} + {spp}"
            );
        }
    }
}

pub fn check_material_class(
    material: &crate::optics::materials::GemMaterial,
    requested: u32,
) -> Result<(), GpuSceneDecline> {
    use crate::renderer::gpu::frame::{classify_material, material_class as c};
    let allowed = classify_material(material);
    let kind = requested & c::KIND_MASK;
    let feature_switches = c::FEATURE_MASK & !(c::OPTICS_TABLES | c::TRAY_SHADOW | c::TRAY_MIRROR);
    if requested & !(c::KIND_MASK | c::FEATURE_MASK) != 0
        || (kind != c::GENERIC && kind != allowed & c::KIND_MASK)
        || (requested & feature_switches & !allowed) != 0
    {
        return Err(GpuSceneDecline::MaterialClass);
    }
    Ok(())
}

pub fn admit(
    scene: &FrameScene<'_>,
    tools: &[ToolPrimitive],
    surface: SurfaceScene<'_>,
    carried: Option<&InteriorExtent>,
) -> Result<GpuSceneAdmission, GpuSceneDecline> {
    if tools.len() > GPU_MAX_TOOL_PRIMITIVES {
        return Err(GpuSceneDecline::TooManyTools(tools.len()));
    }
    if let Some(reason) = gpu_material_decline(scene.material) {
        return Err(match reason {
            GpuZoneDecline::InvalidMaterial(problem) => {
                GpuSceneDecline::Invalid(SceneError::Material(problem))
            }
            _ => GpuSceneDecline::Zone(reason),
        });
    }
    let validated = ValidatedScene::new(
        scene,
        StoneExtras {
            tools,
            surface,
            fluorescence: Fluorescence::none(),
        },
    )
    .map_err(GpuSceneDecline::Invalid)?;
    geometry_bytes(scene.planes.len(), tools.len())?;
    if scene
        .environment
        .lighting_preset()
        .is_some_and(LightingPreset::is_uv_lamp)
    {
        return Err(GpuSceneDecline::UvLamp);
    }
    let extent = if let Some(structure) = scene
        .material
        .oriented_inclusions()
        .and_then(|s| s.structure())
    {
        let extent = InteriorExtent::for_planes(scene.planes, carried);
        let longest = extent.length().ok_or(GpuSceneDecline::BraggExtent)?;
        if bragg_exceeds_gpu_cap(structure, longest) {
            return Err(GpuSceneDecline::BraggDensity);
        }
        Some(extent)
    } else {
        None
    };
    Ok(GpuSceneAdmission {
        layout: validated.layout(),
        bounce_budget: validated.bounce_budget(),
        extent,
    })
}
