//! GPU-side HDR environment-map data (behind the `gpu` feature).
//!
//! [`HdrEnvGpuData`] is the storage-buffer upload
//! `spectral_transport.wgsl`'s `transport_main` megakernel reads from at
//! `env_mode == transport_env_mode::HDR_MAP`. The megakernel reads texels itself via a
//! plain `array<vec4<f32>>` STORAGE buffer and does its own bilinear filtering
//! (`hdr_env_sample_bilinear` in `spectral_transport.wgsl`) to mirror
//! [`super::env_map::EnvironmentMap::radiance_at`]'s exact `f32` arithmetic order --
//! `wgpu`'s hardware texture sampler has no such bit-exactness guarantee, which is why
//! the map is uploaded as a storage buffer rather than a sampled texture. The texels are
//! uploaded as decoded: the scene's exposure is a uniform (`GpuTransportParams::hdr_exposure`)
//! the kernel applies per lookup, so an exposure change never re-uploads the map.
//!
//! # `HdrEnvGpuData` bindings
//!
//! Bound at `spectral_transport.wgsl` group 0, bindings 10 (`hdr_texels`, `vec4<f32>` per
//! texel, row-major, alpha channel unused/zero), 11 (`hdr_env_dims`, a `width`/`height`
//! uniform), and 12/13/14 (the next-event-estimation GPU port's
//! [`super::env_map_distribution::Distribution2D`] importance-sampling data
//! `dist1d_find_bucket`/`dist1d_sample_continuous`/`dist1d_pdf`/`dist2d_sample`/
//! `dist2d_pdf` binary-search against). These bindings are ALWAYS part of
//! `transport_main`'s auto-inferred bind group layout -- `sample_environment_with_rig`
//! calls `hdr_env_radiance_at` unconditionally in the compiled kernel (the `env_mode`
//! branch is a RUNTIME check, not an `override`-resolved one, so naga's per-entry-point
//! reachability analysis cannot prune it) -- so every dispatch of `transport_main`, HDR
//! or not, must bind something valid here. [`HdrEnvGpuData::try_dummy`] is the
//! always-present fallback for every non-HDR scene (and every self-test that never
//! exercises HDR at all): a single black texel plus its (degenerate, but well-formed)
//! `Distribution2D`, bound the same way a real map would be, so `transport_main`'s bind
//! group never needs a HDR-specific pipeline variant.
//!
//! # Bindings 12/13/14's layout
//!
//! `Distribution2D` (see that type's own doc comment) is a marginal
//! [`super::env_map_distribution::Distribution1D`] over rows plus one conditional
//! `Distribution1D` per row. Rather than one buffer per `Distribution1D` field (which
//! would need a variable number of bindings, one per row), the marginal and every row's
//! conditional are flattened into two shared storage buffers:
//!
//! - Binding 12 (`dist_func`, `array<f32>`, length `width*height + height + TABLE_LEN`): the first
//!   `width*height` entries are each row's own raw (un-normalized) bucket weights
//!   (`Distribution1D::func`), row-major; the trailing `height` entries are the
//!   marginal's own `func` array, which -- by the construction of
//!   [`super::env_map_distribution::Distribution2D::new`] (`marginal_func.push(dist.func_int)` per
//!   row) -- is EXACTLY each
//!   row's own [`super::env_map_distribution::Distribution1D::func_int`], so this one
//!   trailing slice serves both "the marginal's own bucket weights" AND "each
//!   conditional row's own normalization scalar" without uploading the same numbers
//!   twice. The last `TABLE_LEN` entries are not part of the distribution: they are the
//!   energy-compensation table of the ground (frosted) facet
//!   (`compensation::table_values`),
//!   which the megakernel and the ground arm kernel read from the END of the buffer
//!   (`arrayLength(&dist_func) - GROUND_TABLE_WORDS`). It rides here rather than in a binding of
//!   its own; the distribution's indexing never reaches it.
//! - Binding 13 (`dist_cdf`, `array<f32>`, length `height*(width+1) + (height+1)`): the
//!   first `height*(width+1)` entries are each row's own `Distribution1D::cdf` (length
//!   `width+1`), row-major; the trailing `height+1` entries are the marginal's own cdf.
//! - Binding 14 (`dist_dims`, uniform): `width`, `height`, and the marginal's own
//!   overall [`super::env_map_distribution::Distribution1D::func_int`] (distinct from
//!   any individual row's -- see binding 12 above), needed by `dist1d_pdf`'s marginal
//!   call exactly like [`GpuHdrEnvDims`] already carries `width`/`height` for bindings
//!   10/11.
use super::env_map::EnvironmentMap;
use crate::renderer::gpu::compute;

