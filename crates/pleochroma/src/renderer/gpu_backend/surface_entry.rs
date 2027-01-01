//! The surface-finish entry points of [`GpuBackend`]: the `try_accumulate_geom*` family with the
//! stone's facet surfaces, faceting machine and abraded edge riding with the request.

use std::sync::atomic::AtomicBool;

use glam::Vec3;

use super::{
    GpuAccumulate, GpuBackend, GpuPass, GpuPictureOutput, GpuSceneRef, RequestTiming,
    backend::GeomStone,
};
use crate::{
    geometry::tool::ToolPrimitive,
    optics::raytracer::{FrameSolveReport, surface::SurfaceScene},
    renderer::{buffers::GpuSurfaceScene, frame_scene::SampleRange},
};

impl GpuBackend {
    /// [`Self::try_accumulate_geom`] with the stone's surface finish: the facet surfaces, the
    /// faceting machine and the abraded edge of `surface`. An ideal scene is exactly
    /// [`Self::try_accumulate_geom`]. The finish rides with the request, so callers sharing
    /// this backend never trace each other's surfaces.
    ///
    /// A picture that is traced (`true`) adds its sums to `out.accum` and merges what it lost to
    /// failed crystal boundary solves into `out.lost`; a declined one touches neither.
    pub fn try_accumulate_geom_surface(
        &self,
        scene: &GpuSceneRef<'_>,
        tools: &[ToolPrimitive],
        surface: &SurfaceScene<'_>,
        sample_offset: u32,
        spp: u32,
        out: &mut GpuPictureOutput<'_>,
    ) -> bool {
        let never_cancel = AtomicBool::new(false);
        matches!(
            self.try_accumulate_geom_surface_cancellable(
                GpuPass {
                    scene,
                    tools,
                    surface,
                    sample_offset,
                    spp,
                },
                out.accum,
                &never_cancel,
                out.lost,
            ),
            GpuAccumulate::Done
        )
    }

    /// [`Self::try_accumulate_geom_cancellable`] with the stone's surface finish -- see
    /// [`Self::try_accumulate_geom_surface`].
    ///
    /// An `accum` that is not `scene.width * scene.height` long is declined with the typed
    /// `SceneError::Buffer` reason, untouched.
    ///
    /// What a [`GpuAccumulate::Done`] picture lost to failed crystal boundary solves is merged
    /// into `lost`; any other outcome leaves `lost` as it was.
    pub fn try_accumulate_geom_surface_cancellable(
        &self,
        pass: GpuPass<'_>,
        accum: &mut [Vec3],
        cancel: &AtomicBool,
        lost: &mut FrameSolveReport,
    ) -> GpuAccumulate {
        self.try_accumulate_filtered(pass, accum, cancel, |_| {}, lost)
    }

    /// Like [`Self::try_accumulate_geom_surface_cancellable`], but applies `filter`
    /// to the completed pass before adding it. A declined or cancelled pass neither
    /// calls the filter nor touches the accumulated prefix.
    ///
    /// An `accum` without one entry per pixel is declined with the typed `SceneError::Buffer`
    /// reason, untouched. `lost` as in [`Self::try_accumulate_geom_surface_cancellable`].
    pub fn try_accumulate_filtered(
        &self,
        pass: GpuPass<'_>,
        accum: &mut [Vec3],
        cancel: &AtomicBool,
        filter: impl FnOnce(&mut [Vec3]),
        lost: &mut FrameSolveReport,
    ) -> GpuAccumulate {
        self.try_accumulate_filtered_timed(pass, accum, cancel, filter, lost)
            .0
    }

    /// [`Self::try_accumulate_filtered`] that also returns the request's own timing summary:
    /// `Some` only with `PLEOCHROMA_GPU_TIMING` set and a request that reached the GPU turns.
    /// The summary belongs to this call alone, so overlapping requests on one backend each get
    /// their own from their own result.
    ///
    /// An `accum` without one entry per pixel is declined with the typed `SceneError::Buffer`
    /// reason, untouched. `lost` as in [`Self::try_accumulate_geom_surface_cancellable`].
    pub fn try_accumulate_filtered_timed(
        &self,
        pass: GpuPass<'_>,
        accum: &mut [Vec3],
        cancel: &AtomicBool,
        filter: impl FnOnce(&mut [Vec3]),
        lost: &mut FrameSolveReport,
    ) -> (GpuAccumulate, Option<RequestTiming>) {
        let surface = GpuSurfaceScene::from_scene(pass.surface);
        self.accumulate_geom_surface(
            GeomStone {
                scene: pass.scene,
                tools: pass.tools,
                surface: Some(&surface),
            },
            SampleRange::new(pass.sample_offset, pass.spp),
            accum,
            cancel,
            filter,
            lost,
        )
    }
}
