//! The coordinator's state as one snapshot: devices, render computers, jobs, pending codes,
//! the library and the render lane.

use super::{
    facts::{ClientCertificates, RouteKind, SettingField},
    ids::{JobId, TokenId, UnixSeconds, WorkerId, fingerprint_short},
    settings::SettingsPatch,
};
use crate::messages::PeerRole;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

/// Where the coordinator is in its life.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoordinatorState {
    /// Binding ports and loading the library.
    Starting,
    /// Accepting connections.
    Running,
    /// Shutting down (draining connections).
    Stopping,
    /// Not running.
    Stopped,
    /// It failed to start or died; the text is plain words for the user.
    Error(String),
}

impl CoordinatorState {
    /// True while the coordinator accepts connections.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }
}

/// The ports and addresses the coordinator listens on. A port is `None` when its
/// listener is not open (for example no worker port in a build without render support).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenAddresses {
    /// The viewer port (also serves remote administration).
    pub viewer: Option<SocketAddr>,
    /// The viewer enrollment port.
    pub viewer_enroll: Option<SocketAddr>,
    /// The render computer port.
    pub worker: Option<SocketAddr>,
    /// The render computer enrollment port.
    pub worker_enroll: Option<SocketAddr>,
    /// The LAN addresses other computers can reach this one on, display text such as
    /// `192.168.178.20`, default route first.
    pub lan: Vec<String>,
}

/// A device allowed to connect (an entry of an allowlist), with its live state.
///
/// The list in [`CoordinatorStatus::devices`] holds every role; the Devices page shows
/// the viewer, monitor and admin entries, the Render computers page the worker entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceStatus {
    /// The name the owner sees (renamable).
    pub name: String,
    /// The certificate fingerprint, 64 lowercase hex characters.
    pub fingerprint: String,
    /// The first [`super::FINGERPRINT_SHORT_LEN`] characters of `fingerprint`.
    pub fingerprint_short: String,
    /// Which allowlist it is on: Viewer, Worker, Monitor or Admin.
    pub role: PeerRole,
    /// A short kind line such as "Phone · Android"; empty when unknown.
    pub platform: String,
    /// When it was paired, if recorded.
    pub added: Option<UnixSeconds>,
    /// When it was last connected (now, if online).
    pub last_seen: Option<UnixSeconds>,
    /// True while a connection is open.
    pub online: bool,
    /// When the open connection started; `None` offline.
    pub connected_since: Option<UnixSeconds>,
    /// What it is doing now, as text ("Rendering 1024 × 1024 · Path-Traced"); empty when idle.
    pub activity: String,
    /// The peer address of the open connection, or the last known one.
    pub address: Option<String>,
}

impl DeviceStatus {
    /// Builds a device from a full hex fingerprint, filling `fingerprint_short`.
    /// Everything else starts offline and empty.
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        fingerprint_hex: impl Into<String>,
        role: PeerRole,
    ) -> Self {
        let fingerprint = fingerprint_hex.into();
        Self {
            name: name.into(),
            fingerprint_short: fingerprint_short(&fingerprint),
            fingerprint,
            role,
            platform: String::new(),
            added: None,
            last_seen: None,
            online: false,
            connected_since: None,
            activity: String::new(),
            address: None,
        }
    }

    /// The raw fingerprint, if `fingerprint` is valid hex.
    #[must_use]
    pub fn raw_fingerprint(&self) -> Option<crate::tls::Fingerprint> {
        crate::tls::fingerprint_from_hex(&self.fingerprint)
    }
}

/// What a render computer renders with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenderHardware {
    /// A graphics card.
    Gpu,
    /// The processor.
    Cpu,
    /// Both (a computer that offers GPU and CPU lanes).
    GpuAndCpu,
}

