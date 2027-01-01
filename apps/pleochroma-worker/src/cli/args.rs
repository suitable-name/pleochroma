//! The parsed-argument types [`super::parse::parse`] produces -- one struct per
//! subcommand, plus the [`Command`] enum that wraps them.

use super::transport::Transport;
use pleochroma_net::messages::{PeerRole, adaptive::PayloadChoice};
use std::{
    net::{IpAddr, SocketAddrV4},
    path::PathBuf,
};

/// Which engine(s) trace a request.
///
/// See `USAGE_RENDER`/`USAGE_SERVE`'s
/// `--only-gpu`/`--only-cpu` entries for the selecting flags; passing both is a parse
/// error, not silent last-wins ([`super::parse::parse`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ComputeMode {
    /// CPU and GPU trace concurrently, disjoint sample sub-ranges, whenever
    /// `stream_emit::tracer::run_tracer` judges the split worthwhile (see
    /// `render_core::hybrid::calibrate`; declining falls back to GPU-only, logged once
    /// at `info`). The default. Only `run_tracer`'s batch loop calibrates, so outside
    /// it this is indistinguishable from [`OnlyGpu`](Self::OnlyGpu).
    #[default]
    Hybrid,
    /// GPU only -- never splits work onto the CPU tracer (skips `calibrate` entirely).
    /// Still falls back to the CPU tracer for a whole request/sub-batch the GPU itself
    /// declines (no adapter, unsupported material); this turns off only the
    /// concurrent split. Rejected at parse time without the `gpu` feature.
    OnlyGpu,
    /// CPU only -- forces `pleochroma::renderer::gpu_backend::GpuBackend::disabled`
    /// even on a `gpu`-feature build with a usable adapter. Always valid, on any build.
    OnlyCpu,
}

/// The image engine `render --engine` names.
///
/// One type for the flag: the parser makes it from the text and `render_cmd` matches it
/// exhaustively, so a third engine cannot be added in one place and forgotten in the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineChoice {
    /// `--engine path`: the path tracer.
    Path,
    /// `--engine ray`: the ray tracer.
    Ray,
}

impl EngineChoice {
    /// Reads the value of `--engine`.
    ///
    /// # Errors
    ///
    /// A message when the value is neither `path` nor `ray`.
    pub fn from_flag(value: &str) -> Result<Self, String> {
        match value {
            "path" => Ok(Self::Path),
            "ray" => Ok(Self::Ray),
            _ => Err("--engine must be path or ray".to_owned()),
        }
    }
}

/// Arguments of `pleochroma-worker render`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderArgs {
    /// Optional image-engine override; absent preserves the JSON scene choice.
    pub engine: Option<EngineChoice>,
    /// Scene file to render.
    pub scene: PathBuf,
    /// Output image path.
    pub out: PathBuf,
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Samples per pixel.
    pub samples: u32,
    /// `0` means "let the OS decide" -- see `render_core::effective_thread_count`.
    /// Governs only the CPU tracer -- see `USAGE_RENDER`'s `--threads` entry.
    pub threads: usize,
    /// `--only-gpu`/`--only-cpu` (default `Hybrid`), see [`ComputeMode`].
    pub compute_mode: ComputeMode,
}

