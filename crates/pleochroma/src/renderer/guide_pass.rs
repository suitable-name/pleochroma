//! Primary-ray-only guide-buffer prepass for denoising radiance that came without guides.
//!
//! An image whose radiance arrived without guide buffers (a remote worker's summed XYZ,
//! or a coordinator's merged lane sum) can then still be denoised by the same
//! edge-avoiding À-Trous filter the local render loop uses.
//!
//! # Why this exists
//!
//! [`crate::renderer::denoise`] is edge-avoiding: it needs a first-hit depth, normal and
//! facet id per pixel. The local render loop gets these from `trace_spectral_ray`, but a
//! remote worker's `FRAME`/`PREVIEW` payload carries only summed XYZ radiance, so guide
//! buffers never travel over the wire. This module instead casts one un-jittered camera
//! ray per pixel and records its first hit, using the same intersection as bounce 0 (the
//! bit-identical SIMD twin of `intersect_polyhedron`). It skips the downstream work
//! (wavelengths, Stokes vectors, Fresnel splitting).
//!
//! The guides depend only on camera pose and the active facet geometry, never on the
//! backend, light, material or exposure. A caller therefore computes them once per
//! pose and geometry and reuses them for the whole accumulation.
//!
//! # Cost and threading
//!
//! [`generate_guide_buffers`] runs in parallel across `thread::available_parallelism`.
//! Large images are run on a background thread via [`generate_guide_buffers_cancellable`],
//! which checks an `AtomicBool` between rows.
//!
//! On `wasm32` the prepass runs on the calling thread, because `std::thread::Scope::spawn`
//! panics there. Every pixel is a pure function of the camera and planes, so the output is
//! bit-identical either way.
//!
//! # Path signature
//!
//! With a refractive index `n_d > 1` the prepass also follows the un-jittered centre ray
//! through the stone at that index (Snell refraction, total internal reflection, at most
//! [`SIGNATURE_BOUNCES`] interior hits). It hashes the facets it meets into
//! [`GuideBuffers::path_sig`]. The denoiser uses the signature as a second hard edge-stop,
//! since the reflection pattern inside one facet maps those interior regions. The plane-only
//! entry points pass `n_d = 0.0`, which leaves the signature all zeros. The walk uses plain
//! `f32` operations and never `mul_add`, so `wasm32` and x86 produce identical signatures.
//!
//! CPU only: no GPU program is involved, so this never takes a `GpuBackend` turn.

use crate::{
    geometry::{
        plane::GpuFacetPlane,
        tool::{PreparedTools, StoneGeometry},
    },
    optics::raytracer::{Camera, build_plane_soa, intersect_stone::intersect_stone_soa},
    renderer::frame_scene::frame_pixel_count,
    share_out::share_out,
    simd::PlanesSoA32,
};
use cancel::CancelSource;
use glam::Vec3;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

/// One pixel-per-camera-ray depth/normal/facet-id capture.
///
/// Row-major (`index = y * width + x`) -- exactly the shape [`crate::renderer::denoise::GBuffers`]
/// expects for its `depth`/`normal`/`facet_id` fields.
#[derive(Debug, Clone)]
pub struct GuideBuffers {
    /// First-hit ray parameter `t` per pixel; `1.0e6` for a miss.
    pub depth: Vec<f32>,
    /// First-hit facet normal per pixel; [`Vec3::ZERO`] for a miss.
    pub normal: Vec<Vec3>,
    /// First-hit facet index per pixel; `-1` for a miss.
    pub facet_id: Vec<i32>,
    /// Hash of the facets the centre ray meets inside the stone (see the module docs'
    /// "Path signature"); `0` for a miss and for every pixel when no index was given.
    pub path_sig: Vec<u32>,
}

impl GuideBuffers {
    /// An all-miss buffer of the given size: `depth = 1.0e6` (matching the GUI render
    /// loop's own "no hit yet" sentinel), `normal = ZERO`, `facet_id = -1`, `path_sig = 0`.
    #[must_use]
    pub fn miss(width: u32, height: u32) -> Self {
        // An overflowing pixel count (only possible where `usize` is 32 bits) is empty.
        let pixel_count = frame_pixel_count(width, height);
        Self {
            depth: vec![1.0e6; pixel_count],
            normal: vec![Vec3::ZERO; pixel_count],
            facet_id: vec![-1; pixel_count],
            path_sig: vec![0; pixel_count],
        }
    }
}

