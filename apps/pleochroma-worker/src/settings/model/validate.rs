//! The checks on the settings: ranges, ports, the listen address and certificate names.

use super::{CoordinatorSettings, Listen};
use crate::cli;
use pleochroma_net::admin::validate;
use std::net::{IpAddr, Ipv4Addr};

/// The lowest port number of a listener the owner may choose.
pub const MIN_PORT: u16 = 1024;

/// The highest base port: three more ports follow it.
pub const MAX_BASE_PORT: u16 = 65_532;

/// The most extra names a certificate may carry.
pub(super) const MAX_CERT_NAMES: usize = 16;

/// The most addresses a saved worker connection may hold (a pairing link carries three).
const MAX_WORKER_ADDRESSES: usize = 3;

/// The four listener ports a set of settings resolves to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectivePorts {
    /// Viewers (devices).
    pub viewer: u16,
    /// Viewer enrollment.
    pub viewer_enroll: u16,
    /// Render computers.
    pub worker: u16,
    /// Render-computer enrollment.
    pub worker_enroll: u16,
}

impl EffectivePorts {
    /// The four ports as a list, for the firewall check.
    #[must_use]
    pub const fn all(self) -> [u16; 4] {
        [
            self.viewer,
            self.viewer_enroll,
            self.worker,
            self.worker_enroll,
        ]
    }
}

