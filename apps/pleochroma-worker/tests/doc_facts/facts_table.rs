//! The rows of the facts table (see `facts.rs`): every default, port, limit, file name,
//! environment variable and version the docs and packaging files state, with the constant of the
//! code that holds it.
//!
//! A doc leaf that makes a literal of the code a named constant adds its row here.

use super::facts::{Fact, row, val};
use pleochroma_net::{messages::PROTOCOL_VERSION, pairing::MAX_ADDRS};
use pleochroma_worker::{
    cli::{
        DEFAULT_BIND, DEFAULT_JOBS_PER_VIEWER, DEFAULT_JOIN_CERT_DIR, DEFAULT_JOIN_SLOTS,
        DEFAULT_MAX_CONNECTIONS, DEFAULT_MAX_JOB_MEMORY_MIB, DEFAULT_MAX_PREAUTH_PER_IP,
        DEFAULT_WHOLE_IMAGE_PIXEL_SAMPLES, DEFAULT_WHOLE_IMAGE_SECS, MAX_JOIN_SLOTS,
        WORKER_PORT_OFFSET,
    },
    pki::{
        CA_CERT_FILE, CA_KEY_FILE, CLIENT_CERT_FILE, CLIENT_KEY_FILE, SERVER_CERT_FILE,
        SERVER_KEY_FILE,
    },
    radv_workaround,
};
use std::net::SocketAddr;

const README: &str = "README.md";
const PROTOCOL: &str = "docs/protocol.md";

/// The four ports of a coordinator: viewers, viewer enrollment, workers, worker enrollment. The
/// enrollment listener sits one port above its listener (no constant names that yet).
fn ports() -> [u16; 4] {
    let bind: SocketAddr = DEFAULT_BIND.parse().expect("DEFAULT_BIND is an address");
    let viewer = bind.port();
    let worker = viewer + WORKER_PORT_OFFSET;
    [viewer, viewer + 1, worker, worker + 1]
}

/// Every row. The rows that need the `worker` feature are left out of a build without it.
pub fn rows() -> Vec<Fact> {
    let mut rows = readme_rows();
    rows.extend(packaging_rows());
    #[cfg(feature = "worker")]
    rows.extend(worker_rows());
    rows
}

fn readme_rows() -> Vec<Fact> {
    let mut rows = readme_default_rows();
    rows.extend(readme_port_rows());
    rows.extend(readme_name_rows());
    rows
}

fn readme_default_rows() -> Vec<Fact> {
    vec![
        row(README, "Wire protocol **{}**", vec![val(&PROTOCOL_VERSION)]),
        row(
            "docs/security.md",
            "trust model (protocol {})",
            vec![val(&PROTOCOL_VERSION)],
        ),
        row(
            "docs/security.md",
            "This page describes wire protocol **{}**. Every app",
            vec![val(&PROTOCOL_VERSION)],
        ),
        row(
            README,
            "| `--bind <ip:port>` | `{}` | Listen address, an IP address and a port",
            vec![val(&DEFAULT_BIND)],
        ),
        row(
            README,
            "| `--max-connections <n>` | {} | Authenticated",
            vec![val(&DEFAULT_MAX_CONNECTIONS)],
        ),
        row(
            README,
            "| `--max-preauth-per-ip <n>` | {} | Most viewer-port",
            vec![val(&DEFAULT_MAX_PREAUTH_PER_IP)],
        ),
        row(
            README,
            "| `--max-job-memory-mib <n>` | {} | Cap on the buffers",
            vec![val(&DEFAULT_MAX_JOB_MEMORY_MIB)],
        ),
        row(
            README,
            "| `--whole-image-secs <secs>` | {} | A `Batch` request",
            vec![val(&DEFAULT_WHOLE_IMAGE_SECS)],
        ),
        row(
            PROTOCOL,
            "(`--whole-image-secs`, default {} s)",
            vec![val(&DEFAULT_WHOLE_IMAGE_SECS)],
        ),
        row(
            README,
            "| `--whole-image-pixel-samples <n>` | {} | The same decision",
            vec![val(&DEFAULT_WHOLE_IMAGE_PIXEL_SAMPLES)],
        ),
        row(
            PROTOCOL,
            "`--whole-image-pixel-samples` (default {})",
            vec![val(&DEFAULT_WHOLE_IMAGE_PIXEL_SAMPLES)],
        ),
        row(
            README,
            "| `--jobs-per-viewer <n>` | {} | Most whole-image jobs",
            vec![val(&DEFAULT_JOBS_PER_VIEWER)],
        ),
        row(
            PROTOCOL,
            "`--jobs-per-viewer` of them at once (default {})",
            vec![val(&DEFAULT_JOBS_PER_VIEWER)],
        ),
        row(
            PROTOCOL,
            "# pleochroma-worker — protocol reference (protocol {})",
            vec![val(&PROTOCOL_VERSION)],
        ),
        // A Ray-Traced request carries the zones of its material too.
        row(
            PROTOCOL,
            "a Ray-Traced request of a zoned material is preceded by its color zones too",
            vec![],
        ),
        row(
            README,
            "One coordinator window runs per data folder: the first start locks the file `{}` in that folder",
            vec![val(&pleochroma_worker::platform::instance::LOCK_FILE)],
        ),
    ]
}

