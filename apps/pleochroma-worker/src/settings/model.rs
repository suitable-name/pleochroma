//! The coordinator's settings file (`coordinator.toml`).
//!
//! Every key the first-run wizard writes and every field the Settings page edits, plus loading,
//! atomic saving, validation and the mapping to the real `serve` arguments:
//!
//! - this file: the types and their defaults;
//! - `file`: [`CoordinatorSettings::load`], [`peek`](CoordinatorSettings::peek) and
//!   [`save`](CoordinatorSettings::save);
//! - `validate`: the checks, the ports and the certificate names;
//! - `patch`: the change a remote administrator or the window sends, and the activity line;
//! - `serve_args`: the mapping to `serve`'s arguments.
//!
//! A settings file is plain TOML. Every field has a default, so a file written by the wizard
//! (eight keys) loads, and so does a file from an older version. A file that is not TOML, is
//! empty or is not text is never edited: it is renamed to
//! `coordinator.toml.broken-<YYYYMMDD-HHMMSS>` and the coordinator starts with the defaults. A
//! file that is TOML but holds a key with a wrong type or a value out of range keeps every other
//! key; the default is used for that key, and the outcome names it. Either way the outcome
//! carries the sentence the window shows in its banner.

use crate::cli::{self, DEFAULT_MAX_CONNECTIONS};
use pleochroma_net::admin::status::{NetworkCompression, RenderMode};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

mod file;
mod patch;
mod serve_args;
mod validate;

#[cfg(test)]
mod file_tests;
#[cfg(test)]
mod tests;

/// The longest display name or worker pin, in characters. One definition, shared with the
/// check on a remote administrator's request.
pub use pleochroma_net::admin::validate::MAX_NAME_CHARS;
pub use serve_args::computer_name;
pub use validate::{EffectivePorts, MAX_BASE_PORT, MIN_PORT, parse_cert_names};

/// What this computer does: run a coordinator, manage other ones, or lend its render power.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunMode {
    /// Run a coordinator here (`"here"`).
    #[default]
    Here,
    /// Only monitor or manage other coordinators (`"monitor"`).
    Monitor,
    /// Help another coordinator: no coordinator runs here, and the saved worker connection is
    /// rejoined when the program starts (`"worker"`).
    Worker,
}

/// Who may connect: the wizard's `"this-computer"` and `"network"`, and a chosen address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Listen {
    /// Only this computer (`127.0.0.1`).
    #[default]
    ThisComputer,
    /// Devices on the network (`0.0.0.0`).
    Network,
    /// One address, kept in `bind_address`.
    Specific,
}

/// What the own render lane renders with: the wizard's `"gpu-and-cpu"`, `"gpu"` and `"cpu"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RenderChoice {
    /// The graphics card and the processor.
    #[default]
    GpuAndCpu,
    /// The graphics card only.
    Gpu,
    /// The processor only.
    Cpu,
}

impl From<RenderMode> for RenderChoice {
    fn from(mode: RenderMode) -> Self {
        match mode {
            RenderMode::GpuAndCpu => Self::GpuAndCpu,
            RenderMode::GpuOnly => Self::Gpu,
            RenderMode::CpuOnly => Self::Cpu,
        }
    }
}

impl From<RenderChoice> for RenderMode {
    fn from(choice: RenderChoice) -> Self {
        match choice {
            RenderChoice::GpuAndCpu => Self::GpuAndCpu,
            RenderChoice::Gpu => Self::GpuOnly,
            RenderChoice::Cpu => Self::CpuOnly,
        }
    }
}

/// The wizard's three switches. Written flat into the settings file (`#[serde(flatten)]`), so the
/// keys are the field names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WizardSwitches {
    /// "Render on this computer" (`--render`).
    pub render: bool,
    /// Keep the computer awake while devices are connected or jobs run.
    pub keep_awake: bool,
    /// Start in the tray when this user logs in.
    pub start_at_login: bool,
}

impl Default for WizardSwitches {
    fn default() -> Self {
        Self {
            render: false,
            keep_awake: true,
            start_at_login: false,
        }
    }
}

/// The per-user switches (never remote). Written flat into the settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSwitches {
    /// Closing the window keeps the coordinator running in the tray.
    pub close_to_tray: bool,
    /// Check for a newer version in the background.
    pub update_check: bool,
    /// The high-contrast palette.
    pub high_contrast: bool,
}

impl Default for GeneralSwitches {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            update_check: true,
            high_contrast: false,
        }
    }
}

/// The security switches. Written flat into the settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecuritySwitches {
    /// New devices may pair (off is `--no-enroll`).
    pub allow_pairing: bool,
    /// Skip the allowlist: any certificate signed by this coordinator's authority connects.
    /// Never remote; shown red under Advanced.
    pub accept_any_client_cert: bool,
    /// Announce the coordinator on the network.
    pub discovery: bool,
}

