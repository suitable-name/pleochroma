//! A snapshot of the running coordinator, as the shared [`CoordinatorStatus`] type.
//!
//! [`status`] reads everything a [`ServeCore`] (what a `ServeHandle` derefs to) knows and puts
//! it into one snapshot:
//!
//! - **devices**: every allowlist entry (viewers, render computers, monitors, administrators)
//!   merged with the live [`ConnectionTable`](super::table::ConnectionTable): online or
//!   offline, address, connected since. A connection whose device is on no list (the
//!   "any client certificate" mode) is listed too. The role comes from the Common Name;
//! - **render computers**: this computer's own lane when it renders, then the joined
//!   computers (one row per computer: its `--slots` connections are grouped by certificate
//!   fingerprint, so two computers with the same name stay two rows);
//! - **jobs**: the job store across all owners (see `control::jobs`);
//! - **renders**: what viewers have asked for and is traced now, live views, final pictures and
//!   the rest (see `control::renders`); a device with one shows "Rendering", and the own lane
//!   counts as busy while a render's route includes this computer;
//! - **pending pairing codes**, without their secrets;
//! - **library**, **addresses** (the listening ports and this computer's LAN addresses),
//!   the **flags** and the **warnings** the Overview shows.
//!
//! The call is cheap enough for a one-second refresh: the operating-system probes (firewall
//! and network profile, which can take up to three seconds) run on a thread of their own and
//! the snapshot uses their last answer.
//!
//! The status also carries the coordinator's clock, whether any certificate is accepted, the
//! library's design count (cached, see [`super::library_count`]) and the reason it did not
//! open, and the saved settings with those that differ from the running ones (see
//! [`super::settings_view`]).
//!
//! What it cannot say, because nothing records it: which design a job shows (`design_name`
//! stays empty), when a device was added (`added` stays unset), which platform a device or a
//! joined computer runs on (`platform` stays empty; only this computer's own lane has one) and
//! when a device that is offline now was last seen (`last_seen` is set for online devices
//! only).
//!
//! A joined computer that is working shows "Rendering"; a viewer shows "Rendering" while its
//! job or one of its renders runs.
//!
//! The parts sit in submodules and are re-exported here: `identity` (clock, names, build),
//! `network` (addresses and warnings), `devices` (the Devices rows), `render` (the own
//! lane and the capacity) and, with render support, `computers` (the joined computers).

mod board;
#[cfg(feature = "worker")]
mod computers;
mod devices;
mod identity;
mod network;
#[cfg(feature = "worker")]
mod render;
mod start_values;

pub use board::{StatusBoard, start_refresher};
pub use start_values::StartValues;

#[cfg(feature = "worker")]
pub use devices::mark_activity;
pub use devices::merge_devices;
pub use identity::{
    build_identity, configured_display_name, default_display_name, discovery_setting,
    extra_certificate_names, unix_now, unix_seconds,
};
pub use network::{
    ANY_CERTIFICATE_WARNING, NO_ENCRYPTION_WARNING, certificate_warnings,
    client_certificate_warnings, lan_strings, listen_addresses, warnings,
};
#[cfg(feature = "worker")]
pub use render::{capacity, own_lane, picture_size};

#[cfg(feature = "worker")]
pub use computers::{computer_id, computer_name, group_render_computers, worker_display_name};

use crate::{
    cli::{ComputeMode, ServeArgs},
    serve::ServeCore,
};
use pleochroma_net::{
    admin::status::{ClientCertificates, CoordinatorState, CoordinatorStatus, LibraryStatus},
    messages::{PROTOCOL_VERSION, adaptive::PayloadChoice},
};
use std::{path::PathBuf, time::SystemTime};

#[cfg(feature = "worker")]
use super::table::ConnectionInfo;

/// The picture size, in pixels, a measured rate is quoted for (samples per second at one
/// megapixel).
#[cfg(feature = "worker")]
const RATE_PIXELS: u32 = 1_000_000;

/// The facts about access that `serve` started with: who may pair and connect, and whether
/// the connections are encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccessFacts {
    /// Whether new devices may pair (the enrollment listeners run).
    pub allow_pairing: bool,
    /// `--trust-any-client-cert`: any certificate of the right role is accepted.
    pub trust_any_certificate: bool,
    /// False with `--insecure-no-tls`.
    pub encrypted: bool,
}

