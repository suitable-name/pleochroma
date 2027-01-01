//! Hand-rolled argument parsing -- no external CLI-parsing crate.
//!
//! The surface is small (four subcommands -- `render`, `serve`, `join` and `cert`, the
//! last with five sub-subcommands -- each a flat list of `--flag [value]` pairs) and
//! every value needs its own validation message anyway, so a dependency buys little.

mod args;
mod console_attach;
mod flags;
mod global;
mod licenses;
mod parse;
mod serve_config;
mod serve_flags;
mod serve_words;
mod start;
mod start_run;
#[cfg(test)]
mod tests;
mod token_input;
mod transport;
mod update_check;

pub use args::{
    CertClaimArgs, CertInitArgs, CertIssueClientArgs, CertIssueServerArgs, CertIssueTokenArgs,
    Command, ComputeMode, EngineChoice, HelpTopic, JoinArgs, Library, RenderArgs, ServeArgs,
};
pub use console_attach::{
    AttachOutcome, ConsoleStep, ParentConsole, SystemConsole, run_after_attach, step_for,
};
pub use flags::{CommandSpec, FlagSpec, flag_table};
pub use global::{
    CONFIG_FLAG, GlobalFlags, HEADLESS_FLAG, LaunchMode, LogStream, MINIMIZED_FLAG, command_word,
    launch_mode, launch_mode_for, requests_window, take_global_flags,
};
pub use licenses::licenses_text;
#[cfg(test)]
pub use licenses::program_license_first_line;
pub use parse::{check_render_out, parse, version_line, wants_licenses, wants_version};
pub use serve_config::{ServeStart, serve_start, serve_start_from};
pub use serve_flags::{ServeFlag, parse_serve_flags, serve_args_over};
pub use serve_words::flags_to_reach;
pub use start::{
    Answer, FailureSink, Plan, bare_command, plan, report_start_failure, settings_beside,
    settings_location, wants_log_file,
};
pub use start_run::{
    StartSteps, UpdateCheck, WindowEnd, run_process, start_notice, window_exit_code,
};
pub use transport::{PairingPort, Start, TlsServing, Transport, WorkerPort};
pub use update_check::{
    UpdateSources, settings_allow_update_check, start_update_check, system_update_sources,
};

/// Default listen address of `serve`.
pub const DEFAULT_BIND: &str = "127.0.0.1:7878";

/// `serve --max-connections`'s default -- see [`ServeArgs::max_connections`]'s doc
/// comment and `serve::ConnectionLimiter`.
pub const DEFAULT_MAX_CONNECTIONS: usize = 64;

/// `serve --max-preauth-per-ip`'s default -- see [`ServeArgs::max_preauth_per_ip`].
pub const DEFAULT_MAX_PREAUTH_PER_IP: usize = 8;

/// `serve --max-job-memory-mib`'s default: 2 GiB of in-flight coordinator job buffers
/// (see [`ServeArgs::max_job_memory_mib`]).
pub const DEFAULT_MAX_JOB_MEMORY_MIB: u32 = 2048;

/// `serve --interactive-workers all` (and `serve`'s default): every idle eligible joined worker
/// takes part in a live-view request.
///
/// Carried as the largest `u32` in [`ServeArgs::interactive_workers`].
pub const ALL_INTERACTIVE_WORKERS: u32 = u32::MAX;

/// `serve --whole-image-secs`'s default: a `Batch` request estimated to render in under 2 s
/// on the fastest eligible joined worker is one picture on one lane.
pub const DEFAULT_WHOLE_IMAGE_SECS: f64 = 2.0;

/// `serve --whole-image-pixel-samples`'s default: 64 million pixel-samples.
///
/// A pixel-sample is `width x height x samples` (64 000 000), the size rule while no joined
/// worker has a measured rate. It reads "64 million" in the Settings window.
pub const DEFAULT_WHOLE_IMAGE_PIXEL_SAMPLES: u64 = 64_000_000;

/// `serve --jobs-per-viewer`'s default: eight whole-image jobs per viewer certificate at once.
pub const DEFAULT_JOBS_PER_VIEWER: u32 = 8;

/// How far above `--bind`'s port the worker port sits by default (7878 -> 7880, leaving 7879 to the
/// viewer enrollment listener).
///
/// Its enrollment listener sits one further up (7881).
pub const WORKER_PORT_OFFSET: u16 = 2;