impl Default for SecuritySwitches {
    fn default() -> Self {
        Self {
            allow_pairing: true,
            accept_any_client_cert: false,
            discovery: true,
        }
    }
}

/// Who else may use this coordinator. Written flat into the settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SharingSwitches {
    /// Monitors and administrators on other computers may look after this coordinator
    /// (`serve --allow-remote-admin`). Off by default. Never remote: only this computer's
    /// window changes it.
    pub allow_remote_admin: bool,
    /// Render computers may join (off is `--no-workers`).
    pub accept_render_computers: bool,
    /// The names an older server certificate listed have been taken into `extra_cert_names`
    /// (done once, at the first start that builds the certificate from these settings). Never
    /// remote; not shown in the window.
    pub cert_names_imported: bool,
}

impl Default for SharingSwitches {
    fn default() -> Self {
        Self {
            allow_remote_admin: false,
            accept_render_computers: true,
            cert_names_imported: false,
        }
    }
}

/// Everything the coordinator remembers between runs.
///
/// Every field has a default (the container is `#[serde(default)]`), so any subset of keys
/// loads. The fields of [`SettingsPatch`](pleochroma_net::admin::status::SettingsPatch) can
/// also change from another computer; the rest (network, ports, certificate names, "Accept any
/// client certificate", the data folder and the per-user choices) are never remote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CoordinatorSettings {
    // ---- The wizard's keys.
    /// The coordinator's name; empty means "the computer's name".
    pub name: String,
    /// Whether a coordinator runs on this computer.
    pub run: RunMode,
    /// Who may connect.
    pub listen: Listen,
    /// The library database; `None` is "rendering only".
    pub library: Option<PathBuf>,
    /// What the own lane renders with.
    pub render_mode: RenderChoice,
    /// The wizard's switches: own lane, keep awake, start at login.
    #[serde(flatten)]
    pub wizard: WizardSwitches,

    // ---- General (per user, never remote).
    /// The per-user switches: tray, update check, contrast.
    #[serde(flatten)]
    pub general: GeneralSwitches,

    // ---- Network (never remote).
    /// The address to listen on when `listen` is [`Listen::Specific`] (no port).
    pub bind_address: String,
    /// The base port of the viewer listener; three more ports follow it.
    pub port: u16,
    /// The viewer port, when it is not `port`.
    pub viewer_port: Option<u16>,
    /// The viewer enrollment port, when it is not the viewer port plus one.
    pub viewer_enroll_port: Option<u16>,
    /// The render-computer port, when it is not the viewer port plus two.
    pub worker_port: Option<u16>,
    /// The render-computer enrollment port, when it is not the worker port plus one.
    pub worker_enroll_port: Option<u16>,
    /// The most connections open at once (per listener).
    pub max_connections: u32,
    /// The most unfinished connections from one address.
    pub max_per_address: u32,
    /// Extra DNS names and addresses the server certificate must be valid for.
    pub extra_cert_names: Vec<String>,

    // ---- Security.
    /// The security switches: pairing, trust of any client certificate, discovery.
    #[serde(flatten)]
    pub security: SecuritySwitches,
    /// Who else may use this coordinator: remote administration, render computers, and the
    /// certificate-name import mark.
    #[serde(flatten)]
    pub sharing: SharingSwitches,

    // ---- Performance (the safe fields of the patch).
    /// Most memory one job may use, in MiB.
    pub max_job_memory_mib: u32,
    /// Seconds below which a whole-image render stays on one computer.
    pub whole_image_seconds: u32,
    /// The same decision by width x height x samples, before a render computer has a rate.
    pub whole_image_pixels: u64,
    /// Jobs one device may have at once.
    pub jobs_per_device: u32,
    /// Render computers a live preview takes besides this one (`u32::MAX` is all).
    pub interactive_workers: u32,
    /// A render computer's name pinned for live previews; empty is no pin.
    pub pinned_worker: String,
    /// How traffic to devices is compressed.
    pub network_compression: NetworkCompression,
    /// CPU threads for rendering; 0 is automatic.
    pub cpu_threads: u32,
    /// CPU threads of the own lane; 0 means `cpu_threads`.
    pub render_threads: u32,

    // ---- Storage.
    /// Days a finished job's result is kept.
    pub job_retention_days: u32,
    /// Size of the asset cache, in MiB.
    pub cache_size_mib: u32,
    /// The data folder (`pki/`, `jobs/`, `asset-cache/`, `logs/`) when it is not the default one.
    pub data_folder: Option<PathBuf>,

    // ---- Help another coordinator (worker mode; per user, never remote).
    /// The other coordinator's render-computer addresses (`host:port`, at most three); empty
    /// when no connection is saved.
    pub worker_coordinator: Vec<String>,
    /// The other coordinator's name, for the window.
    pub worker_coordinator_name: String,
    /// The folder of this computer's worker certificate when it is not the per-user
    /// `worker-cert` folder.
    pub worker_cert_dir: Option<PathBuf>,
    /// Parallel connections to the other coordinator (tiles rendered at the same time).
    pub worker_slots: u32,
    /// What this computer renders with while it helps.
    pub worker_mode: RenderChoice,
    /// CPU threads while it helps; 0 is automatic.
    pub worker_threads: u32,
}