/// A render computer that is joined now (or this computer's own lane, `own_lane`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderComputerStatus {
    /// The registry id; the own lane uses `WorkerId(0)`.
    pub id: WorkerId,
    /// Display name ("garage-rig").
    pub name: String,
    /// The certificate fingerprint (hex) of the joined computer, to tie the row to the Devices
    /// page; empty for the own lane.
    pub fingerprint: String,
    /// True for this computer's own render lane.
    pub own_lane: bool,
    /// GPU, CPU or both.
    pub hardware: RenderHardware,
    /// The hardware line ("RTX 4070"); empty when unknown.
    pub hardware_name: String,
    /// CPU threads it offers.
    pub threads: u32,
    /// Render slots it offers.
    pub slots: u32,
    /// Slots working now (at most `slots`).
    pub busy: u32,
    /// Measured speed in samples per second, once it has rendered; `None` before.
    pub rate: Option<f64>,
    /// A platform line such as "Worker · Windows"; empty when unknown.
    pub platform: String,
    /// When it joined; `None` for the own lane.
    pub connected_since: Option<UnixSeconds>,
    /// What it is doing now; empty when idle.
    pub activity: String,
    /// The peer address; `None` for the own lane.
    pub address: Option<String>,
    /// True when this render computer runs the same version from another source tree (its
    /// `HELLO` carries the same version but a different source hash). Pairing still works.
    pub source_differs: bool,
}

/// A job's phase (mirrors the wire `JobPhase`, without needing the render feature).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobState {
    /// Stored, waiting for a render lane.
    Queued,
    /// Rendering now.
    Running,
    /// Finished; the PNG can be fetched until it expires.
    Done,
    /// Stopped by an error; see `note`.
    Failed,
    /// Stopped by its owner or an administrator.
    Cancelled,
}

impl JobState {
    /// True for Done, Failed and Cancelled.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

/// One job, across all owners (the administrator's list).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobStatus {
    /// The durable id.
    pub id: JobId,
    /// The owner's display name (the device that submitted it).
    pub owner: String,
    /// The owner's fingerprint (hex); empty when unknown.
    pub owner_fingerprint: String,
    /// Queued, Running, Done, Failed or Cancelled.
    pub state: JobState,
    /// Progress from 0.0 to 1.0.
    pub progress: f32,
    /// Samples per pixel done so far.
    pub samples_done: u32,
    /// Samples per pixel asked for.
    pub samples_total: u32,
    /// Picture width in pixels.
    pub width: u32,
    /// Picture height in pixels.
    pub height: u32,
    /// The label the owner gave it ("Final render").
    pub label: String,
    /// The design's name, if the job carries one; empty otherwise.
    pub design_name: String,
    /// Which computers render it now ("this computer + garage-rig"); empty when not running.
    pub route: String,
    /// When it was stored.
    pub created: UnixSeconds,
    /// When it reached a terminal state.
    pub finished: Option<UnixSeconds>,
    /// The PNG's size in bytes, once Done.
    pub result_len: Option<u64>,
    /// Why it failed, or a short remark; empty when there is nothing to say.
    pub note: String,
}

/// The jobs footer: retention and usage.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobsSummary {
    /// Whole days a finished job's result is kept; `None` if kept until deleted.
    pub retention_days: Option<u32>,
    /// Seconds a finished job's result is kept, as the job store in force has it; `None` if
    /// kept until deleted.
    pub retention_secs: Option<u64>,
    /// Jobs stored now.
    pub stored: u32,
    /// The most jobs the store keeps.
    pub max_jobs: u32,
    /// The most unfinished jobs one owner may hold.
    pub max_active_per_owner: u32,
    /// Bytes the stored jobs use on disk.
    pub used_bytes: u64,
    /// The disk budget in bytes, if one is set.
    pub limit_bytes: Option<u64>,
    /// The jobs folder (for "Open jobs folder"); empty if unknown.
    pub folder: String,
}

/// A pairing code that has not been claimed yet. **The secret is never included.**
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingToken {
    /// Names the code (use with `cancel_token`).
    pub id: TokenId,
    /// The role the code mints a certificate for.
    pub role: PeerRole,
    /// The default name the new device will get.
    pub name: String,
    /// When the code stops working.
    pub expires: UnixSeconds,
}

/// The design library the coordinator serves.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryStatus {
    /// The library file; `None` in library-less ("rendering only") mode.
    pub path: Option<String>,
    /// Designs in it; `None` when there is no library or the count is not known yet.
    pub designs: Option<u64>,
    /// True: the coordinator never writes to it (always true today).
    pub read_only: bool,
    /// Why the configured library did not open, in plain words; `None` when it opened or when
    /// no library is configured ("rendering only").
    pub problem: Option<String>,
}

