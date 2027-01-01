//! Scene-keyed GPU upload and admission for the tray buffer at binding 190: the spectral
//! tray-shadow map and the Tray Reflection's header words.

use super::{GpuFrameRenderer, GpuPipelineKind, material_class, tray_shadow_source};
#[cfg(not(target_arch = "wasm32"))]
use crate::optics::raytracer::environment::{
    TrayMirror,
    tray_shadow::{TrayShadowKey, TrayShadowMap, pack_gpu_words_with_mirror},
};
#[cfg(not(target_arch = "wasm32"))]
use crate::renderer::gpu::{compute, lru_slots::SlotCache};
use crate::{
    optics::tables::{OpticsTables, default_optics_tables},
    renderer::gpu::MEGAKERNEL_STORAGE_BUFFERS,
};

/// Buffer bindings (uniform and storage) of the shipped megakernel: bindings 0 through 14 and the
/// CIE tables at 220.
const MEGAKERNEL_TOTAL_BUFFERS: u32 = 16;

/// What the uploaded tray buffer holds: the shadow map's identity and the mirror's two header
/// values as raw bits (plane height and `R0`), so the key is `Eq` and bit-exact.
#[cfg(not(target_arch = "wasm32"))]
type TrayBufferKey = (Option<TrayShadowKey>, Option<[u32; 2]>);

/// The cache key of a (shadow, mirror) pair.
#[cfg(not(target_arch = "wasm32"))]
fn tray_buffer_key(map: Option<&TrayShadowMap>, mirror: Option<TrayMirror>) -> TrayBufferKey {
    (
        map.map(TrayShadowMap::key),
        mirror.map(|m| [m.plane_y().to_bits(), m.reflectance().to_bits()]),
    )
}

/// The tray buffers of the most recently used scenes ([`SlotCache`]), so a few scenes taking turns
/// upload theirs once each. The most recently used buffer is the one bound.
///
/// Native only: the web build binds no tray buffer.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(super) struct TrayShadowGpu {
    slots: SlotCache<TrayBufferKey, wgpu::Buffer>,
}

#[cfg(not(target_arch = "wasm32"))]
impl TrayShadowGpu {
    /// Uploads the shadow and mirror pair unless a cached buffer already holds it. A mirror-only
    /// scene uploads a header-only buffer (shadow flag off, no texels) with header words 10
    /// through 12 set.
    fn ensure(
        &mut self,
        device: &wgpu::Device,
        map: Option<&TrayShadowMap>,
        mirror: Option<TrayMirror>,
    ) -> Result<(), compute::UploadError> {
        let key = tray_buffer_key(map, mirror);
        if self.slots.touch(&key) {
            return Ok(());
        }
        let buffer = compute::try_upload(
            device,
            "tray shadow and reflection",
            &pack_gpu_words_with_mirror(map, mirror),
            wgpu::BufferUsages::STORAGE,
        )?;
        self.slots.insert(key, buffer);
        Ok(())
    }

    /// The buffer of the scene prepared last.
    fn buffer(&self) -> Option<&wgpu::Buffer> {
        self.slots.current()
    }
}

impl GpuFrameRenderer {
    /// Whether an ordinary production pass can bind the shadow and optional optics tables.
    #[must_use]
    pub fn supports_tray_shadow(&self) -> bool {
        let tables = if default_optics_tables() == OpticsTables::On {
            material_class::OPTICS_TABLES
        } else {
            0
        };
        self.supports_tray_shadow_class(
            self.effective_class(material_class::TRAY_SHADOW | tables),
            false,
        )
    }

    /// Exact class admission; no shadow bit is discarded when resources are insufficient.
    pub(super) fn supports_tray_shadow_class(&self, class: u32, live: bool) -> bool {
        let needed = MEGAKERNEL_STORAGE_BUFFERS
            + 1
            + u32::from(live)
            + u32::from(material_class::uses_optics_tables(class));
        // The combined uniform + storage count of the kernel: its sixteen buffers plus the same
        // optional extras (`set_pipeline_kind` checks the wavefront's combined count the same way).
        let needed_total = MEGAKERNEL_TOTAL_BUFFERS
            + 1
            + u32::from(live)
            + u32::from(material_class::uses_optics_tables(class));
        let limits = self.ctx.device.limits();
        self.pipeline_kind == GpuPipelineKind::Megakernel
            && limits.max_storage_buffers_per_shader_stage >= needed
            && limits.max_buffers_and_acceleration_structures_per_shader_stage >= needed_total
            && tray_shadow_source::megakernel_source_for(class).is_some()
            && tray_shadow_source::megakernel_live_source_for(class).is_some()
    }

    /// Whether an ordinary production pass can bind the Tray Reflection and the optics tables.
    ///
    /// Delegates to [`Self::supports_tray_shadow`]: the two features ride the same tray variant of
    /// the megakernel and the same binding 190, and the class admission ignores which tray bit is
    /// set, so a renderer that can run one can run the other.
    #[must_use]
    pub fn supports_tray_mirror(&self) -> bool {
        self.supports_tray_shadow()
    }