fn readme_port_rows() -> Vec<Fact> {
    let [viewer, viewer_enroll, worker, worker_enroll] = ports().map(|port| val(&port));
    vec![
        row(
            README,
            "| `--slots <k>` | {} | Parallel connections, one request stream each (at most {})",
            vec![val(&DEFAULT_JOIN_SLOTS), val(&MAX_JOIN_SLOTS)],
        ),
        row(
            README,
            "| `--cert-dir <dir>` | `{}` | `{}`, `{}`, `{}` of a worker certificate",
            vec![
                val(&DEFAULT_JOIN_CERT_DIR),
                val(&CA_CERT_FILE),
                val(&CLIENT_CERT_FILE),
                val(&CLIENT_KEY_FILE),
            ],
        ),
        row(
            README,
            "viewers on `--bind` ({}) plus the viewer enrollment listener ({}); joining workers on the worker port ({}) plus the worker enrollment listener ({})",
            vec![
                viewer.clone(),
                viewer_enroll.clone(),
                worker.clone(),
                worker_enroll.clone(),
            ],
        ),
        row(
            README,
            "It opens the viewer port {}, the viewer enrollment listener {}, the worker port {} and the worker enrollment listener {}",
            vec![
                viewer.clone(),
                viewer_enroll,
                worker.clone(),
                worker_enroll.clone(),
            ],
        ),
        row(
            README,
            "| `--worker-bind <ip:port>` | `--bind`'s address, two ports up ({}) |",
            vec![worker.clone()],
        ),
        row(
            README,
            "| `--worker-enroll-bind <ip:port>` | the worker port's address, one port up ({}) |",
            vec![worker_enroll.clone()],
        ),
        row(
            README,
            "| `--enroll-addr <host:port>` | coordinator host, worker port + 1 ({}) |",
            vec![worker_enroll],
        ),
        row(
            README,
            "Viewers dial {}, `join` dials {};",
            vec![viewer, worker.clone()],
        ),
        row(
            README,
            "`join <coordinator-host>:{} --cert-dir",
            vec![worker],
        ),
    ]
}

