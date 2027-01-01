//! The mapping from the settings to the real `serve` arguments.

use super::{CoordinatorSettings, RenderChoice};
use crate::{
    cli::{self, ComputeMode, ServeArgs},
    pki,
};
use pleochroma_net::{
    admin::status::NetworkCompression,
    messages::{PayloadEncoding, adaptive::PayloadChoice},
};
use std::{net::SocketAddr, path::Path, sync::OnceLock};

impl CoordinatorSettings {
    /// The `serve` arguments these settings mean.
    ///
    /// `data_dir` is the folder `pki/` lives in when no data folder is chosen: the per-user folder
    /// in the window, the working directory of a headless run.
    ///
    /// Storage (job folder, retention, cache folder and size) has no `serve` flag: it is read
    /// through [`crate::settings::storage_overrides`], and an environment variable still wins.
    ///
    /// # Errors
    ///
    /// A message when a setting is invalid, or when the command-line defaults cannot be built
    /// (an internal fault).
    pub fn serve_args(&self, data_dir: &Path) -> Result<ServeArgs, String> {
        self.validate()?;
        let mut args = default_serve_args()?;
        let data = self.data_dir(data_dir);
        let pki_dir = data.join("pki");
        args.ca = Some(pki_dir.join(pki::CA_CERT_FILE));
        args.cert = Some(pki_dir.join(pki::SERVER_CERT_FILE));
        args.key = Some(pki_dir.join(pki::SERVER_KEY_FILE));

        let ip = self.bind_ip()?;
        let ports = self.effective_ports()?;
        args.bind = SocketAddr::new(ip, ports.viewer).to_string();
        args.allow_remote = !ip.is_loopback();
        let start = |on: bool| if on { cli::Start::On } else { cli::Start::Off };
        let address = |port: Option<u16>| port.map(|p| SocketAddr::new(ip, p).to_string());
        args.transport = cli::Transport::Tls(cli::TlsServing {
            trust_any_client_cert: self.security.accept_any_client_cert,
            pairing: cli::PairingPort {
                start: start(self.security.allow_pairing),
                bind: address(self.viewer_enroll_port),
            },
            workers: cli::WorkerPort {
                start: start(self.sharing.accept_render_computers),
                bind: address(self.worker_port),
                enroll_bind: address(self.worker_enroll_port),
                allowlist: None,
            },
        });
        args.allow_remote_admin = self.sharing.allow_remote_admin;
        // "Rendering only" is an explicit state: no library is served, and nothing falls back
        // to `facet_diagrams.sqlite` in the working directory.
        args.library = self
            .library
            .clone()
            .map_or(cli::Library::None, cli::Library::Db);

        args.render = self.wizard.render;
        args.compute_mode = self.compute_mode();
        args.threads = self.lane_threads();

        args.max_connections = to_usize(self.max_connections);
        args.max_preauth_per_ip = to_usize(self.max_per_address);
        args.interactive_workers = self.interactive_workers;
        args.pin_interactive_worker =
            Some(self.pinned_worker.trim().to_owned()).filter(|name| !name.is_empty());
        args.max_job_memory_mib = self.max_job_memory_mib;
        args.whole_image_secs = f64::from(self.whole_image_seconds);
        args.whole_image_pixel_samples = self.whole_image_pixels;
        args.jobs_per_viewer = self.jobs_per_device;
        args.payload_encoding = self.payload_encoding();
        Ok(args)
    }

    /// The engines the own lane renders with under these settings. "GPU only" needs a build
    /// with the GPU renderer; without it the lane stays hybrid.
    #[must_use]
    pub const fn compute_mode(&self) -> ComputeMode {
        match self.render_mode {
            RenderChoice::Gpu if cfg!(feature = "gpu") => ComputeMode::OnlyGpu,
            RenderChoice::Cpu => ComputeMode::OnlyCpu,
            RenderChoice::GpuAndCpu | RenderChoice::Gpu => ComputeMode::Hybrid,
        }
    }

    /// The CPU threads of the own lane (0 is automatic): its own count, else the general one.
    #[must_use]
    pub fn lane_threads(&self) -> usize {
        let threads = if self.render_threads == 0 {
            self.cpu_threads
        } else {
            self.render_threads
        };
        usize::try_from(threads).unwrap_or(0)
    }

