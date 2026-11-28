//! The disk cache of forward records: the key, and a versioned binary format.
//!
//! The key is an FNV-1a hash over everything the records depend on (mesh, alignment, rig,
//! lighting, surface classes, the zone GEOMETRY (frame, shapes and boundary softness), inclusions,
//! views and masks, camera and backlight spectra, sample counts, bins, record budget, roughness
//! through the surface map, seed) and over [`FORMAT_VERSION`] and [`TRACER_REVISION`]. The
//! absorption of the zones is not part of it: re-fits that only change the absorption never
//! change the key, so they never trace again.
//!
//! The file name holds the key, and the key holds the versions, so a file written by another
//! version of the format or the tracer is never opened: it is orphaned, not overwritten, and the
//! library never deletes anything (the caller sweeps its cache directory by age).
//!
//! File layout (all little endian): the magic `ZFWD`, the format version (`u32`), the key
//! (`u64`), the payload, and an FNV-1a checksum (`u64`) of everything before it. A file of the
//! right name with the wrong magic, version, key or checksum, or with inconsistent lengths, is
//! ignored (the caller traces afresh and overwrites it). Both directions stream: the records are
//! written and read in blocks, never as one more copy of the whole file.

use std::{
    io::{self, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use pleochroma::optics::zoning::{MAX_ZONES, ZonedAbsorption};

use super::{
    ForwardInput, StoneIndex,
    lighting::{LightModel, PanelGeom, RigLighting},
    records::{
        CHROMA_MAX_CODE, CacheStatus, EvalPoint, ForwardRecords, ForwardStats, LENGTHS, PixelLoss,
        SpectralSetup, ViewRecords,
    },
    surface::{SurfaceClass, SurfaceMap},
};
use crate::rough_plan::{
    locate::{InclusionShell, Projection, RigProfile, Rigid},
    photometry::WorkingGrid,
    shape::RoughMesh,
};

/// The version of the binary format and of the key. Bump it when the layout or the set of
/// keyed inputs changes.
pub const FORMAT_VERSION: u32 = 4;

/// The revision of everything that decides what a trace stores for the same inputs.
///
/// That is the tracer
/// itself, the Fresnel and microfacet code, the zone kernels of `pleochroma`, the BVH, the light
/// model. Bump it with any change to those that can change a record; the key then changes and
/// old files are no longer found.
pub const TRACER_REVISION: u32 = 1;

const MAGIC: [u8; 4] = *b"ZFWD";

/// FNV-1a, 64 bits.
#[derive(Debug, Clone, Copy)]
pub struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self::new()
    }
}

