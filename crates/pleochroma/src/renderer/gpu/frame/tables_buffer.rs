//! The GPU table buffer of the optics lookup tables, and the renderer's use of it.
//!
//! A class with [`material_class::OPTICS_TABLES`] compiles the table variant of the megakernel
//! (`super::tables_source`) and binds one storage buffer, built from the material's index range
//! by `optics::tables::pack_gpu_words`, at `OPTICS_TABLES_BINDING` of every bind group of that
//! pipeline. [`OpticsTablesGpu`] holds the buffer and rebuilds it only when the encoded material
//! changes, so a progressive render builds the tables once.
//!
//! A class without the bit never reaches this buffer: its sources, bind groups and uploads
//! are the plain ones.

use std::sync::Once;

use super::{
    GpuPipelineKind,
    renderer::GpuFrameRenderer,
    specialisation::material_class,
    tables_source::{megakernel_tables_source, megakernel_uses_tables},
};
use crate::{
    optics::{
        materials::GemMaterial,
        tables::{OpticsTableSet, pack_disabled_gpu_words, pack_gpu_words, upload_gpu_buffer},
    },
    renderer::{buffers::GpuGemMaterial, gpu::MEGAKERNEL_STORAGE_BUFFERS},
};

/// Cache key of the disabled buffer; its length differs from every encoded material's.
const DISABLED_KEY: &[u8] = b"disabled";

/// The optics-table buffer of one render, rebuilt only when the encoded material changes.
///
/// It keeps the buffer it replaced as well, so two materials that take turns (two requests, or a
/// colour edit and back) build their tables once each.
#[derive(Default)]
pub struct OpticsTablesGpu {
    /// The bytes of the encoded material the buffer was built for (or [`DISABLED_KEY`]).
    key: Vec<u8>,
    buffer: Option<wgpu::Buffer>,
    /// The key and buffer the current ones replaced last.
    spare: Option<(Vec<u8>, wgpu::Buffer)>,
}

impl OpticsTablesGpu {
    /// Makes the buffer for `key` the current one when it is the current or the spare one;
    /// false when neither was built for `key`. A non-matching current buffer becomes the spare.
    fn select(&mut self, key: &[u8]) -> bool {
        if self.buffer.is_some() && self.key == key {
            return true;
        }
        if let Some((spare_key, spare_buffer)) = self
            .spare
            .take_if(|(spare_key, _)| spare_key.as_slice() == key)
        {
            let current_key = std::mem::replace(&mut self.key, spare_key);
            if let Some(current) = self.buffer.replace(spare_buffer) {
                self.spare = Some((current_key, current));
            }
            return true;
        }
        false
    }

    /// Installs a freshly built buffer for `key`, keeping the one it replaces as the spare.
    fn install(&mut self, key: &[u8], buffer: wgpu::Buffer) {
        let current_key = std::mem::replace(&mut self.key, key.to_vec());
        if let Some(current) = self.buffer.replace(buffer) {
            self.spare = Some((current_key, current));
        }
    }

    /// Makes the buffer hold the tables of `material`, building them unless `key` (the bytes of
    /// the encoded material) is the one the buffer (or the spare) was built for.
    pub fn ensure(&mut self, device: &wgpu::Device, material: &GemMaterial, key: &[u8]) {
        if self.select(key) {
            return;
        }
        let set = OpticsTableSet::for_material(material);
        self.install(key, upload_gpu_buffer(device, &pack_gpu_words(&set)));
    }

    /// Makes the buffer a disabled one: a table kernel then runs the shipped closed forms.
    pub fn ensure_disabled(&mut self, device: &wgpu::Device) {
        if self.select(DISABLED_KEY) {
            return;
        }
        self.install(
            DISABLED_KEY,
            upload_gpu_buffer(device, &pack_disabled_gpu_words()),
        );
    }

    /// The buffer to bind at `OPTICS_TABLES_BINDING`; `None` until one was built.
    #[must_use]
    pub const fn buffer(&self) -> Option<&wgpu::Buffer> {
        self.buffer.as_ref()
    }
}

/// Whether `device` can bind the table buffer beside the storage buffers of the largest kernel.
///
/// The megakernel binds [`MEGAKERNEL_STORAGE_BUFFERS`] storage buffers, the table buffer is one
/// more, and an adaptive pass adds its pixel list: a device that grants fewer runs without the
/// tables instead of failing to build a pipeline.
#[must_use]
pub fn tables_supported_by(device: &wgpu::Device) -> bool {
    device.limits().max_storage_buffers_per_shader_stage > MEGAKERNEL_STORAGE_BUFFERS + 1
}