fn readme_name_rows() -> Vec<Fact> {
    vec![
        row(
            README,
            "<pki-dir>/ {} CA certificate (public) {} CA private key (sensitive",
            vec![val(&CA_CERT_FILE), val(&CA_KEY_FILE)],
        ),
        row(
            README,
            "Administrators) {} the coordinator's own certificate (public) {} the coordinator's own private key (sensitive)",
            vec![val(&SERVER_CERT_FILE), val(&SERVER_KEY_FILE)],
        ),
        row(
            README,
            "compiles the shaders once. `{} off` (any command) or `{}=off` starts without it",
            vec![val(&radv_workaround::FLAG), val(&radv_workaround::ENV)],
        ),
        row(
            README,
            "`--no-update-check` (accepted with every command) or the environment variable `{}` (any value)",
            vec![val(&pleochroma_update::NO_UPDATE_CHECK_ENV)],
        ),
        row(
            README,
            "Pairing makes a one-time code, {} seconds, shown as",
            vec![val(&pleochroma_worker::enroll::TOKEN_TTL_SECS)],
        ),
        row(
            README,
            "for a one-time, **{}-second** enrollment token",
            vec![val(&pleochroma_worker::enroll::TOKEN_TTL_SECS)],
        ),
        row(
            README,
            "(valid {} seconds, single use)",
            vec![val(&pleochroma_worker::enroll::TOKEN_TTL_SECS)],
        ),
        row(
            README,
            "`--address <ip:port>` (up to {})",
            vec![val(&MAX_ADDRS)],
        ),
    ]
}

/// Rows that read a constant of the render half of the crate.
#[cfg(feature = "worker")]
fn worker_rows() -> Vec<Fact> {
    let mut rows = worker_limit_rows();
    rows.extend(worker_resource_rows());
    rows.extend(job_memory_rows());
    rows
}

/// Rows for the sample, bounce, plane, asset and refractive-index limits of the render half.
#[cfg(feature = "worker")]
fn worker_limit_rows() -> Vec<Fact> {
    use super::facts::thousands;
    use pleochroma_net::messages::MAX_ASSET_LEN;
    use pleochroma_worker::{
        render_cmd::MAX_CLI_SAMPLES,
        validate::{
            MAX_BOUNCES, MAX_PLANES, MAX_PLAUSIBLE_RI, MAX_SAMPLES_PER_REQUEST, MIN_PLAUSIBLE_RI,
        },
    };
    let mib = 1024 * 1024;
    vec![
        row(
            README,
            "| Max samples per `render` invocation | {} |",
            vec![thousands(u64::from(MAX_CLI_SAMPLES))],
        ),
        row(
            README,
            "Capped at {} (a fat-finger guard",
            vec![thousands(u64::from(MAX_CLI_SAMPLES))],
        ),
        row(
            README,
            "| Max samples per `serve` request | {} |",
            vec![thousands(u64::from(MAX_SAMPLES_PER_REQUEST))],
        ),
        row(README, "| Max bounces | {} |", vec![val(&MAX_BOUNCES)]),
        row(
            README,
            "| Max facet planes per scene | {} |",
            vec![val(&MAX_PLANES)],
        ),
        row(
            README,
            "| HDR map file size | {} MiB (the protocol's asset limit)",
            vec![val(&(u64::from(MAX_ASSET_LEN) / mib))],
        ),
        row(
            README,
            "| Plausible refractive index | {} \u{2013} {}, checked",
            vec![
                format!("{MIN_PLAUSIBLE_RI:.1}"),
                format!("{MAX_PLAUSIBLE_RI:.1}"),
            ],
        ),
    ]
}

/// A charge in MiB rounded to the nearest hundred, as the README writes the 8K figure ("about
/// 3800 MiB").
#[cfg(feature = "worker")]
const fn eight_k_one_lane_mib(bytes: u64) -> u64 {
    const HUNDRED_MIB: u64 = 100 * 1024 * 1024;
    (bytes + HUNDRED_MIB / 2) / HUNDRED_MIB * 100
}

