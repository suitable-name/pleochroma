use super::{WhittedGpuError, WhittedGpuRenderer, env_cache::CachedEnvironment};
use crate::{
    diag::{self, Engine, PrepareStep},
    geometry::tool::{
        GPU_MAX_TOOL_PRIMITIVES, TOOL_RECORD_VECS, ToolPrimitive, pack_planes_and_tools,
    },
    optics::raytracer::FacetFinish,
    renderer::{
        buffers::{GpuCameraParams, whitted::GpuWhittedParams},
        env_map::EnvironmentMap,
        frame_scene::FrameScene,
        gpu::compute,
        whitted::{WhittedPrep, env::WhittedGpuEnv},
    },
};
use std::sync::Arc;
use wgpu::util::DeviceExt;

/// Owns all scene uploads, allowing fair interleaving with another request without
/// overwriting its geometry, tables, or camera. Reuse throughout a tap batch.
pub struct WhittedGpuScene {
    pub(super) device_id: u64,
    pub(super) upload_id: u64,
    pub(super) camera: wgpu::Buffer,
    pub(super) planes: wgpu::Buffer,
    pub(super) environment: wgpu::Buffer,
    pub(super) dimensions: wgpu::Buffer,
    pub(super) frost: wgpu::Buffer,
    pub(super) params: GpuWhittedParams,
    pub pixels: u32,
    pub taps: u32,
}

/// Environment texels and their `[width, height, 0, 0]` dimension record.
type EnvironmentUpload = (Vec<[f32; 4]>, [u32; 4]);

/// Bytes the HDR map occupies as 16-byte storage texels.
const fn hdr_bytes(map: &EnvironmentMap) -> u64 {
    (map.width() as u64)
        .saturating_mul(map.height() as u64)
        .saturating_mul(16)
}

/// The decline rule for an oversize HDR map; runs whether or not the upload is cached.
fn hdr_within_limit(map: &EnvironmentMap, storage_limit: u64) -> Result<(), WhittedGpuError> {
    if hdr_bytes(map) > storage_limit {
        return Err(WhittedGpuError::Declined(
            "HDR map exceeds Ray-Traced GPU storage limit".into(),
        ));
    }
    Ok(())
}

/// Flatten the prepared environment into the storage-buffer texels the shader reads.
///
/// # Errors
///
/// Returns [`WhittedGpuError::Declined`] when the HDR map or the stone-shadow upload would
/// exceed `storage_limit` bytes.
fn environment_upload(
    env: &WhittedGpuEnv<'_>,
    storage_limit: u64,
) -> Result<EnvironmentUpload, WhittedGpuError> {
    #[cfg(test)]
    super::env_cache::note_upload();
    Ok(match *env {
        WhittedGpuEnv::Studio {
            tray_shadow: Some(map),
            ..
        } => {
            let texels = u64::from(map.resolution())
                .saturating_mul(u64::from(map.resolution()))
                .saturating_add(1);
            if texels.saturating_mul(16) > storage_limit {
                return Err(WhittedGpuError::Declined(
                    "Stone shadow exceeds Ray-Traced GPU storage limit".into(),
                ));
            }
            let mut data = vec![[0.0; 4]];
            data.extend(crate::optics::raytracer::environment::tray_shadow::pack_whitted_rgb(map));
            (data, [1, 1, 0, 0])
        }
        WhittedGpuEnv::Hdr { map, .. } => {
            hdr_within_limit(map, storage_limit)?;
            let data: Vec<[f32; 4]> = map
                .pixels()
                .iter()
                .map(|p| [p[0], p[1], p[2], 0.0])
                .collect();
            let width = u32::try_from(map.width())
                .expect("HDR width fits u32 (storage-limit checked above)");
            let height = u32::try_from(map.height())
                .expect("HDR height fits u32 (storage-limit checked above)");
            (data, [width, height, 0, 0])
        }
        WhittedGpuEnv::Aset { table, .. } => (
            table.iter().map(|v| [v.x, v.y, v.z, 0.0]).collect(),
            [1024, 1, 0, 0],
        ),
        WhittedGpuEnv::Studio {
            tray_shadow: None, ..
        } => (vec![[0.0; 4]], [1, 1, 0, 0]),
        // The test-only constant environment uploads the same one-texel dummy.
        #[cfg(test)]
        WhittedGpuEnv::Constant(_) => dummy_environment_upload(),
    })
}

/// The one-texel dummy environment of a studio without a tray shadow.
#[cfg(test)]
fn dummy_environment_upload() -> EnvironmentUpload {
    (vec![[0.0; 4]], [1, 1, 0, 0])
}

/// Per-plane frost RGB plus a frosted-finish flag in the fourth channel.
fn frost_records(scene: &FrameScene<'_>, prep: &WhittedPrep<'_>, count: usize) -> Vec<[f32; 4]> {
    (0..count)
        .map(|index| {
            let rgb = prep.frost.get(index).copied().unwrap_or(glam::Vec3::ZERO);
            [
                rgb.x,
                rgb.y,
                rgb.z,
                if matches!(scene.facet_finishes.get(index), Some(FacetFinish::Frosted)) {
                    1.0
                } else {
                    0.0
                },
            ]
        })
        .collect()
}

