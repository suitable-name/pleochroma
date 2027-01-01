//! `serve` flags written back as command-line words, and the flags that take one set of `serve`
//! arguments to another. The Tools page prints a command with them.

use super::{
    args::{ComputeMode, Library, ServeArgs},
    serve_flags::ServeFlag,
    transport::{Start, Transport},
};

impl ServeFlag {
    /// The words this flag is written with on a command line (the flag, then its value).
    #[must_use]
    pub fn words(&self) -> Vec<String> {
        let pair = |flag: &str, value: String| vec![flag.to_owned(), value];
        let path =
            |flag: &str, path: &std::path::Path| pair(flag, path.to_string_lossy().into_owned());
        let bare = |flag: &str| vec![flag.to_owned()];
        match self {
            Self::Bind(bind) => pair("--bind", bind.clone()),
            Self::Threads(n) => pair("--threads", n.to_string()),
            Self::AllowRemote => bare("--allow-remote"),
            Self::AllowRemoteAdmin => bare("--allow-remote-admin"),
            Self::Ca(p) => path("--ca", p),
            Self::Cert(p) => path("--cert", p),
            Self::Key(p) => path("--key", p),
            Self::Allowlist(p) => path("--allowlist", p),
            Self::TrustAnyClientCert => bare("--trust-any-client-cert"),
            Self::InsecureNoTls => bare("--insecure-no-tls"),
            Self::EnrollBind(bind) => pair("--enroll-bind", bind.clone()),
            Self::NoEnroll => bare("--no-enroll"),
            Self::WorkerBind(bind) => pair("--worker-bind", bind.clone()),
            Self::WorkerEnrollBind(bind) => pair("--worker-enroll-bind", bind.clone()),
            Self::NoWorkers => bare("--no-workers"),
            Self::WorkerAllowlist(p) => path("--worker-allowlist", p),
            Self::Db(p) => path("--db", p),
            Self::NoLibrary => bare("--no-library"),
            Self::MaxConnections(n) => pair("--max-connections", n.to_string()),
            Self::MaxPreauthPerIp(n) => pair("--max-preauth-per-ip", n.to_string()),
            Self::InteractiveWorkers(n) => pair(
                "--interactive-workers",
                if *n == super::ALL_INTERACTIVE_WORKERS {
                    "all".to_owned()
                } else {
                    n.to_string()
                },
            ),
            Self::PinInteractiveWorker(label) => pair("--pin-interactive-worker", label.clone()),
            Self::MaxJobMemoryMib(n) => pair("--max-job-memory-mib", n.to_string()),
            Self::WholeImageSecs(secs) => pair("--whole-image-secs", secs.to_string()),
            Self::WholeImagePixelSamples(n) => pair("--whole-image-pixel-samples", n.to_string()),
            Self::JobsPerViewer(n) => pair("--jobs-per-viewer", n.to_string()),
            Self::PayloadEncoding(choice) => pair("--payload-encoding", choice.to_string()),
            Self::Render | Self::Compute(ComputeMode::Hybrid) => bare("--render"),
            Self::Compute(ComputeMode::OnlyGpu) => bare("--only-gpu"),
            Self::Compute(ComputeMode::OnlyCpu) => bare("--only-cpu"),
        }
    }
}

/// The constructor of a flag that carries one path.
type PathFlag = fn(std::path::PathBuf) -> ServeFlag;

/// The flags that lay `base` over to `target`, in the order a person reads them.
///
/// A flag can only set or turn something off, so what it cannot say is left out: the caller checks the result
/// with [`super::serve_args_over`]. `always_bind` names `--bind` even when it is the base's.
#[must_use]
pub fn flags_to_reach(base: &ServeArgs, target: &ServeArgs, always_bind: bool) -> Vec<ServeFlag> {
    let mut flags = Vec::new();
    if always_bind || target.bind != base.bind {
        flags.push(ServeFlag::Bind(target.bind.clone()));
    }
    transport_flags(base, target, &mut flags);
    let paths: [(_, _, PathFlag); 4] = [
        (&base.ca, &target.ca, ServeFlag::Ca),
        (&base.cert, &target.cert, ServeFlag::Cert),
        (&base.key, &target.key, ServeFlag::Key),
        (&base.allowlist, &target.allowlist, ServeFlag::Allowlist),
    ];
    for (was, now, flag) in paths {
        if let Some(path) = now.as_ref().filter(|_| was != now) {
            flags.push(flag(path.clone()));
        }
    }
    match &target.library {
        Library::Db(path) if target.library != base.library => {
            flags.push(ServeFlag::Db(path.clone()));
        }
        Library::None if target.library != base.library => flags.push(ServeFlag::NoLibrary),
        _ => {}
    }
    if target.allow_remote && !base.allow_remote {
        flags.push(ServeFlag::AllowRemote);
    }
    if target.allow_remote_admin && !base.allow_remote_admin {
        flags.push(ServeFlag::AllowRemoteAdmin);
    }
    if target.render && (!base.render || target.compute_mode != base.compute_mode) {
        flags.push(if target.compute_mode == ComputeMode::Hybrid {
            ServeFlag::Render
        } else {
            ServeFlag::Compute(target.compute_mode)
        });
    }
    tuning_flags(base, target, &mut flags);
    flags
}

