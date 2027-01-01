//! Server side of HDR environment maps over the protocol.
//!
//! A viewer's `SceneState` names an HDR panorama by the SHA-256 of its `.hdr` file
//! (`SceneEnvironment::Hdr`). Before such a request is served, the request loop resolves
//! the map ([`ensure_environment`]): already decoded in this process, else from the
//! on-disk [`AssetCache`], else by asking the viewer (`NEED_ASSET` -> `ASSET`), verifying
//! the bytes' hash, caching them and decoding them with the viewer's own builder
//! (`pleochroma::renderer::env_map::environment_from_hdr_bytes`). The tracer then lights
//! the scene with that map ([`resolved_hdr_map`]/[`environment_source`]), bit-identical
//! to the viewer's.
//!
//! A coordinator resolves the map through its OWN cache before a job starts
//! ([`ensure_held`]: asking the viewer only if the cache lacks it, decoding only when
//! its own lane renders) and answers each joined worker's `NEED_ASSET` from that copy
//! (`crate::coordinator`'s lanes, via [`HeldAsset`]); every joined worker keeps its own
//! cache, so it asks at most once per map.
//!
//! - [`cache`]: the bounded on-disk LRU (hash-named files, atomic writes, verified).
//! - `decoded`: the process-wide decoded-map registry and the tracer's environment.
//! - `tray`: the Stone Shadow and the Tray Reflection of one request.
//! - `fetch`: the `NEED_ASSET`/`ASSET` exchange.
//! - `held`: the map a coordinator holds for one job.
//! - [`policy`]: which requests may be served with an HDR map at all, and what a
//!   coordinator advertises.
//!
//! # Configuration
//!
//! The cache directory is the first of: `$PLEOCHROMA_ASSET_CACHE_DIR` if set; the folder the
//! coordinator window's storage settings name (a build with the `gui` feature; the settings
//! file); `asset-cache` next to an anchor path: the served library database for `serve` (the
//! coordinator's data directory; opened with `--render` or a worker port), the certificate
//! directory (`--cert-dir`, default `worker-cert` in the working directory) for `join`. Its
//! size cap is likewise the first of `$PLEOCHROMA_ASSET_CACHE_MIB` MiB, the settings
//! file's value, [`DEFAULT_CACHE_BYTES`] (2 GiB). A set environment value that is not a whole
//! number is ignored with a warning in the log. A cache that cannot be opened disables HDR on
//! that node (a joined worker then advertises `hdr: false` and gets no HDR chunks).
//!
//! The order is pinned by `location_tests::the_storage_folder_comes_from_the_environment_then_the_settings_then_the_anchor`
//! and the warning by `location_tests::an_environment_number_that_does_not_parse_is_ignored_with_a_warning_not_silently`.

pub mod cache;
mod decoded;
mod fetch;
#[cfg(test)]
mod fetch_deadline_tests;
#[cfg(test)]
mod fetch_refused_tests;
mod held;
#[cfg(test)]
mod held_tests;
#[cfg(test)]
pub(crate) mod location_tests;
pub mod policy;
mod registry;
#[cfg(test)]
mod tests;
mod tray;

pub use cache::{AssetCache, CacheError, DEFAULT_CACHE_BYTES};
#[cfg(test)]
pub(crate) use decoded::IDLE_PASSES;
pub use decoded::{
    Resolved, decode_and_register, decode_and_register_unless, environment_source, lookup,
    release_idle_maps, resolve, resolved_hdr_map,
};
pub use fetch::{
    ASSET_WAIT, Fetched, PAYLOAD_MIN_RATE, Pending, discard_asset, ensure_environment, ensure_held,
    payload_budget, read_verified_asset,
};
pub use held::HeldAsset;
pub use policy::{HdrRoute, coordinator_advertises_hdr, hdr_route};
pub use tray::{
    Shadow, Tray, TrayPin, TrayRef, TrayStop, environment_for, mirror_for_scene, resolve_tray,
    shadow_for_scene, shadow_quality,
};

use std::path::{Path, PathBuf};

/// Environment variable overriding the cache directory.
pub const CACHE_DIR_ENV: &str = "PLEOCHROMA_ASSET_CACHE_DIR";

/// Environment variable overriding the cache size cap, in MiB.
pub const CACHE_MIB_ENV: &str = "PLEOCHROMA_ASSET_CACHE_MIB";

/// The directory name used next to the anchor path (see the module doc comment) when
/// [`CACHE_DIR_ENV`] is unset.
pub const DEFAULT_DIR_NAME: &str = "asset-cache";

