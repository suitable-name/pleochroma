//! Compile the actual material pipeline and upload the actual scene off the image
//! worker, retaining all preparation in the backend for the next real sample range.
//!
//! A shader warm-up ([`GpuBackend::warm_pipelines_cancellable`] over
//! [`GpuBackend::warm_up_materials`]) does the same for one stand-in scene per material class,
//! before any real scene asks.
use super::{DECLINE_DEVICE_LOST, DECLINE_NO_ADAPTER, GpuBackend};
use crate::{
    geometry::tool::ToolPrimitive,
    optics::{materials::GemMaterial, raytracer::surface::SurfaceScene},
    renderer::{
        buffers::GpuSurfaceScene,
        gpu::frame::{
            DECLINE_INVALID, TurnRequest, classify_material, material_class, nothing_to_build,
        },
        gpu_backend::{GpuPreparationKey, GpuSceneRef, GpuWarmFamilies, GpuWarmUp},
        scene_admission::effective_bounces,
    },
};
use std::sync::atomic::{AtomicBool, Ordering};

impl GpuBackend {
    /// What [`Self::prepare_geom_surface_cancellable`] compiles for `scene`: the class of its
    /// pipeline (material, optics tables, tray variant) and its bounce limit.
    #[must_use]
    pub fn preparation_key(scene: &GpuSceneRef<'_>) -> GpuPreparationKey {
        let environment = scene.environment;
        let tray = if environment.tray_shadow().is_some() || environment.tray_mirror().is_some() {
            material_class::TRAY_SHADOW
        } else {
            0
        };
        GpuPreparationKey {
            class: material_class::pipeline_key(classify_material(scene.material) | tray),
            bounces: effective_bounces(scene.max_bounces),
        }
    }

    /// Compiles the scene's selected pipeline and uploads its geometry, surfaces and
    /// environment without tracing or changing any accumulation/sample counter.
    ///
    /// Check cancellation before and after the FIFO turn and synchronous compilation.
    /// A preparation worker should retain this backend for subsequent image work.
    pub fn prepare_geom_surface_cancellable(
        &self,
        scene: &GpuSceneRef<'_>,
        tools: &[ToolPrimitive],
        surface: &SurfaceScene<'_>,
        cancel: &AtomicBool,
    ) -> GpuWarmUp {
        self.warm_pipelines_cancellable(scene, tools, surface, GpuWarmFamilies::default(), cancel)
    }

    /// [`Self::prepare_geom_surface_cancellable`] plus the pipelines of `families` for the
    /// scene's material class, so a later live or cached pass of a scene of that class compiles
    /// nothing. The scene's uploads stay until the next turn replaces them.
    ///
    /// Takes one FIFO turn like any request, so a real request waits for at most one warm-up
    /// step. Cancellation is checked before and after the turn.
    ///
    /// [`GpuWarmUp::NotNeeded`] says that this device never runs such a scene;
    /// [`GpuWarmUp::Failed`] that a kernel is missing.
    pub fn warm_pipelines_cancellable(
        &self,
        scene: &GpuSceneRef<'_>,
        tools: &[ToolPrimitive],
        surface: &SurfaceScene<'_>,
        families: GpuWarmFamilies,
        cancel: &AtomicBool,
    ) -> GpuWarmUp {
        if cancel.load(Ordering::Relaxed) {
            return GpuWarmUp::Cancelled;
        }
        if scene.width == 0 || scene.height == 0 {
            return GpuWarmUp::Failed(DECLINE_INVALID);
        }
        let gpu_scene = scene.frame();
        let accepted = match super::super::admission::admit(
            &gpu_scene,
            tools,
            *surface,
            scene.interior_extent.as_ref(),
        ) {
            Ok(accepted) => accepted,
            Err(reason) => return GpuWarmUp::NotNeeded(reason.message()),
        };
        if let Some(reason) = self.work_decline(scene, 1) {
            return GpuWarmUp::NotNeeded(reason);
        }
        if self.lost.load(Ordering::Acquire) && !self.try_recover() {
            return GpuWarmUp::Failed(DECLINE_DEVICE_LOST);
        }
        let Some(mutex) = &self.renderer else {
            return GpuWarmUp::Failed(DECLINE_NO_ADAPTER);
        };
        let ticket = self.turnstile.take_ticket();
        let _turn = self.turnstile.wait_for_turn(ticket);
        if cancel.load(Ordering::Relaxed) {
            return GpuWarmUp::Cancelled;
        }
        if self.lost.load(Ordering::Acquire) {
            return GpuWarmUp::Failed(DECLINE_DEVICE_LOST);
        }
        let Some(mut renderer) = self.lock_renderer(mutex) else {
            return GpuWarmUp::Failed(DECLINE_DEVICE_LOST);
        };
        if let Some(limits) = self.configured_limits() {
            renderer.set_chunk_budget_bytes(limits.chunk_budget_bytes);
        }

        let encoded_surface = GpuSurfaceScene::from_scene(surface);
        let request = TurnRequest {
            scene: &gpu_scene,
            tools,
            pipeline_class: classify_material(scene.material),
            sample_offset: 0,
            spp: 1,
            cancel: Some(cancel),
            max_chunks: 0,
            surface: Some(&encoded_surface),
            estimator: None,
            interior_extent: accepted.extent,
        };
        let result = renderer.warm_pipelines(&request, families);
        drop(renderer);
        if let Err(error) = result {
            let never_runs = nothing_to_build(&error);
            let reason = self.note_error(error);
            return if never_runs {
                GpuWarmUp::NotNeeded(reason)
            } else {
                GpuWarmUp::Failed(reason)
            };
        }
        if cancel.load(Ordering::Relaxed) {
            GpuWarmUp::Cancelled
        } else {
            GpuWarmUp::Built
        }
    }