impl CoordinatorSettings {
    /// The address the listeners bind (without a port).
    ///
    /// # Errors
    ///
    /// A message when the chosen address is not an IP address.
    pub fn bind_ip(&self) -> Result<IpAddr, String> {
        match self.listen {
            Listen::ThisComputer => Ok(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            Listen::Network => Ok(IpAddr::V4(Ipv4Addr::UNSPECIFIED)),
            Listen::Specific => self.bind_address.trim().parse::<IpAddr>().map_err(|_| {
                "The address to listen on is not a valid address, such as 192.168.1.20.".to_owned()
            }),
        }
    }

    /// The four listener ports, with the same defaults `serve` derives from the viewer port.
    ///
    /// # Errors
    ///
    /// A message when a derived port would pass 65535.
    pub fn effective_ports(&self) -> Result<EffectivePorts, String> {
        let viewer = self.viewer_port.unwrap_or(self.port);
        let next = |base: u16, by: u16| {
            base.checked_add(by)
                .ok_or_else(|| "The port is too high: three more ports follow it.".to_owned())
        };
        let viewer_enroll = self
            .viewer_enroll_port
            .map_or_else(|| next(viewer, 1), Ok)?;
        let worker = self
            .worker_port
            .map_or_else(|| next(viewer, cli::WORKER_PORT_OFFSET), Ok)?;
        let worker_enroll = self
            .worker_enroll_port
            .map_or_else(|| next(worker, 1), Ok)?;
        Ok(EffectivePorts {
            viewer,
            viewer_enroll,
            worker,
            worker_enroll,
        })
    }

    /// Checks every value; the first problem comes back in plain words.
    ///
    /// # Errors
    ///
    /// A message naming the setting and its allowed range.
    pub fn validate(&self) -> Result<(), String> {
        validate::text("The name", &self.name, true)?;
        validate::text("The pinned render computer", &self.pinned_worker, true)?;
        self.validate_ports()?;
        self.bind_ip()?;
        range("Connections", self.max_connections, (1, 100_000))?;
        range("Connections per address", self.max_per_address, (1, 10_000))?;
        if self.extra_cert_names.len() > MAX_CERT_NAMES {
            return Err(format!(
                "A certificate can carry at most {MAX_CERT_NAMES} extra names."
            ));
        }
        for name in &self.extra_cert_names {
            check_cert_name(name)?;
        }
        for (what, path) in [
            ("The data folder", &self.data_folder),
            ("The design library", &self.library),
            (
                "The certificate folder of this computer",
                &self.worker_cert_dir,
            ),
        ] {
            if let Some(path) = path {
                check_absolute_path(what, path)?;
            }
        }
        range(
            "Job memory",
            self.max_job_memory_mib,
            validate::JOB_MEMORY_MIB,
        )?;
        range(
            "The whole-image time",
            self.whole_image_seconds,
            validate::WHOLE_IMAGE_SECONDS,
        )?;
        range(
            "The whole-image size",
            self.whole_image_pixels,
            validate::WHOLE_IMAGE_PIXELS,
        )?;
        range(
            "Jobs per device",
            self.jobs_per_device,
            validate::JOBS_PER_DEVICE,
        )?;
        range("CPU threads", self.cpu_threads, validate::CPU_THREADS)?;
        range(
            "CPU threads of this computer",
            self.render_threads,
            validate::CPU_THREADS,
        )?;
        range(
            "Job retention (days)",
            self.job_retention_days,
            validate::JOB_RETENTION_DAYS,
        )?;
        range(
            "The cache size (MiB)",
            self.cache_size_mib,
            validate::CACHE_SIZE_MIB,
        )?;
        self.validate_worker()
    }

    /// The ports: each in range, and no two listeners on the same one.
    fn validate_ports(&self) -> Result<(), String> {
        range("The port", self.port, (MIN_PORT, MAX_BASE_PORT))?;
        for (what, port) in [
            ("The viewer port", self.viewer_port),
            ("The viewer enrollment port", self.viewer_enroll_port),
            ("The render computer port", self.worker_port),
            (
                "The render computer enrollment port",
                self.worker_enroll_port,
            ),
        ] {
            if let Some(port) = port {
                range(what, port, (MIN_PORT, u16::MAX))?;
            }
        }
        let ports = self.effective_ports()?.all();
        for (i, a) in ports.iter().enumerate() {
            if ports[i + 1..].contains(a) {
                return Err(format!(
                    "Port {a} is used twice. Each listener needs its own."
                ));
            }
        }
        Ok(())
    }

    /// The worker-mode fields.
    fn validate_worker(&self) -> Result<(), String> {
        range("Slots", self.worker_slots, (1, 64))?;
        range(
            "CPU threads while helping",
            self.worker_threads,
            validate::CPU_THREADS,
        )?;
        validate::text(
            "The coordinator's name",
            &self.worker_coordinator_name,
            true,
        )?;
        if self.worker_coordinator.len() > MAX_WORKER_ADDRESSES {
            return Err(format!(
                "A saved connection can have at most {MAX_WORKER_ADDRESSES} addresses."
            ));
        }
        for address in &self.worker_coordinator {
            let ok = address.len() <= 260
                && address
                    .rsplit_once(':')
                    .is_some_and(|(host, port)| !host.is_empty() && port.parse::<u16>().is_ok())
                && !address
                    .chars()
                    .any(|c| c.is_control() || c == ',' || c == ' ');
            if !ok {
                return Err(format!(
                    "\"{address}\" is not a coordinator address. Use host:port, such as 192.168.1.20:7880."
                ));
            }
        }
        Ok(())
    }
}

/// `Ok` when `lo <= value <= hi`, otherwise a sentence naming `what` and the range.
///
/// The ranges of the settings an administrator can also change come from
/// `pleochroma_net::admin::validate`, so this check and the one on a remote request agree.
fn range<T: PartialOrd + Copy + std::fmt::Display>(
    what: &str,
    value: T,
    (lo, hi): (T, T),
) -> Result<(), String> {
    if value < lo || value > hi {
        Err(format!("{what} must be between {lo} and {hi}."))
    } else {
        Ok(())
    }
}

/// A folder or file the settings name must be written out in full: a path that is empty or
/// relative would resolve against whatever folder the program was started in (different for a
/// login start and a manual one), so `pki/` would be looked for in another place each time.
///
/// "In full" is judged by the spelling, the same on every system, so a settings file moved from
/// one computer to another is not refused for a folder the other system writes differently:
/// a leading `/` or `\`, or a drive letter with its colon and a separator.
fn check_absolute_path(what: &str, path: &std::path::Path) -> Result<(), String> {
    let text = path.to_string_lossy();
    let bytes = text.as_bytes();
    let rooted = matches!(bytes.first(), Some(b'/' | b'\\'))
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'/' | b'\\'));
    if rooted && !text.chars().any(char::is_control) {
        Ok(())
    } else {
        Err(format!(
            "{what} must be written out in full, such as D:\\Pleochroma or /srv/pleochroma, not left empty or relative."
        ))
    }
}

/// One extra certificate name: an IP address, or a DNS name of dot-separated labels of 1 to 63
/// letters, digits and `-` each, none starting or ending with `-`.
fn check_cert_name(name: &str) -> Result<(), String> {
    let label = |label: &str| {
        (1..=63).contains(&label.len())
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    let ok = name.len() <= 253 && (name.parse::<IpAddr>().is_ok() || name.split('.').all(label));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "\"{name}\" is not a valid name. Use a DNS name or an address, such as studio.example.com or 10.0.0.5."
        ))
    }
}

/// Splits the page's one-line list ("a.example.com, 10.0.0.5") into validated names, without
/// duplicates. Commas, semicolons and spaces separate.
///
/// # Errors
///
/// A message naming the first name that is not valid, or saying there are too many.
pub fn parse_cert_names(text: &str) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = Vec::new();
    for part in text.split([',', ';', ' ', '\n', '\t']) {
        let name = part.trim();
        if name.is_empty() {
            continue;
        }
        check_cert_name(name)?;
        if !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            names.push(name.to_owned());
        }
    }
    if names.len() > MAX_CERT_NAMES {
        return Err(format!(
            "A certificate can carry at most {MAX_CERT_NAMES} extra names."
        ));
    }
    Ok(names)
}