impl Fnv {
    #[must_use]
    pub const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub fn bytes(&mut self, data: &[u8]) {
        for &byte in data {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    pub fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }

    pub fn usize(&mut self, v: usize) {
        self.u64(v as u64);
    }

    pub fn f64(&mut self, v: f64) {
        self.u64(v.to_bits());
    }

    pub fn f32(&mut self, v: f32) {
        self.bytes(&v.to_bits().to_le_bytes());
    }

    pub fn str(&mut self, s: &str) {
        self.usize(s.len());
        self.bytes(s.as_bytes());
    }

    #[must_use]
    pub const fn finish(&self) -> u64 {
        self.0
    }
}

fn hash_f64s(h: &mut Fnv, values: &[f64]) {
    for &v in values {
        h.f64(v);
    }
}

fn hash_mesh(h: &mut Fnv, mesh: &RoughMesh) {
    h.usize(mesh.vertices().len());
    for v in mesh.vertices() {
        hash_f64s(h, &v.to_array());
    }
    h.usize(mesh.triangles().len());
    for t in mesh.triangles() {
        for &i in t {
            h.u64(u64::from(i));
        }
    }
}

fn hash_rig(h: &mut Fnv, rig: &RigProfile) {
    h.usize(rig.views.len());
    for view in &rig.views {
        hash_f64s(h, &view.position);
        hash_f64s(h, &view.forward);
        hash_f64s(h, &view.up);
        match view.projection {
            Projection::Pinhole { focal_px } => {
                h.u64(1);
                h.f64(focal_px);
            }
            Projection::Orthographic { px_per_mm } => {
                h.u64(2);
                h.f64(px_per_mm);
            }
        }
        hash_f64s(h, &view.principal_point);
        h.u64(u64::from(view.image_size[0]));
        h.u64(u64::from(view.image_size[1]));
    }
    h.f64(rig.stone_n);
    h.f64(rig.surround_n);
}

fn hash_panel(h: &mut Fnv, panel: &PanelGeom) {
    hash_f64s(h, &panel.centre);
    hash_f64s(h, &panel.normal);
    hash_f64s(h, &panel.up);
    hash_f64s(h, &panel.size_mm);
}

fn hash_lighting(h: &mut Fnv, lighting: &RigLighting) {
    match &lighting.model {
        LightModel::Backlight { per_view, white } => {
            h.u64(1);
            h.usize(per_view.len());
            for panel in per_view {
                hash_panel(h, panel);
            }
            h.usize(white.len());
            for frame in white {
                match frame {
                    None => h.u64(0),
                    Some(frame) => {
                        h.u64(1);
                        let [fw, fh] = frame.full_size();
                        let (w, hh, scale) = frame.cells();
                        h.usize(fw);
                        h.usize(fh);
                        h.usize(w);
                        h.usize(hh);
                        h.f64(scale);
                        for level in frame.levels() {
                            for &channel in level {
                                h.f32(channel);
                            }
                        }
                    }
                }
            }
        }
        LightModel::UniformSurround => h.u64(2),
    }
    match &lighting.holder {
        None => h.u64(0),
        Some(mesh) => {
            h.u64(1);
            hash_mesh(h, mesh);
        }
    }
}

fn hash_surfaces(h: &mut Fnv, surfaces: &SurfaceMap) {
    let class = |h: &mut Fnv, class: SurfaceClass| match class {
        SurfaceClass::Polished => h.u64(0),
        SurfaceClass::Frosted { roughness } => {
            h.u64(1);
            h.f32(roughness);
        }
    };
    class(h, surfaces.default_class());
    h.usize(surfaces.overrides().len());
    for &(triangle, c) in surfaces.overrides() {
        h.u64(u64::from(triangle));
        class(h, c);
    }
}

fn hash_index(h: &mut Fnv, index: &StoneIndex) {
    match index {
        StoneIndex::Rig => h.u64(0),
        StoneIndex::Constant(n) => {
            h.u64(1);
            h.f64(*n);
        }
        StoneIndex::Dispersion(model) => {
            h.u64(2);
            h.str(&format!("{model:?}"));
        }
    }
}

/// The geometry of the zones: what the tracer reads (the `ZoneKernel` takes the frame, the
/// shapes and the boundary softness), and nothing of the absorption they carry or the axis flag.
fn hash_zones(h: &mut Fnv, zones: Option<&ZonedAbsorption>) {
    match zones {
        None => h.u64(0),
        Some(z) => {
            h.u64(1);
            h.str(&format!("{:?}", z.frame));
            h.f32(z.boundary_softness_mm);
            let used = z.zones.len().min(MAX_ZONES);
            h.usize(used);
            for zone in &z.zones[..used] {
                h.str(&format!("{:?}", zone.shape));
            }
        }
    }
}

fn hash_inclusion(h: &mut Fnv, shell: &InclusionShell) {
    h.usize(shell.points.len());
    for p in &shell.points {
        hash_f64s(h, &p.to_array());
    }
    h.usize(shell.triangles.len());
    for t in &shell.triangles {
        for &i in t {
            h.u64(u64::from(i));
        }
    }
    h.f64(shell.margin_mm);
}

fn hash_alignment(h: &mut Fnv, alignment: &Rigid) {
    hash_f64s(h, &alignment.rotation);
    hash_f64s(h, &alignment.translation);
}

/// The cache key of a trace request.
#[must_use]
pub fn cache_key(input: &ForwardInput<'_>) -> u64 {
    let mut h = Fnv::new();
    h.u64(u64::from(FORMAT_VERSION));
    h.u64(u64::from(TRACER_REVISION));
    hash_mesh(&mut h, input.mesh);
    hash_alignment(&mut h, &input.alignment);
    hash_rig(&mut h, &input.rig.rig);
    hash_lighting(&mut h, &input.rig.lighting);
    hash_surfaces(&mut h, input.surfaces);
    hash_index(&mut h, input.index);
    hash_zones(&mut h, input.zones);
    h.usize(input.inclusions.len());
    for shell in input.inclusions {
        hash_inclusion(&mut h, shell);
    }
    let opts = input.options;
    h.usize(input.views.len());
    for v in input.views {
        h.usize(v.view);
        h.usize(v.grid.width);
        h.usize(v.grid.height);
        hash_f64s(&mut h, &v.grid.origin);
        h.f64(v.grid.scale);
        match v.mask {
            None => h.u64(0),
            Some(mask) => {
                h.u64(1);
                h.usize(mask.width());
                h.usize(mask.height());
                for &bits in mask.bits() {
                    h.bytes(&[bits & opts.skip_flags]);
                }
            }
        }
        match v.rel_error_targets {
            None => h.u64(0),
            Some(targets) => {
                h.u64(1);
                for &t in targets {
                    h.f32(t);
                }
            }
        }
    }
    for channel in input.camera.sensitivity() {
        hash_f64s(&mut h, channel);
    }
    hash_f64s(&mut h, input.backlight.spd());
    h.usize(opts.samples);
    h.usize(opts.bins);
    hash_f64s(&mut h, &opts.lambda_range_nm);
    h.usize(opts.spectral_sub);
    h.u64(u64::from(opts.trace_dispersion));
    h.usize(opts.max_records);
    h.usize(opts.max_depth);
    h.usize(opts.max_sample_factor);
    h.f64(opts.target_rel_error);
    h.f64(opts.abs_error);
    h.f64(opts.reference_alpha_per_mm);
    h.f64(opts.flagged_limit);
    h.f64(opts.inclusion_limit);
    h.u64(u64::from(opts.skip_flags));
    h.u64(opts.seed);
    h.finish()
}

/// The file the records with this key live in.
#[must_use]
pub fn cache_path(dir: &Path, key: u64) -> PathBuf {
    dir.join(format!("forward-{key:016x}.zfwd"))
}

// ---------------------------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------------------------

/// A writer that hashes everything written through it.
struct HashWriter<W> {
    inner: W,
    hash: Fnv,
}

impl<W: Write> HashWriter<W> {
    fn put(&mut self, data: &[u8]) -> io::Result<()> {
        self.hash.bytes(data);
        self.inner.write_all(data)
    }