/// Arguments of `pleochroma-worker serve`.
#[derive(Debug, Clone, PartialEq)]
pub struct ServeArgs {
    /// Listen address: an IP address and a port (`ip:port`).
    pub bind: String,
    /// `0` means "let the OS decide" -- see `render_core::effective_thread_count`.
    /// Governs only the CPU tracer -- see `USAGE_SERVE`'s `--threads` entry.
    pub threads: usize,
    /// Whether to bind a non-loopback address.
    pub allow_remote: bool,
    /// CA certificate path. Required by `serve::start` unless `transport` is `InsecureNoTls`;
    /// left optional here because parsing doesn't validate that dependency.
    pub ca: Option<PathBuf>,
    /// Server certificate path.
    pub cert: Option<PathBuf>,
    /// Server private key path.
    pub key: Option<PathBuf>,
    /// The VIEWER allowlist. Defaults to `pki::default_viewer_allowlist_path(ca)`
    /// (`allowlist-viewers.txt` next to `--ca`, or a pre-role `allowlist.txt` while only
    /// that exists) when `None` -- see `serve::start`. A missing default file is created
    /// empty at start-up; a missing explicit path is an error.
    pub allowlist: Option<PathBuf>,
    /// TLS with the CA, or plain TCP (`--insecure-no-tls`). Everything that needs TLS
    /// (trusting any client certificate, the pairing listeners, the worker port) lives
    /// inside the TLS variant, so plain TCP cannot carry it.
    pub transport: Transport,
    /// `--only-gpu`/`--only-cpu` (default `Hybrid`) -- see [`ComputeMode`]. `OnlyCpu`
    /// forces `Backend::Cpu` for every request even with a usable GPU adapter. Only
    /// meaningful with [`Self::render`]; either flag implies it.
    pub compute_mode: ComputeMode,
    /// `--render` (implied by `--only-gpu`/`--only-cpu`): this coordinator renders with
    /// its own CPU/GPU lane. Without it `serve` serves the library and accepts joining
    /// workers, but never traces a sample itself and never acquires the GPU.
    pub render: bool,
    /// The design library this `serve` instance serves (see `crate::serve::library`):
    /// `--db <path>` is [`Library::Db`], no flag is [`Library::Default`]
    /// (`facet_diagrams.sqlite` relative to the working directory), `--no-library` is
    /// [`Library::None`] ("rendering only": nothing is opened or created for the library,
    /// and the jobs and cache folders are anchored on the data folder instead of the
    /// library file: the data folder of the loaded settings (the window), else the folder
    /// above the one holding `--ca`, else the working directory). `--db` and
    /// `--no-library` cannot be combined.
    pub library: Library,
    /// `--max-connections <n>`: the most connections `serve::start` handles at once
    /// (default 64, see `serve::ConnectionLimiter`), counted separately for the viewer
    /// port and for joined workers on the worker port -- each listener gets its own cap
    /// of `n`, regardless of transport (TLS or `--insecure-no-tls`) or build mode
    /// (library-only or `worker`). A connection past its cap is still accepted and told
    /// so with a definitive `<- ERROR` reply, not left to hang.
    pub max_connections: usize,
    /// `--max-preauth-per-ip <n>` (default [`super::DEFAULT_MAX_PREAUTH_PER_IP`], at
    /// least 1): the most viewer-port connections one source IP address may have open
    /// that have not finished authenticating. A connection stops counting once its TLS
    /// handshake and allowlist check succeed (for `--insecure-no-tls`, once its
    /// `--max-connections` slot is decided); a connection over the cap is closed at once.
    pub max_preauth_per_ip: usize,
    /// `--interactive-workers <n|all>` (advanced, default
    /// [`super::ALL_INTERACTIVE_WORKERS`], i.e. `all`): how many of the fastest idle
    /// joined workers an `Interactive` (live-view) request takes besides the own lane;
    /// `all` is every idle eligible worker. `0` keeps the live view on the own lane
    /// alone; a coordinator without `--render` then uses the single fastest worker.
    pub interactive_workers: u32,
    /// `--pin-interactive-worker <label>` (advanced): the joined worker (by its
    /// certificate label, the `<label>` of `worker:<label>`) that `Interactive` requests
    /// taking workers use first while it is connected, idle and eligible; otherwise the
    /// fastest-by-rate rule applies. `None` (default): no pin.
    pub pin_interactive_worker: Option<String>,
    /// `--max-job-memory-mib <n>` (default [`super::DEFAULT_MAX_JOB_MEMORY_MIB`]): the
    /// in-flight buffer budget of multi-lane coordinator jobs. Each job is charged
    /// width x height x 48 bytes, width x height x 48 bytes per lane,
    /// width x height x 12 bytes per parked frame (one more than the lanes), and its HDR
    /// map and viewer contribution bytes; a job that would exceed it even with a single
    /// lane is refused.
    pub max_job_memory_mib: u32,
    /// `--whole-image-secs <secs>` (default [`super::DEFAULT_WHOLE_IMAGE_SECS`]): a
    /// `Batch` request whose estimated render time on the fastest eligible joined worker
    /// is below this goes to one lane as a whole picture instead of being split.
    pub whole_image_secs: f64,
    /// `--whole-image-pixel-samples <n>` (default
    /// [`super::DEFAULT_WHOLE_IMAGE_PIXEL_SAMPLES`]): the same decision, by `width x height
    /// x samples`, while no joined worker has a measured rate yet.
    pub whole_image_pixel_samples: u64,
    /// `--jobs-per-viewer <n>` (default [`super::DEFAULT_JOBS_PER_VIEWER`], at least 1):
    /// the most whole-image jobs one viewer certificate has running at once.
    pub jobs_per_viewer: u32,
    /// `--payload-encoding auto|raw|lz4|zstd[:LEVEL]` (default `auto`): how this
    /// coordinator compresses the `FRAME`/`PREVIEW`/`DISPLAY_FRAME` payloads it sends each
    /// viewer. `auto` follows each connection's measured speed (loopback peers get raw);
    /// the others pin one encoding for every link.
    pub payload_encoding: PayloadChoice,
    /// `--allow-remote-admin` (default off): let a monitor or admin device, paired with a
    /// code from `cert issue-token --role monitor|admin`, administer this coordinator
    /// over the viewer port. Off, such a device is refused in plain words.
    pub allow_remote_admin: bool,
    /// The folder of the HDR asset cache. `None` (every flag set, the window): the environment's
    /// `PLEOCHROMA_ASSET_CACHE_DIR`, then the folder the settings name, then `asset-cache`
    /// beside the data folder (see `crate::assets::configured_location`). A folder set here wins
    /// over all of those, so a caller that must own its cache (a test) is not redirected.
    pub asset_cache_dir: Option<PathBuf>,
}