impl LibraryStatus {
    /// True in library-less mode.
    #[must_use]
    pub const fn is_none(&self) -> bool {
        self.path.is_none()
    }
}

/// How the own render lane is set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenderMode {
    /// Graphics card and processor.
    GpuAndCpu,
    /// Graphics card only.
    GpuOnly,
    /// Processor only.
    CpuOnly,
}

/// "Render on this computer": the own lane's switch and mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnRenderStatus {
    /// Whether the own lane renders (`--render`).
    pub enabled: bool,
    /// GPU + CPU, GPU only or CPU only.
    pub mode: RenderMode,
    /// CPU threads in use; `None` means automatic.
    pub threads: Option<u32>,
    /// The hardware line ("Radeon 780M · 16 threads"); empty when unknown.
    pub hardware: String,
    /// True while it renders something.
    pub busy: bool,
}

/// The sum of what the coordinator can render with (the Render computers footer).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapacitySummary {
    /// GPUs across the own lane and joined computers.
    pub gpus: u32,
    /// CPU threads across all of them.
    pub threads: u32,
    /// The largest picture it accepts, width in pixels (0 when unknown).
    pub max_width: u32,
    /// The largest picture it accepts, height in pixels (0 when unknown).
    pub max_height: u32,
}

/// Where the graphics-card shader-cache warm-up stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShaderCacheState {
    /// No graphics-card lane, or the warm-up has not started.
    #[default]
    Idle,
    /// Building now.
    Running,
    /// Every step finished.
    Ready,
    /// Cancelled (the coordinator is stopping) before every step finished, or finished with
    /// steps the render device did not load (a helper device built them, the device that
    /// renders declined them), so the warm-up is not ready for it.
    Stopped,
    /// This computer has no usable graphics card for it.
    Unavailable,
}

/// The shader-cache warm-up of the own render lane, for the Overview card and the shell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShaderCacheStatus {
    /// Where the warm-up stands.
    pub state: ShaderCacheState,
    /// Build steps finished so far.
    pub done: u32,
    /// Build steps in total (0 when unknown).
    pub total: u32,
    /// True when some step compiled from source instead of loading the disk cache.
    pub fresh: bool,
}

/// What an interactive render of a viewer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RenderKind {
    /// The live view: samples keep arriving as the picture refines.
    #[default]
    Live,
    /// One finished picture (an export or a final render).
    FinalImage,
    /// The tilt curves of a design.
    TiltCurves,
    /// One chunk of an adaptive live pass.
    LivePass,
    /// A batch of preview pictures.
    Batch,
}

/// A render a viewer asked for and the coordinator is serving now (not a stored job).
///
/// It exists exactly as long as the request: it is gone when the picture is done, cancelled or
/// the viewer disconnected.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveRender {
    /// Unique for this coordinator run; stable while the render lives.
    pub id: u64,
    /// The asking device's name as the Devices page shows it ("Phone 1"), else its short
    /// fingerprint.
    pub device: String,
    /// The asking device's fingerprint (hex), to tie the row to the Devices page; empty for an
    /// unauthenticated loopback viewer.
    pub fingerprint: String,
    /// What kind of request it is.
    pub kind: RenderKind,
    /// "Path-Traced" or "Ray-Traced" (empty when unknown).
    pub engine: String,
    /// Picture width in pixels.
    pub width: u32,
    /// Picture height in pixels.
    pub height: u32,
    /// Samples per pixel traced so far (the latest progress the viewer was sent).
    pub samples_done: u32,
    /// The target samples per pixel, or `None` for an open-ended live view.
    pub samples_target: Option<u32>,
    /// Unix seconds when the request started.
    pub started_unix: UnixSeconds,
    /// Who traces it: "This computer", "2 render computers", "This computer + 1 render
    /// computer". For display only; read [`Self::route_kind`] for the fact.
    pub route: String,
    /// Who traces it, as a kind.
    pub route_kind: RouteKind,
    /// Millions of samples times pixels per second over the last few seconds, when known.
    pub rate_mps: Option<f64>,
    /// While the graphics card builds its shaders: (done, total) of the warm-up.
    pub preparing: Option<(u32, u32)>,
}