impl WhittedGpuRenderer {
    /// Bytes held by the cached HDR environment buffer (0 when none), for diagnostics.
    #[must_use]
    pub fn cached_environment_bytes(&self) -> u64 {
        self.environment_cache.bytes()
    }

    /// The environment storage buffer and its `[width, height]` texel dimensions.
    ///
    /// An HDR map the prep owns (`shared_hdr`) is uploaded once and reused by every
    /// later scene built from the same `Arc`, such as each orbit step of the camera. ASET
    /// tables, constants and borrowed maps are small or ownerless and are never cached.
    /// The entry is stored only after the buffer exists, so nothing half-built is kept.
    fn environment_buffer(
        &self,
        prep: &WhittedPrep<'_>,
        storage_limit: u64,
    ) -> Result<(wgpu::Buffer, [u32; 2]), WhittedGpuError> {
        let data = prep.env.gpu_data();
        let shadow = match &data {
            WhittedGpuEnv::Studio {
                tray_shadow: Some(map),
                ..
            } => Some(*map),
            _ => None,
        };
        if let Some(map) = shadow {
            let bytes = (u64::from(map.resolution())
                .saturating_mul(u64::from(map.resolution()))
                .saturating_add(1))
            .saturating_mul(16);
            if bytes > storage_limit {
                return Err(WhittedGpuError::Declined(
                    "Stone shadow exceeds Ray-Traced GPU storage limit".into(),
                ));
            }
            if let Some(buffer) = self.environment_cache.lookup_shadow(map.key()) {
                return Ok((buffer, [1, 1]));
            }
        }
        let shared = prep.env.shared_hdr();
        if let Some(map) = shared {
            // The decline rule applies to a cache hit exactly as to a fresh upload.
            hdr_within_limit(map, storage_limit)?;
            if let Some(hit) = self.environment_cache.lookup(map) {
                return Ok(hit);
            }
        }
        let (texels, dims) = environment_upload(&data, storage_limit)?;
        let buffer = self
            .ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Ray HDR/ASET"),
                contents: bytemuck::cast_slice(&texels),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let texel_dims = [dims[0], dims[1]];
        if let Some(map) = shared {
            self.environment_cache.store(CachedEnvironment {
                owner: Arc::clone(map),
                buffer: buffer.clone(),
                texel_dims,
                bytes: hdr_bytes(map),
            });
        }
        if let Some(map) = shadow {
            self.environment_cache
                .store_shadow(map.key(), buffer.clone());
        }
        Ok((buffer, texel_dims))
    }

    /// Upload one frame's camera, planes, tools, environment and frost tables.
    ///
    /// # Errors
    ///
    /// Returns an error when the renderer is unhealthy, or declines the scene
    /// because its dimensions, geometry or environment exceed the GPU limits.
    ///
    /// # Panics
    ///
    /// Does not panic in practice: the `u32` conversions it unwraps are guarded by
    /// the limit checks that precede them.
    pub fn prepare(
        &self,
        scene: &FrameScene<'_>,
        tools: &[ToolPrimitive],
        prep: &WhittedPrep<'_>,
    ) -> Result<WhittedGpuScene, WhittedGpuError> {
        diag::set_prepare(Engine::RayTraced, PrepareStep::Uploading, 0, 1);
        let uploaded = self.prepare_uploads(scene, tools, prep);
        if uploaded.is_err() {
            diag::clear_prepare(Engine::RayTraced);
        }
        uploaded
    }