/// `spectral_transport.wgsl`'s `HdrEnvDims` uniform struct, binding 11. Four `u32`s, 16 bytes;
/// the two pad words are explicit. [`HdrEnvGpuData::try_upload`] and [`HdrEnvGpuData::try_dummy`] are
/// the production constructors. `pub(crate)` only so `layout_check::run_hdr_env_dims` can echo
/// a sample instance through `phase2_layout_echo.wgsl`.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuHdrEnvDims {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) _pad0: u32,
    pub(crate) _pad1: u32,
}

const _: () = assert!(size_of::<GpuHdrEnvDims>() == 16);

/// `spectral_transport.wgsl`'s `GpuDistDims` uniform struct, binding 14 (see the layout notes
/// above for what each field feeds). `_pad0` makes it 16 bytes, as for [`GpuHdrEnvDims`].
/// `pub(crate)` for the same reason.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuDistDims {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) marginal_func_int: f32,
    pub(crate) _pad0: f32,
}

const _: () = assert!(size_of::<GpuDistDims>() == 16);

/// The five GPU buffers backing `spectral_transport.wgsl`'s bindings 10-14 -- see this
/// module's doc comment. Rebuilt (never mutated in place) whenever the bound
/// [`EnvironmentMap`] changes identity; see `renderer::gpu::frame::FrameSceneBuffers`'s
/// own doc comment for the caching policy around this type.
pub(crate) struct HdrEnvGpuData {
    pub(crate) texels: wgpu::Buffer,
    pub(crate) dims: wgpu::Buffer,
    /// Binding 12 (`dist_func`) -- see this module's doc comment.
    pub(crate) dist_func: wgpu::Buffer,
    /// Binding 13 (`dist_cdf`) -- see this module's doc comment.
    pub(crate) dist_cdf: wgpu::Buffer,
    /// Binding 14 (`dist_dims`) -- see this module's doc comment.
    pub(crate) dist_dims: wgpu::Buffer,
    /// The bytes of the texel, `dist_func` and `dist_cdf` storage buffers (`hdr_env_storage_bytes`).
    storage_bytes: u64,
}

/// Flattens `dist`'s marginal + per-row-conditional [`Distribution1D`]s into the
/// `(dist_func, dist_cdf, dist_dims)` triple bindings 12/13/14 read -- see this module's
/// doc comment ("Bindings 12/13/14's layout") for the exact layout this builds.
/// Shared by [`HdrEnvGpuData::try_upload`] and [`HdrEnvGpuData::try_dummy`] (the latter via a
/// degenerate `1x1` [`EnvironmentMap::uniform`]) so there is exactly one place that
/// encodes this layout, rather than a hand-derived dummy risking drifting from it.
fn flatten_distribution(
    device: &wgpu::Device,
    dist: &super::env_map::Distribution2D,
    label_prefix: &str,
) -> Result<(wgpu::Buffer, wgpu::Buffer, wgpu::Buffer), compute::UploadError> {
    let width = dist.width();
    let height = dist.height();
    let marginal = dist.marginal();
    let conditional = dist.conditional();

    let mut func = Vec::with_capacity(
        width * height + height + crate::optics::raytracer::surface::compensation::TABLE_LEN,
    );
    let mut cdf = Vec::with_capacity(height * (width + 1) + (height + 1));
    for row in conditional {
        func.extend_from_slice(row.func());
        cdf.extend_from_slice(row.cdf());
    }
    // Trailing `height` entries: the marginal's own func array, which is exactly each
    // row's own `func_int` by `Distribution2D::new`'s construction -- see this module's
    // doc comment for why one array serves both roles.
    func.extend_from_slice(marginal.func());
    cdf.extend_from_slice(marginal.cdf());
    // The ground facet's energy-compensation table (see the module documentation).
    func.extend_from_slice(crate::optics::raytracer::surface::compensation::table_values());

    let func_buf = compute::try_upload(
        device,
        &format!("{label_prefix} dist func"),
        &func,
        wgpu::BufferUsages::STORAGE,
    )?;
    let cdf_buf = compute::try_upload(
        device,
        &format!("{label_prefix} dist cdf"),
        &cdf,
        wgpu::BufferUsages::STORAGE,
    )?;
    let dist_label = format!("{label_prefix} dist dims");
    let dims = GpuDistDims {
        width: compute::gpu_size(width, &dist_label, "the distribution width")?,
        height: compute::gpu_size(height, &dist_label, "the distribution height")?,
        marginal_func_int: marginal.func_int(),
        _pad0: 0.0,
    };
    let dims_buf = compute::try_upload(
        device,
        &format!("{label_prefix} dist dims"),
        std::slice::from_ref(&dims),
        wgpu::BufferUsages::UNIFORM,
    )?;
    Ok((func_buf, cdf_buf, dims_buf))
}