/// Everything the coordinator pages show, in one snapshot.
///
/// The wire form is positional (`postcard`): a field added, removed or reordered changes it, so
/// such a change comes with a new [`crate::messages::PROTOCOL_VERSION`]. A `#[serde(default)]`
/// on a field would only help a self-describing format such as JSON, never the wire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoordinatorStatus {
    /// The display name ("Studio PC").
    pub name: String,
    /// The product version ("0.12.0").
    pub version: String,
    /// The wire protocol version ([`crate::messages::PROTOCOL_VERSION`]).
    pub protocol: u16,
    /// The build identity (the hash both sides must share); empty when not known.
    pub build: String,
    /// Starting, Running, Stopping, Stopped or Error.
    pub state: CoordinatorState,
    /// When the coordinator started running; `None` before.
    pub started: Option<UnixSeconds>,
    /// Ports and LAN addresses.
    pub addresses: ListenAddresses,
    /// Every allowlisted device of every role, with live state.
    pub devices: Vec<DeviceStatus>,
    /// Joined render computers, the own lane first when it is on.
    pub render_computers: Vec<RenderComputerStatus>,
    /// The own render lane's switch and mode.
    pub own_render: OwnRenderStatus,
    /// Totals for the Render computers footer.
    pub capacity: CapacitySummary,
    /// All jobs across owners, newest first.
    pub jobs: Vec<JobStatus>,
    /// Retention and usage of the job store.
    pub jobs_summary: JobsSummary,
    /// Unclaimed pairing codes (never their secrets).
    pub pending_tokens: Vec<PendingToken>,
    /// The design library, or "no library".
    pub library: LibraryStatus,
    /// Whether remote administration is switched on.
    pub remote_admin_enabled: bool,
    /// Whether new devices may pair (`--no-enroll` off).
    pub allow_pairing: bool,
    /// Whether the coordinator announces itself on the network.
    pub discovery: bool,
    /// Plain-words warnings for the Overview (for example "any certificate is accepted").
    pub warnings: Vec<String>,
    /// The own lane's shader-cache warm-up; `Idle` when there is no graphics-card lane.
    pub shader_cache: ShaderCacheStatus,
    /// The renders viewers asked for that run now, newest first (not the stored jobs).
    pub renders: Vec<ActiveRender>,
    /// The coordinator's clock when it made this snapshot, in unix seconds. A window that
    /// manages another computer measures every age against this, not against its own clock.
    pub now: UnixSeconds,
    /// Which client certificates the coordinator accepts. The warning text for the
    /// any-certificate mode is in `warnings`; this is the fact.
    pub client_certificates: ClientCertificates,
    /// The settings as saved in the settings file (every field set), or `None` when the
    /// coordinator runs without a settings file.
    pub saved_settings: Option<SettingsPatch>,
    /// The settings whose saved value is not the one this running coordinator uses, so a
    /// restart is due for them. The coordinator works it out at each status; empty without a
    /// settings file.
    pub settings_differ: Vec<SettingField>,
}

