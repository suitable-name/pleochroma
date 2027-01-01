//! The upload of one path cache slab: every byte of it crosses to the device through
//! [`SlabTransfers`], one transfer per buffer and slab.

use wgpu::BufferUsages;

use crate::renderer::{gpu::compute, gpu_backend::HostSlab};

/// A slab on the GPU.
pub(super) struct GpuSlab {
    pub(super) words: wgpu::Buffer,
    pub(super) tile_offsets: wgpu::Buffer,
}

/// The device side of a slab upload. Each call is one transfer, and [`upload_slab`] reaches the
/// device through nothing else.
pub(super) trait SlabTransfers {
    /// A storage buffer of `size` bytes holding `parts` back to back from offset 0.
    ///
    /// # Errors
    ///
    /// The symptom text when the creation mapping cannot be written. It is not classified here:
    /// the caller that reports it asks what the device recorded.
    fn words(&mut self, size: u64, parts: &[&[u8]]) -> Result<wgpu::Buffer, String>;

    /// The storage buffer of the word offset of every tile.
    fn tile_offsets(&mut self, offsets: &[u32]) -> wgpu::Buffer;
}

/// One transfer a test saw: which buffer it filled and the bytes of it that it wrote.
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Transfer {
    pub(super) buffer: &'static str,
    pub(super) range: std::ops::Range<u64>,
}

/// The transfers into the device. It has no queue, so a slab costs no staging copy.
pub(super) struct DeviceTransfers<'a> {
    pub(super) device: &'a wgpu::Device,
    /// Test seam: every transfer of the renderer, in order.
    #[cfg(test)]
    pub(super) log: &'a mut Vec<Transfer>,
    /// Test seam: the creation mapping of the words cannot be written.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) unmappable: bool,
}

/// The symptom of a creation mapping that cannot be written.
fn unwritable(cause: &dyn std::fmt::Display) -> String {
    format!("mapped buffer range could not be written: {cause}")
}

impl SlabTransfers for DeviceTransfers<'_> {
    fn words(&mut self, size: u64, parts: &[&[u8]]) -> Result<wgpu::Buffer, String> {
        #[cfg(all(test, not(target_arch = "wasm32")))]
        if self.unmappable {
            return Err(unwritable(&"the test's fault"));
        }
        let words = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("path cache slab words"),
            size: size.max(4),
            // The words are written through the creation mapping, so no COPY_DST; COPY_SRC lets
            // the upload test read the buffer back.
            usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC,
            mapped_at_creation: true,
        });
        let mut mapped = words
            .slice(..)
            .get_mapped_range_mut()
            .map_err(|error| unwritable(&error))?;
        let mut offset = 0_usize;
        for bytes in parts {
            mapped
                .slice(offset..offset + bytes.len())
                .copy_from_slice(bytes);
            offset += bytes.len();
        }
        drop(mapped);
        words.unmap();
        #[cfg(test)]
        self.log.push(Transfer {
            buffer: "words",
            range: 0..offset as u64,
        });
        Ok(words)
    }

    fn tile_offsets(&mut self, offsets: &[u32]) -> wgpu::Buffer {
        let buffer = compute::upload(
            self.device,
            "path cache slab tile offsets",
            offsets,
            // COPY_SRC for the upload test's readback.
            BufferUsages::STORAGE | BufferUsages::COPY_SRC,
        );
        #[cfg(test)]
        self.log.push(Transfer {
            buffer: "tile offsets",
            range: 0..size_of_val(offsets) as u64,
        });
        buffer
    }
}

/// Uploads a slab: its tiles back to back in one storage buffer, and the table of tile offsets.
///
/// The tiles are copied straight into the buffer's creation mapping, so no staging copy of the
/// whole slab is made.
///
/// # Errors
///
/// The symptom text of [`SlabTransfers::words`].
pub(super) fn upload_slab(
    device: &mut impl SlabTransfers,
    host: &HostSlab<'_>,
) -> Result<GpuSlab, String> {
    let parts: Vec<&[u8]> = host
        .tiles
        .iter()
        .map(|tile| bytemuck::cast_slice(tile.as_words()))
        .collect();
    let words = device.words(host.bytes(), &parts)?;
    let tile_offsets = device.tile_offsets(&host.tile_offsets);
    Ok(GpuSlab {
        words,
        tile_offsets,
    })
}