    /// Makes the current map and mirror available to subsequent ordinary and live dispatches.
    /// Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn prepare_tray_shadow(
        &mut self,
        map: Option<&TrayShadowMap>,
        mirror: Option<TrayMirror>,
    ) -> Result<(), super::GpuFrameError> {
        if map.is_some() || mirror.is_some() {
            self.tray_shadow
                .ensure(&self.ctx.device, map, mirror)
                .map_err(|error| {
                    error.classify(
                        &self.ctx,
                        super::GpuFrameError::Declined,
                        super::GpuFrameError::DeviceLost,
                    )
                })?;
        }
        Ok(())
    }

    /// Buffer bound only by a pipeline carrying the scene's shadow or mirror bit. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn tray_shadow_for(&self, class: u32) -> Option<&wgpu::Buffer> {
        if material_class::uses_tray_variant(class) {
            self.tray_shadow.buffer()
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geometry::cuts::StandardGemCuts,
        optics::{
            materials::GemMaterial,
            raytracer::{Camera, EnvironmentSource, LightingPreset},
        },
        renderer::{
            frame_scene::FrameScene,
            gpu::{
                environment_check::build_tray_shadow_check_map,
                event_wavefront::{EventWavefrontRenderer, EwError},
                merge_tests,
            },
        },
    };
    use glam::Vec3;

    /// Asserts that the legacy wavefront and the event wavefront decline a scene whose rig gets
    /// the tray feature `attach` adds, and that `supports` says the same, writing nothing.
    fn wavefront_declines<'t>(
        name: &str,
        attach: impl FnOnce(EnvironmentSource<'static>) -> EnvironmentSource<'t>,
        supports: fn(&GpuFrameRenderer) -> bool,
    ) {
        let Some(mut renderer) = merge_tests::renderer_or_skip(name) else {
            return;
        };
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let rig = LightingPreset::LightTent
            .studio(1.0, 0.0, 0.5)
            .with_backdrop(0.23);
        let scene = FrameScene {
            camera: &camera,
            width: 2,
            height: 2,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 4,
            environment: attach(rig),
        };
        let mut output = vec![Vec3::ZERO; 4];
        // `set_pipeline_kind` stays on the megakernel on a device too small for the wavefront.
        renderer.set_pipeline_kind(GpuPipelineKind::Wavefront);
        if renderer.pipeline_kind() == GpuPipelineKind::Wavefront {
            assert!(!supports(&renderer));
            assert!(matches!(
                renderer.accumulate(&scene, 0, 1, &mut output),
                Err(super::super::GpuFrameError::TrayVariant)
            ));
            assert_eq!(output, vec![Vec3::ZERO; 4]);
        }
        let Some(ctx) = merge_tests::context_or_skip(name) else {
            return;
        };
        let mut event = EventWavefrontRenderer::new(ctx);
        let result = pollster::block_on(event.accumulate(&scene, 0, 1, &mut output));
        assert!(matches!(result, Err(EwError::TrayVariant)));
        assert_eq!(output, vec![Vec3::ZERO; 4]);
    }

    #[test]
    fn legacy_and_event_wavefront_decline_shadowed_scenes() {
        let shadow = build_tray_shadow_check_map();
        wavefront_declines(
            "legacy_and_event_wavefront_decline_shadowed_scenes",
            |rig| rig.with_tray_shadow(Some(&shadow)),
            GpuFrameRenderer::supports_tray_shadow,
        );
    }

    #[test]
    fn legacy_and_event_wavefront_decline_mirrored_scenes() {
        let mirror = TrayMirror::new(-1.0, 0.04).expect("valid mirror");
        wavefront_declines(
            "legacy_and_event_wavefront_decline_mirrored_scenes",
            |rig| rig.with_tray_mirror(Some(mirror)),
            GpuFrameRenderer::supports_tray_mirror,
        );
    }

    /// A shadow map and a mirror attached to a light that stays with the viewer reach no
    /// kernel: the device frame equals the frame without them, bit for bit. Fails if the frame
    /// renderer selects or binds the tray variant for such a scene. The light tent is the control.
    #[test]
    fn a_viewer_lighting_binds_no_tray_on_the_device() {
        let name = "a_viewer_lighting_binds_no_tray_on_the_device";
        let Some(mut renderer) = merge_tests::renderer_or_skip(name) else {
            return;
        };
        let camera = Camera::new(0.35, 0.6, 5.0, 18.0).expect("a fixed pose is a valid camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let shadow = build_tray_shadow_check_map();
        let mirror = TrayMirror::new(shadow.plane_y(), 0.5).expect("valid mirror");
        let can_bind = renderer.supports_tray_shadow();
        let mut bits = |environment: EnvironmentSource<'_>| -> Vec<[u32; 3]> {
            let scene = FrameScene {
                camera: &camera,
                width: 16,
                height: 16,
                planes: &planes,
                facet_finishes: &[],
                material: &material,
                max_bounces: 4,
                environment,
            };
            let mut output = vec![Vec3::ZERO; 256];
            renderer
                .accumulate(&scene, 0, 4, &mut output)
                .expect("a device frame");
            output
                .iter()
                .map(|p| p.to_array().map(f32::to_bits))
                .collect()
        };
        for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
            let plain = preset.studio(1.0, 0.0, 0.5).with_backdrop(0.23);
            let attached = plain
                .with_tray_shadow(Some(&shadow))
                .with_tray_mirror(Some(mirror));
            assert_eq!(bits(attached), bits(plain), "{preset:?}");
        }
        let tent = LightingPreset::LightTent
            .studio(1.0, 0.0, 0.5)
            .with_backdrop(0.23);
        let unsupported = bits(tent);
        if can_bind {
            assert_ne!(
                bits(tent.with_tray_mirror(Some(mirror))),
                unsupported,
                "the control: the light tent reads the mirror"
            );
        }
    }

    /// Two scenes taking turns (A, B, A) swap their buffers through the cache: the
    /// third call uploads nothing, and the buffer that was current stays cached.
    #[test]
    fn the_tray_buffer_swaps_back_to_the_cached_one_without_an_upload() {
        let name = "the_tray_buffer_swaps_back_to_the_cached_one_without_an_upload";
        let Some(ctx) = merge_tests::context_or_skip(name) else {
            return;
        };
        let device = &ctx.device;
        let map = build_tray_shadow_check_map();
        let mirror = TrayMirror::new(-1.0, 0.04).expect("valid mirror");
        let key_a = tray_buffer_key(Some(&map), None);
        let key_b = tray_buffer_key(None, Some(mirror));
        assert_ne!(key_a, key_b);

        let mut tray = TrayShadowGpu::default();
        tray.ensure(device, Some(&map), None)
            .expect("upload the tray buffer");
        let buffer_a = tray.buffer().cloned();
        assert_eq!(tray.slots.current_key(), Some(&key_a));
        tray.ensure(device, None, Some(mirror))
            .expect("upload the tray buffer");
        let buffer_b = tray.buffer().cloned();
        assert_eq!(tray.slots.current_key(), Some(&key_b));
        assert_ne!(
            buffer_a.as_ref().map(wgpu::Buffer::size),
            buffer_b.as_ref().map(wgpu::Buffer::size),
            "a mirror-only buffer has no texels"
        );

        tray.ensure(device, Some(&map), None)
            .expect("upload the tray buffer");
        assert_eq!(tray.slots.current_key(), Some(&key_a));
        assert!(
            tray.buffer().cloned() == buffer_a,
            "A came back, not rebuilt"
        );
    }

    /// Three scenes taking turns (A, B, C, A, B, C) upload their tray buffers once
    /// each: the second round binds the very buffers the first round uploaded.
    #[test]
    fn three_tray_scenes_taking_turns_upload_each_buffer_once() {
        let name = "three_tray_scenes_taking_turns_upload_each_buffer_once";
        let Some(ctx) = merge_tests::context_or_skip(name) else {
            return;
        };
        let map = build_tray_shadow_check_map();
        let mirror_a = TrayMirror::new(-1.0, 0.04).expect("valid mirror");
        let mirror_b = TrayMirror::new(-1.0, 0.05).expect("valid mirror");
        let scenes = [
            (Some(&map), None),
            (None, Some(mirror_a)),
            (None, Some(mirror_b)),
        ];
        let mut tray = TrayShadowGpu::default();
        let mut first_round = Vec::new();
        for round in 0..2 {
            for (index, &(shadow, mirror)) in scenes.iter().enumerate() {
                tray.ensure(&ctx.device, shadow, mirror)
                    .expect("upload the tray buffer");
                let bound = tray.buffer().cloned().expect("a buffer is bound");
                if round == 0 {
                    first_round.push(bound);
                } else {
                    assert!(
                        bound == first_round[index],
                        "scene {index} uploaded again on the second round"
                    );
                }
            }
        }
        assert!(
            first_round[1] != first_round[2],
            "two mirrors are two uploads"
        );
    }

    /// The cache key follows the map and every mirror field (reflectance and plane):
    /// a key that leaves out the reflectance, the plane height or the map equates two different
    /// buffers, and one of the inequalities below fails.
    #[test]
    fn the_tray_buffer_key_follows_the_map_and_the_mirror_bits() {
        let shadow = build_tray_shadow_check_map();
        assert_ne!(
            tray_buffer_key(Some(&shadow), None),
            tray_buffer_key(None, None)
        );
        let a = TrayMirror::new(-1.0, 0.04);
        let b = TrayMirror::new(-1.0, 0.05);
        let c = TrayMirror::new(-1.5, 0.04);
        assert_eq!(tray_buffer_key(None, a), tray_buffer_key(None, a));
        assert_ne!(tray_buffer_key(None, a), tray_buffer_key(None, b));
        assert_ne!(tray_buffer_key(None, a), tray_buffer_key(None, c));
        assert_ne!(tray_buffer_key(None, a), tray_buffer_key(None, None));
    }
}