/// Rows for the memory, cache, job-folder, backoff and batch limits of the render half.
#[cfg(feature = "worker")]
fn worker_resource_rows() -> Vec<Fact> {
    use pleochroma_net::messages::MAX_BATCH_ITEMS;
    use pleochroma_worker::{
        assets::{CACHE_DIR_ENV, CACHE_MIB_ENV, DEFAULT_CACHE_BYTES, DEFAULT_DIR_NAME},
        jobs::{DEFAULT_DIR_NAME as JOBS_DIR_NAME, JOB_DIR_ENV, JOB_RETENTION_HOURS_ENV, Limits},
        join::{BACKOFF_MAX, BACKOFF_MIN, JOIN_IDLE_TIMEOUT},
        render_core::{BLEND_KEEP_WEIGHT, BLEND_NEW_WEIGHT, HYBRID_MAX_GPU_SHARE},
    };
    let mib = 1024 * 1024;
    vec![
        row(
            README,
            "| In-flight multi-lane job buffers | `--max-job-memory-mib` (default {} MiB)",
            vec![val(&DEFAULT_MAX_JOB_MEMORY_MIB)],
        ),
        row(
            README,
            "| Unauthenticated connections per source IP | `--max-preauth-per-ip` (default {})",
            vec![val(&DEFAULT_MAX_PREAUTH_PER_IP)],
        ),
        row(
            README,
            "| always | | Environment variable | Default | Meaning | |---|---|---| | `{}` | `{}` next to the anchor above | Cache directory",
            vec![val(&CACHE_DIR_ENV), val(&DEFAULT_DIR_NAME)],
        ),
        row(
            README,
            "started with it set. | | `{}` | {} | Size cap in MiB",
            vec![val(&CACHE_MIB_ENV), val(&(DEFAULT_CACHE_BYTES / mib))],
        ),
        row(
            README,
            "| Node | Cache directory (unless `{}` is set) | When |",
            vec![val(&CACHE_DIR_ENV)],
        ),
        row(
            "docs/security.md",
            "its bounded asset cache (`{}`, then the settings file, then the default; see the README,",
            vec![val(&CACHE_DIR_ENV)],
        ),
        row(
            "docs/security.md",
            "The cache is capped (`{}`, least recently used files evicted first)",
            vec![val(&CACHE_MIB_ENV)],
        ),
        row(
            README,
            "jittered backoff ({} s doubling to {} s)",
            vec![val(&BACKOFF_MIN.as_secs()), val(&BACKOFF_MAX.as_secs())],
        ),
        row(
            README,
            "the worker gives up on an idle one after {} s",
            vec![val(&JOIN_IDLE_TIMEOUT.as_secs())],
        ),
        row(
            README,
            "a finished job is deleted after a retention time: | Environment variable | Default | Meaning | |---|---|---| | `{}` | `{}` next to `--db` | Job folder. | | `{}` | {} | Hours a finished job is kept.",
            vec![
                val(&JOB_DIR_ENV),
                val(&JOBS_DIR_NAME),
                val(&JOB_RETENTION_HOURS_ENV),
                val(&(Limits::default().retention_secs / 3600)),
            ],
        ),
        row(
            "docs/architecture.md",
            "exceeds a fixed cutoff (`HYBRID_MAX_GPU_SHARE`, {}), because",
            vec![val(&HYBRID_MAX_GPU_SHARE)],
        ),
        row(
            "docs/architecture.md",
            "as a moving average that weights the old split {} and the new measurement {},",
            vec![val(&BLEND_KEEP_WEIGHT), val(&BLEND_NEW_WEIGHT)],
        ),
        row(
            PROTOCOL,
            "`BatchRenderRequest`: up to {} pictures per request on one persistent connection",
            vec![val(&MAX_BATCH_ITEMS)],
        ),
        row(
            PROTOCOL,
            "A lane request carries at most {} pictures",
            vec![val(&MAX_BATCH_ITEMS)],
        ),
    ]
}