    /// Whether this backend's device keeps compiled pipelines between runs: wgpu's pipeline
    /// cache (Vulkan) with the application's cache folder set
    /// (`gpu::pipeline_cache::set_pipeline_cache_dir`). Without it every start compiles again.
    /// `false` for a disabled or lost backend. Never waits for a render: while the renderer is
    /// busy, the answer is the one last read from it.
    #[must_use]
    pub fn persists_pipelines(&self) -> bool {
        if self.lost.load(Ordering::Acquire) {
            return false;
        }
        let Some(mutex) = &self.renderer else {
            return false;
        };
        if let Some(renderer) = self.peek_renderer(mutex) {
            self.pipelines_persist
                .store(renderer.persists_pipelines(), Ordering::Relaxed);
        }
        !self.lost.load(Ordering::Acquire) && self.pipelines_persist.load(Ordering::Relaxed)
    }

    /// How many pipelines this process compiled from source instead of loading them from the
    /// persistent cache, since it started
    /// ([`crate::renderer::gpu::pipeline_cache::fresh_compiles`]). A shader warm-up compares the
    /// number before and after a step: a step that raises it built something fresh. Stays `0`
    /// on a device that keeps no driver data, where the caller treats every step as fresh
    /// ([`Self::persists_pipelines`] is `false`).
    #[must_use]
    pub fn fresh_pipeline_compiles() -> u64 {
        crate::renderer::gpu::pipeline_cache::fresh_compiles()
    }

    /// The part of [`Self::fresh_pipeline_compiles`] counted on the calling thread
    /// ([`crate::renderer::gpu::pipeline_cache::fresh_compiles_on_this_thread`]): a warm-up step
    /// compares it before and after, exactly even while other threads compile.
    #[must_use]
    pub fn fresh_pipeline_compiles_on_this_thread() -> u64 {
        crate::renderer::gpu::pipeline_cache::fresh_compiles_on_this_thread()
    }