    fn put_u32(&mut self, v: u32) -> io::Result<()> {
        self.put(&v.to_le_bytes())
    }

    /// A count or index as the format's `u32`.
    fn put_len(&mut self, n: usize) -> io::Result<()> {
        let value = u32::try_from(n).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "a record count or index does not fit the u32 cache format",
            )
        })?;
        self.put_u32(value)
    }

    fn put_u64(&mut self, v: u64) -> io::Result<()> {
        self.put(&v.to_le_bytes())
    }

    fn put_f64(&mut self, v: f64) -> io::Result<()> {
        self.put(&v.to_bits().to_le_bytes())
    }

    fn put_f32(&mut self, v: f32) -> io::Result<()> {
        self.put(&v.to_bits().to_le_bytes())
    }

    /// Floats in blocks, so the bytes of a long list are never held at once.
    fn put_f32s(&mut self, values: &[f32]) -> io::Result<()> {
        let mut block = [0_u8; 4096];
        for part in values.chunks(block.len() / 4) {
            for (slot, &v) in block.as_chunks_mut::<4>().0.iter_mut().zip(part) {
                slot.copy_from_slice(&v.to_bits().to_le_bytes());
            }
            self.put(&block[..part.len() * 4])?;
        }
        Ok(())
    }

    fn put_u32s(&mut self, values: &[u32]) -> io::Result<()> {
        let mut block = [0_u8; 4096];
        for part in values.chunks(block.len() / 4) {
            for (slot, &v) in block.as_chunks_mut::<4>().0.iter_mut().zip(part) {
                slot.copy_from_slice(&v.to_le_bytes());
            }
            self.put(&block[..part.len() * 4])?;
        }
        Ok(())
    }

    fn put_u16s(&mut self, values: &[u16]) -> io::Result<()> {
        let mut block = [0_u8; 4096];
        for part in values.chunks(block.len() / 2) {
            for (slot, &v) in block.as_chunks_mut::<2>().0.iter_mut().zip(part) {
                slot.copy_from_slice(&v.to_le_bytes());
            }
            self.put(&block[..part.len() * 2])?;
        }
        Ok(())
    }
}

