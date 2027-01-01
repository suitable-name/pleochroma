//! The `serve` flags as values: [`parse_serve_flags`] reads a command line into the list of
//! flags that were given, and [`serve_args_over`] lays them over a base [`ServeArgs`] -- the
//! command-line defaults, or the arguments a settings file means (`serve --config <file>`). A
//! flag that was given wins; a flag that was not given leaves the base as it is.
//!
//! Plain TCP (`--insecure-no-tls`) is absorbing: it drops the flags that need TLS (trusting any
//! client certificate, the pairing and worker addresses and switches), in either order on the
//! line.

use super::{
    args::{ComputeMode, Library, ServeArgs},
    flags::reject_unknown,
    parse::{arg_at, parse_payload_choice, parse_u32, resolve_compute_mode},
    transport::{Start, TlsServing, Transport},
};
use pleochroma_net::messages::adaptive::PayloadChoice;
use std::path::PathBuf;

/// One `serve` flag, with its value, as it stood on the command line.
#[derive(Debug, Clone, PartialEq)]
pub enum ServeFlag {
    /// `--bind <ip:port>`
    Bind(String),
    /// `--threads <n>`
    Threads(usize),
    /// `--allow-remote`
    AllowRemote,
    /// `--allow-remote-admin`
    AllowRemoteAdmin,
    /// `--ca <path>`
    Ca(PathBuf),
    /// `--cert <path>`
    Cert(PathBuf),
    /// `--key <path>`
    Key(PathBuf),
    /// `--allowlist <path>`
    Allowlist(PathBuf),
    /// `--trust-any-client-cert`
    TrustAnyClientCert,
    /// `--insecure-no-tls`
    InsecureNoTls,
    /// `--enroll-bind <ip:port>`
    EnrollBind(String),
    /// `--no-enroll`
    NoEnroll,
    /// `--worker-bind <ip:port>`
    WorkerBind(String),
    /// `--worker-enroll-bind <ip:port>`
    WorkerEnrollBind(String),
    /// `--no-workers`
    NoWorkers,
    /// `--worker-allowlist <path>`
    WorkerAllowlist(PathBuf),
    /// `--db <path>`
    Db(PathBuf),
    /// `--no-library`
    NoLibrary,
    /// `--max-connections <n>`
    MaxConnections(usize),
    /// `--max-preauth-per-ip <n>`
    MaxPreauthPerIp(usize),
    /// `--interactive-workers <n|all>`
    InteractiveWorkers(u32),
    /// `--pin-interactive-worker <label>`
    PinInteractiveWorker(String),
    /// `--max-job-memory-mib <n>`
    MaxJobMemoryMib(u32),
    /// `--whole-image-secs <secs>`
    WholeImageSecs(f64),
    /// `--whole-image-pixel-samples <n>`
    WholeImagePixelSamples(u64),
    /// `--jobs-per-viewer <n>`
    JobsPerViewer(u32),
    /// `--payload-encoding <choice>`
    PayloadEncoding(PayloadChoice),
    /// `--render`
    Render,
    /// `--only-gpu` or `--only-cpu` (either implies `--render`)
    Compute(ComputeMode),
}

/// `serve`'s defaults: everything off, `--bind` [`super::DEFAULT_BIND`], 64 connections.
pub(super) fn default_serve_args() -> ServeArgs {
    ServeArgs {
        bind: super::DEFAULT_BIND.to_string(),
        threads: 0,
        allow_remote: false,
        ca: None,
        cert: None,
        key: None,
        allowlist: None,
        transport: Transport::default(),
        compute_mode: ComputeMode::default(),
        render: false,
        library: Library::Default,
        max_connections: super::DEFAULT_MAX_CONNECTIONS,
        max_preauth_per_ip: super::DEFAULT_MAX_PREAUTH_PER_IP,
        interactive_workers: super::ALL_INTERACTIVE_WORKERS,
        pin_interactive_worker: None,
        max_job_memory_mib: super::DEFAULT_MAX_JOB_MEMORY_MIB,
        whole_image_secs: super::DEFAULT_WHOLE_IMAGE_SECS,
        whole_image_pixel_samples: super::DEFAULT_WHOLE_IMAGE_PIXEL_SAMPLES,
        jobs_per_viewer: super::DEFAULT_JOBS_PER_VIEWER,
        payload_encoding: PayloadChoice::Auto,
        allow_remote_admin: false,
        asset_cache_dir: None,
    }
}

