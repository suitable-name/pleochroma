//! Deterministic native orchestration of blocked light and ordered photon deposits.
use super::{
    super::LightingPreset,
    TRAY_SHADOW_BAND_WIDTH_NM, TRAY_SHADOW_BANDS, TRAY_SHADOW_FIRST_CENTER_NM,
    TRAY_SHADOW_MODEL_VERSION, TrayShadowKey, TrayShadowMap, TrayShadowOff, TrayShadowQuality,
    filter::blur,
    gather::blocked_fraction,
    geometry::{FADE_START, FADE_WIDTH, StoneFrame, StoneHit},
    lights::{LightTable, shadow_light_dirs},
    photons::{Deposit, PHOTON_CHUNK, PhotonCtx, trace_chunk},
    zoned::ZonedAbsorptionMap,
};
use crate::{
    geometry::tool::StoneGeometry,
    optics::{
        materials::{GemMaterial, material_fingerprint},
        raytracer::scattering::hg::clamped_sigma_s,
    },
    render_setup::hash_geometry,
    renderer::whitted::tint::{bin_weights, binned_absorption_for},
    share_out::start_helper,
};
use glam::Vec3;
use std::{
    collections::BTreeMap,
    num::NonZeroUsize,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

/// Inputs affecting the paper's spectral irradiance ratio; camera and exposure cancel.
pub struct TrayShadowInput<'a> {
    /// The facet planes and subtractive tools.
    pub geom: StoneGeometry<'a>,
    /// The stone's dispersion and absorption.
    pub material: &'a GemMaterial,
    /// Analytic incident lighting.
    pub preset: LightingPreset,
    /// Studio yaw in radians.
    pub yaw: f32,
    /// Studio pitch in radians.
    pub pitch: f32,
    /// Maximum optical interface depth.
    pub max_bounces: u32,
}

/// Computes the identity of precisely the physical precompute inputs.
#[must_use]
pub fn tray_shadow_key(input: &TrayShadowInput<'_>, quality: TrayShadowQuality) -> TrayShadowKey {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for word in [
        hash_geometry(input.geom),
        material_fingerprint(input.material),
        u64::from(input.preset as u8),
        u64::from(input.yaw.to_bits()),
        u64::from(input.pitch.to_bits()),
        u64::from(quality.resolution()),
        u64::from(quality.gather_directions()),
        u64::from(quality.photons()),
        u64::from(input.max_bounces),
        u64::from(TRAY_SHADOW_MODEL_VERSION),
    ] {
        for byte in word.to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    TrayShadowKey(hash)
}

