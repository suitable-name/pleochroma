//! The process-wide registry of DECODED environment maps, keyed by content hash, and the
//! one way the tracer turns a scene into its `EnvironmentSource` ([`environment_source`]). The
//! Stone Shadow and the Tray Reflection live in `tray`.
//!
//! # Lifetimes
//!
//! - A request that resolved its map holds an `Arc` for as long as it streams, so the
//!   tracer thread's [`resolved_hdr_map`] always finds it.
//! - The most recently resolved maps stay alive between requests, for a while: a live
//!   view sends a new request per settle, and re-decoding a large panorama each time
//!   would dominate the latency. The list is short and ages out (see `registry`).
//! - The registry holds a `Weak` per live map and nothing for a dead one. The GPU backend
//!   recognises a map by `EnvironmentMap::id()`, never by its address, so a dead map needs no
//!   reservation. The decoded bytes alive at once are bounded by one budget for the process;
//!   a decode that would exceed it is refused.
//!
//! # Decoding
//!
//! Radiance (`.hdr`) assets are decoded only by
//! `pleochroma::renderer::env_map::environment_from_hdr_bytes` with `HdrLimits::DEFAULT`,
//! the viewer's own builder, so both sides hold the identical map. An `IXENVMAP` float
//! asset (`pleochroma_net::messages::envmap_asset`) is rebuilt with
//! `EnvironmentMap::from_rgb` from its exact texels, so it is bit-identical too. One decode
//! runs at a time per process ([`DECODE_LOCK`]), which bounds peak memory to one decode, and a
//! request that waited for the lock looks the map up again, so one hash is decoded once.
//!
//! # One answer for a scene's map
//!
//! [`resolve`] is the one place that turns a scene's `HdrEnvironment` into a map: a map already
//! decoded is checked against the dimensions the scene declares exactly as a fresh decode is,
//! so whether a request is valid never depends on what happens to be in memory.

use super::registry::{DEFAULT_BUDGET_BYTES, Registry, texel_cost};
use pleochroma::{
    optics::raytracer::EnvironmentSource,
    renderer::env_map::{EnvironmentMap, HdrLimits, environment_from_hdr_bytes},
};
use pleochroma_net::{
    SceneState,
    messages::{ContentHash, content_hash, envmap_asset, hash_hex},
    scene::HdrEnvironment,
};
use std::{
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// The decoded maps of this process (see the module doc comment's "Lifetimes").
static REGISTRY: Mutex<Registry> = Mutex::new(Registry::new(DEFAULT_BUDGET_BYTES));

/// Serialises decodes process-wide (see the module doc comment's "Decoding").
static DECODE_LOCK: Mutex<()> = Mutex::new(());

/// How many times [`release_idle_maps`] ran in this process (tests only).
#[cfg(test)]
pub static IDLE_PASSES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn registry() -> MutexGuard<'static, Registry> {
    crate::blocks::lock::lock(&REGISTRY)
}

/// The decoded map for `hash`, if one is alive (pinned by a request or kept recent).
#[must_use]
pub fn lookup(hash: &ContentHash) -> Option<Arc<EnvironmentMap>> {
    registry().lookup(hash, Instant::now())
}

/// Lets go of the recently used maps that nobody used for a while.
///
/// Their memory is freed once no request pins them. The executor's housekeeping and every durable job request call this;
/// every lookup does it too.
pub fn release_idle_maps() {
    #[cfg(test)]
    IDLE_PASSES.fetch_add(1, Ordering::Relaxed);
    registry().release_idle(Instant::now());
}

/// What [`resolve`] found.
pub enum Resolved {
    /// The decoded map, with the dimensions the scene declared.
    Ready(Arc<EnvironmentMap>),
    /// No decoded map and no bytes to decode one from: the asset has to be (re)uploaded.
    Missing,
}

/// The decoded map the scene's `expected` names: from the registry, else decoded from the bytes
/// `load` returns. The dimensions are checked either way.
///
/// # Errors
///
/// A human-readable reason when the map (decoded or not) has other dimensions than the scene
/// declared, or the bytes do not decode (see [`decode_and_register`]).
pub fn resolve(
    expected: &HdrEnvironment,
    load: impl FnOnce() -> Option<Vec<u8>>,
) -> Result<Resolved, String> {
    if let Some(map) = lookup(&expected.content_hash) {
        return check_size(expected, map).map(Resolved::Ready);
    }
    load().map_or(Ok(Resolved::Missing), |bytes| {
        decode_and_register(expected, &bytes).map(Resolved::Ready)
    })
}

/// Builds the map one asset holds: an `IXENVMAP` float asset (told apart by its
/// magic) is rebuilt from its texels with `EnvironmentMap::from_rgb`; anything else goes
/// through the shared Radiance builder. Both routes are bounded before the pixel buffer
/// exists (the asset's exact length, `HdrLimits::DEFAULT`'s header check).
fn build_map(bytes: &[u8]) -> Result<EnvironmentMap, String> {
    if envmap_asset::is_envmap_asset(bytes) {
        let (width, height, texels) =
            envmap_asset::decode_envmap_asset(bytes).map_err(|e| e.to_string())?;
        return EnvironmentMap::from_rgb(width as usize, height as usize, texels)
            .map_err(|e| e.to_string());
    }
    environment_from_hdr_bytes(bytes, HdrLimits::DEFAULT).map_err(|e| e.to_string())
}