/// Which design library `serve` serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Library {
    /// No flag: `facet_diagrams.sqlite` relative to the working directory.
    Default,
    /// `--db <path>`.
    Db(PathBuf),
    /// `--no-library`: rendering only.
    None,
}

impl ServeArgs {
    /// `--no-library` was given.
    #[must_use]
    pub const fn no_library(&self) -> bool {
        matches!(self.library, Library::None)
    }

    /// The `--db` path, when one was given.
    #[must_use]
    pub fn db(&self) -> Option<&std::path::Path> {
        match &self.library {
            Library::Db(path) => Some(path),
            Library::Default | Library::None => None,
        }
    }
}

/// Arguments of `cert init`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertInitArgs {
    /// Directory the CA is created in.
    pub dir: PathBuf,
}

/// Arguments of `cert issue-server`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertIssueServerArgs {
    /// Directory holding the CA.
    pub dir: PathBuf,
    /// DNS names for the certificate.
    pub hosts: Vec<String>,
    /// IP addresses for the certificate.
    pub ips: Vec<IpAddr>,
}

/// Arguments of `cert issue-client`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertIssueClientArgs {
    /// Directory holding the CA.
    pub dir: PathBuf,
    /// Client name placed in the certificate.
    pub name: String,
    /// Output bundle path.
    pub out: PathBuf,
    /// `--role viewer|worker` (default viewer) -- see `crate::pki::role`.
    pub role: PeerRole,
}

/// Arguments of `cert issue-token`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertIssueTokenArgs {
    /// CA directory or file used to sign.
    pub ca: PathBuf,
    /// Enrollment listener address.
    pub admin_addr: String,
    /// Client name the token enrolls.
    pub name: String,
    /// `--role viewer|worker|monitor|admin` (default viewer): which enrollment listener
    /// `admin_addr` must be -- the worker one (7881) for a worker, the viewer one (7879)
    /// for the others. A mismatch is refused by the listener, never silently minted in
    /// the wrong role. Monitor and admin codes also need the coordinator to run with
    /// `serve --allow-remote-admin`.
    pub role: PeerRole,
    /// `--address <ip:port>` (repeatable, at most three): the coordinator addresses put
    /// in the pairing link. Empty means this machine's LAN addresses on the coordinator
    /// port.
    pub addresses: Vec<SocketAddrV4>,
    /// `--no-qr`: print the code and link only, no QR code.
    pub no_qr: bool,
}