/// What `serve` was started with that the status reports, kept in the [`ServeCore`].
#[derive(Debug, Clone)]
pub struct ServeInfo {
    /// When the coordinator started running.
    pub started: SystemTime,
    /// Who may pair and connect, and whether the connections are encrypted.
    pub access: AccessFacts,
    /// Whether the coordinator announces itself on the network (the announcement started).
    pub discovery: bool,
    /// `--allow-remote-admin` with encryption on: monitors and administrators on other
    /// computers may connect to the viewer port.
    pub remote_admin: bool,
    /// `--render`: this computer renders with its own lane.
    pub render: bool,
    /// Which engines the own lane uses.
    pub compute_mode: ComputeMode,
    /// `--threads` (0 means automatic).
    pub threads: usize,
    /// The library file, when it could be opened; `None` in rendering-only mode.
    pub library: Option<PathBuf>,
    /// The path the jobs and the asset cache sit next to (the configured library path).
    pub library_anchor: PathBuf,
    /// Why the configured library could not be opened, in plain words; `None` when it opened
    /// or none is configured.
    pub library_problem: Option<String>,
    /// The running configuration the saved settings are compared with (what `serve` started
    /// with).
    pub running: RunningConfig,
    /// The CA certificate file (`--ca`), whose end the status warns about; `None` without TLS.
    pub ca: Option<PathBuf>,
}

/// The settings-backed values `serve` started with, kept to tell which saved settings differ.
#[derive(Debug, Clone)]
pub struct RunningConfig {
    /// Most memory one job may use, in MiB.
    pub max_job_memory_mib: u32,
    /// Seconds below which a whole-image render stays on one computer.
    pub whole_image_secs: f64,
    /// The same decision by width x height x samples.
    pub whole_image_pixel_samples: u64,
    /// Jobs one device may have at once.
    pub jobs_per_viewer: u32,
    /// Render computers a live preview takes besides this one.
    pub interactive_workers: u32,
    /// The render computer pinned for live previews, if any.
    pub pin_interactive_worker: Option<String>,
    /// How traffic to devices is compressed.
    pub payload_encoding: PayloadChoice,
    /// Render computers may join.
    pub accept_render_computers: bool,
    /// Whether the discovery setting asked for the announcement.
    pub discovery_requested: bool,
    /// The size cap in MiB of the asset cache that opened at start, if any.
    pub cache_mib: Option<u64>,
    /// What only a restart changes (who can connect, ports, limits, certificate names, data
    /// folder, library file), as this start had it.
    pub start: StartValues,
}

impl RunningConfig {
    /// The running configuration of a `serve` started with `args`.
    #[must_use]
    pub fn new(args: &ServeArgs) -> Self {
        Self {
            max_job_memory_mib: args.max_job_memory_mib,
            whole_image_secs: args.whole_image_secs,
            whole_image_pixel_samples: args.whole_image_pixel_samples,
            jobs_per_viewer: args.jobs_per_viewer,
            interactive_workers: args.interactive_workers,
            pin_interactive_worker: args.pin_interactive_worker.clone(),
            payload_encoding: args.payload_encoding,
            accept_render_computers: !args.no_workers(),
            discovery_requested: discovery_setting(),
            cache_mib: None,
            start: StartValues::of_args(args, extra_certificate_names()),
        }
    }
}

impl ServeInfo {
    /// The same facts with the cap of the asset cache that opened.
    #[cfg(feature = "worker")]
    #[must_use]
    pub(crate) fn with_asset_cache(mut self, cache: Option<&crate::assets::AssetCache>) -> Self {
        self.running.cache_mib = cache.map(|cache| cache.cap_bytes() / (1024 * 1024));
        self
    }

    /// The same facts with the reason the library did not open.
    #[must_use]
    pub fn with_library_problem(mut self, problem: Option<String>) -> Self {
        self.library_problem = problem;
        self
    }

    /// The facts for a `serve` started with `args`. `library_present` is whether the library
    /// database opened; `discovery` whether the announcement started.
    #[must_use]
    pub fn new(
        args: &ServeArgs,
        library_anchor: PathBuf,
        library_present: bool,
        discovery: bool,
    ) -> Self {
        Self {
            started: SystemTime::now(),
            access: AccessFacts {
                allow_pairing: !args.no_enroll() && !args.insecure_no_tls(),
                trust_any_certificate: args.trust_any_client_cert(),
                encrypted: !args.insecure_no_tls(),
            },
            discovery,
            // A remote administrator needs a certificate, so never without encryption.
            remote_admin: args.allow_remote_admin && !args.insecure_no_tls(),
            render: args.render,
            compute_mode: args.compute_mode,
            threads: args.threads,
            library: library_present.then(|| library_anchor.clone()),
            library_anchor,
            library_problem: None,
            running: RunningConfig::new(args),
            ca: args.ca.clone().filter(|_| !args.insecure_no_tls()),
        }
    }
}