/// Builds the spectral irradiance ratio with a fixed reduction order, on every available core.
///
/// # Errors
/// Returns a decline for unsupported lighting, invalid geometry, or cancellation.
pub fn build_tray_shadow(
    input: &TrayShadowInput<'_>,
    quality: TrayShadowQuality,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<TrayShadowMap, TrayShadowOff> {
    let threads = thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
    build_tray_shadow_with_threads(input, quality, cancel, progress, threads)
}

/// [`build_tray_shadow`] with a cap on the worker threads. The cap never changes the map's
/// bits: seeds and the order of every floating-point reduction are independent of it.
///
/// # Errors
/// Returns a decline for unsupported lighting, invalid geometry, or cancellation.
pub fn build_tray_shadow_with_threads(
    input: &TrayShadowInput<'_>,
    quality: TrayShadowQuality,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
    threads: NonZeroUsize,
) -> Result<TrayShadowMap, TrayShadowOff> {
    build_with_settings(
        input,
        quality,
        cancel,
        progress,
        BuildSettings {
            resolution: quality.resolution(),
            directions: quality.gather_directions(),
            photons: u64::from(quality.photons()),
            #[cfg(test)]
            photon_chunk_size: PHOTON_CHUNK,
            stream: 0,
            threads: threads
                .min(thread::available_parallelism().unwrap_or(NonZeroUsize::MIN))
                .get(),
        },
    )
}

/// Sampling configuration, overridable for deterministic small-map verification.
#[derive(Clone, Copy)]
pub(super) struct BuildSettings {
    /// Width and height in texels.
    pub(super) resolution: u32,
    /// Gather directions per texel.
    pub(super) directions: u32,
    /// Total incident photons.
    pub(super) photons: u64,
    /// Test-only chunk budget; production always traces 4,096 photons per chunk.
    #[cfg(test)]
    pub(super) photon_chunk_size: u64,
    /// Concurrent workers; seeds and reduction order are independent of this value.
    pub(super) threads: usize,
    /// Which set of random streams the gather and the photons draw: production uses 0; a
    /// test builds the same map with another one to estimate its sampling noise.
    pub(super) stream: u64,
}

impl BuildSettings {
    /// The index offset of this stream, past every texel and chunk index of another.
    const fn stream_offset(&self) -> u64 {
        self.stream << 32
    }
}

/// Executes the same ordered build with small sizes and forced workers for verification.
///
/// The entry of both public builders, so the lighting scope
/// ([`LightingPreset::tray_options_apply`]) is checked here.
pub(super) fn build_with_settings(
    input: &TrayShadowInput<'_>,
    quality: TrayShadowQuality,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
    settings: BuildSettings,
) -> Result<TrayShadowMap, TrayShadowOff> {
    if !input.preset.tray_options_apply() {
        return Err(if input.preset.is_uv_lamp() {
            TrayShadowOff::UvLamp
        } else {
            TrayShadowOff::StaysWithViewer
        });
    }
    build_inner(
        input,
        quality,
        cancel,
        progress,
        settings,
        #[cfg(test)]
        None,
    )
}

/// Test-only access to the pre-filter, pre-fade energy balance of the production stages.
///
/// It checks no lighting scope: the physics checks of the builder also run under the even
/// dome, where closed forms and symmetries hold.
#[cfg(test)]
pub(super) fn build_with_energy(
    input: &TrayShadowInput<'_>,
    quality: TrayShadowQuality,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
    settings: BuildSettings,
) -> Result<(TrayShadowMap, [f64; TRAY_SHADOW_BANDS]), TrayShadowOff> {
    let mut energy = [0.0; TRAY_SHADOW_BANDS];
    let map = build_inner(
        input,
        quality,
        cancel,
        progress,
        settings,
        Some(&mut energy),
    )?;
    Ok((map, energy))
}

fn build_inner(
    input: &TrayShadowInput<'_>,
    quality: TrayShadowQuality,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
    settings: BuildSettings,
    #[cfg(test)] energy: Option<&mut [f64; TRAY_SHADOW_BANDS]>,
) -> Result<TrayShadowMap, TrayShadowOff> {
    if cancel.load(Ordering::Relaxed) {
        return Err(TrayShadowOff::Cancelled);
    }
    let light_dirs = shadow_light_dirs(input.preset, input.yaw, input.pitch);
    let frame = StoneFrame::for_lights(input.geom, &light_dirs)?;
    if !(frame.plane_y.is_finite()
        && frame.center.iter().all(|coordinate| coordinate.is_finite())
        && frame.half_extent.is_finite()
        && frame.half_extent > 0.0)
    {
        return Err(TrayShadowOff::DegenerateStone);
    }
    // The map's resolution grows with its extent, so a long shadow keeps the texel size of a short
    // one; the extent and the resolution reach the GPU through the map's header.
    let settings = BuildSettings {
        resolution: scaled_resolution(settings.resolution, frame.resolution_scale),
        ..settings
    };
    let BuildSettings {
        resolution,
        photons,
        ..
    } = settings;
    let stone = StoneHit::new(input.geom);
    let gather = LightTable::gather(input.preset, input.yaw, input.pitch);
    let emission = LightTable::emission(input.preset, input.yaw, input.pitch);
    let environment = input.preset.studio(1.0, input.yaw, input.pitch);
    let absorption = binned_absorption_for(input.material, environment);
    let zoned = ZonedAbsorptionMap::new(input.material, environment);
    let n = std::array::from_fn(|band| {
        input
            .material
            .dispersion
            .evaluate(TRAY_SHADOW_BAND_WIDTH_NM.mul_add(band as f32, TRAY_SHADOW_FIRST_CENTER_NM))
    });
    let blocked = gather_blocked(&frame, &stone, &gather, &settings, cancel, progress);
    if cancel.load(Ordering::Relaxed) {
        return Err(TrayShadowOff::Cancelled);
    }
    let radius = f64::from(frame.sphere_radius);
    let weight = emission.total * std::f64::consts::PI * radius * radius / photons as f64;
    let ctx = PhotonCtx {
        frame: &frame,
        stone: &stone,
        table: &emission,
        n,
        absorption: &absorption,
        zoned: zoned.as_ref(),
        sigma_s: clamped_sigma_s(input.material.scattering_sigma_s),
        convex: input.geom.tools.is_empty(),
        max_bounces: input.max_bounces,
        weight: round_to_f32(weight),
    };
    let acc = ordered_photons(&ctx, &settings, cancel, progress);
    if cancel.load(Ordering::Relaxed) {
        return Err(TrayShadowOff::Cancelled);
    }
    let frame_data = AssemblyFrame {
        input,
        quality,
        frame: &frame,
        gather: &gather,
        environment,
        resolution,
    };
    assemble_map(
        &frame_data,
        blocked,
        acc,
        cancel,
        #[cfg(test)]
        energy,
    )
}

/// The inputs of the map assembly that describe the stone, the light and the map's size.
struct AssemblyFrame<'a> {
    input: &'a TrayShadowInput<'a>,
    quality: TrayShadowQuality,
    frame: &'a StoneFrame,
    gather: &'a LightTable,
    environment: crate::optics::raytracer::EnvironmentSource<'a>,
    resolution: u32,
}