/// Casts one un-jittered camera ray per pixel and records its first hit.
///
/// Thin wrapper over [`generate_guide_buffers_cancellable`] with a cancel flag that's
/// never set, so it always runs to completion.
///
/// # Panics
///
/// Never in practice: the wrapped call only returns `None` once its cancel flag is set,
/// and this one's never is.
#[must_use]
pub fn generate_guide_buffers(
    width: u32,
    height: u32,
    camera: &Camera,
    planes: &[GpuFacetPlane],
) -> GuideBuffers {
    generate_guide_buffers_with_index(width, height, camera, planes, 0.0)
}

/// [`generate_guide_buffers`] that also fills [`GuideBuffers::path_sig`].
///
/// The signature is for the reference refractive index `n_d` (`DispersionModel::n_d`).
/// `n_d <= 1.0` (or NaN) leaves the signature all zeros, as [`generate_guide_buffers`] does.
///
/// # Panics
///
/// Never in practice, for the reason [`generate_guide_buffers`] gives.
#[must_use]
pub fn generate_guide_buffers_with_index(
    width: u32,
    height: u32,
    camera: &Camera,
    planes: &[GpuFacetPlane],
    n_d: f32,
) -> GuideBuffers {
    generate_guide_buffers_cancellable_with_index(
        width,
        height,
        camera,
        planes,
        n_d,
        &AtomicBool::new(false),
    )
    .expect("a cancel flag that is never set to true never yields a cancelled result")
}

/// [`generate_guide_buffers`] for a stone with tools.
///
/// A tool hit records a facet id of `planes.len() + k`, which fits the `i32` id buffer
/// and the guide's equality-based edge test unchanged. With no tools the output is
/// [`generate_guide_buffers`]'s, bit for bit.
///
/// # Panics
///
/// Never in practice, for the reason [`generate_guide_buffers`] gives.
#[must_use]
pub fn generate_guide_buffers_geom(
    width: u32,
    height: u32,
    camera: &Camera,
    geom: StoneGeometry<'_>,
) -> GuideBuffers {
    generate_guide_buffers_geom_with_index(width, height, camera, geom, 0.0)
}

/// [`generate_guide_buffers_geom`] with the path signature of
/// [`generate_guide_buffers_with_index`].
///
/// # Panics
///
/// Never in practice, for the reason [`generate_guide_buffers`] gives.
#[must_use]
pub fn generate_guide_buffers_geom_with_index(
    width: u32,
    height: u32,
    camera: &Camera,
    geom: StoneGeometry<'_>,
    n_d: f32,
) -> GuideBuffers {
    generate_guide_buffers_cancellable_geom_with_index(
        width,
        height,
        camera,
        geom,
        n_d,
        &AtomicBool::new(false),
    )
    .expect("a cancel flag that is never set to true never yields a cancelled result")
}

/// Geometry-aware guides on the calling worker only, for externally governed jobs.
///
/// # Panics
///
/// Never in practice: the cancellation flag it passes is never set.
#[must_use]
pub fn generate_guide_buffers_geom_single_thread(
    width: u32,
    height: u32,
    camera: &Camera,
    geom: StoneGeometry<'_>,
    n_d: f32,
) -> GuideBuffers {
    generate_guide_buffers_cancellable_geom_single_thread(
        width,
        height,
        camera,
        geom,
        n_d,
        &AtomicBool::new(false),
    )
    .expect("an unset cancellation flag cannot cancel guide generation")
}