/// `pleochroma-worker join <coordinator-host:port> ...` (worker feature): dial a
/// coordinator's worker port and serve its render requests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinArgs {
    /// The coordinator's WORKER port (`host:port`, default port 7880), given
    /// positionally or as `--coordinator`.
    pub coordinator: String,
    /// Where the worker certificate bundle (`ca.pem`, `client.pem`, `client.key`) lives
    /// -- or, with `--token`, where the claimed bundle is written first. Default
    /// `worker-cert` in the working directory.
    pub cert_dir: PathBuf,
    /// `--slots K` (default 2): parallel connections, each serving one request stream.
    /// A joined worker's own chunk transfer/decode gap otherwise leaves it idle between
    /// chunks on a single slot (see `DEFAULT_JOIN_SLOTS`'s own doc comment); 2 keeps a
    /// second chunk in flight to cover it.
    pub slots: usize,
    /// `--threads` for the CPU tracer; `0` = all cores.
    pub threads: usize,
    /// `--only-gpu`/`--only-cpu` (default hybrid).
    pub compute_mode: ComputeMode,
    /// The `GW1-...` token read from `--token -` (standard input) or `--token-file <path>`
    /// (a token typed after `--token` stays in the shell history): claim a WORKER enrollment
    /// token first.
    pub token: Option<String>,
    /// `--enroll-addr`: the coordinator's worker enrollment listener. Defaults to the
    /// coordinator host, one port above `coordinator` (7881 for 7880).
    pub enroll_addr: Option<String>,
    /// `--payload-encoding auto|raw|lz4|zstd[:LEVEL]` (default `auto`): how this worker
    /// compresses the frames it sends the coordinator (see [`ServeArgs::payload_encoding`]).
    pub payload_encoding: PayloadChoice,
}

/// Arguments of `cert claim`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertClaimArgs {
    /// Enrollment token to redeem (from `--token`, `--token -` or `--token-file`, already read).
    pub token: String,
    /// Enrollment listener address.
    pub addr: String,
    /// Where the claimed bundle is written.
    pub out: PathBuf,
}

/// A parsed command line.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Render a scene to an image file.
    Render(RenderArgs),
    /// Boxed: by far the largest variant (`clippy::large_enum_variant`).
    Serve(Box<ServeArgs>),
    /// Join a coordinator as a render worker.
    Join(JoinArgs),
    /// Create a certificate authority.
    CertInit(CertInitArgs),
    /// Issue a server certificate.
    CertIssueServer(CertIssueServerArgs),
    /// Issue a client certificate bundle.
    CertIssueClient(CertIssueClientArgs),
    /// Mint an enrollment token.
    CertIssueToken(CertIssueTokenArgs),
    /// Redeem an enrollment token.
    CertClaim(CertClaimArgs),
    /// Print a help page.
    Help(HelpTopic),
    /// `--version` / `-V`: print the program name and version, exit 0.
    Version,
    /// `--licenses`: print the license of the program and of its font, exit 0.
    Licenses,
}

/// Which `--help` page a command line resolves to.
///
/// See [`super::parse::HelpTopic::from_argv`] for the resolution rule and [`super::USAGE_ROOT`] and
/// its siblings for the actual page text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpTopic {
    /// `pleochroma-worker --help` / `pleochroma-worker -h` / no arguments at all: the
    /// four subcommands (`render`, `serve`, `join`, `cert`) with one-line descriptions.
    Root,
    /// `pleochroma-worker render --help`: render's own usage line and flags only.
    Render,
    /// `pleochroma-worker serve --help`: serve's own usage lines and flags only.
    Serve,
    /// `pleochroma-worker join --help`.
    Join,
    /// `pleochroma-worker cert --help`: the CA overview plus the five sub-subcommands
    /// with one-line descriptions.
    Cert,
    /// `pleochroma-worker cert init --help`.
    CertInit,
    /// `pleochroma-worker cert issue-server --help`.
    CertIssueServer,
    /// `pleochroma-worker cert issue-client --help`.
    CertIssueClient,
    /// `pleochroma-worker cert issue-token --help`.
    CertIssueToken,
    /// `pleochroma-worker cert claim --help`.
    CertClaim,
}