/// The library block: the path when the library opened, else "no library".
pub(super) fn library_status(info: &ServeInfo) -> LibraryStatus {
    LibraryStatus {
        path: info.library.as_ref().map(|p| p.display().to_string()),
        designs: info
            .library
            .as_deref()
            .and_then(super::library_count::designs),
        read_only: true,
        problem: info.library_problem.clone(),
    }
}

/// The last snapshot the coordinator's refresher built (see [`board`]).
///
/// It is what a window or a session that polls reads, so the same work is not repeated for
/// every watcher and no poller builds one on its own thread. At most about a second old, and
/// newer as soon as an event was published. The first snapshot is built when the coordinator
/// starts; only a core that was never given a refresher builds here.
#[must_use]
pub fn latest(handle: &ServeCore) -> CoordinatorStatus {
    handle.status_board().last().map_or_else(
        || status(handle),
        |(_, snapshot)| CoordinatorStatus::clone(&snapshot),
    )
}

/// The coordinator's full status, built now (a request that wants the state after its own
/// change; pollers use [`latest`]).
///
/// State `Running`, the version, protocol, build, the listening ports and LAN addresses, the
/// devices (allowlists merged with the live connections), render computers, jobs, pending
/// pairing codes, the library and the warnings; see the module doc comment. Never blocks on
/// the network.
#[must_use]
pub fn status(handle: &ServeCore) -> CoordinatorStatus {
    #[cfg(test)]
    handle.status_board().note_build();
    // The facts as they are now, not as `serve` started: a live switch shows at once.
    let running_info = super::live_lane::running_info(handle);
    let info = &running_info;
    let now = unix_now();
    // Read now, not at start-up, so a rename in the settings shows without a restart.
    let display_name = configured_display_name();
    let mut status = CoordinatorStatus::minimal(
        display_name.as_str(),
        env!("CARGO_PKG_VERSION"),
        PROTOCOL_VERSION,
        CoordinatorState::Running,
    );
    status.build = build_identity();
    status.started = Some(unix_seconds(info.started));
    status.addresses = listen_addresses(handle);

    let live = handle.control.table().list();
    // One read of the allowlists and one listing of the table serve the whole build.
    let lists = handle.control.read_lists();
    status.devices = merge_devices(&lists.devices, &live, now);
    status.pending_tokens = handle.control.pending_tokens();
    status.library = library_status(info);
    status.remote_admin_enabled = info.remote_admin;
    status.allow_pairing = info.access.allow_pairing;
    status.discovery = info.discovery;
    status.now = now;
    status.client_certificates = if info.access.trust_any_certificate {
        ClientCertificates::AnyAccepted
    } else {
        ClientCertificates::Allowlisted
    };
    #[cfg(feature = "worker")]
    fill_render(&mut status, handle, &live, &lists.devices, &display_name);
    super::settings_view::fill(&mut status, handle);
    status.warnings = warnings(info, network::network_warnings_for(&status.addresses));
    status.warnings.extend(lists.problems);
    // Why durable jobs cannot be used, when the own lane tried to open them and could not.
    #[cfg(feature = "worker")]
    status.warnings.extend(handle.live.jobs_unavailable());
    let today = time::OffsetDateTime::now_utc();
    status
        .warnings
        .extend(network::certificate_warnings(info.ca.as_deref(), today));
    status
        .warnings
        .extend(network::client_certificate_warnings(&lists.devices, today));
    status
}