/// Writes `records` for `key` to `writer`: the body, then the checksum of the body.
///
/// # Errors
///
/// The writer's errors, and [`io::ErrorKind::InvalidInput`] for a count that does not fit the
/// format's `u32`.
pub fn write_records<W: Write>(
    writer: &mut W,
    records: &ForwardRecords,
    key: u64,
) -> io::Result<()> {
    let mut out = HashWriter {
        inner: writer,
        hash: Fnv::new(),
    };
    out.put(&MAGIC)?;
    out.put_u32(FORMAT_VERSION)?;
    out.put_u64(key)?;
    let spectral = &records.spectral;
    out.put_f64(spectral.lambda_min_nm)?;
    out.put_f64(spectral.lambda_max_nm)?;
    out.put_len(spectral.bins)?;
    out.put_len(spectral.traced_bins)?;
    out.put_len(spectral.eval_points.len())?;
    for point in &spectral.eval_points {
        out.put_len(point.bin)?;
        out.put_f64(point.lambda_nm)?;
        for w in point.weight {
            out.put_f64(w)?;
        }
    }
    out.put_len(records.n_zones)?;
    out.put_u64(records.stats.samples)?;
    out.put_f32(records.stats.max_cluster_range_mm)?;
    out.put_len(records.views.len())?;
    for view in &records.views {
        out.put_len(view.view)?;
        out.put_u64(view.grid.width as u64)?;
        out.put_u64(view.grid.height as u64)?;
        out.put_f64(view.grid.origin[0])?;
        out.put_f64(view.grid.origin[1])?;
        out.put_f64(view.grid.scale)?;
        out.put(&view.status)?;
        out.put_u16s(&view.samples)?;
        out.put_f32s(&view.mc_mean)?;
        out.put_f32s(&view.mc_variance)?;
        out.put_f32s(&view.mc_mean_clear)?;
        out.put_f32s(&view.mc_variance_clear)?;
        for loss in &view.loss {
            out.put_f32(loss.depth)?;
            out.put_f32(loss.invalid)?;
            out.put_f32(loss.inclusion)?;
            out.put_f32(loss.flagged)?;
        }
        out.put_u32s(&view.offsets)?;
        out.put_u64(view.record_count() as u64)?;
        out.put_f32s(&view.records)?;
        out.put_u64(view.chroma.len() as u64)?;
        out.put(&view.chroma)?;
    }
    let sum = out.hash.finish();
    out.inner.write_all(&sum.to_le_bytes())
}

/// Serialises `records` for `key`.
///
/// # Panics
///
/// When a record count or index does not fit the format's `u32` (records hold far fewer items).
#[must_use]
pub fn encode(records: &ForwardRecords, key: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(records.memory_bytes() + 1024);
    write_records(&mut out, records, key)
        .expect("a record count or index fits the u32 cache format");
    out
}

// ---------------------------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------------------------

/// A reader of the body of a cache file that hashes what it reads and never reads more than the
/// body holds, so a damaged length cannot ask for more memory than the file has bytes.
struct Reader<R> {
    inner: R,
    hash: Fnv,
    /// Bytes of the body not yet read.
    left: u64,
}

impl<R: Read> Reader<R> {
    /// Takes `n` bytes out of the body's budget.
    fn claim(&mut self, n: usize) -> Option<()> {
        let n = u64::try_from(n).ok()?;
        self.left = self.left.checked_sub(n)?;
        Some(())
    }