fn assemble_map(
    assembly: &AssemblyFrame<'_>,
    blocked: Vec<f32>,
    acc: Vec<f64>,
    cancel: &AtomicBool,
    #[cfg(test)] mut energy: Option<&mut [f64; TRAY_SHADOW_BANDS]>,
) -> Result<TrayShadowMap, TrayShadowOff> {
    let AssemblyFrame {
        input,
        quality,
        frame,
        gather,
        environment,
        resolution,
    } = *assembly;
    let side = usize::try_from(resolution).expect("map resolution fits usize");
    let texel_side = 2.0 * f64::from(frame.half_extent) / f64::from(resolution);
    let area = texel_side * texel_side;
    let row_width = side * TRAY_SHADOW_BANDS;
    let mut caustic = Vec::with_capacity(acc.len());
    for (row, caustic_row) in acc.chunks_exact(row_width).zip(blocked.chunks_exact(side)) {
        check_cancel(cancel)?;
        let normalization = area * gather.total;
        #[cfg(not(test))]
        let _ = caustic_row;
        caustic.extend(row.iter().map(|value| round_to_f32(value / normalization)));
        #[cfg(test)]
        if let Some(energy) = energy.as_deref_mut() {
            let redirected = &caustic[caustic.len() - row_width..];
            for (&blocked_fraction, redirected) in caustic_row
                .iter()
                .zip(redirected.as_chunks::<TRAY_SHADOW_BANDS>().0.iter())
            {
                for (balance, &redirected) in energy.iter_mut().zip(redirected) {
                    let net = f64::from(blocked_fraction) - f64::from(redirected);
                    *balance = (net * gather.total).mul_add(area, *balance);
                }
            }
        }
    }
    drop(acc);
    blur(&mut caustic, side, cancel)?;
    let rgb = assemble_factors(
        &mut caustic,
        blocked,
        side,
        resolution,
        &bin_weights(environment),
        cancel,
    )?;
    check_cancel(cancel)?;
    Ok(TrayShadowMap {
        plane_y: frame.plane_y,
        center: frame.center,
        half_extent: frame.half_extent,
        resolution,
        factors: Arc::new(caustic),
        factors_rgb: Arc::new(rgb),
        key: tray_shadow_key(input, quality),
    })
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), TrayShadowOff> {
    if cancel.load(Ordering::Relaxed) {
        return Err(TrayShadowOff::Cancelled);
    }
    Ok(())
}