/// [`generate_guide_buffers_geom_single_thread`] that stops when `cancel` is raised.
///
/// Runs on the calling worker only (no extra thread, so a caller's single permit stays
/// the whole CPU budget). `cancel` is checked once per row, so an abandoned generation
/// stops within one row's work. Returns `None` if cancellation was observed -- discard
/// any partial result. With a flag that is never set the buffers are bit-identical to
/// [`generate_guide_buffers_geom_single_thread`]'s. The flag must not be cleared while
/// this call runs.
#[must_use]
pub fn generate_guide_buffers_cancellable_geom_single_thread(
    width: u32,
    height: u32,
    camera: &Camera,
    geom: StoneGeometry<'_>,
    n_d: f32,
    cancel: &AtomicBool,
) -> Option<GuideBuffers> {
    let tools = PreparedTools::new(geom.tools);
    generate_with_threads(
        GuideJob {
            width,
            height,
            camera,
            planes: geom.planes,
            tools: &tools,
            n_d,
            cancel,
        },
        1,
    )
}

/// The cancellable core [`generate_guide_buffers`] wraps.
///
/// Casts one un-jittered camera ray per pixel and records its first hit. Parallel across
/// `thread::available_parallelism` natively, chunked by row; single-threaded on
/// `wasm32` (see the module doc comment), with bit-identical output either way.
///
/// `cancel` is checked once per row, so a generation abandoned mid-flight (pose changed
/// again before it finished) stops within roughly one row's work. Returns `None` if
/// cancellation was observed at any point -- the caller must discard any partial
/// buffers rather than publish them.
///
/// Returns an all-miss [`GuideBuffers`] (still correctly sized) for a zero-area image
/// rather than panicking, even if `cancel` is already set.
#[must_use]
pub fn generate_guide_buffers_cancellable(
    width: u32,
    height: u32,
    camera: &Camera,
    planes: &[GpuFacetPlane],
    cancel: &AtomicBool,
) -> Option<GuideBuffers> {
    generate_guide_buffers_cancellable_with_index(width, height, camera, planes, 0.0, cancel)
}

/// [`generate_guide_buffers_cancellable`] with the path signature of
/// [`generate_guide_buffers_with_index`].
#[must_use]
pub fn generate_guide_buffers_cancellable_with_index(
    width: u32,
    height: u32,
    camera: &Camera,
    planes: &[GpuFacetPlane],
    n_d: f32,
    cancel: &AtomicBool,
) -> Option<GuideBuffers> {
    generate_guide_buffers_cancellable_geom_with_index(
        width,
        height,
        camera,
        StoneGeometry::planes_only(planes),
        n_d,
        cancel,
    )
}

/// [`generate_guide_buffers_cancellable`] for a stone with tools.
#[must_use]
pub fn generate_guide_buffers_cancellable_geom(
    width: u32,
    height: u32,
    camera: &Camera,
    geom: StoneGeometry<'_>,
    cancel: &AtomicBool,
) -> Option<GuideBuffers> {
    generate_guide_buffers_cancellable_geom_with_index(width, height, camera, geom, 0.0, cancel)
}

/// [`generate_guide_buffers_cancellable_geom`] with the path signature of
/// [`generate_guide_buffers_with_index`].
#[must_use]
pub fn generate_guide_buffers_cancellable_geom_with_index(
    width: u32,
    height: u32,
    camera: &Camera,
    geom: StoneGeometry<'_>,
    n_d: f32,
    cancel: &AtomicBool,
) -> Option<GuideBuffers> {
    let tools = PreparedTools::new(geom.tools);
    let job = GuideJob {
        width,
        height,
        camera,
        planes: geom.planes,
        tools: &tools,
        n_d,
        cancel,
    };
    generate_with_threads(job, auto_thread_count(0))
}

/// [`generate_guide_buffers_cancellable`] writing into caller-owned buffers.
///
/// A caller that regenerates guides repeatedly (a pose that keeps moving) reuses one
/// allocation instead of paying three fresh full-frame vectors per call.
///
/// `out` is resized to `width * height` pixels; every pixel of a completed run is
/// overwritten, so its previous contents are irrelevant. Returns `false` if cancellation
/// was observed, in which case `out` holds a partial mix of old and new rows and must be
/// discarded rather than published. The result of a `true` return is bit-identical to
/// the buffers [`generate_guide_buffers_cancellable`] would allocate.
#[must_use]
pub fn generate_guide_buffers_into(
    width: u32,
    height: u32,
    camera: &Camera,
    planes: &[GpuFacetPlane],
    cancel: &AtomicBool,
    out: &mut GuideBuffers,
) -> bool {
    generate_guide_buffers_into_with_index(width, height, camera, planes, 0.0, cancel, out)
}