    /// Fills `buf` from the file and hashes it; the budget was claimed by the caller.
    fn fill(&mut self, buf: &mut [u8]) -> Option<()> {
        self.inner.read_exact(buf).ok()?;
        self.hash.bytes(buf);
        Some(())
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.claim(N)?;
        let mut bytes = [0_u8; N];
        self.fill(&mut bytes)?;
        Some(bytes)
    }

    fn u8s(&mut self, n: usize) -> Option<Vec<u8>> {
        self.claim(n)?;
        let mut out = vec![0_u8; n];
        self.fill(&mut out)?;
        Some(out)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }

    fn f64(&mut self) -> Option<f64> {
        self.u64().map(f64::from_bits)
    }

    fn f32(&mut self) -> Option<f32> {
        self.u32().map(f32::from_bits)
    }

    fn usize(&mut self) -> Option<usize> {
        usize::try_from(self.u64()?).ok()
    }

    /// `n` values of `WIDTH` bytes each, read in blocks and converted by `convert`.
    fn values<T, const WIDTH: usize>(
        &mut self,
        n: usize,
        convert: impl Fn([u8; WIDTH]) -> T,
    ) -> Option<Vec<T>> {
        self.claim(n.checked_mul(WIDTH)?)?;
        let mut out = Vec::with_capacity(n);
        let mut block = [0_u8; 4096];
        let mut remaining = n;
        while remaining > 0 {
            let take = remaining.min(block.len() / WIDTH);
            self.fill(&mut block[..take * WIDTH])?;
            out.extend(
                block[..take * WIDTH]
                    .as_chunks::<WIDTH>()
                    .0
                    .iter()
                    .map(|c| convert(*c)),
            );
            remaining -= take;
        }
        Some(out)
    }

    fn u16s(&mut self, n: usize) -> Option<Vec<u16>> {
        self.values(n, u16::from_le_bytes)
    }

    fn u32s(&mut self, n: usize) -> Option<Vec<u32>> {
        self.values(n, u32::from_le_bytes)
    }

    fn f32s(&mut self, n: usize) -> Option<Vec<f32>> {
        self.values(n, |bytes| f32::from_bits(u32::from_le_bytes(bytes)))
    }

    /// One view's records (the body of the per-view loop of [`decode`]); `None` when truncated
    /// or when the per-pixel offsets are not a monotone cover of the records.
    fn view_records(&mut self, traced_bins: usize, n_zones: usize) -> Option<ViewRecords> {
        let view = self.u32()? as usize;
        let width = self.usize()?;
        let height = self.usize()?;
        let origin = [self.f64()?, self.f64()?];
        let scale = self.f64()?;
        let n = width.checked_mul(height)?;
        let status = self.u8s(n)?;
        let samples_per_pixel = self.u16s(n)?;
        let mc_mean = self.f32s(n)?;
        let mc_variance = self.f32s(n)?;
        let mc_mean_clear = self.f32s(n)?;
        let mc_variance_clear = self.f32s(n)?;
        let loss_raw = self.f32s(n.checked_mul(4)?)?;
        let loss = loss_raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| PixelLoss {
                depth: c[0],
                invalid: c[1],
                inclusion: c[2],
                flagged: c[3],
            })
            .collect();
        let offsets = self.u32s(n.checked_mul(traced_bins)?.checked_add(1)?)?;
        let record_count = self.usize()?;
        let stride = n_zones + 1;
        let records = self.f32s(record_count.checked_mul(stride)?)?;
        let chroma_len = self.usize()?;
        if chroma_len != 0 && chroma_len != record_count.checked_mul(3)? {
            return None;
        }
        let chroma = self.u8s(chroma_len)?;
        if chroma.iter().any(|&code| code > CHROMA_MAX_CODE) {
            return None;
        }
        let monotone = offsets.first() == Some(&0)
            && offsets.windows(2).all(|w| w[0] <= w[1])
            && offsets.last().map(|&o| o as usize) == Some(record_count);
        if !monotone {
            return None;
        }
        Some(ViewRecords {
            view,
            grid: WorkingGrid {
                width,
                height,
                origin,
                scale,
            },
            status,
            samples: samples_per_pixel,
            mc_mean,
            mc_variance,
            mc_mean_clear,
            mc_variance_clear,
            loss,
            offsets,
            stride,
            records,
            chroma,
        })
    }
}