/// Combines the blocked fractions and filtered caustic into faded per-band ratios and their
/// Ray-Traced RGB projections, one entry per texel.
///
/// The arithmetic is plain (two roundings, no `mul_add`): the precompute has no GPU twin and no
/// bit pin, and a fused multiply-add is a library call on targets without the instruction.
fn assemble_factors(
    caustic: &mut [f32],
    blocked: Vec<f32>,
    side: usize,
    resolution: u32,
    weights: &[Vec3; 40],
    cancel: &AtomicBool,
) -> Result<Vec<[f32; 3]>, TrayShadowOff> {
    let mut rgb = Vec::with_capacity(blocked.len());
    let texels = caustic.as_chunks_mut::<TRAY_SHADOW_BANDS>().0;
    for (texel, (blocked, factors)) in blocked.into_iter().zip(texels).enumerate() {
        if texel % side == 0 {
            check_cancel(cancel)?;
        }
        let u = -1.0 + (2 * (texel % side) + 1) as f32 / resolution as f32;
        let v = -1.0 + (2 * (texel / side) + 1) as f32 / resolution as f32;
        let edge = ((u.abs().max(v.abs()) - FADE_START) / FADE_WIDTH).clamp(0.0, 1.0);
        let doubled = -2.0_f32 * edge;
        let smooth = edge * edge * (doubled + 3.0);
        let fade = 1.0 - smooth;
        for factor in &mut *factors {
            let redirected_share = (*factor - blocked) * fade;
            *factor = redirected_share + 1.0;
        }
        let color = spectral_to_rgb(&*factors, weights);
        if !factors
            .iter()
            .all(|value| value.is_finite() && *value >= 0.0)
            || !color.iter().all(|value| value.is_finite())
        {
            return Err(TrayShadowOff::DegenerateStone);
        }
        rgb.push(color);
    }
    Ok(rgb)
}

/// Adds photons in chunk order, preserving every floating-point reduction across workers.
///
/// Bilinear corners outside the map are dropped, like deposits that land off the map; the border
/// fade (`assemble_factors`) is about zero there, so it hides the half-texel loss.
///
/// The arithmetic is plain (two roundings, no `mul_add`), as in `assemble_factors`.
fn splat(acc: &mut [f64], frame: &StoneFrame, resolution: u32, deposits: &[Deposit]) {
    let side = usize::try_from(resolution).expect("map resolution fits usize");
    for deposit in deposits {
        let half = 0.5 * resolution as f32;
        let scaled_x = ((deposit.x - frame.center[0]) / frame.half_extent + 1.0) * half;
        let scaled_y = ((deposit.z - frame.center[1]) / frame.half_extent + 1.0) * half;
        let fx = scaled_x - 0.5;
        let fy = scaled_y - 0.5;
        let x0 = fx.floor();
        let y0 = fy.floor();
        let ax = f64::from(fx - x0);
        let ay = f64::from(fy - y0);
        for (x, wx) in [(x0, 1.0 - ax), (x0 + 1.0, ax)] {
            for (y, wy) in [(y0, 1.0 - ay), (y0 + 1.0, ay)] {
                if x >= 0.0 && y >= 0.0 && x < resolution as f32 && y < resolution as f32 {
                    let ix = texel_index(x);
                    let iy = texel_index(y);
                    let slot = (iy * side + ix) * TRAY_SHADOW_BANDS + usize::from(deposit.band);
                    let share = (f64::from(deposit.weight) * wx) * wy;
                    acc[slot] += share;
                }
            }
        }
    }
}

/// Gathers fixed row chunks into their texel indices, irrespective of arrival order.
fn gather_blocked(
    frame: &StoneFrame,
    stone: &StoneHit<'_>,
    gather: &LightTable,
    settings: &BuildSettings,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Vec<f32> {
    let BuildSettings {
        resolution,
        directions,
        threads,
        ..
    } = *settings;
    let offset = settings.stream_offset();
    let side = usize::try_from(resolution).expect("map resolution fits usize");
    let mut blocked = vec![0.0; side * side];
    progress(0.0);
    let next = AtomicUsize::new(0);
    let job = GatherJob {
        frame,
        stone,
        gather,
        resolution,
        directions,
        offset,
    };
    thread::scope(|scope| {
        let (tx, rx) = mpsc::sync_channel(2 * threads);
        // The helpers claim rows, so one of them is enough to finish.
        let mut helpers = 0;
        for _ in 0..threads {
            let (next, tx, job) = (&next, tx.clone(), &job);
            let helper = start_helper(scope, move || {
                loop {
                    let chunk = next.fetch_add(1, Ordering::Relaxed);
                    let row = chunk * 8;
                    if row >= side || cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    if tx.send((row, gather_rows(job, row, cancel))).is_err() {
                        break;
                    }
                }
            });
            if helper.is_err() {
                break;
            }
            helpers += 1;
        }
        drop(tx);
        let mut done = 0;
        let mut write_row = |row: usize, values: Vec<f32>| {
            blocked[row * side..row * side + values.len()].copy_from_slice(&values);
            done += values.len();
            progress(0.3 * done as f32 / blocked.len() as f32);
        };
        if helpers == 0 {
            // No channel is involved: this thread would have to empty what it fills.
            for row in (0..side).step_by(8) {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                write_row(row, gather_rows(&job, row, cancel));
            }
        } else {
            for (row, values) in rx {
                write_row(row, values);
            }
        }
    });
    blocked
}

/// What the rows of the gather pass read.
struct GatherJob<'a> {
    frame: &'a StoneFrame,
    stone: &'a StoneHit<'a>,
    gather: &'a LightTable,
    resolution: u32,
    directions: u32,
    offset: u64,
}