impl GpuFrameRenderer {
    /// `class` as this renderer can run it: without [`material_class::OPTICS_TABLES`] when the
    /// legacy wavefront is selected, the device grants too few storage buffers, or the shipped
    /// megakernel has no table variant. A class without the bit is returned unchanged.
    pub(super) fn effective_class(&self, class: u32) -> u32 {
        // Warns once per process that the tables are dropped.
        static WARNED: Once = Once::new();
        if !material_class::uses_optics_tables(class) {
            return class;
        }
        if self.pipeline_kind == GpuPipelineKind::Megakernel
            && tables_supported_by(&self.ctx.device)
            && megakernel_tables_source().is_some()
        {
            return class;
        }
        WARNED.call_once(|| {
            tracing::warn!(
                "the optics lookup tables are not available on this GPU renderer (legacy \
                 wavefront selected, too few storage buffers, or no table variant of the \
                 shader); rendering without them"
            );
        });
        class & !material_class::OPTICS_TABLES
    }

    /// Builds the table buffer of `material` when the prepared `class` uses the tables, and
    /// records whether it does ([`Self::optics_tables_in_use`]).
    pub(super) fn prepare_tables(
        &mut self,
        class: u32,
        material: &GemMaterial,
        encoded: &GpuGemMaterial,
    ) {
        self.tables_in_use = megakernel_uses_tables(class);
        if self.tables_in_use {
            self.optics_tables
                .ensure(&self.ctx.device, material, bytemuck::bytes_of(encoded));
        }
    }

    /// The table buffer a bind group of `class` must hold at `OPTICS_TABLES_BINDING`; `None` for
    /// a class that does not use the tables.
    pub(super) fn optics_tables_for(&self, class: u32) -> Option<&wgpu::Buffer> {
        if megakernel_uses_tables(class) {
            self.optics_tables.buffer()
        } else {
            None
        }
    }

    /// Whether the most recently prepared turn compiled and bound the optics lookup tables.
    ///
    /// `false` before the first turn, and for every turn whose class does not carry
    /// [`material_class::OPTICS_TABLES`] (or whose renderer cannot run the tables, see
    /// [`Self::effective_class`]).
    #[must_use]
    pub const fn optics_tables_in_use(&self) -> bool {
        self.tables_in_use
    }
}

#[cfg(test)]
mod tests {
    use super::OpticsTablesGpu;
    use crate::renderer::gpu::merge_tests;

    /// A storage buffer of `size` bytes, standing in for a built table buffer.
    fn buffer_of(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("optics tables spare test"),
            size,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        })
    }

    /// The buffer that was current is the spare, and a key neither slot holds is refused.
    #[test]
    fn the_spare_table_buffer_swaps_back_and_unknown_keys_change_nothing() {
        let name = "the_spare_table_buffer_swaps_back_and_unknown_keys_change_nothing";
        let Some(ctx) = merge_tests::context_or_skip(name) else {
            return;
        };
        let device = &ctx.device;
        let mut tables = OpticsTablesGpu::default();
        tables.install(b"A", buffer_of(device, 4));
        tables.install(b"B", buffer_of(device, 8));
        assert_eq!(tables.buffer().map(wgpu::Buffer::size), Some(8));

        assert!(tables.select(b"A"), "A is the spare and comes back");
        assert_eq!(tables.buffer().map(wgpu::Buffer::size), Some(4));
        assert_eq!(tables.key, b"A".to_vec());
        assert_eq!(
            tables.spare.as_ref().map(|(key, _)| key.as_slice()),
            Some(b"B".as_slice())
        );

        assert!(!tables.select(b"C"), "C was never built");
        assert_eq!(tables.buffer().map(wgpu::Buffer::size), Some(4));
        assert_eq!(tables.key, b"A".to_vec());
        assert_eq!(
            tables.spare.as_ref().map(|(key, _)| key.as_slice()),
            Some(b"B".as_slice())
        );

        // A third buffer replaces the spare: B is gone, A is the spare.
        tables.install(b"C", buffer_of(device, 12));
        assert_eq!(tables.buffer().map(wgpu::Buffer::size), Some(12));
        assert!(!tables.select(b"B"));
        assert!(tables.select(b"A"));
        assert_eq!(tables.buffer().map(wgpu::Buffer::size), Some(4));
    }
}