/// Fills the render computers, the own lane, the capacity and the jobs (`worker` builds).
#[cfg(feature = "worker")]
fn fill_render(
    status: &mut CoordinatorStatus,
    handle: &ServeCore,
    live: &[ConnectionInfo],
    listed: &[super::devices::ListedDevice],
    display_name: &str,
) {
    use super::{
        jobs::{job_rows, running_job},
        renders,
    };
    use crate::coordinator::{LaneKey, WorkerInfo};

    // The own lane as it is now, not as `serve` started: a live switch shows at once.
    let live_info = super::live_lane::running_info(handle);
    let info = &live_info;
    let job_admin = handle.job_admin();
    let jobs = job_admin.as_ref().map_or_default(|admin| admin.list());
    let names = super::devices::device_names_from(listed, live);
    // A running job's route is the same text a viewer's render shows for the own lane.
    status.jobs = job_rows(&jobs, &names, renders::THIS_COMPUTER);
    if let Some(admin) = &job_admin {
        status.jobs_summary = admin.summary(&jobs);
    }
    let rendering = job_admin.as_ref().and_then(|admin| admin.rendering());
    mark_activity(&mut status.devices, running_job(&jobs, rendering));
    // The renders viewers asked for: a short copy behind a short lock, never a wait for a render.
    status.renders = handle.live.renders().snapshot();
    renders::apply_device_names(&mut status.renders, &names);
    renders::mark_device_activity(&mut status.devices, &status.renders);

    let rates = handle
        .coordinator
        .as_ref()
        .map(|coordinator| std::sync::Arc::clone(coordinator.rates()));
    let rate_of = |worker: &WorkerInfo| {
        rates
            .as_ref()
            .and_then(|book| crate::blocks::lock::lock(book).worker(worker, RATE_PIXELS))
    };
    let own_rate = rates
        .as_ref()
        .and_then(|book| crate::blocks::lock::lock(book).get(&LaneKey::Own, RATE_PIXELS));
    let own_gpu = handle
        .coordinator
        .as_ref()
        .and_then(|coordinator| coordinator.own())
        .and_then(|own| own.gpu.adapter_label());
    let own_busy = renders::own_lane_busy(rendering.is_some(), &status.renders);
    let (own_row, own_render) =
        own_lane(info, display_name, own_gpu.as_deref(), own_busy, own_rate);
    status.own_render = own_render;
    // Never waits for a render: a small copy behind a short lock.
    status.shader_cache = handle.live.renders().warmup().state();

    let workers = handle
        .registry
        .as_ref()
        .map_or_default(|registry| registry.slots());
    let mut computers = Vec::new();
    if info.render {
        computers.push(own_row);
    }
    computers.extend(group_render_computers(&workers, live, &names, rate_of));
    let joined = handle
        .registry
        .as_ref()
        .map_or_default(|registry| registry.capacity());
    let own_pixels = if info.render {
        crate::validate::MAX_PIXELS
    } else {
        0
    };
    status.capacity = capacity(
        computers.first().filter(|row| row.own_lane),
        joined.gpus,
        joined.threads,
        own_pixels.max(joined.max_pixels),
    );
    status.render_computers = computers;
}

#[cfg(all(test, feature = "worker"))]
mod end_to_end_tests;

/// The tests start a real coordinator; the ones that need the render side (`renders`, `jobs`) are
/// gated one by one.
#[cfg(test)]
mod tests {
    use super::{ClientCertificates, CoordinatorState, NO_ENCRYPTION_WARNING, status, unix_now};
    use crate::test_support::{TempDir, args::insecure_args};
    use pleochroma_net::admin::status::{DeviceStatus, PendingToken};
    use std::time::Duration;

    /// `serve` on loopback without TLS, workers or enrollment, over a library that is not there.
    fn start_without_library(dir: &TempDir) -> crate::serve::ServeHandle {
        let args = insecure_args(dir.join("absent.sqlite"));
        crate::serve::start(&args).expect("the coordinator starts")
    }

    #[test]
    fn a_running_coordinator_reports_itself() {
        let dir = TempDir::new("status-reports");
        let handle = start_without_library(&dir);

        let status = status(&handle);
        assert_eq!(status.state, CoordinatorState::Running);
        assert_eq!(status.addresses.viewer, Some(handle.viewer_addr));
        assert!(status.started.is_some());
        assert!(status.library.is_none(), "no library file was found");
        assert!(!status.allow_pairing);
        assert!(!status.remote_admin_enabled);
        assert_eq!(status.devices, [] as [DeviceStatus; 0]);
        assert_eq!(status.pending_tokens, [] as [PendingToken; 0]);
        assert!(status.warnings.iter().any(|w| w == NO_ENCRYPTION_WARNING));
        assert!(status.now >= unix_now().saturating_sub(60), "the clock");
        assert_eq!(status.client_certificates, ClientCertificates::Allowlisted);

        assert!(handle.shutdown(Duration::from_secs(10)).is_clean());
    }

