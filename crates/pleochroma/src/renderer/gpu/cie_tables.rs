//! The CIE tables buffer of the transport shaders.
//!
//! `cie_1931_cmf` and `d65_relative_spectral_power` read one uniform buffer, `cie_tables`
//! (`@group(0) @binding(220)`, the struct `CieTables` that `build/cie_tables.rs` declares), whose
//! rows [`buffers::cie_table_rows`] builds. The buffer is built once per device ([`upload_cie_tables`]) and
//! bound by every pipeline whose entry point reaches one of the two functions.

use crate::renderer::{buffers, gpu::compute};

/// The `@binding` number of `cie_tables` in `@group(0)`.
pub const CIE_TABLES_BINDING: u32 = 220;

/// Uploads [`buffers::cie_table_rows`] into a new uniform buffer on `device`.
#[must_use]
pub fn upload_cie_tables(device: &wgpu::Device) -> wgpu::Buffer {
    compute::upload(
        device,
        "cie tables",
        &buffers::cie_table_rows(),
        wgpu::BufferUsages::UNIFORM,
    )
}