/// Decodes `bytes` (the asset `expected` names) with the shared builder and registers
/// the result. The decoded dimensions must equal `expected`'s.
///
/// # Errors
///
/// A human-readable reason when the bytes do not decode (malformed, over
/// `HdrLimits::DEFAULT`) or decode to other dimensions than the scene declared.
pub fn decode_and_register(
    expected: &HdrEnvironment,
    bytes: &[u8],
) -> Result<Arc<EnvironmentMap>, String> {
    decode_and_register_unless(expected, bytes, &AtomicBool::new(false))
}

/// [`decode_and_register`] for a caller that may give up while it waits for its turn: when
/// `abandoned` is raised by the time the decode lock is free, nothing is decoded.
///
/// # Errors
///
/// As [`decode_and_register`]; also when `abandoned` is raised, and when the decoded maps
/// alive in this process leave no room (see the module doc comment).
pub fn decode_and_register_unless(
    expected: &HdrEnvironment,
    bytes: &[u8],
    abandoned: &AtomicBool,
) -> Result<Arc<EnvironmentMap>, String> {
    decode_in_turn(expected, bytes, abandoned, || {})
}

/// [`decode_and_register_unless`] with a step run just before it waits for its turn, so a
/// test can order two requests for one map.
fn decode_in_turn(
    expected: &HdrEnvironment,
    bytes: &[u8],
    abandoned: &AtomicBool,
    before_wait: impl FnOnce(),
) -> Result<Arc<EnvironmentMap>, String> {
    before_wait();
    let _one_at_a_time = crate::blocks::lock::lock(&DECODE_LOCK);
    if abandoned.load(Ordering::Acquire) {
        return Err("the request that asked for this HDR map has ended".to_owned());
    }
    // A request that waited for the lock finds the map the one before it decoded. The bytes
    // must be the ones the hash names, as for a fresh decode.
    if let Some(map) = lookup(&expected.content_hash)
        && content_hash(bytes) == expected.content_hash
    {
        return check_size(expected, map);
    }
    registry().reserve(texel_cost(
        u64::from(expected.width),
        u64::from(expected.height),
    ))?;
    let map = check_size(expected, Arc::new(build_map(bytes)?))?;
    registry().register(&expected.content_hash, &map, Instant::now());
    Ok(map)
}

/// `map` if it has the dimensions the scene declared.
fn check_size(
    expected: &HdrEnvironment,
    map: Arc<EnvironmentMap>,
) -> Result<Arc<EnvironmentMap>, String> {
    if (map.width(), map.height()) != (expected.width as usize, expected.height as usize) {
        return Err(format!(
            "the HDR map decodes to {}x{} texels but the scene declared {}x{}",
            map.width(),
            map.height(),
            expected.width,
            expected.height
        ));
    }
    Ok(map)
}

/// The decoded HDR map `scene` is lit by, or `None` for the studio rig.
///
/// # Panics
///
/// When `scene` names an HDR map that no request resolved first. The request path
/// resolves and pins the map before tracing; the panic (reported to the viewer as
/// `TRACE_PANIC`) keeps an HDR scene from ever being lit by the studio rig.
#[must_use]
pub fn resolved_hdr_map(scene: &SceneState) -> Option<Arc<EnvironmentMap>> {
    let hdr = scene.hdr()?;
    Some(lookup(&hdr.content_hash).unwrap_or_else(|| {
        panic!(
            "HDR environment {} was not resolved before tracing (the request path must fetch it first)",
            hash_hex(&hdr.content_hash)
        )
    }))
}

/// The `EnvironmentSource` the tracer lights `scene` with.
///
/// The studio rig from the scene's lighting fields, or `hdr_map` (from
/// [`resolved_hdr_map`]) lit as the viewer lights an HDR scene: `EnvironmentSource::hdr_at`
/// at `scene.exposure`, turned by `scene.hdr_orientation` for the scene's camera yaw, with
/// no backdrop and no surface glare. The studio rig carries the scene's backdrop and
/// `surface_glare`. `scene.backdrop` is the sender's resolved tray radiance at exposure 1
/// (`Backdrop::resolve`), passed through unchanged, so every peer lights the same tray.
/// Either way the exposure is applied once, in the lighting, so the raw sums a worker
/// streams and the pictures it tone-maps carry it alike.
#[must_use]
pub fn environment_source<'a>(
    scene: &SceneState,
    hdr_map: Option<&'a EnvironmentMap>,
) -> EnvironmentSource<'a> {
    hdr_map.map_or_else(
        || {
            scene
                .lighting_preset
                .studio(scene.exposure, scene.light_yaw, scene.light_pitch)
                .with_backdrop(scene.backdrop)
                .with_surface_glare(scene.surface_glare)
                .with_head_shadow(scene.head_shadow_deg)
        },
        |map| {
            EnvironmentSource::hdr_at(map, scene.exposure)
                .with_hdr_rotation(scene.hdr_orientation.rotation_for(scene.yaw))
        },
    )
}

#[cfg(test)]
mod tests;