/// The blocked fractions of the chunk of up to eight rows that starts at `row`; short when
/// `cancel` is raised.
fn gather_rows(job: &GatherJob<'_>, row: usize, cancel: &AtomicBool) -> Vec<f32> {
    let side = usize::try_from(job.resolution).expect("map resolution fits usize");
    let mut values = Vec::new();
    for y in row..(row + 8).min(side) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        for x in 0..side {
            values.push(blocked_fraction(
                job.frame,
                job.stone,
                job.gather,
                (
                    u32::try_from(x).expect("texel x fits u32"),
                    u32::try_from(y).expect("texel y fits u32"),
                ),
                job.resolution,
                job.directions,
                job.offset,
            ));
        }
    }
    values
}

/// Raises its flag when dropped while a panic unwinds, so threads that wait on the panicking
/// thread's output stop waiting instead of hanging the scope.
struct PanicFlag<'a>(&'a AtomicBool);

impl Drop for PanicFlag<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.store(true, Ordering::Release);
        }
    }
}

/// Reduces the bounded producer stream in ascending chunk order using double precision.
fn ordered_photons(
    ctx: &PhotonCtx<'_>,
    settings: &BuildSettings,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Vec<f64> {
    let BuildSettings {
        resolution,
        photons,
        threads,
        ..
    } = *settings;
    let side = usize::try_from(resolution).expect("map resolution fits usize");
    #[cfg(test)]
    let chunk_size = settings.photon_chunk_size.min(PHOTON_CHUNK);
    #[cfg(not(test))]
    let chunk_size = PHOTON_CHUNK;
    let chunks = usize::try_from(photons.div_ceil(chunk_size)).unwrap_or(usize::MAX);
    let mut acc = vec![0.0_f64; side * side * TRAY_SHADOW_BANDS];
    let offset = settings.stream_offset();
    let stream = (offset, photons, chunk_size);
    let shared = PhotonShared {
        next: AtomicUsize::new(0),
        committed: AtomicUsize::new(0),
        failed: AtomicBool::new(false),
        gate: (Mutex::new(()), Condvar::new()),
        // A sliding window bounds completed, queued and in-flight deposit vectors. A slow
        // early chunk cannot let all later chunks accumulate in the pending tree.
        window: 2 * threads,
        chunks,
    };
    thread::scope(|scope| {
        let _guard = PanicFlag(&shared.failed);
        let (tx, rx) = mpsc::sync_channel(shared.window);
        // The helpers claim chunks, so one of them is enough to finish.
        let mut helpers = 0;
        for _ in 0..threads {
            let (shared, tx) = (&shared, tx.clone());
            let helper = start_helper(scope, move || {
                photon_worker(ctx, stream, shared, cancel, &tx);
            });
            if helper.is_err() {
                break;
            }
            helpers += 1;
        }
        drop(tx);
        if helpers == 0 {
            photons_alone(ctx, stream, chunks, &mut acc, resolution, cancel, progress);
            return;
        }
        let mut pending = BTreeMap::new();
        let mut want = 0;
        for (chunk, deposits) in rx {
            if cancel.load(Ordering::Relaxed) {
                continue;
            }
            pending.insert(chunk, deposits);
            while let Some(deposits) = pending.remove(&want) {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                splat(&mut acc, ctx.frame, resolution, &deposits);
                want += 1;
                shared.commit(want);
                progress(0.3 + 0.7 * want as f32 / chunks as f32);
            }
        }
    });
    acc
}

/// What the helpers of the photon pass share with the reducer.
struct PhotonShared {
    /// The next chunk to claim.
    next: AtomicUsize,
    /// The chunks splatted so far.
    committed: AtomicUsize,
    /// Raised when any thread of the scope panics: a panicked worker's chunk never commits,
    /// so the others must stop waiting for it and let the scope propagate the panic.
    failed: AtomicBool,
    /// Workers ahead of the window park here; the reducer notifies after every commit.
    gate: (Mutex<()>, Condvar),
    window: usize,
    chunks: usize,
}

impl PhotonShared {
    /// Records that `want` chunks are splatted and wakes the parked workers.
    fn commit(&self, want: usize) {
        let _held = self.gate.0.lock().unwrap_or_else(PoisonError::into_inner);
        self.committed.store(want, Ordering::Release);
        self.gate.1.notify_all();
    }
}

/// Traces the chunk `chunk` of the stream `(offset, photons, chunk_size)`; `None` when
/// `stopped` ended it.
fn photon_chunk(
    ctx: &PhotonCtx<'_>,
    (offset, photons, chunk_size): (u64, u64, u64),
    chunk: usize,
    stopped: &impl Fn() -> bool,
) -> Option<Vec<Deposit>> {
    let first = chunk as u64 * chunk_size;
    let mut deposits = Vec::new();
    trace_chunk(
        ctx,
        offset + chunk as u64,
        first,
        (photons - first).min(chunk_size),
        &mut deposits,
        |_| stopped(),
    )
    .then_some(deposits)
}

/// One helper of the photon pass: claims chunks and sends their deposits to the reducer.
fn photon_worker(
    ctx: &PhotonCtx<'_>,
    stream: (u64, u64, u64),
    shared: &PhotonShared,
    cancel: &AtomicBool,
    tx: &mpsc::SyncSender<(usize, Vec<Deposit>)>,
) {
    let _guard = PanicFlag(&shared.failed);
    let stopped = || cancel.load(Ordering::Relaxed) || shared.failed.load(Ordering::Acquire);
    loop {
        let chunk = shared.next.fetch_add(1, Ordering::Relaxed);
        if chunk >= shared.chunks || stopped() {
            break;
        }
        // Park until the reducer commits; the short timeout also observes `cancel` and
        // `failed`, which nobody notifies.
        let mut held = shared.gate.0.lock().unwrap_or_else(PoisonError::into_inner);
        while chunk
            >= shared
                .committed
                .load(Ordering::Acquire)
                .saturating_add(shared.window)
        {
            if stopped() {
                break;
            }
            held = shared
                .gate
                .1
                .wait_timeout(held, Duration::from_millis(5))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        drop(held);
        if stopped() {
            break;
        }
        let Some(deposits) = photon_chunk(ctx, stream, chunk, &stopped) else {
            break;
        };
        if tx.send((chunk, deposits)).is_err() {
            break;
        }
    }
}

/// The photon pass without a helper: the calling thread traces and splats chunk after chunk.
fn photons_alone(
    ctx: &PhotonCtx<'_>,
    stream: (u64, u64, u64),
    chunks: usize,
    acc: &mut [f64],
    resolution: u32,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) {
    let stopped = || cancel.load(Ordering::Relaxed);
    for chunk in 0..chunks {
        if stopped() {
            break;
        }
        let Some(deposits) = photon_chunk(ctx, stream, chunk, &stopped) else {
            break;
        };
        splat(acc, ctx.frame, resolution, &deposits);
        progress(0.3 + 0.7 * (chunk + 1) as f32 / chunks as f32);
    }
}

/// Rounds double-precision accumulated energy once to the map's scalar format.
///
/// The map intentionally stores f32 after ordered f64 accumulation.
fn round_to_f32(value: f64) -> f32 {
    crate::cast::f64_to_f32(value)
}

/// The map's resolution per side after growing by `scale` (at least one), rounded to whole
/// texels. A scale of exactly one gives the resolution back.
///
/// The product is a small positive texel count, and the conversion saturates.
fn scaled_resolution(resolution: u32, scale: f32) -> u32 {
    crate::cast::f32_to_u32((resolution as f32 * scale).round()).max(resolution)
}

/// Converts an already bounds-checked nonnegative integral texel coordinate.
///
/// `splat` checks the integral coordinate against the map bounds before indexing.
fn texel_index(value: f32) -> usize {
    crate::cast::f32_to_usize(value)
}

/// Projects twenty tray bands with the actual Ray-Traced illuminant-bin weights.
pub(super) fn spectral_to_rgb(
    factors: &[f32; TRAY_SHADOW_BANDS],
    weights: &[Vec3; 40],
) -> [f32; 3] {
    let mut color = Vec3::ZERO;
    for (band, factor) in factors.iter().enumerate() {
        color += *factor * (weights[2 * band] + weights[2 * band + 1]);
    }
    color.to_array()
}