/// Reads a cache file of `length` bytes from `reader`; `None` for anything that is not a valid
/// file of this version and `key`.
fn decode_from<R: Read>(reader: R, length: u64, key: u64) -> Option<ForwardRecords> {
    let body_len = length.checked_sub(8)?;
    let mut r = Reader {
        inner: reader,
        hash: Fnv::new(),
        left: body_len,
    };
    if r.array::<4>()? != MAGIC || r.u32()? != FORMAT_VERSION || r.u64()? != key {
        return None;
    }
    let lambda_min_nm = r.f64()?;
    let lambda_max_nm = r.f64()?;
    let bins = r.u32()? as usize;
    let traced_bins = r.u32()? as usize;
    let point_count = r.u32()? as usize;
    if bins == 0 || traced_bins == 0 || traced_bins > bins || point_count > 1 << 16 {
        return None;
    }
    let mut eval_points = Vec::with_capacity(point_count);
    for _ in 0..point_count {
        let bin = r.u32()? as usize;
        let lambda_nm = r.f64()?;
        let weight = [r.f64()?, r.f64()?, r.f64()?];
        if bin >= traced_bins {
            return None;
        }
        eval_points.push(EvalPoint {
            bin,
            lambda_nm,
            weight,
        });
    }
    let n_zones = r.u32()? as usize;
    if n_zones == 0 || n_zones > LENGTHS {
        return None;
    }
    let samples = r.u64()?;
    let max_cluster_range_mm = r.f32()?;
    let view_count = r.u32()? as usize;
    let mut views = Vec::new();
    for _ in 0..view_count {
        views.push(r.view_records(traced_bins, n_zones)?);
    }
    // The body must be read to its end, then the checksum of it, then nothing.
    if r.left != 0 {
        return None;
    }
    let computed = r.hash.finish();
    let mut tail = [0_u8; 8];
    r.inner.read_exact(&mut tail).ok()?;
    if u64::from_le_bytes(tail) != computed || r.inner.read(&mut [0_u8; 1]).ok()? != 0 {
        return None;
    }
    Some(ForwardRecords {
        spectral: SpectralSetup {
            lambda_min_nm,
            lambda_max_nm,
            bins,
            traced_bins,
            eval_points,
        },
        n_zones,
        views,
        stats: ForwardStats {
            cache: CacheStatus::Hit,
            samples,
            max_cluster_range_mm,
        },
    })
}

/// Parses a cache file; `None` for anything that is not a valid file of this version and `key`.
#[must_use]
pub fn decode(bytes: &[u8], key: u64) -> Option<ForwardRecords> {
    decode_from(bytes, u64::try_from(bytes.len()).ok()?, key)
}

/// Reads the records for `key` from `dir`; `None` when there is no usable file. The file is read
/// in blocks into the vectors of the records.
#[must_use]
pub fn load(dir: &Path, key: u64) -> Option<ForwardRecords> {
    let file = std::fs::File::open(cache_path(dir, key)).ok()?;
    let length = file.metadata().ok()?.len();
    decode_from(BufReader::new(file), length, key)
}

/// A counter that keeps the temporary names of two stores of one key in one process apart.
static STORE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes the records for `key` to `dir` (created if needed), through a temporary file and a
/// rename so a crash never leaves a half file. Returns whether it worked.
#[must_use]
pub fn store(dir: &Path, key: u64, records: &ForwardRecords) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let path = cache_path(dir, key);
    let temp = path.with_extension(format!(
        "tmp{}-{}",
        std::process::id(),
        STORE_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let written = std::fs::File::create(&temp).and_then(|file| {
        let mut writer = BufWriter::new(file);
        write_records(&mut writer, records, key)?;
        writer.flush()
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    if std::fs::rename(&temp, &path).is_err() {
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    true
}