    /// Needs the render book of the own lane (`renders`), which only a `worker` build has.
    #[cfg(feature = "worker")]
    #[test]
    fn a_running_render_shows_in_the_status_and_busies_the_own_lane() {
        use crate::control::renders::{self, ActiveRenderStart};
        use pleochroma_net::admin::status::RenderKind;

        let dir = TempDir::new("status-renders");
        let handle = start_without_library(&dir);

        let before = status(&handle);
        assert!(before.renders.iter().all(|r| r.device != "t-status-phone"));
        assert!(before.now > 1_600_000_000, "the coordinator's own clock");
        assert_eq!(before.client_certificates, ClientCertificates::Allowlisted);
        assert!(
            before
                .library
                .problem
                .as_deref()
                .is_some_and(|problem| problem.contains("absent.sqlite")),
            "the library that did not open is named: {:?}",
            before.library.problem
        );

        // The status reads the book of the coordinator it is given, so the render goes there.
        let guard = handle.live.renders().begin(ActiveRenderStart {
            device: "t-status-phone".to_owned(),
            fingerprint: String::new(),
            kind: RenderKind::Live,
            engine: renders::PATH_TRACED.to_owned(),
            width: 640,
            height: 360,
            target: None,
            route: renders::RenderRoute::new(true, 0),
        });
        guard.progress(64);
        let during = status(&handle);
        let mine = during
            .renders
            .iter()
            .find(|r| r.id == guard.id())
            .expect("the running render is in the status");
        assert_eq!((mine.samples_done, mine.samples_target), (64, None));
        assert!(during.own_render.busy, "its route includes this computer");

        drop(guard);
        assert!(
            status(&handle)
                .renders
                .iter()
                .all(|r| r.device != "t-status-phone")
        );
        assert!(handle.shutdown(Duration::from_secs(10)).is_clean());
    }

    /// A job folder written by a newer build is refused and nothing is deleted; the refusal is
    /// not only logged: the status carries it as a warning that names the reason, so the window
    /// can show why jobs are not available. Fails if the status stops adding the line of
    /// `LiveRender::jobs_unavailable`, or if the open error is dropped on the way (`.ok()`).
    /// Needs the job store (`jobs`), which only a `worker` build has.
    #[cfg(feature = "worker")]
    #[test]
    fn a_job_folder_of_a_newer_build_shows_in_the_status_as_a_warning_with_its_reason() {
        let dir = TempDir::new("status-jobs-newer");
        let library = dir.join("absent.sqlite");
        let (jobs_dir, limits) = crate::jobs::configured_location(&library);
        let store = crate::jobs::JobStore::open(&jobs_dir, limits, crate::jobs::unix_now())
            .expect("a job folder opens");
        let request = pleochroma_net::messages::JobSubmit {
            client_token: [1; 16],
            label: "Job".to_owned(),
            scene: crate::test_support::scene(16, 16),
            samples: 8,
            color_space: pleochroma_net::messages::WireColorSpace::Srgb,
        };
        store
            .submit("alice", &request, crate::jobs::unix_now())
            .expect("a job is queued");
        drop(store);
        let mut written = 0;
        for entry in std::fs::read_dir(&jobs_dir).expect("the job folder lists") {
            let path = entry.expect("an entry").path();
            if path.to_string_lossy().ends_with(".state.json") {
                let mut value: serde_json::Value =
                    serde_json::from_str(&std::fs::read_to_string(&path).expect("readable"))
                        .expect("a state file is JSON");
                value["format"] = serde_json::json!(3);
                std::fs::write(&path, value.to_string()).expect("rewritten");
                written += 1;
            }
        }
        assert_eq!(written, 1, "the queued job has one state file");

        let mut args = insecure_args(library);
        args.render = true;
        args.compute_mode = crate::cli::ComputeMode::OnlyCpu;
        let handle = crate::serve::start(&args).expect("the coordinator starts");

        let shown = status(&handle);
        let line = shown
            .warnings
            .iter()
            .find(|warning| warning.starts_with("durable jobs unavailable: "))
            .expect("the status warns that durable jobs are unavailable");
        assert!(line.contains("newer build"), "{line}");
        assert!(handle.live.jobs().is_none(), "no service is handed out");
        assert!(handle.shutdown(Duration::from_secs(10)).is_clean());
    }