/// [`generate_guide_buffers_into`] with the path signature of
/// [`generate_guide_buffers_with_index`].
#[must_use]
pub fn generate_guide_buffers_into_with_index(
    width: u32,
    height: u32,
    camera: &Camera,
    planes: &[GpuFacetPlane],
    n_d: f32,
    cancel: &AtomicBool,
    out: &mut GuideBuffers,
) -> bool {
    generate_guide_buffers_into_geom_with_index(
        width,
        height,
        camera,
        StoneGeometry::planes_only(planes),
        n_d,
        cancel,
        out,
    )
}

/// [`generate_guide_buffers_into`] for a stone with tools.
#[must_use]
pub fn generate_guide_buffers_into_geom(
    width: u32,
    height: u32,
    camera: &Camera,
    geom: StoneGeometry<'_>,
    cancel: &AtomicBool,
    out: &mut GuideBuffers,
) -> bool {
    generate_guide_buffers_into_geom_with_index(width, height, camera, geom, 0.0, cancel, out)
}

/// [`generate_guide_buffers_into_geom`] with the path signature of
/// [`generate_guide_buffers_with_index`].
#[must_use]
pub fn generate_guide_buffers_into_geom_with_index(
    width: u32,
    height: u32,
    camera: &Camera,
    geom: StoneGeometry<'_>,
    n_d: f32,
    cancel: &AtomicBool,
    out: &mut GuideBuffers,
) -> bool {
    generate_guide_buffers_into_geom_threads(
        width,
        height,
        camera,
        geom,
        GuideRun {
            n_d,
            threads: 0,
            cancel,
        },
        out,
    )
}

/// What one guide prepass is told besides the picture and the stone: the path-signature index,
/// the thread count and the cancel flag.
#[derive(Clone, Copy)]
pub struct GuideRun<'a> {
    /// The index of the path signature (`0.0` for none), as in
    /// [`generate_guide_buffers_with_index`].
    pub n_d: f32,
    /// Threads the rows are split across; `0` means the machine's count, as
    /// [`effective_thread_count`](crate::renderer::tonemap::effective_thread_count) resolves it.
    pub threads: usize,
    /// Stops the prepass between rows.
    pub cancel: &'a AtomicBool,
}

/// [`generate_guide_buffers_into_geom_with_index`] with the thread count in `run`.
///
/// A live view that shares the machine with the tracer passes its share here. The buffers are
/// bit-identical for every count: each row is a pure function of its own rays.
#[must_use]
pub fn generate_guide_buffers_into_geom_threads(
    width: u32,
    height: u32,
    camera: &Camera,
    geom: StoneGeometry<'_>,
    run: GuideRun<'_>,
    out: &mut GuideBuffers,
) -> bool {
    let tools = PreparedTools::new(geom.tools);
    let job = GuideJob {
        width,
        height,
        camera,
        planes: geom.planes,
        tools: &tools,
        n_d: run.n_d,
        cancel: run.cancel,
    };
    fill_with_threads(job, auto_thread_count(run.threads), out)
}

/// The thread count the prepass splits its rows across for a request of `requested` threads
/// (`0` = the machine's count).
// wasm32 cannot spawn threads (`std::thread::Scope::spawn` panics), so this is pinned to 1.
// That makes `generate_with_threads` take its inline path and never reach `thread::scope`.
#[cfg(target_arch = "wasm32")]
const fn auto_thread_count(_requested: usize) -> usize {
    1
}

#[cfg(not(target_arch = "wasm32"))]
fn auto_thread_count(requested: usize) -> usize {
    crate::renderer::tonemap::effective_thread_count(requested)
}

/// The per-call inputs every row of the prepass shares, bundled so the row worker
/// ([`fill_rows`]) stays under clippy's argument-count limit.
#[derive(Clone, Copy)]
struct GuideJob<'a> {
    width: u32,
    height: u32,
    camera: &'a Camera,
    planes: &'a [GpuFacetPlane],
    /// Tools subtracted from the polyhedron `planes` define, prepared once per call; empty
    /// for a planar stone.
    tools: &'a PreparedTools,
    /// Reference refractive index of the path signature; `<= 1.0` disables it.
    n_d: f32,
    cancel: &'a dyn CancelSource,
}