/// The cache directory and byte cap (see the module doc comment).
///
/// The directory is, in this order: `explicit` (`ServeArgs::asset_cache_dir`, which the
/// caller decided on), the environment's [`CACHE_DIR_ENV`], the folder the settings file names,
/// and [`DEFAULT_DIR_NAME`] beside `anchor` -- the library database `serve` serves, or `join`'s
/// certificate directory.
#[must_use]
pub fn configured_location(explicit: Option<&Path>, anchor: &Path) -> (PathBuf, u64) {
    let (dir, cap) = environment_location(anchor);
    (explicit_first(explicit, dir), cap)
}

/// `explicit` when there is one, else the `resolved` folder of the lower sources: an explicit
/// folder is not redirected by the environment or by the settings file.
fn explicit_first(explicit: Option<&Path>, resolved: PathBuf) -> PathBuf {
    explicit.map_or(resolved, Path::to_path_buf)
}

/// The directory and cap from the environment, the settings file and the default.
fn environment_location(anchor: &Path) -> (PathBuf, u64) {
    #[cfg(feature = "gui")]
    let (stored_dir, stored_cap) = crate::settings::storage_overrides().map_or((None, None), |s| {
        (
            Some(s.cache_dir.clone()),
            Some(s.cache_mib.saturating_mul(1024 * 1024)),
        )
    });
    #[cfg(not(feature = "gui"))]
    let (stored_dir, stored_cap): (Option<PathBuf>, Option<u64>) = (None, None);
    location_from(
        (
            std::env::var_os(CACHE_DIR_ENV),
            std::env::var(CACHE_MIB_ENV).ok(),
        ),
        (stored_dir, stored_cap),
        anchor,
    )
}

/// [`configured_location`] with the environment's values `(directory, MiB)` and the settings
/// file's `(directory, bytes)` passed in.
fn location_from(
    environment: (Option<std::ffi::OsString>, Option<String>),
    stored: (Option<PathBuf>, Option<u64>),
    anchor: &Path,
) -> (PathBuf, u64) {
    let cap_mib = whole_number_from_env(CACHE_MIB_ENV, environment.1, true);
    (
        storage_dir(environment.0, stored.0, anchor, DEFAULT_DIR_NAME),
        cap_mib
            .map(|mib| mib.saturating_mul(1024 * 1024))
            .or(stored.1)
            .unwrap_or(DEFAULT_CACHE_BYTES),
    )
}

/// The folder a store lives in, shared by the asset cache and the job store: the environment
/// variable's value wins, then the folder the coordinator window's storage settings name
/// (`stored`; only a `gui` build has them), then `default_name` beside `anchor`.
pub(crate) fn storage_dir(
    environment: Option<std::ffi::OsString>,
    stored: Option<PathBuf>,
    anchor: &Path,
    default_name: &str,
) -> PathBuf {
    environment
        .map(PathBuf::from)
        .or(stored)
        .unwrap_or_else(|| {
            anchor
                .parent()
                .unwrap_or_else(|| Path::new(""))
                .join(default_name)
        })
}

/// The whole number an environment variable (`name`, its value `text`) asks for. A value that
/// is not a whole number (or is zero where `allow_zero` is false) is ignored with a warning,
/// never silently: the setting below it applies.
pub(crate) fn whole_number_from_env(
    name: &str,
    text: Option<String>,
    allow_zero: bool,
) -> Option<u64> {
    let text = text?;
    let number = text
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|number| allow_zero || *number > 0);
    if number.is_none() {
        tracing::warn!(
            "pleochroma-worker: {name}={text:?} is not a {}whole number; the setting below it applies",
            if allow_zero { "" } else { "positive " }
        );
    }
    number
}

/// Opens the configured cache (see [`configured_location`] for `explicit` and `anchor`),
/// logging where it lives.
///
/// `None` -- HDR scenes then refused, never rendered wrongly -- when the
/// directory cannot be created or listed.
#[must_use]
pub fn open_configured(
    explicit: Option<&Path>,
    anchor: &Path,
) -> Option<std::sync::Arc<AssetCache>> {
    let (dir, cap) = configured_location(explicit, anchor);
    match AssetCache::open(&dir, cap) {
        Ok(cache) => {
            tracing::info!(
                "pleochroma-worker: HDR asset cache at {} (cap {} MiB, {} MiB in use)",
                dir.display(),
                cap / (1024 * 1024),
                cache.total_bytes() / (1024 * 1024)
            );
            Some(std::sync::Arc::new(cache))
        }
        Err(e) => {
            tracing::warn!(
                "pleochroma-worker: cannot open the HDR asset cache at {} ({e}); HDR scenes will be \
                 refused (set {CACHE_DIR_ENV} to a writable directory)",
                dir.display()
            );
            None
        }
    }
}