/// `join --cert-dir`'s default, relative to the working directory.
pub const DEFAULT_JOIN_CERT_DIR: &str = "worker-cert";

/// `join --slots`'s default: two connections.
///
/// The second slot keeps a chunk in flight while the first one's transfer/decode gap
/// would otherwise leave this worker idle between chunks. Raise it only for a CPU-only
/// machine juggling many small chunks (see `USAGE_JOIN`).
pub const DEFAULT_JOIN_SLOTS: usize = 2;

/// The most `join --slots` accepted -- a sanity bound, not a tuning knob.
pub const MAX_JOIN_SLOTS: usize = 64;

impl HelpTopic {
    /// The `--help` page text for this topic. `main.rs` prints exactly this and
    /// nothing else -- each page is meant to stand alone on a terminal screen.
    #[must_use]
    pub const fn usage(&self) -> &'static str {
        match self {
            Self::Root => USAGE_ROOT,
            Self::Render => USAGE_RENDER,
            Self::Serve => USAGE_SERVE,
            Self::Join => USAGE_JOIN,
            Self::Cert => USAGE_CERT,
            Self::CertInit => USAGE_CERT_INIT,
            Self::CertIssueServer => USAGE_CERT_ISSUE_SERVER,
            Self::CertIssueClient => USAGE_CERT_ISSUE_CLIENT,
            Self::CertIssueToken => USAGE_CERT_ISSUE_TOKEN,
            Self::CertClaim => USAGE_CERT_CLAIM,
        }
    }
}

/// `pleochroma-worker --help` / `pleochroma-worker -h` / no arguments at all.
///
/// Fits one terminal screen; command-specific detail lives on [`USAGE_RENDER`],
/// [`USAGE_SERVE`] and [`USAGE_CERT`].
pub const USAGE_ROOT: &str = "pleochroma-worker -- the Pleochroma coordinator and render worker

USAGE:
    pleochroma-worker --headless <render|serve|join|cert> [args...]
    pleochroma-worker --version | -V
    pleochroma-worker --licenses       Prints the license of this program and of its font.
    pleochroma-worker                  Opens the coordinator window (builds with a window).

COMMANDS:
    render    Trace a scene straight to a PNG. No networking (worker feature).
    serve     The coordinator: serve pleochroma-net's design-library protocol,
              accept joining workers, and (with --render) render requests itself.
    join      Dial a coordinator's worker port and render its requests
              (worker feature).
    cert      Manage the private CA used for serve's and join's mutual TLS.

Run `pleochroma-worker --headless <command> --help` for that command's own flags (and
`pleochroma-worker --headless cert <sub-command> --help` for one of cert's five).

GLOBAL FLAGS (anywhere on the line, removed before the command is parsed):
    --headless          Run the command line, never a window. Required for every command in
                        a build with a window: without it the command still runs, with a
                        warning that this is deprecated, and a later version will refuse the
                        line. Accepted everywhere: a build without a window always runs
                        headless.
    --minimized         Start the window minimized. Ignored with --headless.
    --config <file>     The settings file (also --config=<file>). The window uses it as its
                        settings; `serve` starts from it, as the window does (flags on the
                        line win over it); `cert issue-token` reads the coordinator's name
                        and ports from it; `serve` and `join` write their log under the
                        data folder it chooses. Other commands do not read it.

OUTPUT STREAMS: a command that prints a result and ends (render, cert, --help, --version)
keeps standard output for that result; its log lines go to standard error. serve and join
write their log to standard output.

--version, -V prints the version and exits. It must come first: only the global flags,
--no-update-check and --radv-workaround may stand before it. --licenses prints the license
of the worker and the license of the Noto Sans font it draws text with, under the same rule.