/// [`generate_guide_buffers_cancellable`] with an explicit thread count (`0` is treated
/// as 1). A count that leaves every row in one chunk runs inline on the calling thread
/// without `thread::scope`; the output does not depend on the count.
fn generate_with_threads(job: GuideJob<'_>, num_threads: usize) -> Option<GuideBuffers> {
    let mut buffers = GuideBuffers {
        depth: Vec::new(),
        normal: Vec::new(),
        facet_id: Vec::new(),
        path_sig: Vec::new(),
    };
    fill_with_threads(job, num_threads, &mut buffers).then_some(buffers)
}

/// The shared body of [`generate_with_threads`] and [`generate_guide_buffers_into`]:
/// fits `out` to the image and fills every pixel of it, returning `false` on cancellation.
///
/// The plane arena is built once here and shared by every row worker; the `SoA` scan is the
/// bit-identical twin of the scalar `intersect_polyhedron` loop, so the output does not
/// depend on which one runs.
fn fill_with_threads(job: GuideJob<'_>, num_threads: usize, out: &mut GuideBuffers) -> bool {
    let GuideJob {
        width,
        height,
        cancel,
        planes,
        ..
    } = job;
    // An overflowing pixel count (only possible where `usize` is 32 bits) is an empty image.
    let pixel_count = frame_pixel_count(width, height);
    if pixel_count == 0 {
        out.depth.clear();
        out.normal.clear();
        out.facet_id.clear();
        out.path_sig.clear();
        return true;
    }
    if cancel.is_cancelled() {
        return false;
    }

    // Every pixel is written below, so a reused buffer needs no re-initialisation: only
    // growth fills, with the miss sentinels.
    out.depth.resize(pixel_count, 1.0e6);
    out.normal.resize(pixel_count, Vec3::ZERO);
    out.facet_id.resize(pixel_count, -1);
    out.path_sig.resize(pixel_count, 0);

    let soa = build_plane_soa(planes);
    let soa = &soa;
    // A thread is worth spawning only for a few thousand pixels; the output does not depend
    // on the count, so a small image runs inline.
    let threads = scoped_thread_count(num_threads, height as usize, pixel_count);

    if threads <= 1 {
        fill_rows(
            job,
            soa,
            0,
            &mut out.depth,
            &mut out.normal,
            &mut out.facet_id,
            &mut out.path_sig,
        );
    } else {
        fill_rows_dynamic(job, soa, threads, out);
    }

    !cancel.is_cancelled()
}

/// Fewest pixels a scoped thread of the prepass is given.
const MIN_PIXELS_PER_THREAD: usize = 4096;

/// How many threads the prepass uses, the calling one among them: at most `requested`, one per row, and one per
/// [`MIN_PIXELS_PER_THREAD`] pixels. `1` means inline, nothing spawned.
fn scoped_thread_count(requested: usize, rows: usize, pixel_count: usize) -> usize {
    requested
        .max(1)
        .min(rows)
        .min((pixel_count / MIN_PIXELS_PER_THREAD).max(1))
}

/// One image row's four output slices, as handed to a worker by [`fill_rows_dynamic`].
type GuideRowSlices<'a> = (&'a mut [f32], &'a mut [Vec3], &'a mut [i32], &'a mut [u32]);

