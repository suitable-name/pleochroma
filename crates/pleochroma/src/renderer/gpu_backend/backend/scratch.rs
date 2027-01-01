//! The scratch-buffer pool of [`GpuBackend`]: zeroed frame-sized buffers kept between requests.

use std::sync::{Mutex, PoisonError};

use glam::Vec3;

use super::{DECLINE_DEVICE_LOST, GpuBackend, error_reason};
use crate::{
    geometry::tool::ToolPrimitive,
    renderer::{frame_scene::FrameScene, gpu::GpuFrameRenderer, gpu_backend::admission},
};

/// The most scratch buffers [`GpuBackend`] keeps between requests. Each is as large as
/// the biggest frame it served (12 bytes a pixel), so the pool is kept small; requests
/// beyond it allocate their own and drop it afterwards.
const MAX_POOLED_SCRATCH: usize = 2;

impl GpuBackend {
    pub(super) fn check_scratch_device_admission(
        &self,
        mutex: &Mutex<GpuFrameRenderer>,
        scene: &FrameScene<'_>,
        tools: &[ToolPrimitive],
        pixels: usize,
        spp: u32,
    ) -> Result<(), &'static str> {
        if pixels == 0 || spp == 0 {
            return Ok(());
        }
        // `lock_renderer` yields `None` only for a poisoned mutex, which marks the backend lost.
        let renderer = self.lock_renderer(mutex).ok_or(DECLINE_DEVICE_LOST)?;
        admission::check_geometry_binding(scene, tools, &renderer.context().device.limits())
            .map_err(admission::GpuSceneDecline::message)?;
        renderer
            .storage_chunk_pixels(pixels, spp)
            .map_err(|error| error_reason(&error))?;
        drop(renderer);
        Ok(())
    }

    /// A zeroed buffer of `len` pixels from the pool (or a new one).
    pub(in crate::renderer::gpu_backend) fn take_scratch(
        &self,
        len: usize,
    ) -> Result<Vec<Vec3>, &'static str> {
        let mut buffer = self
            .scratch_pool
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop()
            .unwrap_or_default();
        crate::renderer::scene_admission::resize_sums(&mut buffer, len)?;
        Ok(buffer)
    }

    /// Takes an exact-capacity scratch so a previously pooled large frame cannot bypass a budget.
    pub(super) fn take_exact_scratch(&self, len: usize) -> Result<Vec<Vec3>, &'static str> {
        let mut buffer = {
            let mut pool = self
                .scratch_pool
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            pool.iter()
                .position(|buffer| buffer.capacity() == len)
                .map_or_else(Vec::new, |index| pool.swap_remove(index))
        };
        crate::renderer::gpu_backend::resize_budgeted_sums(&mut buffer, len)?;
        Ok(buffer)
    }

    pub(super) fn take_live_scratch(
        &self,
        pixels: usize,
    ) -> Result<(Vec<Vec3>, Vec<Vec3>), &'static str> {
        let sum = self.take_scratch(pixels)?;
        match self.take_scratch(pixels) {
            Ok(odd) => Ok((sum, odd)),
            Err(reason) => {
                self.return_scratch(sum);
                Err(reason)
            }
        }
    }

    /// Hands `buffer` back for the next request, unless the pool is already full.
    pub(in crate::renderer::gpu_backend) fn return_scratch(&self, buffer: Vec<Vec3>) {
        if buffer.capacity() == 0 {
            return;
        }
        let mut pool = self
            .scratch_pool
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if pool.len() < MAX_POOLED_SCRATCH {
            pool.push(buffer);
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::GpuBackend;

    #[test]
    fn exact_scratch_keeps_an_old_large_frame_out_of_the_active_byte_budget() {
        let backend = GpuBackend::disabled();
        let large = vec![Vec3::ONE; 1024];
        backend.return_scratch(large);
        let old_policy = backend.take_scratch(4).expect("ordinary pooled scratch");
        assert_eq!(old_policy.len(), 4);
        assert!(
            old_policy.capacity() >= 1024,
            "a length-only check would undercount"
        );
        backend.return_scratch(old_policy);

        let small = backend
            .take_exact_scratch(4)
            .expect("admitted small scratch");
        assert_eq!(small.capacity(), 4);
        assert_eq!(small, [Vec3::ZERO; 4]);
        let address = small.as_ptr();
        backend.return_scratch(small);
        let reused = backend
            .take_exact_scratch(4)
            .expect("an exact pool match can be reused");
        assert_eq!(reused.as_ptr(), address);
        assert_eq!(reused.capacity(), 4);
    }
}