impl Default for CoordinatorSettings {
    fn default() -> Self {
        Self {
            name: String::new(),
            run: RunMode::Here,
            listen: Listen::ThisComputer,
            library: None,
            render_mode: RenderChoice::GpuAndCpu,
            wizard: WizardSwitches::default(),
            general: GeneralSwitches::default(),
            bind_address: String::new(),
            port: 7878,
            viewer_port: None,
            viewer_enroll_port: None,
            worker_port: None,
            worker_enroll_port: None,
            max_connections: u32::try_from(DEFAULT_MAX_CONNECTIONS).unwrap_or(64),
            max_per_address: u32::try_from(cli::DEFAULT_MAX_PREAUTH_PER_IP).unwrap_or(8),
            extra_cert_names: Vec::new(),
            security: SecuritySwitches::default(),
            sharing: SharingSwitches::default(),
            max_job_memory_mib: cli::DEFAULT_MAX_JOB_MEMORY_MIB,
            whole_image_seconds: 2,
            whole_image_pixels: cli::DEFAULT_WHOLE_IMAGE_PIXEL_SAMPLES,
            jobs_per_device: cli::DEFAULT_JOBS_PER_VIEWER,
            interactive_workers: cli::ALL_INTERACTIVE_WORKERS,
            pinned_worker: String::new(),
            network_compression: NetworkCompression::Default,
            cpu_threads: 0,
            render_threads: 0,
            job_retention_days: 7,
            cache_size_mib: 2048,
            data_folder: None,
            worker_coordinator: Vec::new(),
            worker_coordinator_name: String::new(),
            worker_cert_dir: None,
            worker_slots: 2,
            worker_mode: RenderChoice::GpuAndCpu,
            worker_threads: 0,
        }
    }
}

/// What [`CoordinatorSettings::load`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadOutcome {
    /// The settings to use: the file's, or the defaults.
    pub settings: CoordinatorSettings,
    /// Plain words for the window's banner when the file could not be read, or when a key of it
    /// could not be used; `None` otherwise (a missing file is not a problem).
    pub notice: Option<String>,
}

impl CoordinatorSettings {
    /// Whether this computer runs a coordinator (`run` is `"here"`; `"monitor"` and `"worker"`
    /// start none).
    #[must_use]
    pub fn runs_here(&self) -> bool {
        self.run == RunMode::Here
    }

    /// Whether the program rejoins another coordinator by itself: `run` is `"worker"` and a
    /// connection is saved.
    #[must_use]
    pub fn resumes_worker(&self) -> bool {
        self.run == RunMode::Worker && !self.worker_coordinator.is_empty()
    }

    /// The name the window shows: the setting, or the computer's name when it is empty.
    #[must_use]
    pub fn display_name(&self) -> String {
        if self.name.trim().is_empty() {
            computer_name().unwrap_or_else(crate::control::status::default_display_name)
        } else {
            self.name.trim().to_owned()
        }
    }

    /// The data folder in use: the chosen one, or `default_dir`.
    #[must_use]
    pub fn data_dir(&self, default_dir: &Path) -> PathBuf {
        self.data_folder
            .clone()
            .unwrap_or_else(|| default_dir.to_path_buf())
    }

    /// Adds `names` to the extra certificate names: each valid name that is not listed yet, while
    /// the list stays within its limit. Returns how many names were left out (invalid, or no room
    /// left).
    pub fn add_cert_names(&mut self, names: &[String]) -> usize {
        let mut left_out = 0;
        for name in names {
            let Ok(parsed) = parse_cert_names(name) else {
                left_out += 1;
                continue;
            };
            for new in parsed {
                if self
                    .extra_cert_names
                    .iter()
                    .any(|listed| listed.eq_ignore_ascii_case(&new))
                {
                    continue;
                }
                if self.extra_cert_names.len() >= validate::MAX_CERT_NAMES {
                    left_out += 1;
                } else {
                    self.extra_cert_names.push(new);
                }
            }
        }
        left_out
    }

    /// The extra certificate names as the one text line the Settings page edits.
    #[must_use]
    pub fn cert_names_text(&self) -> String {
        self.extra_cert_names.join(", ")
    }
}