    /// How traffic to devices is compressed under these settings.
    #[must_use]
    pub const fn payload_encoding(&self) -> PayloadChoice {
        match self.network_compression {
            NetworkCompression::Default => PayloadChoice::Auto,
            NetworkCompression::Fast => PayloadChoice::Fixed(PayloadEncoding::ShuffleLz4),
            NetworkCompression::Off => PayloadChoice::Fixed(PayloadEncoding::Raw),
        }
    }
}

/// The computer's own name, or `None` when it cannot be found.
///
/// Windows has `COMPUTERNAME`. Elsewhere `HOSTNAME` is usually not exported to a program
/// (it is a shell variable), so the kernel's host name file, `/etc/hostname` and the
/// `hostname` command are tried in turn.
///
/// Looked up once per run and remembered: a status asks for it every second, and on a system
/// without the kernel's file the lookup starts a process.
#[must_use]
pub fn computer_name() -> Option<String> {
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    remembered(&NAME, look_up_computer_name)
}

/// The value in `cell`, looked up with `look_up` the first time only.
fn remembered(
    cell: &OnceLock<Option<String>>,
    look_up: impl FnOnce() -> Option<String>,
) -> Option<String> {
    cell.get_or_init(look_up).clone()
}

/// What [`computer_name`] remembers: the name as the system gives it now.
fn look_up_computer_name() -> Option<String> {
    fn clean(text: &str) -> Option<String> {
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
    if cfg!(windows) {
        return std::env::var("COMPUTERNAME")
            .ok()
            .and_then(|text| clean(&text));
    }
    if let Some(name) = std::env::var("HOSTNAME").ok().and_then(|text| clean(&text)) {
        return Some(name);
    }
    for file in ["/proc/sys/kernel/hostname", "/etc/hostname"] {
        if let Some(name) = std::fs::read_to_string(file)
            .ok()
            .and_then(|text| clean(&text))
        {
            return Some(name);
        }
    }
    std::process::Command::new("hostname")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .and_then(|text| clean(&text))
}

/// `serve` with every option at its default, taken from the command-line parser so the two
/// never drift apart.
fn default_serve_args() -> Result<ServeArgs, String> {
    match cli::parse(&["serve".to_owned()]) {
        Ok(cli::Command::Serve(args)) => Ok(*args),
        Ok(_) => Err("internal error: `serve` did not parse to the serve command".to_owned()),
        Err(e) => Err(format!("internal error: {e}")),
    }
}

/// A `u32` as a `usize` (every supported platform has at least 32 bits).
fn to_usize(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The computer's name is looked up once, however often a status asks.
    #[test]
    fn the_computer_name_is_looked_up_once() {
        let cell = OnceLock::new();
        let mut lookups = 0;
        for _ in 0..5 {
            let name = remembered(&cell, || {
                lookups += 1;
                Some("Studio".to_owned())
            });
            assert_eq!(name.as_deref(), Some("Studio"));
        }
        assert_eq!(lookups, 1);
        // A name that was not found is remembered too: no process is started every second.
        let missing = OnceLock::new();
        let mut lookups = 0;
        for _ in 0..3 {
            assert_eq!(
                remembered(&missing, || {
                    lookups += 1;
                    None
                }),
                None
            );
        }
        assert_eq!(lookups, 1);
        assert_eq!(computer_name(), computer_name());
        // The public lookup goes through the memory: a direct lookup would start a process
        // at every status on a system without the kernel's file.
        let source = include_str!("serve_args.rs");
        let production = source.split("mod tests").next().unwrap_or_default();
        assert!(production.contains("remembered(&NAME, look_up_computer_name)"));
    }

    /// The compression choice maps to the encodings themselves, not through the
    /// spelling the command line parses.
    #[test]
    fn network_compression_maps_to_encodings_directly() {
        let with = |network_compression| CoordinatorSettings {
            network_compression,
            ..CoordinatorSettings::default()
        };
        assert_eq!(
            with(NetworkCompression::Default).payload_encoding(),
            PayloadChoice::Auto
        );
        assert_eq!(
            with(NetworkCompression::Fast).payload_encoding(),
            PayloadChoice::Fixed(PayloadEncoding::ShuffleLz4)
        );
        assert_eq!(
            with(NetworkCompression::Off).payload_encoding(),
            PayloadChoice::Fixed(PayloadEncoding::Raw)
        );
        // The spellings still agree with the command line's.
        assert_eq!(
            "lz4".parse::<PayloadChoice>().expect("lz4 parses"),
            with(NetworkCompression::Fast).payload_encoding()
        );
    }
}