    /// A coordinator whose job folder opens carries no such warning. Needs the job store
    /// (`jobs`), which only a `worker` build has.
    #[cfg(feature = "worker")]
    #[test]
    fn a_usable_job_folder_adds_no_warning_to_the_status() {
        let dir = TempDir::new("status-jobs-usable");
        let mut args = insecure_args(dir.join("absent.sqlite"));
        args.render = true;
        args.compute_mode = crate::cli::ComputeMode::OnlyCpu;
        let handle = crate::serve::start(&args).expect("the coordinator starts");

        assert!(handle.live.jobs().is_some(), "the jobs opened");
        assert!(
            status(&handle)
                .warnings
                .iter()
                .all(|warning| !warning.starts_with("durable jobs unavailable"))
        );
        assert!(handle.shutdown(Duration::from_secs(10)).is_clean());
    }

    /// One refresher thread builds the snapshot; a published event makes it build a
    /// new one, and `latest` hands out that snapshot instead of building its own.
    #[test]
    fn the_refresher_builds_the_snapshot_that_the_pollers_read() {
        use pleochroma_net::admin::status::{CoordinatorEvent, TokenId};

        let dir = TempDir::new("status-refresher");
        let handle = start_without_library(&dir);
        let board = handle.status_board();
        let (first, _) = board
            .wait_newer(0, Duration::from_secs(10))
            .expect("the refresher stores a first snapshot");

        handle
            .control
            .hub()
            .publish(&CoordinatorEvent::TokenCancelled { id: TokenId(1) });
        let (second, stored) = board
            .wait_newer(first, Duration::from_secs(10))
            .expect("an event makes the refresher build another one");
        assert!(second > first);
        let polled = super::latest(&handle);
        assert!(
            polled.now >= stored.now,
            "latest is a stored snapshot or newer"
        );
        assert_eq!(polled.addresses, stored.addresses);
        assert!(handle.shutdown(Duration::from_secs(10)).is_clean());
    }

    /// With no saved reads anywhere, a connection that appears shows in the next
    /// snapshot the refresher stores (the window waits for a newer one), and the named device
    /// comes from the one table listing of that build.
    #[test]
    fn a_new_connection_shows_in_the_next_stored_snapshot_without_any_saved_read() {
        use pleochroma_net::messages::PeerRole;

        let dir = TempDir::new("status-fresh-window");
        let handle = start_without_library(&dir);
        let board = handle.status_board();
        let (mut seen, _) = board
            .wait_newer(0, Duration::from_secs(10))
            .expect("the refresher stores a first snapshot");

        let guest = handle.control.table().register(
            "t-fresh-guest".to_string(),
            [9; 32],
            PeerRole::Viewer,
            None,
            None,
        );
        let mut shown = false;
        for _ in 0..50 {
            let Some((number, snapshot)) = board.wait_newer(seen, Duration::from_secs(10)) else {
                break;
            };
            seen = number;
            if snapshot.devices.iter().any(|d| d.name == "t-fresh-guest") {
                shown = true;
                break;
            }
        }
        assert!(shown, "the connection shows in a snapshot built after it");
        drop(guest);
        assert!(handle.shutdown(Duration::from_secs(10)).is_clean());
    }

    /// The status shows the renders and the warm-up of the coordinator it is given;
    /// a second coordinator in the same process shows none of them. Needs the render book
    /// (`renders`), which only a `worker` build has.
    #[cfg(feature = "worker")]
    #[test]
    fn the_status_reads_the_instance_it_is_given_and_two_coordinators_do_not_mix() {
        use crate::control::renders::{self, ActiveRenderStart};
        use pleochroma_net::admin::status::RenderKind;

        let (dir_a, dir_b) = (TempDir::new("status-two-a"), TempDir::new("status-two-b"));
        let (first, second) = (start_without_library(&dir_a), start_without_library(&dir_b));

        let guard = first.live.renders().begin(ActiveRenderStart {
            device: "t-two-phone".to_owned(),
            fingerprint: String::new(),
            kind: RenderKind::Live,
            engine: renders::PATH_TRACED.to_owned(),
            width: 64,
            height: 36,
            target: None,
            route: renders::RenderRoute::new(true, 0),
        });
        first.live.renders().warmup().remote().note(9, 1, 5);

        let shown = status(&first);
        let mine = shown
            .renders
            .iter()
            .find(|r| r.id == guard.id())
            .expect("the first coordinator lists its own render");
        assert_eq!(mine.preparing, Some((1, 5)), "and its own warm-up counts");
        let other = status(&second);
        assert!(
            other.renders.is_empty(),
            "the second one lists none of them"
        );

        drop(guard);
        assert!(first.shutdown(Duration::from_secs(10)).is_clean());
        assert!(second.shutdown(Duration::from_secs(10)).is_clean());
    }
}