impl CoordinatorStatus {
    /// A status with the given identity and state and nothing else: no devices, jobs or
    /// library. Used by backends that know little (and as the base of `Connecting…`).
    #[must_use]
    pub fn minimal(
        name: impl Into<String>,
        version: impl Into<String>,
        protocol: u16,
        state: CoordinatorState,
    ) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
            protocol,
            build: String::new(),
            state,
            started: None,
            addresses: ListenAddresses::default(),
            devices: Vec::new(),
            render_computers: Vec::new(),
            own_render: OwnRenderStatus {
                enabled: false,
                mode: RenderMode::GpuAndCpu,
                threads: None,
                hardware: String::new(),
                busy: false,
            },
            capacity: CapacitySummary::default(),
            jobs: Vec::new(),
            jobs_summary: JobsSummary::default(),
            pending_tokens: Vec::new(),
            library: LibraryStatus {
                path: None,
                designs: None,
                read_only: true,
                problem: None,
            },
            remote_admin_enabled: false,
            allow_pairing: true,
            discovery: false,
            warnings: Vec::new(),
            shader_cache: ShaderCacheStatus::default(),
            renders: Vec::new(),
            now: 0,
            client_certificates: ClientCertificates::Allowlisted,
            saved_settings: None,
            settings_differ: Vec::new(),
        }
    }

    /// This status as a Monitor may see it: the local paths are blanked.
    ///
    /// The jobs folder becomes empty and the library path shrinks to its file name (so "no
    /// library" stays distinguishable from "a library"). Call it before a status leaves the
    /// coordinator for a Monitor.
    #[must_use]
    pub fn for_monitor(mut self) -> Self {
        self.jobs_summary.folder = String::new();
        if let Some(path) = self.library.path.take() {
            let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
            self.library.path = Some(name.to_string());
        }
        self
    }

    /// Devices that are online now and are not render computers.
    #[must_use]
    pub fn devices_online(&self) -> usize {
        self.devices
            .iter()
            .filter(|d| d.online && d.role != PeerRole::Worker)
            .count()
    }

    /// Jobs in the Running state.
    #[must_use]
    pub fn jobs_running(&self) -> usize {
        self.jobs
            .iter()
            .filter(|j| j.state == JobState::Running)
            .count()
    }

    /// Jobs in the Queued state.
    #[must_use]
    pub fn jobs_queued(&self) -> usize {
        self.jobs
            .iter()
            .filter(|j| j.state == JobState::Queued)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_status() -> CoordinatorStatus {
        let mut status =
            CoordinatorStatus::minimal("Studio PC", "0.12.0", 45, CoordinatorState::Running);
        status.addresses.viewer = Some("192.168.178.20:7878".parse().unwrap());
        status.addresses.lan = vec!["192.168.178.20".to_string()];
        let mut device = DeviceStatus::new("Niklas's S23", "ab".repeat(32), PeerRole::Viewer);
        device.online = true;
        device.last_seen = Some(1_700_000_000);
        device.address = Some("192.168.178.42".to_string());
        status.devices.push(device);
        status.render_computers.push(RenderComputerStatus {
            id: WorkerId(3),
            name: "garage-rig".to_string(),
            fingerprint: "cd".repeat(32),
            own_lane: false,
            hardware: RenderHardware::Gpu,
            hardware_name: "RTX 4070".to_string(),
            threads: 24,
            slots: 2,
            busy: 1,
            rate: Some(12.5),
            platform: "Worker · Windows".to_string(),
            connected_since: Some(1_700_000_100),
            activity: "Final render".to_string(),
            address: Some("192.168.178.40".to_string()),
            source_differs: false,
        });
        status.jobs.push(JobStatus {
            id: JobId([7; 16]),
            owner: "Niklas's S23".to_string(),
            owner_fingerprint: String::new(),
            state: JobState::Running,
            progress: 0.41,
            samples_done: 840,
            samples_total: 2048,
            width: 4096,
            height: 2304,
            label: "Final render".to_string(),
            design_name: "Ring".to_string(),
            route: "garage-rig".to_string(),
            created: 1_700_000_200,
            finished: None,
            result_len: None,
            note: String::new(),
        });
        status.pending_tokens.push(PendingToken {
            id: TokenId(9),
            role: PeerRole::Worker,
            name: "Attic PC".to_string(),
            expires: 1_700_000_900,
        });
        status.library = LibraryStatus {
            path: Some("D:/Gems/facet_diagrams.sqlite".to_string()),
            designs: Some(4812),
            read_only: true,
            problem: None,
        };
        status
            .warnings
            .push("Any client certificate is accepted".to_string());
        status.shader_cache = ShaderCacheStatus {
            state: ShaderCacheState::Running,
            done: 12,
            total: 40,
            fresh: true,
        };
        status.renders.push(ActiveRender {
            id: 7,
            device: "Phone 1".to_string(),
            fingerprint: "ab".repeat(32),
            kind: RenderKind::FinalImage,
            engine: "Path-Traced".to_string(),
            width: 1920,
            height: 1080,
            samples_done: 128,
            samples_target: Some(512),
            started_unix: 1_700_000_300,
            route: "This computer + 1 render computer".to_string(),
            route_kind: RouteKind::ThisComputerAndRenderComputers,
            rate_mps: Some(4.2),
            preparing: Some((12, 40)),
        });
        status
    }

    /// the renders list and the shader-cache field are positional parts of the snapshot,
    /// like every other field: a snapshot without either of them does not decode as one.
    #[test]
    fn a_new_status_starts_with_no_renders_and_an_idle_shader_cache() {
        let minimal = CoordinatorStatus::minimal("A", "0.12.0", 45, CoordinatorState::Running);
        assert_eq!(minimal.renders, [] as [ActiveRender; 0]);
        assert_eq!(RenderKind::default(), RenderKind::Live);
        assert_eq!(minimal.shader_cache, ShaderCacheStatus::default());
        assert_eq!(minimal.shader_cache.state, ShaderCacheState::Idle);

        for field in ["renders", "shader_cache"] {
            let mut value = serde_json::to_value(sample_status()).unwrap();
            value.as_object_mut().unwrap().remove(field);
            assert!(
                serde_json::from_value::<CoordinatorStatus>(value).is_err(),
                "{field} has no default, so a missing one cannot slip through"
            );
        }
    }

    #[test]
    fn an_active_render_round_trips_through_json_and_postcard() {
        let render = sample_status().renders.remove(0);
        let text = serde_json::to_string(&render).unwrap();
        assert_eq!(serde_json::from_str::<ActiveRender>(&text).unwrap(), render);
        let bytes = postcard::to_allocvec(&render).unwrap();
        assert_eq!(
            postcard::from_bytes::<ActiveRender>(&bytes).unwrap(),
            render
        );
        for kind in [
            RenderKind::Live,
            RenderKind::FinalImage,
            RenderKind::TiltCurves,
            RenderKind::LivePass,
            RenderKind::Batch,
        ] {
            let bytes = postcard::to_allocvec(&kind).unwrap();
            assert_eq!(postcard::from_bytes::<RenderKind>(&bytes).unwrap(), kind);
        }
    }

    #[test]
    fn status_round_trips_through_json() {
        let status = sample_status();
        let text = serde_json::to_string(&status).unwrap();
        let back: CoordinatorStatus = serde_json::from_str(&text).unwrap();
        assert_eq!(back, status);
        assert_eq!(back.devices_online(), 1);
        assert_eq!(back.jobs_running(), 1);
        assert_eq!(back.jobs_queued(), 0);
    }

    #[test]
    fn for_monitor_blanks_local_paths() {
        let mut status = sample_status();
        status.jobs_summary.folder = "C:\\Users\\x\\jobs".to_string();
        status.library.path = Some("C:\\Users\\x\\lib\\designs.sqlite".to_string());
        let shown = status.for_monitor();
        assert_eq!(shown.jobs_summary.folder, "");
        assert_eq!(shown.library.path.as_deref(), Some("designs.sqlite"));
        assert!(!shown.library.is_none());
    }

    #[test]
    fn status_round_trips_through_postcard() {
        let status = sample_status();
        let bytes = postcard::to_allocvec(&status).unwrap();
        let back: CoordinatorStatus = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(back, status);
    }

    #[test]
    fn pending_token_has_no_secret_field() {
        let text = serde_json::to_string(&sample_status().pending_tokens[0]).unwrap();
        assert!(!text.contains("token\""));
        assert!(!text.contains("secret"));
    }

    #[test]
    fn state_error_round_trips() {
        let state = CoordinatorState::Error("port 7878 is taken".to_string());
        let text = serde_json::to_string(&state).unwrap();
        assert_eq!(
            serde_json::from_str::<CoordinatorState>(&text).unwrap(),
            state
        );
        assert!(!state.is_running());
        assert!(CoordinatorState::Running.is_running());
    }

    #[test]
    fn a_device_keeps_its_short_fingerprint() {
        let device = DeviceStatus::new("x", "00ff".repeat(16), PeerRole::Admin);
        assert_eq!(device.fingerprint_short, "00ff00ff");
        assert!(device.raw_fingerprint().is_some());
        let signed = DeviceStatus::new("x", "+a".repeat(32), PeerRole::Admin);
        assert!(signed.raw_fingerprint().is_none());
    }
}
