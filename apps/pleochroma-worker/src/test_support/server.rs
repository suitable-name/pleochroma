//! Whole-server fixtures: a `serve` on ephemeral loopback ports that owns its folder.
//!
//! Everything a server writes lives in one [`TempDir`]: the throwaway library database, the PKI
//! and client bundles, the job store, and the HDR asset cache. The cache folder is `asset-cache`
//! beside the library database (see `crate::assets::configured_location`), so putting the
//! database in the guard pins the cache to it too. Dropping the fixture shuts the server down
//! first and removes the folder after.

use super::TempDir;
use crate::{
    cli::{ComputeMode, ServeArgs},
    coordinator::{JobConfig, LivenessConfig},
    join::WorkerSetup,
    serve::{self, ConnectionTimeouts, ServeHandle},
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_net::messages::{PeerRole, RenderCapability};
use rustls::pki_types::ServerName;
use std::{
    net::{Ipv4Addr, SocketAddr, TcpStream},
    ops::Deref,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

// Defined in `super` (every build has it); kept here so `server::wait_for` still resolves.
pub use super::wait_for;
// Defined in `args` (every build has it); kept here so the `server::` paths still resolve.
pub use super::args::{coordinator_args, empty_library, ephemeral_tls, insecure_args};

/// How long a test server's batch session lingers with nothing in flight.
pub const TEST_BATCH_LINGER: Duration = Duration::from_millis(150);

/// The batch setup of a test server: the defaults with a short idle linger, set through the
/// setup (the production code reads the setting, never a test-only constant).
#[must_use]
pub fn short_linger_batch_setup() -> serve::stream_hub::BatchSetup {
    serve::stream_hub::BatchSetup::default().with_linger(TEST_BATCH_LINGER)
}

/// Liveness fast enough for a test: ping after 100 ms idle, drop after 2 s silent.
///
/// The 2 s window leaves margin for a loaded machine, so a slow PONG is not read as a dead peer.
pub const FAST_LIVENESS: LivenessConfig = LivenessConfig {
    ping_interval: Duration::from_millis(100),
    dead_after: Duration::from_secs(2),
    tick: Duration::from_millis(20),
};

/// Names the worker asset folders of one process apart.
static NEXT_WORKER: AtomicU64 = AtomicU64::new(0);

/// The job config of a test coordinator that splits every request over all its lanes: no request
/// is little enough to render whole, so a test of the fan-out sees the fan-out.
#[must_use]
pub fn fan_out_config() -> JobConfig {
    JobConfig {
        whole_image_secs: 0.0,
        whole_image_pixel_samples: 0,
        ..JobConfig::default()
    }
}

/// A running `serve` and the folder it owns.
///
/// Derefs to the [`ServeHandle`], so `fixture.viewer_addr` and `fixture.coordinator` work. The
/// handle is declared first: it shuts down (a drop releases the ports) before the folder goes.
pub struct ServerFixture {
    handle: ServeHandle,
    dir: TempDir,
    pki: Option<PathBuf>,
    /// A server reads the process-wide settings store (the settings sink, the status, the
    /// storage choices): the fixture holds the "no store loaded" guard for its whole life, last
    /// field so it is released after the server is gone, so no test that loads a store runs
    /// beside it.
    #[cfg(test)]
    _no_store: crate::settings::LoadedForTest,
}

impl ServerFixture {
    /// A library server on loopback without TLS, workers or enrollment, serving an empty library.
    ///
    /// # Panics
    ///
    /// When the server does not start.
    #[must_use]
    pub fn insecure(label: &str) -> Self {
        Self::insecure_with(label, |_| {})
    }

    /// [`Self::insecure`] where `edit` changes the `serve` args first.
    ///
    /// # Panics
    ///
    /// When the server does not start.
    #[must_use]
    pub fn insecure_with(label: &str, edit: impl FnOnce(&mut ServeArgs)) -> Self {
        Self::with_timeouts(label, ConnectionTimeouts::default(), edit)
    }

    /// [`Self::insecure_with`] with short connection bounds (`timeouts`) in place of the
    /// production ones, so a real-socket test of a handshake, idle or write timeout runs in
    /// milliseconds.
    ///
    /// # Panics
    ///
    /// When the server does not start.
    #[must_use]
    pub fn with_timeouts(
        label: &str,
        timeouts: ConnectionTimeouts,
        edit: impl FnOnce(&mut ServeArgs),
    ) -> Self {
        #[cfg(test)]
        let no_store = crate::settings::absent_for_test();
        let dir = TempDir::new(label);
        let db = empty_library(&dir, "library.sqlite");
        let mut args = insecure_args(db);
        args.asset_cache_dir = Some(dir.join(crate::assets::DEFAULT_DIR_NAME));
        edit(&mut args);
        let handle = serve::start_with_timeouts(&args, LivenessConfig::default(), timeouts)
            .expect("the server starts");
        Self {
            handle,
            dir,
            pki: None,
            #[cfg(test)]
            _no_store: no_store,
        }
    }

    /// A coordinator over real mutual TLS with a worker port, on ephemeral loopback ports,
    /// splitting every request over all its lanes ([`fan_out_config`]).
    ///
    /// # Panics
    ///
    /// When the PKI cannot be made or the coordinator does not start.
    #[must_use]
    pub fn coordinator(label: &str, liveness: LivenessConfig) -> Self {
        Self::coordinator_with(label, liveness, |_| {})
    }

    /// [`Self::coordinator`] where `edit` changes the `serve` args first.
    ///
    /// # Panics
    ///
    /// See [`Self::coordinator`].
    #[must_use]
    pub fn coordinator_with(
        label: &str,
        liveness: LivenessConfig,
        edit: impl FnOnce(&mut ServeArgs),
    ) -> Self {
        Self::coordinator_timed(label, liveness, ConnectionTimeouts::default(), edit)
    }

    /// [`Self::coordinator_with`] with short connection bounds (`timeouts`): the TLS handshake
    /// of a real mutual-TLS peer is bounded by `timeouts.handshake`.
    ///
    /// # Panics
    ///
    /// See [`Self::coordinator`].
    #[must_use]
    pub fn coordinator_timed(
        label: &str,
        liveness: LivenessConfig,
        timeouts: ConnectionTimeouts,
        edit: impl FnOnce(&mut ServeArgs),
    ) -> Self {
        #[cfg(test)]
        let no_store = crate::settings::absent_for_test();
        let dir = TempDir::new(label);
        let pki = dir.create_dir("pki");
        crate::pki::init(&pki).expect("the CA is made");
        crate::pki::issue_server(
            &pki,
            &["localhost".to_string()],
            &["127.0.0.1".parse().expect("a literal address")],
        )
        .expect("the server certificate is issued");
        let db = empty_library(&dir, "library.sqlite");
        let mut args = coordinator_args(&pki, db);
        // Explicit, so `PLEOCHROMA_ASSET_CACHE_DIR` cannot redirect this server's cache.
        args.asset_cache_dir = Some(dir.join(crate::assets::DEFAULT_DIR_NAME));
        edit(&mut args);
        let handle =
            serve::start_with_timeouts(&args, liveness, timeouts).expect("the coordinator starts");
        if let Some(coordinator) = &handle.coordinator {
            coordinator.set_job_config(fan_out_config());
        }
        Self {
            handle,
            dir,
            pki: Some(pki),
            #[cfg(test)]
            _no_store: no_store,
        }
    }

    /// The folder everything of this server lives in.
    #[must_use]
    pub const fn dir(&self) -> &TempDir {
        &self.dir
    }

    /// The folder of the HDR asset cache this server opened (it may not exist before the first
    /// HDR scene).
    #[must_use]
    pub fn asset_dir(&self) -> PathBuf {
        self.dir.join(crate::assets::DEFAULT_DIR_NAME)
    }

    /// The PKI folder of a coordinator.
    ///
    /// # Panics
    ///
    /// On an [`Self::insecure`] fixture, which has no PKI.
    #[must_use]
    pub fn pki(&self) -> &Path {
        self.pki.as_deref().expect("this fixture has no PKI")
    }

    /// A client bundle named `name` of `role`, issued by this coordinator's CA (and allowlisted for
    /// that role); returns the bundle folder, inside the fixture's folder.
    ///
    /// # Panics
    ///
    /// On a fixture without PKI, or when the bundle cannot be issued.
    #[must_use]
    pub fn bundle(&self, name: &str, role: PeerRole) -> PathBuf {
        let out = self.dir.create_dir(format!("bundle-{name}"));
        crate::pki::issue_client_with_role(self.pki(), name, &out, role)
            .expect("the bundle is issued");
        out
    }

    /// A CPU-only worker setup (2 threads, GPU disabled) for `join_once`, with its own fresh HDR
    /// asset cache (so it advertises `hdr`) inside the fixture's folder, like a production `join`.
    #[must_use]
    pub fn cpu_worker(&self) -> Arc<WorkerSetup> {
        self.cpu_worker_with_cache(true)
    }

    /// [`Self::cpu_worker`], with (`cache`) or without an HDR asset cache; without one the worker
    /// advertises `hdr: false`, like a `join` whose cache failed to open.
    ///
    /// # Panics
    ///
    /// When the cache folder cannot be opened.
    #[must_use]
    pub fn cpu_worker_with_cache(&self, cache: bool) -> Arc<WorkerSetup> {
        let gpu = Arc::new(GpuBackend::disabled());
        let assets = cache.then(|| {
            let folder = self.dir.create_dir(format!(
                "worker-assets-{}",
                NEXT_WORKER.fetch_add(1, Ordering::Relaxed)
            ));
            Arc::new(crate::assets::AssetCache::open(&folder, 1 << 26).expect("the cache opens"))
        });
        let capability = RenderCapability {
            hdr: assets.is_some(),
            ..serve::local_render_capability(&gpu, 2)
        };
        Arc::new(WorkerSetup {
            gpu,
            threads: 2,
            compute_mode: ComputeMode::OnlyCpu,
            batch: Arc::new(short_linger_batch_setup()),
            capability,
            assets,
            payload: pleochroma_net::messages::adaptive::PayloadChoice::Auto,
        })
    }
}

impl Deref for ServerFixture {
    type Target = ServeHandle;

    fn deref(&self) -> &ServeHandle {
        &self.handle
    }
}

/// A mutual-TLS client to `addr` presenting the bundle in `bundle_dir`.
///
/// # Panics
///
/// When the bundle cannot be read or the connection cannot be made.
#[must_use]
pub fn tls_client(
    addr: SocketAddr,
    bundle_dir: &Path,
) -> rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    let ca = pleochroma_net::tls::load_ca(&bundle_dir.join(crate::pki::CA_CERT_FILE))
        .expect("the CA is read");
    let certs = pleochroma_net::tls::load_certs(&bundle_dir.join(crate::pki::CLIENT_CERT_FILE))
        .expect("the certificate is read");
    let key = pleochroma_net::tls::load_private_key(&bundle_dir.join(crate::pki::CLIENT_KEY_FILE))
        .expect("the key is read");
    let config = pleochroma_net::tls::client_config(ca, certs, key).expect("a client config");
    let tcp = TcpStream::connect(addr).expect("the coordinator accepts");
    tcp.set_read_timeout(Some(Duration::from_secs(20)))
        .expect("a read timeout");
    let conn = rustls::ClientConnection::new(
        config,
        ServerName::from(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST)),
    )
    .expect("a TLS client connection");
    rustls::StreamOwned::new(conn, tcp)
}

/// How long a plain client socket of a test waits for the server before it fails. Tilt curves
/// take more than a minute on a machine that runs other tests at the same time.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(600);

/// A client socket to `addr` that fails instead of hanging.
///
/// Reads and writes give up after ten minutes, so a server that stops answering fails the test
/// with a timeout error and does not hang the whole round.
///
/// # Panics
///
/// When the connection or the timeouts cannot be made.
#[must_use]
pub fn connect_client(addr: SocketAddr) -> TcpStream {
    let client = TcpStream::connect(addr).expect("the server accepts");
    client
        .set_read_timeout(Some(CLIENT_TIMEOUT))
        .expect("a read timeout");
    client
        .set_write_timeout(Some(CLIENT_TIMEOUT))
        .expect("a write timeout");
    client
}