/// Fills every row of `out` on `threads` threads, the calling one among them. Each claims rows one at a
/// time from an atomic counter. Rows cost very different amounts (a miss is one failed
/// intersection, a gem row with the signature up to four), so fixed bands would leave the
/// thread holding the stone's centre running long. Every row lands in its own slice, so
/// the output does not depend on which thread fills which row.
fn fill_rows_dynamic(job: GuideJob<'_>, soa: &PlanesSoA32, threads: usize, out: &mut GuideBuffers) {
    let width = job.width as usize;
    let rows: Vec<Option<GuideRowSlices<'_>>> = out
        .depth
        .chunks_mut(width)
        .zip(out.normal.chunks_mut(width))
        .zip(out.facet_id.chunks_mut(width))
        .zip(out.path_sig.chunks_mut(width))
        .map(|(((depth, normal), facet), sig)| Some((depth, normal, facet, sig)))
        .collect();
    let row_count = rows.len();
    let rows = Mutex::new(rows);
    let next_row = AtomicUsize::new(0);
    #[cfg(test)]
    let audit = super::thread_audit::WorkAudit::active(super::thread_audit::Stage::Guide);
    // An item is the number of a worker: one that starts late finds nothing left and ends.
    share_out((0..threads).collect(), |_: usize| {
        // The calling thread may hold the audit already.
        #[cfg(test)]
        let _audit = audit
            .as_ref()
            .filter(|_| {
                super::thread_audit::WorkAudit::active(super::thread_audit::Stage::Guide).is_none()
            })
            .map(super::thread_audit::WorkAudit::install);
        loop {
            let y = next_row.fetch_add(1, Ordering::Relaxed);
            if y >= row_count || job.cancel.is_cancelled() {
                break;
            }
            // The lock is held only to take the row's slices out, never while tracing it.
            let claimed = rows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)[y]
                .take();
            // `fetch_add` hands each index out once, so `None` cannot happen.
            let Some((depth, normal, facet, sig)) = claimed else {
                break;
            };
            fill_rows(job, soa, y, depth, normal, facet, sig);
        }
    });
}

/// Fills the whole rows `depth`/`normal`/`facet_id`/`path_sig` hold (each a multiple of
/// `job.width` long), the first of which is image row `start_y`. Stops early once
/// `job.cancel` is set, checked once per row. `soa` is the arena built from `job.planes`.
fn fill_rows(
    job: GuideJob<'_>,
    soa: &PlanesSoA32,
    start_y: usize,
    depth: &mut [f32],
    normal: &mut [Vec3],
    facet_id: &mut [i32],
    path_sig: &mut [u32],
) {
    let width = job.width as usize;
    let rows = depth
        .chunks_mut(width)
        .zip(normal.chunks_mut(width))
        .zip(facet_id.chunks_mut(width))
        .zip(path_sig.chunks_mut(width));
    #[cfg(test)]
    let audit = super::thread_audit::WorkAudit::active(super::thread_audit::Stage::Guide);
    for (local_y, (((depth_row, normal_row), facet_row), sig_row)) in rows.enumerate() {
        if job.cancel.is_cancelled() {
            return;
        }
        let y = start_y + local_y;
        let cells = depth_row
            .iter_mut()
            .zip(normal_row.iter_mut())
            .zip(facet_row.iter_mut())
            .zip(sig_row.iter_mut());
        for (x, (((depth_out, normal_out), facet_out), sig_out)) in cells.enumerate() {
            // No jitter: this is a single deterministic prepass, not an accumulated
            // sample -- there is nothing to anti-alias against.
            let ray = job.camera.generate_ray(
                x as f32,
                y as f32,
                job.width as f32,
                job.height as f32,
                0.0,
                0.0,
            );
            // An empty plane list has no stone: the intersection routine's sentinel hit for it
            // is not a surface, so every pixel is a miss.
            let hit = if job.planes.is_empty() {
                None
            } else {
                intersect_stone_soa(ray, soa, soa.len(), job.tools)
            };

            *depth_out = hit.map_or(1.0e6, |h| h.t);
            *normal_out = hit.map_or(Vec3::ZERO, |h| h.normal);
            *facet_out = hit.map_or(-1, |h| {
                i32::try_from(h.facet_idx).expect("the facet index fits i32")
            });
            *sig_out = hit.map_or(0, |h| path_signature(ray, &h, soa, job.tools, job.n_d));
        }
        #[cfg(test)]
        if let Some(audit) = &audit {
            audit.completed(0, y..y + 1);
        }
    }
}

mod cancel;
mod signature;

pub use signature::SIGNATURE_BOUNCES;
use signature::path_signature;
#[cfg(test)]
use signature::{SIG_EXIT_BIT, fnv_mix};

#[cfg(test)]
mod cancel_tests;
#[cfg(test)]
mod single_thread_cancel_tests;
#[cfg(test)]
mod tests;