/// Byte counts of the texel, `dist_func` and `dist_cdf` storage buffers of a `width x height` map.
///
/// The counts are `16wh`, `4(wh + h + TABLE_LEN)` and `4(h(w + 1) + h + 1)`, saturating at `u64::MAX`.
#[must_use]
pub(crate) const fn hdr_env_storage_bytes(width: u64, height: u64) -> [u64; 3] {
    let texels = width.saturating_mul(height);
    let texel_bytes = texels.saturating_mul(16);
    let func_entries = texels
        .saturating_add(height)
        .saturating_add(crate::optics::raytracer::surface::compensation::TABLE_LEN as u64);
    let cdf_entries = height
        .saturating_mul(width.saturating_add(1))
        .saturating_add(height)
        .saturating_add(1);
    [
        texel_bytes,
        func_entries.saturating_mul(4),
        cdf_entries.saturating_mul(4),
    ]
}

impl HdrEnvGpuData {
    /// One-shot upload for the shader self-checks.
    ///
    /// # Errors
    ///
    /// [`compute::UploadError`] when the device cannot map a buffer for its initial contents; a
    /// self-check reports it as a failed check, a frame declines the pass.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub(crate) fn upload(
        device: &wgpu::Device,
        map: &EnvironmentMap,
    ) -> Result<Self, compute::UploadError> {
        Self::try_upload(device, map)
    }

    /// One-shot placeholder for the shader self-checks.
    ///
    /// # Errors
    ///
    /// As [`Self::upload`].
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub(crate) fn dummy(device: &wgpu::Device) -> Result<Self, compute::UploadError> {
        Self::try_dummy(device)
    }

    /// Uploads `map`'s texels (row-major RGB, see [`EnvironmentMap::pixels`]) as a
    /// `vec4<f32>`-padded storage buffer (alpha channel `0.0`, unread by
    /// `hdr_env_sample_bilinear`) plus its `(width, height)` uniform, and
    /// `map`'s own importance-sampling [`Distribution2D`](super::env_map::Distribution2D)
    /// flattened via [`flatten_distribution`].
    ///
    /// A fresh upload every call -- no in-place update -- since a caller only calls this
    /// when the map's identity has actually changed (a whole new panorama, not a
    /// per-frame refresh of the same one).
    ///
    /// Reports a failed initial mapping. Callers check
    /// [`Self::fits_storage_binding`] first (the device cache, `HdrEnvCache::map`, does so for
    /// every production path), so an oversized map never reaches `compute::upload`.
    pub(crate) fn try_upload(
        device: &wgpu::Device,
        map: &EnvironmentMap,
    ) -> Result<Self, compute::UploadError> {
        // Checked before anything is allocated: an oversized map is a typed error, not a panic.
        let width = compute::gpu_size(map.width(), "hdr env dims", "the env-map width")?;
        let height = compute::gpu_size(map.height(), "hdr env dims", "the env-map height")?;
        let texels: Vec<[f32; 4]> = map
            .pixels()
            .iter()
            .map(|&[r, g, b]| [r, g, b, 0.0])
            .collect();
        let texels_buf = compute::try_upload(
            device,
            "hdr env texels",
            &texels,
            wgpu::BufferUsages::STORAGE,
        )?;
        let dims = GpuHdrEnvDims {
            width,
            height,
            _pad0: 0,
            _pad1: 0,
        };
        let dims_buf = compute::try_upload(
            device,
            "hdr env dims",
            std::slice::from_ref(&dims),
            wgpu::BufferUsages::UNIFORM,
        )?;
        let (dist_func, dist_cdf, dist_dims) =
            flatten_distribution(device, map.distribution(), "hdr env")?;
        let storage_bytes = hdr_env_storage_bytes(
            u64::try_from(map.width()).unwrap_or(u64::MAX),
            u64::try_from(map.height()).unwrap_or(u64::MAX),
        )
        .iter()
        .fold(0_u64, |sum, bytes| sum.saturating_add(*bytes));
        Ok(Self {
            texels: texels_buf,
            dims: dims_buf,
            dist_func,
            dist_cdf,
            dist_dims,
            storage_bytes,
        })
    }

    /// The bytes of this upload's texel, `dist_func` and `dist_cdf` storage buffers.
    #[must_use]
    pub(crate) const fn storage_bytes(&self) -> u64 {
        self.storage_bytes
    }

    /// `true` if `map`'s texel buffer (`width * height * 16` bytes, one `vec4<f32>` per texel)
    /// fits within `device`'s `max_storage_buffer_binding_size`.
    ///
    /// Nothing upstream of [`Self::try_upload`] bounds the map's size. An oversized buffer would
    /// fail wgpu validation in `compute::upload`, an uncaptured error that can panic the render
    /// thread. The limit is the adapter's own: the WebGPU baseline is 128 MiB, and a real
    /// adapter may offer more. The device cache (`HdrEnvCache::map`) makes this check for every
    /// production path.
    #[must_use]
    pub(crate) fn fits_storage_binding(device: &wgpu::Device, map: &EnvironmentMap) -> bool {
        let width = u64::try_from(map.width()).unwrap_or(u64::MAX);
        let height = u64::try_from(map.height()).unwrap_or(u64::MAX);
        let max_binding_bytes = device.limits().max_storage_buffer_binding_size;
        let [texel_bytes, func_bytes, cdf_bytes] = hdr_env_storage_bytes(width, height);
        texel_bytes <= max_binding_bytes
            && func_bytes <= max_binding_bytes
            && cdf_bytes <= max_binding_bytes
    }

    /// A single black (`0,0,0,0`) texel at `1x1` -- the always-valid placeholder bound
    /// whenever the scene's environment is NOT an HDR map (see this module's doc comment
    /// for why bindings 10/11 must still hold something). `hdr_env_radiance_at` is never
    /// actually called against this data at runtime (the `env_mode` branch that would call
    /// it is only taken for `EnvironmentSource::HdrMap`), so its content is arbitrary; zero
    /// keeps it visibly inert if that invariant is ever violated by a future edit. Bindings
    /// 12/13/14 get the degenerate-but-well-formed `Distribution2D` a `1x1`
    /// [`EnvironmentMap::uniform`] builds (via [`flatten_distribution`]), for the same
    /// "never actually read, but must still be a valid bind group entry" reason.
    pub(crate) fn try_dummy(device: &wgpu::Device) -> Result<Self, compute::UploadError> {
        let texels: [[f32; 4]; 1] = [[0.0, 0.0, 0.0, 0.0]];
        let texels_buf = compute::try_upload(
            device,
            "hdr env texels (dummy, non-HDR scene)",
            &texels,
            wgpu::BufferUsages::STORAGE,
        )?;
        let dims = GpuHdrEnvDims {
            width: 1,
            height: 1,
            _pad0: 0,
            _pad1: 0,
        };
        let dims_buf = compute::try_upload(
            device,
            "hdr env dims (dummy, non-HDR scene)",
            std::slice::from_ref(&dims),
            wgpu::BufferUsages::UNIFORM,
        )?;
        let dummy_map = EnvironmentMap::uniform(1, 1, [0.0, 0.0, 0.0]);
        let (dist_func, dist_cdf, dist_dims) = flatten_distribution(
            device,
            dummy_map.distribution(),
            "hdr env (dummy, non-HDR scene)",
        )?;
        let storage_bytes = hdr_env_storage_bytes(1, 1)
            .iter()
            .fold(0_u64, |sum, bytes| sum.saturating_add(*bytes));
        Ok(Self {
            texels: texels_buf,
            dims: dims_buf,
            dist_func,
            dist_cdf,
            dist_dims,
            storage_bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::hdr_env_storage_bytes;

    /// The WebGPU baseline `max_storage_buffer_binding_size`.
    const BASELINE_BINDING_BYTES: u64 = 128 * 1024 * 1024;

    #[test]
    fn the_distribution_buffers_never_exceed_the_texel_buffer_or_the_baseline() {
        for (width, height) in [(1_u64, 1_u64), (2, 1), (64, 32), (8192, 4096)] {
            let [texels, func, cdf] = hdr_env_storage_bytes(width, height);
            assert_eq!(texels, 16 * width * height);
            let bound = texels.max(BASELINE_BINDING_BYTES);
            assert!(func <= bound, "func {func} > {bound} at {width}x{height}");
            assert!(cdf <= bound, "cdf {cdf} > {bound} at {width}x{height}");
        }
    }

    #[test]
    fn the_byte_counts_match_the_documented_formulas() {
        let table = crate::optics::raytracer::surface::compensation::TABLE_LEN as u64;
        let [_, func, cdf] = hdr_env_storage_bytes(64, 32);
        assert_eq!(func, 4 * (64 * 32 + 32 + table));
        assert_eq!(cdf, 4 * (32 * 65 + 32 + 1));
    }

    #[test]
    fn an_absurd_map_size_saturates_instead_of_wrapping() {
        let [texels, func, cdf] = hdr_env_storage_bytes(u64::MAX, u64::MAX);
        assert_eq!([texels, func, cdf], [u64::MAX; 3]);
    }
}