At most once every 24 hours the worker asks GitHub at start (at most 2 s, never waited
for) whether a newer Pleochroma release exists; when one is known it logs one info line
naming it. --no-update-check (with any
command), the environment variable PLEOCHROMA_NO_UPDATE_CHECK, or the update_check
setting being off in the --config file (or the window's settings) skips the request.

RADV WORKAROUND (Linux, gpu builds): Mesa's RADV driver (the open AMD Vulkan driver)
mis-schedules the GPU kernel, so some zoned stones and stones with oriented inclusions
render wrong. At start the worker therefore sets ACO_DEBUG=nosched (about 10 % slower GPU
rendering, correct pictures) and gives Mesa a shader cache folder of its own under
<cache>/pleochroma-worker. By default it is ON only when the machine has an AMD GPU on the
amdgpu kernel driver (read from /sys/class/drm); NVIDIA and Intel machines are left alone.
--radv-workaround off (with any command) or PLEOCHROMA_RADV_WORKAROUND=off starts without
it, --radv-workaround on forces it on over the variable. An ACO_DEBUG you set yourself is
always left alone.
";

/// `pleochroma-worker render --help`.
pub const USAGE_RENDER: &str = "pleochroma-worker render -- trace a scene straight to a PNG. No networking.

USAGE:
    pleochroma-worker --headless render --scene <scene.json> --out <render.png> --width <px> --height <px> --samples <n> [--engine <path|ray>] [--threads <n>] [--only-gpu | --only-cpu]

    Needs a build with the `worker` feature; a build without it refuses `render`.

    `render` traces the whole sample budget in one call on the GPU, with the CPU tracer as
    the fallback whenever the GPU declines. It has no hybrid CPU+GPU split (that is for
    `serve` and `join`).

    --scene <path>    Path to a JSON-encoded scene (a pleochroma-net SceneState). Its own
                       width/height fields, if present, are ignored -- --width/--height
                       below are authoritative for the output image, so the same
                       scene.json can be re-rendered at different resolutions.
    --out <path>      Output PNG path. Parent directories are created if missing. The
                       picture is always a PNG; a name with another extension than .png
                       is refused. The folder is made and the file opened before the
                       trace starts, and the finished picture is moved into place.
    --width <px>      Output image width, in pixels.
    --height <px>     Output image height, in pixels.
    --engine <path|ray>
                      Optional engine override (default: the engine the scene names).
    --samples <n>     Total samples per pixel; Ray-Traced uses 1, 4, 8 or 16 AA taps.
    --threads <n>     CPU threads to use (default: all available cores). Only governs
                       the CPU tracer -- ignored by the GPU path itself (a single
                       compute-pipeline dispatch, not thread-parallel), so it still
                       applies whenever the GPU declines a request (no adapter,
                       --only-cpu, built without the gpu feature, or a scene past the
                       adapter's buffer limits) and this falls back to the CPU tracer.
    --only-gpu        Accepted for symmetry with `serve` and `join`; it is the same as the
                       default: the GPU, with the CPU tracer as the fallback for a request
                       the GPU itself declines (no adapter, or a scene past its buffer
                       limits). Rejected at parse time on a binary built without the gpu
                       feature (there is no GPU path to route through at all). Mutually
                       exclusive with --only-cpu.
    --only-cpu        Force the CPU tracer even if this binary was built with the gpu
                       feature and a usable adapter is present. For A/B comparison
                       against the GPU path, or a machine whose adapter misbehaves.
                       Meaningless (and harmless) on a binary built without the gpu
                       feature, which never uses the GPU regardless. Mutually exclusive
                       with --only-gpu.
                       Default (neither flag given): the same as --only-gpu.
";

/// `pleochroma-worker serve --help`.
pub const USAGE_SERVE: &str = "pleochroma-worker serve -- the coordinator: serve the design library, accept
joining workers, and (with --render) render requests itself

USAGE:
    pleochroma-worker --headless serve [--bind <ip:port>] [--allow-remote] [--db <path> | --no-library] [--max-connections <n>] [--max-preauth-per-ip <n>]
                         [--render] [--threads <n>] [--only-gpu | --only-cpu]
                         --ca <ca.pem> --cert <server.pem> --key <server.key> [--allowlist <path>] [--trust-any-client-cert]
                         [--enroll-bind <ip:port>] [--no-enroll]
                         [--worker-bind <ip:port>] [--worker-enroll-bind <ip:port>] [--worker-allowlist <path>] [--no-workers]
                         [--interactive-workers <n|all>] [--pin-interactive-worker <label>] [--max-job-memory-mib <n>]
                         [--whole-image-secs <secs>] [--whole-image-pixel-samples <n>] [--jobs-per-viewer <n>]
                         [--payload-encoding <auto|raw|lz4|zstd[:LEVEL]>] [--allow-remote-admin]
    pleochroma-worker --headless serve [--bind <ip:port>] [--render] [--threads <n>] [--only-gpu | --only-cpu] [--db <path>] [--max-connections <n>] --insecure-no-tls

    `serve` renders only with --render (or --only-gpu/--only-cpu, which imply it).

    Always serves pleochroma-net's read-only design-library protocol to viewers on the
    address of --bind (default 7878) and accepts `pleochroma-worker join` render workers
    on the separate worker port (default 7880). It renders with its own CPU/GPU only
    with --render; the render protocol needs a build with the `worker` feature. WELCOME
    advertises what is actually available: no render capability at all for a bare
    coordinator with no joined workers, the plain CPU/GPU backend for --render alone,
    and Backend::Coordinator{workers, threads, gpus} once workers have joined.
    Requires mutual TLS by default -- see `pleochroma-worker cert --help`.

    SETTINGS FILE: with the global --config <file>, `serve` starts from the settings in the
    file, as the window does (name, ports, switches, library, limits), and the flags on the
    line win over it. A missing or invalid file is reported in the log and the defaults of
    the settings are used. Without --config no file is read and the flags apply to the
    defaults below.

    PORTS: viewers 7878 + viewer enrollment 7879; workers 7880 + worker
    enrollment 7881. Two TLS listeners, two allowlists (allowlist-viewers.txt,
    allowlist-workers.txt); a viewer certificate is never accepted on the worker port
    and a worker certificate never on the viewer port (ROLE_REFUSED).

    --bind <ip:port>          Viewer address to listen on: an IP address and a port, IPv6 in
                               brackets ([::1]:7878); a host name is refused (default:
                               127.0.0.1:7878, loopback only).
    --db <path>               The design-library database to serve (see pleochroma-vault).
                              Opened read-only. Defaults to facet_diagrams.sqlite
                              resolved relative to the process's working directory.
    --no-library              Serve no design library at all (rendering only). Nothing is
                              opened or created for the library; the jobs and cache
                              folders live in the folder above the one holding --ca, or
                              in the working directory without --ca (the window uses
                              its data folder). Cannot be combined with --db.
    --render                  Render requests with this machine's own CPU/GPU lane.
                               Without it no GPU is acquired and no sample is traced here.
                               The own lane also takes the preview batches the coordinator
                               forwards, next to one batch lane per joined computer.
    --threads <n>             CPU threads one render request of the own lane may use
                               (default: all cores). Only governs the CPU tracer. All
                               requests of this process share one pool of cores, so
                               several requests together never use more than that.
    --only-gpu                Own lane GPU only -- never splits work onto the CPU tracer.
                               Still falls back to the CPU tracer per request/sub-batch the
                               GPU itself declines. Implies --render. Rejected at parse
                               time on a binary built without the gpu feature. Mutually
                               exclusive with --only-cpu.
    --only-cpu                Own lane CPU only, even with a usable GPU adapter -- WELCOME
                               then reports Backend::Cpu. Implies --render. Mutually
                               exclusive with --only-gpu.
                               Default with --render alone: hybrid -- CPU and GPU trace
                               concurrently whenever the measured split is worth it (see
                               render_core::hybrid), else GPU-only.
    --allow-remote            Required to bind any non-loopback address (viewer, worker or
                               enrollment port), TLS or not.
    --allow-remote-admin      Let monitor and admin devices manage this coordinator over the
                               viewer port. Off by default: without it such a device is
                               refused, and `cert issue-token --role monitor|admin` is
                               refused too. A code from `cert issue-token` pairs the device;
                               its certificate then goes in allowlist-monitors.txt or
                               allowlist-admins.txt next to --ca.
    --ca <path>               CA certificate that issued --cert and every trusted client
                               certificate. Required unless --insecure-no-tls.
    --cert <path>             This coordinator's own certificate (see `pleochroma-worker
                               cert issue-server --help`). Used on both ports.
    --key <path>              This coordinator's own private key.
    --allowlist <path>        SHA-256 fingerprints of trusted VIEWER certificates, one per
                               line. Defaults to allowlist-viewers.txt next to --ca -- or,
                               while only that exists, the pre-role allowlist.txt (kept as
                               the viewers list; rename it whenever convenient). A missing
                               default file is created empty: no viewer is trusted until
                               one is paired. A missing --allowlist path is an error.
    --trust-any-client-cert   Skip BOTH fingerprint allowlists -- trust any client whose
                               certificate chains to --ca and carries the port's role.
                               Off by default; skipping the allowlist must be explicit.
    --insecure-no-tls         Serve plaintext, no TLS, no authentication at all. Refused
                               on a non-loopback --bind. Disables the worker port and both
                               enrollment listeners. For local debugging only.
    --enroll-bind <ip:port>   VIEWER enrollment listener (see `cert issue-token --help`): an
                               IP address and a port, such as [::1]:7879. Defaults to the
                               --bind address, one port up (7879).
    --no-enroll               Start neither enrollment listener (viewer or worker).
    --worker-bind <ip:port>   The worker port `pleochroma-worker join` dials: an IP address
                               and a port, such as [::1]:7880. Defaults to the --bind
                               address, two ports up (7880). Worker client certificates
                               (`cert issue-client --role worker`) only.
    --worker-enroll-bind <ip:port>
                              WORKER enrollment listener (`cert issue-token --role
                               worker`, claimed by `join --token`): an IP address and a
                               port, such as [::1]:7881. Defaults to the worker port's
                               address, one port up (7881).
    --worker-allowlist <path> SHA-256 fingerprints of trusted WORKER certificates.
                               Defaults to allowlist-workers.txt next to --ca. May not
                               exist yet: every worker connection is then refused until
                               the first worker is enrolled.
    --no-workers              Don't open the worker port or its enrollment listener.
    --max-connections <n>     Most connections handled at once (default 64), counted
                               separately for viewers and for joined workers. A connection
                               past the cap gets a definitive error reply. At least 1.
    --max-preauth-per-ip <n>  Most viewer-port connections one source IP address may have
                               open that have not finished authenticating (default 8).
                               A connection counts only until its TLS handshake and
                               allowlist check succeed; after that it counts against
                               --max-connections alone. Over-cap connections are closed
                               at once and logged. At least 1.

    RENDERING OVER JOINED WORKERS (worker builds): a large export-type request (Batch)
    is split into chunks over every idle joined worker whose pixel cap accepts it plus
    the own lane; a small one (see --whole-image-secs) is one picture on the machine
    expected to finish it first. A live-view request (Interactive) runs on the own lane
    and every idle joined worker; without --render it takes the fastest idle worker alone.

    --interactive-workers <n|all>
                              ADVANCED. Give each live-view request up to n of the
                               fastest idle joined workers besides the own lane (default
                               all: every idle one). 0 keeps the live view on the own
                               lane alone, the lowest-latency path for a slow link.
    --pin-interactive-worker <label>
                              ADVANCED. When a live-view request takes joined workers
                               (no --render, or --interactive-workers above 0), use the
                               worker whose certificate label is <label> (the --name its
                               worker certificate was issued with; `worker:<label>` also
                               works) first, while it is connected, idle and accepts the
                               image. Otherwise the fastest-idle-worker rule applies
                               (logged).
    --whole-image-secs <secs> A Batch request estimated to render in less than this on
                               the fastest eligible joined worker (default 2) is rendered
                               whole on one lane: an idle joined worker, the own lane or
                               a busy joined worker it waits for, whichever is expected
                               to finish it first.
    --whole-image-pixel-samples <n>
                              The same rule by size while no joined worker has a
                               measured rate yet: width x height x samples at most n
                               (default 64000000).
    --jobs-per-viewer <n>     Most whole-image jobs one viewer certificate has running
                               at once (default 8). At least 1. Preview batches do not
                               count against it.
    --payload-encoding <auto|raw|lz4|zstd[:LEVEL]>
                              How the radiance and picture payloads sent to each viewer
                               are compressed. auto (default): follow each connection's
                               measured write speed (zstd or LZ4 on slow links, raw on
                               fast ones; a loopback peer always gets raw). raw, lz4,
                               zstd (level 1) or zstd:LEVEL (1-22) pin one encoding on
                               every link, loopback included, when the viewer accepts it.
    --max-job-memory-mib <n>  Cap on the buffers of all in-flight multi-lane jobs
                               (default 2048). Each job is charged width x height x 48
                               bytes, plus width x height x 48 bytes for every lane (the
                               joined workers and the own lane), plus
                               width x height x 12 bytes for every lane and one more for
                               chunks parked ahead of the merge. A viewer's contribution
                               adds width x height x 12 bytes, and an HDR map adds its
                               file size and 12 bytes for every texel the coordinator
                               decodes for its own lane. A job whose lanes do not all fit
                               runs on fewer; one past the cap even with a single lane is
                               refused, not queued. A maximum-size 8K job needs
                               about 3800 MiB with one lane.

    HDR MAPS (worker builds): a scene lit by an HDR map names it by hash.
    With --render or a worker port the coordinator keeps a bounded on-disk cache
    (asset-cache next to --db, or $PLEOCHROMA_ASSET_CACHE_DIR; size cap
    $PLEOCHROMA_ASSET_CACHE_MIB MiB, default 2048), asks the viewer once for a map it
    lacks, and forwards it to each joined worker that asks. HDR jobs only go to joined
    workers whose own cache works; WELCOME advertises HDR when some lane can render it.
    The cache folder and size, and the job folder ($PLEOCHROMA_JOB_DIR) and retention
    ($PLEOCHROMA_JOB_RETENTION_HOURS), come from the environment first, then from the
    settings file (a build with the window), then from the default. A value that does
    not parse is ignored with a warning in the log.
";

/// `pleochroma-worker join --help`.
pub const USAGE_JOIN: &str = "pleochroma-worker join -- dial a coordinator and render its requests

USAGE:
    pleochroma-worker --headless join <coordinator-host:port> [--cert-dir <dir>] [--slots <k>] [--threads <n>] [--only-gpu | --only-cpu]
                           [--payload-encoding <auto|raw|lz4|zstd[:LEVEL]>]
    pleochroma-worker --headless join --coordinator <host:port> --token <GW1-...> [--enroll-addr <host:port>] [--cert-dir <dir>] ...

    Connects OUT to a coordinator's worker port (`serve`, default port 7880) over mutual
    TLS with a WORKER client certificate, reports this machine's render capability, and
    then serves the coordinator's render requests on that connection -- no inbound port
    is needed here, so this works from behind NAT or a cloud VM. It also serves the
    preview batches the coordinator forwards on this computer's GPU stream, and reports
    its batch credits in the HELLO. Reconnects forever
    with jittered backoff (1 s doubling to 60 s) whenever the connection drops or is
    refused. Needs a build with the `worker` feature.

    <coordinator-host:port>   The coordinator's WORKER port (also as --coordinator).
    --cert-dir <dir>          The worker certificate bundle (ca.pem, client.pem,
                               client.key; default: worker-cert in the working
                               directory). With --token, the claimed bundle is written
                               here first.
    --token <GW1-...>         Claim a WORKER enrollment token (`cert issue-token --role
                               worker` on the coordinator host) before joining. `--token -`
                               reads the token from standard input; a token typed as a value
                               stays in the shell history and shows to other users, so it
                               prints a warning.
    --token-file <path>       Read the token from the first line of this file instead.
    --enroll-addr <host:port> The coordinator's WORKER enrollment listener (default: the
                               coordinator host, one port above the worker port -- 7881).
    --slots <k>               Parallel connections (default 2), each serving one request
                               stream at a time. A second slot keeps a chunk in flight
                               while another one's transfer/decode gap would otherwise
                               idle a fast worker; higher k mainly helps CPU-only
                               machines juggling many small chunks. At most 64.
    --threads <n>             CPU tracer threads one request may use (default: all cores).
                               All slots of this process share one pool of cores, so
                               several requests together never use more than that.
    --only-gpu                GPU only (rejected without the gpu feature). Mutually
                               exclusive with --only-cpu.
    --only-cpu                CPU only, even with a usable GPU adapter.
    --payload-encoding <auto|raw|lz4|zstd[:LEVEL]>
                              How the frames sent to the coordinator are compressed.
                               auto (default): follow the measured speed of each
                               connection (zstd or LZ4 on slow links, raw on fast ones;
                               a loopback coordinator always gets raw). raw, lz4, zstd
                               (level 1) or zstd:LEVEL (1-22) pin one encoding.

    HDR MAPS: a scene lit by an HDR map names it by hash; this worker asks
    the coordinator for a map it lacks (once) and keeps it in a bounded on-disk cache:
    asset-cache next to --cert-dir (worker-cert -> ./asset-cache), or
    $PLEOCHROMA_ASSET_CACHE_DIR; size cap $PLEOCHROMA_ASSET_CACHE_MIB MiB (default
    2048). The folder and size come from the environment first, then from the settings
    file (a build with the window), then from the default; a value that does not parse
    is ignored with a warning in the log. If the cache cannot be opened, the worker
    tells the coordinator it renders no HDR scenes and only gets studio-lit work.
";

/// `pleochroma-worker cert --help`.
pub const USAGE_CERT: &str =
    "pleochroma-worker cert -- manage the private CA used for serve's and join's mutual TLS

USAGE:
    pleochroma-worker --headless cert <init|issue-server|issue-client|issue-token|claim> [args...]

    Manages an in-process private CA for the coordinator's mutual TLS. Client
    certificates carry a role: viewer (pleochroma-cut), worker (`pleochroma-worker
    join`), or, from `issue-token`, monitor or admin (a remote administration device),
    each with its own allowlist (allowlist-viewers.txt, allowlist-workers.txt,
    allowlist-monitors.txt, allowlist-admins.txt).
    There is no CRL or OCSP -- revoking a client is deleting its line from the allowlist
    `issue-client` (or a successful claim) added it to (see `pleochroma-worker serve
    --help`'s --allowlist and --worker-allowlist entries).

COMMANDS:
    init            Generate a new CA keypair and self-signed certificate.
    issue-server    Issue the coordinator's (serve's) own certificate, signed by the CA.
    issue-client    Issue one viewer's or worker's certificate onto a bundle, BY HAND.
    issue-token     Mint a one-time enrollment token from a running `serve`.
    claim           Redeem an enrollment token on the machine being enrolled.

Run `pleochroma-worker --headless cert <command> --help` for that command's own flags.
";

/// `pleochroma-worker cert init --help`.
pub const USAGE_CERT_INIT: &str = "pleochroma-worker cert init -- generate a new CA keypair

USAGE:
    pleochroma-worker --headless cert init --dir <pki-dir>

    Generates a new CA keypair and self-signed certificate in --dir. Refuses to run if
    --dir already has one (regenerating it would invalidate every certificate already
    issued from it).

    --dir <path>      The private CA's directory (ca.pem, ca.key, allowlists).
";

/// `pleochroma-worker cert issue-server --help`.
pub const USAGE_CERT_ISSUE_SERVER: &str =
    "pleochroma-worker cert issue-server -- issue the coordinator's own TLS certificate

USAGE:
    pleochroma-worker --headless cert issue-server --dir <pki-dir> [--host <name> ...] [--ip <addr> ...]
                                                   (at least one --host or --ip)

    Issues the certificate `serve` presents (its --cert/--key) on every listener it
    opens, signed by the CA in --dir. --host/--ip become the certificate's Subject
    Alternative Names and may each be repeated; at least one of either is required --
    TLS ignores Common Name entirely, so a viewer or joining worker connecting by IP
    needs an IP SAN specifically, not just a DNS name.

    --dir <path>      The private CA's directory (ca.pem, ca.key, allowlists).
    --host <name>     A DNS Subject Alternative Name. Repeatable.
    --ip <addr>       An IP Subject Alternative Name. Repeatable.
";

/// `pleochroma-worker cert issue-client --help`.
pub const USAGE_CERT_ISSUE_CLIENT: &str =
    "pleochroma-worker cert issue-client -- issue one viewer's or worker's TLS certificate

USAGE:
    pleochroma-worker --headless cert issue-client --dir <pki-dir> --name <label> --out <bundle-dir> [--role viewer|worker]

    Issues one client certificate, signed by the CA in --dir, and writes a
    self-contained bundle (ca.pem, client.pem, client.key) to --out for copying to that
    machine BY HAND. --name labels the certificate's subject and the allowlist entry
    this also adds immediately. Still here, unchanged, for air-gapped or offline setups
    where nothing can dial out to a running `serve`.

    --dir <path>      The private CA's directory (ca.pem, ca.key, allowlists).
    --name <label>    A human label for the certificate and allowlist entry. A viewer
                       name may not start with \"worker:\", \"monitor:\" or \"admin:\".
    --out <path>      Where to write the certificate bundle.
    --role <role>     viewer (default): a viewer certificate, Common Name <label>, added
                       to allowlist-viewers.txt (or a pre-role allowlist.txt while only
                       that exists). worker: a certificate for `pleochroma-worker join`,
                       Common Name worker:<label>, added to allowlist-workers.txt. A
                       listener checks both the role and its own allowlist.
";

/// `pleochroma-worker cert issue-token --help`.
pub const USAGE_CERT_ISSUE_TOKEN: &str =
    "pleochroma-worker cert issue-token -- mint a one-time enrollment token

USAGE:
    pleochroma-worker --headless cert issue-token --ca <ca.pem> --admin-addr <host:port> --name <label> [--role viewer|worker|monitor|admin]
                                       [--address <ip:port> ...] [--no-qr]

    Asks a RUNNING `serve` process's enrollment listener to mint a one-time, 180-second
    enrollment token for a viewer (or, with --role worker, a joining worker; with --role
    monitor or admin, a remote administration device) named --name, and prints it for
    the operator to read or send to whoever is enrolling. It also prints a
    `pleochroma://pair` link carrying the code and, unless --no-qr, a QR code of the link
    that the Pleochroma app on a phone or another computer can scan. The code, link and QR
    code go to the terminal only, never to a log.
    Connects using --ca (the operator's own already-possessed CA file -- ordinary TLS
    verification, no bootstrap problem on this side) to --admin-addr, which the running
    `serve` process logged at startup (see `pleochroma-worker serve --help`'s
    --enroll-bind and --worker-enroll-bind entries) and only honors from a loopback
    connection, regardless of --admin-addr. Mints the certificate bundle immediately but
    holds it in that `serve` process's memory only -- nothing is written to disk, and
    nothing is added to either allowlist, until the token is claimed (`pleochroma-worker
    cert claim --help`, or `pleochroma-worker join --help`'s --token for a worker).

    A loopback connection alone does not authorise issuing: the request also presents the
    operator secret in `issue.secret`, which `serve` creates in the PKI directory (the
    directory holding --ca) on its first start, readable only by its owner. This command
    reads that file, so run it as the user who can read the PKI directory, on the
    coordinator host. A `serve` that predates the operator secret must be updated first.

    --ca <path>           The CA certificate to verify the enrollment listener against --
                           ordinary verification, not pinned, since the operator already
                           has this file. `issue.secret` is read from the same directory.
    --admin-addr <addr>   The running coordinator's enrollment listener address: the
                           viewer one (default port 7879) for --role viewer, the worker
                           one (default port 7881) for --role worker.
    --name <label>        A human label for the certificate and allowlist entry.
    --role <role>         viewer (default), worker, monitor or admin. A worker token is
                           claimed with `pleochroma-worker join --token ...` and yields a
                           worker certificate (Common Name worker:<label>,
                           allowlist-workers.txt). A monitor (look only) or admin (look
                           and change) code goes to the viewer enrollment listener, is
                           claimed by the Pleochroma app, and yields a certificate named
                           monitor:<label> or admin:<label> (allowlist-monitors.txt,
                           allowlist-admins.txt). It works only while the coordinator
                           runs with `serve --allow-remote-admin`; otherwise the
                           coordinator refuses and this command says so.
                           A listener refuses a token request for the other role.
    --address <ip:port>   An address of the coordinator to put in the pairing link, for
                           the device that scans it. Repeat it for up to 3 addresses.
                           Without it the link carries this machine's LAN addresses on
                           the coordinator port: the one the --config settings give for
                           that enrollment port, else the enrollment port minus one
                           (7879 -> 7878, 7881 -> 7880). A coordinator started with
                           its own --enroll-bind and no --config needs --address.
    --no-qr               Print the code and the link only, without the QR code.
    --config <file>       (A global flag, see `pleochroma-worker --help`.) The
                           coordinator's settings file. Only with it does the link carry
                           the coordinator's name from the settings and its real ports;
                           without it the name is this computer's name and the ports
                           are the defaults above.
";

/// `pleochroma-worker cert claim --help`.
pub const USAGE_CERT_CLAIM: &str = "pleochroma-worker cert claim -- redeem an enrollment token

USAGE:
    pleochroma-worker --headless cert claim (--token <token> | --token - | --token-file <path>) --addr <host:port> --out <bundle-dir>

    Redeems a token from `cert issue-token`, on the machine being enrolled: connects to
    --addr (the coordinator's enrollment listener), verifies it presents a certificate
    chain rooted at the CA fingerprint the token itself carries -- BEFORE sending the
    token's secret, so an attacker who isn't the real coordinator can't collect a valid
    client certificate by impersonating it -- and on success writes the same three-file
    bundle (ca.pem, client.pem, client.key) to --out that `cert issue-client` would have:
    a viewer bundle for pleochroma-cut's certificate folder, or a worker bundle for
    `join --cert-dir` (`join --token` claims a worker token itself). Only works once per
    token: a second claim with the same token fails, whether or not the first one
    succeeded.

    --token <token>   The token text printed by `cert issue-token`. `--token -` reads it
                       from standard input; a token typed as a value stays in the shell
                       history and shows to other users, so it prints a warning.
    --token-file <path>  Read the token from the first line of this file instead.
    --addr <addr>     The coordinator's enrollment listener for the token's role: the
                       viewer one (default port 7879) or the worker one (default port
                       7881).
    --out <path>      Where to write the claimed certificate bundle (viewer or worker).
";