    /// The uploads of [`Self::prepare`], without the preparation bookkeeping.
    fn prepare_uploads(
        &self,
        scene: &FrameScene<'_>,
        tools: &[ToolPrimitive],
        prep: &WhittedPrep<'_>,
    ) -> Result<WhittedGpuScene, WhittedGpuError> {
        self.healthy()?;
        // Ahead of every upload, in every build: a preparation kept across a turn of the sky
        // holds the old axis.
        if !prep.is_for(&scene.environment) {
            return Err(WhittedGpuError::Declined(
                "Ray-Traced preparation belongs to another sky axis".into(),
            ));
        }
        // The kernel has no zone tables and would tint a zoned stone by its base zone
        // alone; the CPU chain renders the zones.
        if prep.zoned.is_some() {
            return Err(WhittedGpuError::Declined(
                "Ray-Traced GPU does not trace color zones".into(),
            ));
        }
        let pixels = u64::from(scene.width) * u64::from(scene.height);
        if pixels == 0
            || pixels > u64::from(u32::MAX)
            || tools.len() > GPU_MAX_TOOL_PRIMITIVES
            || scene.planes.len() > u32::MAX as usize
        {
            return Err(WhittedGpuError::Declined(
                "Ray-Traced GPU geometry or dimensions exceed supported limits".into(),
            ));
        }
        let storage_limit = self
            .ctx
            .device
            .limits()
            .max_storage_buffer_binding_size
            .min(self.ctx.device.limits().max_buffer_size);
        // Check before packing: tools require an owned copy of every plane.
        let packed_count = (scene.planes.len() as u64)
            .saturating_add((tools.len() as u64).saturating_mul(TOOL_RECORD_VECS as u64))
            .max(1);
        let count = (scene.planes.len() + tools.len()).max(1);
        if packed_count.saturating_mul(16) > storage_limit
            || (count as u64).saturating_mul(16) > storage_limit
        {
            return Err(WhittedGpuError::Declined(
                "Ray-Traced geometry exceeds GPU storage budget".into(),
            ));
        }
        let (environment, texel_dims) = self.environment_buffer(prep, storage_limit)?;
        let mut packed = pack_planes_and_tools(scene.planes, tools);
        if packed.is_empty() {
            // Padding for the empty buffer: all zero, not a plane (`GpuFacetPlane::new` refuses a
            // zero normal).
            packed.to_mut().push(crate::geometry::GpuFacetPlane {
                normal: [0.0; 3],
                d: 0.0,
            });
        }
        // Keep raster indexing integer-exact even beyond f32's exact integer range.
        let dims = [texel_dims[0], texel_dims[1], scene.width, scene.height];
        let frost = frost_records(scene, prep, count);
        let camera = GpuCameraParams {
            origin: scene.camera.origin.to_array(),
            fov_tan: scene.camera.fov_tan,
            forward: scene.camera.forward.to_array(),
            width: scene.width as f32,
            right: scene.camera.right.to_array(),
            height: scene.height as f32,
            up: scene.camera.up.to_array(),
            num_samples: 1,
        };
        let upload = |label, bytes, usage| {
            self.ctx
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents: bytes,
                    usage,
                })
        };
        let params = GpuWhittedParams::new(scene, tools.len(), prep);
        Ok(WhittedGpuScene {
            device_id: self.id,
            upload_id: next_upload_id(),
            camera: upload(
                "Ray camera",
                bytemuck::bytes_of(&camera),
                wgpu::BufferUsages::UNIFORM,
            ),
            planes: upload(
                "Ray planes/tools",
                bytemuck::cast_slice(&packed),
                wgpu::BufferUsages::STORAGE,
            ),
            environment,
            dimensions: upload(
                "Ray HDR dimensions",
                bytemuck::bytes_of(&dims),
                wgpu::BufferUsages::UNIFORM,
            ),
            frost: compute::upload(
                &self.ctx.device,
                "Ray frost",
                &frost,
                wgpu::BufferUsages::STORAGE,
            ),
            params,
            pixels: u32::try_from(pixels).expect("pixel count checked against u32::MAX above"),
            taps: params.counts[2],
        })
    }
}

fn next_upload_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_UPLOAD: AtomicU64 = AtomicU64::new(1);
    NEXT_UPLOAD.fetch_add(1, Ordering::Relaxed)
}

#[cfg(test)]
mod shadow_upload_tests {
    use super::*;
    use crate::optics::{
        raytracer::environment::{
            LightingPreset,
            tray_shadow::{TRAY_SHADOW_BANDS, TrayShadowKey, TrayShadowMap},
        },
        studio_rig::StudioRig,
    };

    /// The stone-shadow upload declines a map over the storage limit (it never
    /// truncates) and lays the texels out after the one-texel pad in the map's own order, which
    /// distinct texels make visible: a reordered or dropped texel changes the vector.
    #[test]
    fn shadow_upload_obeys_storage_limit_and_preserves_texel_order() {
        let map = TrayShadowMap::from_parts(
            -1.0,
            [0.0, 0.0],
            2.0,
            2,
            vec![1.0; 4 * TRAY_SHADOW_BANDS],
            vec![
                [0.1, 0.2, 0.3],
                [0.4, 0.5, 0.6],
                [0.7, 0.8, 0.9],
                [1.0, 1.1, 1.2],
            ],
            TrayShadowKey(42),
        );
        let rig = StudioRig::new(0.0, 0.5);
        let env = WhittedGpuEnv::Studio {
            preset: LightingPreset::LightTent,
            exposure: 1.0,
            rig: &rig,
            shadow: [0.0; 2],
            rgb: glam::Vec3::ONE,
            backdrop: 0.5,
            tray_shadow: Some(&map),
            tray_mirror: None,
            sky_axis: glam::Vec3::Y,
        };
        assert!(matches!(
            environment_upload(&env, 79),
            Err(WhittedGpuError::Declined(_))
        ));
        let (texels, _) = environment_upload(&env, 80).expect("fits exactly");
        assert_eq!(
            texels,
            vec![
                [0.0; 4],
                [0.1, 0.2, 0.3, 0.0],
                [0.4, 0.5, 0.6, 0.0],
                [0.7, 0.8, 0.9, 0.0],
                [1.0, 1.1, 1.2, 0.0]
            ]
        );
    }
}