/// The `serve` flags on `args` (the words after `serve`), in the order given.
///
/// # Errors
///
/// A message in plain words for an unknown flag, a missing or malformed value, `--db` together
/// with `--no-library`, or `--only-gpu` together with `--only-cpu`.
pub fn parse_serve_flags(args: &[String]) -> Result<Vec<ServeFlag>, String> {
    reject_unknown("serve", args)?;
    let mut flags = Vec::new();
    let mut i = 0;
    while i < args.len() {
        flags.push(parse_one(args, &mut i)?);
        i += 1;
    }
    if flags.iter().any(|f| matches!(f, ServeFlag::Db(_))) && flags.contains(&ServeFlag::NoLibrary)
    {
        return Err(
            "--no-library and --db cannot be combined: one serves no library, the other names it \
             (see --help)"
                .to_string(),
        );
    }
    let mut modes = flags.iter().filter_map(|f| match f {
        ServeFlag::Compute(mode) => Some(*mode),
        _ => None,
    });
    if let Some(first) = modes.next()
        && modes.any(|mode| mode != first)
    {
        return Err(
            "--only-gpu and --only-cpu are mutually exclusive -- pass at most one (see --help)"
                .to_string(),
        );
    }
    Ok(flags)
}

/// The flag at `args[*i]`, with its value; `*i` ends on the last word it used.
fn parse_one(args: &[String], i: &mut usize) -> Result<ServeFlag, String> {
    let flag = args[*i].as_str();
    let mut value = || -> Result<String, String> {
        *i += 1;
        arg_at(args, *i, flag).map(str::to_string)
    };
    let positive = |raw: String, what: &str| -> Result<u32, String> {
        let n = parse_u32(flag, &raw)?;
        if n == 0 {
            return Err(format!("{flag} must be positive ({what})"));
        }
        Ok(n)
    };
    Ok(match flag {
        "--bind" => ServeFlag::Bind(value()?),
        "--threads" => ServeFlag::Threads(parse_u32(flag, &value()?)? as usize),
        "--allow-remote" => ServeFlag::AllowRemote,
        "--allow-remote-admin" => ServeFlag::AllowRemoteAdmin,
        "--ca" => ServeFlag::Ca(PathBuf::from(value()?)),
        "--cert" => ServeFlag::Cert(PathBuf::from(value()?)),
        "--key" => ServeFlag::Key(PathBuf::from(value()?)),
        "--allowlist" => ServeFlag::Allowlist(PathBuf::from(value()?)),
        "--trust-any-client-cert" => ServeFlag::TrustAnyClientCert,
        "--insecure-no-tls" => ServeFlag::InsecureNoTls,
        "--enroll-bind" => ServeFlag::EnrollBind(value()?),
        "--no-enroll" => ServeFlag::NoEnroll,
        "--worker-bind" => ServeFlag::WorkerBind(value()?),
        "--worker-enroll-bind" => ServeFlag::WorkerEnrollBind(value()?),
        "--no-workers" => ServeFlag::NoWorkers,
        "--worker-allowlist" => ServeFlag::WorkerAllowlist(PathBuf::from(value()?)),
        "--db" => ServeFlag::Db(PathBuf::from(value()?)),
        "--no-library" => ServeFlag::NoLibrary,
        "--max-connections" => ServeFlag::MaxConnections(positive(
            value()?,
            "0 would accept no connections at all",
        )? as usize),
        "--max-preauth-per-ip" => ServeFlag::MaxPreauthPerIp(positive(
            value()?,
            "0 would refuse every connection",
        )? as usize),
        "--interactive-workers" => {
            ServeFlag::InteractiveWorkers(parse_interactive_workers(&value()?)?)
        }
        "--pin-interactive-worker" => {
            ServeFlag::PinInteractiveWorker(parse_worker_label(&value()?)?)
        }
        "--max-job-memory-mib" => ServeFlag::MaxJobMemoryMib(parse_u32(flag, &value()?)?),
        "--whole-image-secs" => ServeFlag::WholeImageSecs(parse_whole_image_secs(&value()?)?),
        "--whole-image-pixel-samples" => {
            let raw = value()?;
            ServeFlag::WholeImagePixelSamples(
                raw.parse::<u64>()
                    .map_err(|_| format!("{flag} expects a non-negative integer, got {raw:?}"))?,
            )
        }
        "--payload-encoding" => ServeFlag::PayloadEncoding(parse_payload_choice(&value()?)?),
        "--jobs-per-viewer" => {
            ServeFlag::JobsPerViewer(positive(value()?, "0 would run no whole-image job at all")?)
        }
        "--render" => ServeFlag::Render,
        "--only-gpu" => ServeFlag::Compute(ComputeMode::OnlyGpu),
        "--only-cpu" => ServeFlag::Compute(ComputeMode::OnlyCpu),
        other => return Err(format!("unknown flag {other:?} for \"serve\" (see --help)")),
    })
}

/// `--interactive-workers`'s value: `all` ([`super::ALL_INTERACTIVE_WORKERS`]) or a count.
fn parse_interactive_workers(raw: &str) -> Result<u32, String> {
    if raw == "all" {
        return Ok(super::ALL_INTERACTIVE_WORKERS);
    }
    raw.parse::<u32>().map_err(|_| {
        format!("--interactive-workers expects \"all\" or a non-negative integer, got {raw:?}")
    })
}