/// Rows for what a job and each of its lanes are charged against the job memory budget.
#[cfg(feature = "worker")]
fn job_memory_rows() -> Vec<Fact> {
    use pleochroma_worker::coordinator::{job_bytes, lane_bytes, parked_bytes};
    vec![
        row(
            README,
            "Each job is charged `width × height × {}` bytes (a 4K job is about 380 MiB), plus `width × height × {}` bytes for every lane",
            vec![val(&job_bytes(1, 1)), val(&lane_bytes(1, 1, 1))],
        ),
        row(
            "docs/security.md",
            "Each job is charged `width × height × {}` bytes plus `width × height × {}` bytes for every lane (each joined worker and the coordinator's own lane), plus `width × height × {}` bytes for every lane and one more for chunks parked ahead of the merge",
            vec![
                val(&job_bytes(1, 1)),
                val(&lane_bytes(1, 1, 1)),
                val(&parked_bytes(1, 1, 0)),
            ],
        ),
        row(
            README,
            "every lane is charged four), plus `width × height × {}` bytes for every lane and one more for chunks parked ahead of the merge",
            vec![val(&parked_bytes(1, 1, 0))],
        ),
        row(
            README,
            "A maximum-size 8K job needs about {} MiB with one lane",
            vec![val(&eight_k_one_lane_mib(
                job_bytes(7680, 4320) + lane_bytes(7680, 4320, 1) + parked_bytes(7680, 4320, 1),
            ))],
        ),
        row(
            "docs/architecture.md",
            "and `width × height × {}` bytes per lane (its four frame buffers and one more frame of parked-chunk allowance)",
            vec![val(&(lane_bytes(1, 1, 1) + parked_bytes(1, 1, 0)))],
        ),
    ]
}

const SERVICE_FILES: [&str; 2] = [
    "packaging/systemd/pleochroma-coordinator.service",
    "packaging/openrc/pleochroma-coordinator.confd",
];
const WORKER_FILES: [&str; 2] = [
    "packaging/systemd/pleochroma-worker.service",
    "packaging/openrc/pleochroma-worker.confd",
];

/// Ports, defaults and environment variables the service files state.
fn packaging_rows() -> Vec<Fact> {
    let [viewer, viewer_enroll, worker, worker_enroll] = ports().map(|port| val(&port));
    let mut rows = Vec::new();
    for file in SERVICE_FILES {
        rows.push(row(
            file,
            "the address the viewers connect to. 0.0.0.0:{} listens on every interface; the enrollment listener takes {}, the worker port {} and the worker enrollment listener {}",
            vec![viewer.clone(), viewer_enroll.clone(), worker.clone(), worker_enroll.clone()],
        ));
        rows.push(row(
            file,
            "--bind 0.0.0.0:{} --allow-remote",
            vec![viewer.clone()],
        ));
    }
    for file in WORKER_FILES {
        rows.push(row(
            file,
            "the coordinator's WORKER port (host:port, default port {})",
            vec![worker.clone()],
        ));
        rows.push(row(
            file,
            "Optional flags: --slots <k> (default {})",
            vec![val(&DEFAULT_JOIN_SLOTS)],
        ));
    }
    rows.push(row(
        "packaging/systemd/pleochroma-worker.service",
        "join coordinator.example:{}",
        vec![worker.clone()],
    ));
    rows.push(row(
        "packaging/openrc/pleochroma-worker.confd",
        "worker_args=\"coordinator.example:{}",
        vec![worker],
    ));
    let skip = val(&pleochroma_update::NO_UPDATE_CHECK_ENV);
    let radv = val(&radv_workaround::ENV);
    for file in [SERVICE_FILES[0], WORKER_FILES[0]] {
        rows.push(row(
            file,
            "for a newer release (offline server). #Environment={}=1",
            vec![skip.clone()],
        ));
        rows.push(row(
            file,
            "Set this only to force it on or off. #Environment={}=on",
            vec![radv.clone()],
        ));
    }
    for file in [SERVICE_FILES[1], WORKER_FILES[1]] {
        rows.push(row(
            file,
            "for a newer release (offline server). #export {}=1",
            vec![skip.clone()],
        ));
        rows.push(row(
            file,
            "Set this only to force it on or off. #export {}=\"on\"",
            vec![radv.clone()],
        ));
    }
    rows
}