/// The flags for the transport, the pairing listeners and the worker port.
fn transport_flags(base: &ServeArgs, target: &ServeArgs, flags: &mut Vec<ServeFlag>) {
    let (Transport::Tls(was), Transport::Tls(now)) = (&base.transport, &target.transport) else {
        if target.insecure_no_tls() && !base.insecure_no_tls() {
            flags.push(ServeFlag::InsecureNoTls);
        }
        return;
    };
    if now.trust_any_client_cert && !was.trust_any_client_cert {
        flags.push(ServeFlag::TrustAnyClientCert);
    }
    if now.pairing.start == Start::Off && was.pairing.start == Start::On {
        flags.push(ServeFlag::NoEnroll);
    }
    if let Some(bind) = now
        .pairing
        .bind
        .as_ref()
        .filter(|_| was.pairing.bind != now.pairing.bind)
    {
        flags.push(ServeFlag::EnrollBind(bind.clone()));
    }
    if now.workers.start == Start::Off && was.workers.start == Start::On {
        flags.push(ServeFlag::NoWorkers);
    }
    if let Some(bind) = now
        .workers
        .bind
        .as_ref()
        .filter(|_| was.workers.bind != now.workers.bind)
    {
        flags.push(ServeFlag::WorkerBind(bind.clone()));
    }
    if let Some(bind) = now
        .workers
        .enroll_bind
        .as_ref()
        .filter(|_| was.workers.enroll_bind != now.workers.enroll_bind)
    {
        flags.push(ServeFlag::WorkerEnrollBind(bind.clone()));
    }
    if let Some(path) = now
        .workers
        .allowlist
        .as_ref()
        .filter(|_| was.workers.allowlist != now.workers.allowlist)
    {
        flags.push(ServeFlag::WorkerAllowlist(path.clone()));
    }
}

/// The flags for the numeric limits and the encoding.
fn tuning_flags(base: &ServeArgs, target: &ServeArgs, flags: &mut Vec<ServeFlag>) {
    if target.threads != base.threads {
        flags.push(ServeFlag::Threads(target.threads));
    }
    if target.max_connections != base.max_connections {
        flags.push(ServeFlag::MaxConnections(target.max_connections));
    }
    if target.max_preauth_per_ip != base.max_preauth_per_ip {
        flags.push(ServeFlag::MaxPreauthPerIp(target.max_preauth_per_ip));
    }
    if target.interactive_workers != base.interactive_workers {
        flags.push(ServeFlag::InteractiveWorkers(target.interactive_workers));
    }
    if let Some(label) = target
        .pin_interactive_worker
        .as_ref()
        .filter(|_| base.pin_interactive_worker != target.pin_interactive_worker)
    {
        flags.push(ServeFlag::PinInteractiveWorker(label.clone()));
    }
    if target.max_job_memory_mib != base.max_job_memory_mib {
        flags.push(ServeFlag::MaxJobMemoryMib(target.max_job_memory_mib));
    }
    if target.whole_image_secs.to_bits() != base.whole_image_secs.to_bits() {
        flags.push(ServeFlag::WholeImageSecs(target.whole_image_secs));
    }
    if target.whole_image_pixel_samples != base.whole_image_pixel_samples {
        flags.push(ServeFlag::WholeImagePixelSamples(
            target.whole_image_pixel_samples,
        ));
    }
    if target.jobs_per_viewer != base.jobs_per_viewer {
        flags.push(ServeFlag::JobsPerViewer(target.jobs_per_viewer));
    }
    if target.payload_encoding != base.payload_encoding {
        flags.push(ServeFlag::PayloadEncoding(target.payload_encoding));
    }
}