/// `--whole-image-secs`'s value: a finite, non-negative number of seconds. `0` is never
/// satisfied, so with `--whole-image-pixel-samples 0` as well no request is rendered whole.
fn parse_whole_image_secs(raw: &str) -> Result<f64, String> {
    match raw.parse::<f64>() {
        Ok(secs) if secs.is_finite() && secs >= 0.0 => Ok(secs),
        _ => Err(format!(
            "--whole-image-secs expects a non-negative number of seconds, got {raw:?}"
        )),
    }
}

/// `--pin-interactive-worker`'s value: a worker certificate label, given bare (`gpu-box`)
/// or as the certificate's full Common Name (`worker:gpu-box`).
fn parse_worker_label(value: &str) -> Result<String, String> {
    let label = value
        .strip_prefix(crate::pki::WORKER_CN_PREFIX)
        .unwrap_or(value);
    if label.is_empty() {
        return Err(
            "--pin-interactive-worker needs a worker certificate label (the --name the worker \
             certificate was issued with)"
                .to_string(),
        );
    }
    Ok(label.to_string())
}

impl ServeFlag {
    /// Sets what this flag says on `out`.
    fn apply(self, out: &mut ServeArgs) {
        match self {
            Self::Bind(bind) => out.bind = bind,
            Self::Threads(threads) => out.threads = threads,
            Self::AllowRemote => out.allow_remote = true,
            Self::AllowRemoteAdmin => out.allow_remote_admin = true,
            Self::Ca(path) => out.ca = Some(path),
            Self::Cert(path) => out.cert = Some(path),
            Self::Key(path) => out.key = Some(path),
            Self::Allowlist(path) => out.allowlist = Some(path),
            Self::InsecureNoTls => out.transport = Transport::InsecureNoTls,
            Self::TrustAnyClientCert => {
                with_tls(out, |tls| tls.trust_any_client_cert = true);
            }
            Self::EnrollBind(bind) => with_tls(out, |tls| tls.pairing.bind = Some(bind)),
            Self::NoEnroll => with_tls(out, |tls| tls.pairing.start = Start::Off),
            Self::WorkerBind(bind) => with_tls(out, |tls| tls.workers.bind = Some(bind)),
            Self::WorkerEnrollBind(bind) => {
                with_tls(out, |tls| tls.workers.enroll_bind = Some(bind));
            }
            Self::NoWorkers => with_tls(out, |tls| tls.workers.start = Start::Off),
            Self::WorkerAllowlist(path) => {
                with_tls(out, |tls| tls.workers.allowlist = Some(path));
            }
            Self::Db(path) => out.library = Library::Db(path),
            Self::NoLibrary => out.library = Library::None,
            Self::MaxConnections(n) => out.max_connections = n,
            Self::MaxPreauthPerIp(n) => out.max_preauth_per_ip = n,
            Self::InteractiveWorkers(n) => out.interactive_workers = n,
            Self::PinInteractiveWorker(label) => out.pin_interactive_worker = Some(label),
            Self::MaxJobMemoryMib(n) => out.max_job_memory_mib = n,
            Self::WholeImageSecs(secs) => out.whole_image_secs = secs,
            Self::WholeImagePixelSamples(n) => out.whole_image_pixel_samples = n,
            Self::JobsPerViewer(n) => out.jobs_per_viewer = n,
            Self::PayloadEncoding(choice) => out.payload_encoding = choice,
            // The render flags are settled together in `serve_args_over`.
            Self::Render | Self::Compute(_) => {}
        }
    }
}

/// Runs `change` on the TLS side of `out`; plain TCP has none, so the flag is dropped.
fn with_tls(out: &mut ServeArgs, change: impl FnOnce(&mut TlsServing)) {
    if let Transport::Tls(tls) = &mut out.transport {
        change(tls);
    }
}

/// `base` with `flags` laid over it.
///
/// `--render`, `--only-gpu` and `--only-cpu` switch the coordinator's own lane on; `--only-gpu`
/// and `--only-cpu` also choose its engine. Without any of them the base keeps its lane.
///
/// # Errors
///
/// When the lane is asked for on a build without the `worker` feature, or `--only-gpu` on a
/// build without the `gpu` feature.
pub fn serve_args_over(base: ServeArgs, flags: &[ServeFlag]) -> Result<ServeArgs, String> {
    let mut out = base;
    for flag in flags {
        flag.clone().apply(&mut out);
    }
    let asks_for_lane = flags
        .iter()
        .any(|f| matches!(f, ServeFlag::Render | ServeFlag::Compute(_)));
    if asks_for_lane {
        out.render = true;
        if let Some(mode) = flags.iter().find_map(|f| match f {
            ServeFlag::Compute(mode) => Some(*mode),
            _ => None,
        }) {
            out.compute_mode = mode;
        }
    }
    if out.render && !cfg!(feature = "worker") {
        if asks_for_lane {
            return Err(
                "--render (and --only-gpu/--only-cpu, which imply it) needs a binary built with \
                 the `worker` feature -- this build serves the design library only (see --help)"
                    .to_string(),
            );
        }
        // A settings file that renders, read by a build that cannot: serve the library only.
        out.render = false;
    }
    out.compute_mode = resolve_compute_mode(Some(out.compute_mode))?;
    Ok(out)
}