    /// One material per Path-Traced pipeline class, for a shader warm-up: `first` when the GPU
    /// traces it, then the first built-in material of every other class, in catalogue order.
    ///
    /// The class is the material's ([`classify_material`], with the process's optics-table
    /// choice) folded like the pipeline caches fold it ([`material_class::pipeline_key`]); the
    /// tray variants come from the scene, not the material.
    #[must_use]
    pub fn warm_up_materials(first: Option<&GemMaterial>) -> Vec<GemMaterial> {
        let catalogue: &[GemMaterial] = GemMaterial::built_in();
        let mut keys = Vec::new();
        let mut materials = Vec::new();
        for material in first.into_iter().chain(catalogue) {
            if !material.gpu_supported() {
                continue;
            }
            let key = material_class::pipeline_key(classify_material(material));
            if !keys.contains(&key) {
                keys.push(key);
                materials.push(material.clone());
            }
        }
        materials
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane},
        optics::raytracer::{
            Camera, DEFAULT_FOV_DEG, EnvironmentSource, LightingPreset, MAX_TRACER_BOUNCES,
            environment::TrayMirror,
        },
    };

    fn scene<'a>(
        camera: &'a Camera,
        material: &'a GemMaterial,
        planes: &'a [GpuFacetPlane],
        environment: EnvironmentSource<'a>,
        width: u32,
        max_bounces: u32,
    ) -> GpuSceneRef<'a> {
        GpuSceneRef {
            camera,
            width,
            height: 8,
            planes,
            facet_finishes: &[],
            material,
            max_bounces,
            environment,
            estimator: None,
            interior_extent: None,
        }
    }

    fn key(
        material: &GemMaterial,
        planes: &[GpuFacetPlane],
        environment: EnvironmentSource<'_>,
        width: u32,
        max_bounces: u32,
    ) -> GpuPreparationKey {
        let camera = Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a valid pose");
        GpuBackend::preparation_key(&scene(
            &camera,
            material,
            planes,
            environment,
            width,
            max_bounces,
        ))
    }

    #[test]
    fn the_preparation_key_follows_the_kernel_and_nothing_else() {
        let diamond = GemMaterial::diamond();
        let brilliant = StandardGemCuts::standard_round_brilliant();
        let emerald = StandardGemCuts::emerald_cut();
        let studio = |exposure, yaw| {
            LightingPreset::RingLights
                .studio(exposure, yaw, 0.95)
                .with_backdrop(0.23)
        };
        let plain = studio(1.0, 0.85);
        let base = key(&diamond, &brilliant, plain, 8, 12);
        assert_eq!(key(&diamond, &brilliant, plain, 16, 12), base);
        assert_eq!(key(&diamond, &brilliant, studio(2.0, 0.85), 8, 12), base);
        assert_eq!(key(&diamond, &brilliant, studio(1.0, 1.2), 8, 12), base);
        assert_eq!(key(&diamond, &emerald, plain, 8, 12), base);

        let mirrored = plain.with_tray_mirror(TrayMirror::new(-0.3, 0.04));
        let tray = key(&diamond, &brilliant, mirrored, 8, 12);
        assert_ne!(tray, base);
        #[cfg(feature = "stone-shadow")]
        {
            use crate::{
                geometry::tool::StoneGeometry,
                optics::raytracer::environment::tray_shadow::{
                    TrayShadowInput, TrayShadowQuality, build_tray_shadow,
                },
            };
            let map = build_tray_shadow(
                &TrayShadowInput {
                    geom: StoneGeometry {
                        planes: &brilliant,
                        tools: &[],
                    },
                    material: &diamond,
                    preset: LightingPreset::RingLights,
                    yaw: 0.3,
                    pitch: 0.8,
                    max_bounces: 1,
                },
                TrayShadowQuality::Preview,
                &AtomicBool::new(false),
                &mut |_| {},
            )
            .expect("a round brilliant under a ring light carries a shadow");
            for environment in [
                plain.with_tray_shadow(Some(&map)),
                mirrored.with_tray_shadow(Some(&map)),
            ] {
                assert_eq!(key(&diamond, &brilliant, environment, 8, 12), tray);
            }
        }

        let zircon = GemMaterial::by_name("Zircon").expect("a built-in material");
        assert_ne!(key(&zircon, &brilliant, plain, 8, 12), base);
        assert_ne!(key(&diamond, &brilliant, plain, 8, 2), base);
        assert_eq!(
            key(&diamond, &brilliant, plain, 8, u32::MAX),
            key(&diamond, &brilliant, plain, 8, MAX_TRACER_BOUNCES)
        );
    }

    #[test]
    fn the_warm_up_list_has_one_gpu_material_per_class_with_the_first_one_first() {
        let first = GemMaterial::built_in()
            .iter()
            .rev()
            .find(|material| material.gpu_supported())
            .expect("a built-in material the GPU traces")
            .clone();
        let list = GpuBackend::warm_up_materials(Some(&first));
        assert_eq!(
            list.first().map(|m| m.name.as_str()),
            Some(first.name.as_str())
        );
        let mut keys: Vec<u32> = list
            .iter()
            .map(|m| material_class::pipeline_key(classify_material(m)))
            .collect();
        assert!(list.iter().all(GemMaterial::gpu_supported));
        let count = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), count, "one material per class");
        // Every class of the catalogue is covered.
        for material in GemMaterial::built_in().iter().filter(|m| m.gpu_supported()) {
            let key = material_class::pipeline_key(classify_material(material));
            assert!(keys.contains(&key), "{} has no stand-in", material.name);
        }
    }

    #[test]
    fn without_a_first_material_the_list_starts_with_the_catalogue() {
        let list = GpuBackend::warm_up_materials(None);
        let first = GemMaterial::built_in()
            .iter()
            .find(|material| material.gpu_supported())
            .expect("a built-in material the GPU traces");
        assert_eq!(
            list.first().map(|m| m.name.as_str()),
            Some(first.name.as_str())
        );
    }
}
