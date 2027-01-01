//! What a coordinator is started with that only a restart can change: who can connect, the
//! ports, the connection limits, the extra certificate names, the data folder and the library
//! file.
//!
//! The running coordinator keeps these in its [`RunningConfig`](super::RunningConfig), filled
//! from the `serve` arguments when it starts. The saved settings are turned into the same form
//! with the same mapping the start uses (`CoordinatorSettings::serve_args`), so the two compare
//! value by value and a window that looks late, or never saw the start, still tells what waits.

use crate::{cli::ServeArgs, settings::CoordinatorSettings};
use std::{
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
};

/// The restart-only values of one start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartValues {
    /// The address the coordinator listens on (the viewer address' IP).
    listen: Option<IpAddr>,
    /// The viewer port and the viewer enrollment, render computer and render enrollment ports.
    ports: [Option<u16>; 4],
    /// Connections open at once and unfinished connections per address.
    limits: [usize; 2],
    /// The extra names the server certificate lists.
    cert_names: Vec<String>,
    /// The folder `pki/` lives in, when the arguments name the certificate files.
    data_folder: Option<PathBuf>,
    /// The library file; `None` when no library is served.
    library: Option<PathBuf>,
}

impl StartValues {
    /// The values a `serve` started with `args` has. `cert_names` are the extra certificate
    /// names the start used.
    #[must_use]
    pub fn of_args(args: &ServeArgs, cert_names: Vec<String>) -> Self {
        let addr = |text: &str| text.parse::<SocketAddr>().ok();
        let port = |text: Option<&str>| text.and_then(addr).as_ref().map(SocketAddr::port);
        let viewer = addr(&args.bind);
        Self {
            listen: viewer.as_ref().map(SocketAddr::ip),
            ports: [
                viewer.as_ref().map(SocketAddr::port),
                port(args.enroll_bind()),
                port(args.worker_bind()),
                port(args.worker_enroll_bind()),
            ],
            limits: [args.max_connections, args.max_preauth_per_ip],
            cert_names,
            data_folder: args
                .ca
                .as_deref()
                .and_then(Path::parent)
                .and_then(Path::parent)
                .map(Path::to_path_buf),
            library: args.db().map(Path::to_path_buf),
        }
    }

    /// The values a start with the saved `settings` would have, or `None` when those settings
    /// cannot start a coordinator.
    #[must_use]
    pub fn of_settings(settings: &CoordinatorSettings, data_dir: &Path) -> Option<Self> {
        let args = settings.serve_args(data_dir).ok()?;
        Some(Self::of_args(&args, settings.extra_cert_names.clone()))
    }

    /// The words for every value of `self` (the saved settings) that is not the one `started`
    /// holds.
    #[must_use]
    pub fn differences(&self, started: &Self) -> Vec<&'static str> {
        let checks = [
            ("Who can connect", self.listen != started.listen),
            ("Ports", self.ports != started.ports),
            ("Connection limits", self.limits != started.limits),
            ("Certificate names", self.cert_names != started.cert_names),
            ("Data folder", self.data_folder != started.data_folder),
            ("Library file", self.library != started.library),
        ];
        checks
            .into_iter()
            .filter_map(|(label, differs)| differs.then_some(label))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: &str = "data";

    fn values(settings: &CoordinatorSettings) -> StartValues {
        StartValues::of_settings(settings, Path::new(DATA)).expect("the defaults can start")
    }

    #[test]
    fn the_same_settings_wait_for_nothing() {
        let settings = CoordinatorSettings::default();
        assert_eq!(
            values(&settings).differences(&values(&settings)),
            [] as [&str; 0]
        );
    }

    /// The case a snapshot taken when the window first sees a start misses: the settings are
    /// saved after the start and the first look comes later. The start holds port A; the saved
    /// settings say port B.
    #[test]
    fn a_port_saved_after_the_start_waits_however_late_it_is_looked_at() {
        let started = values(&CoordinatorSettings::default());
        let saved = CoordinatorSettings {
            port: CoordinatorSettings::default().port + 1,
            ..CoordinatorSettings::default()
        };
        assert_eq!(values(&saved).differences(&started), ["Ports"]);
        assert!(started.differences(&values(&saved)).contains(&"Ports"));
    }

    #[test]
    fn each_restart_only_setting_has_its_own_words() {
        let started = values(&CoordinatorSettings::default());
        let folder = CoordinatorSettings {
            data_folder: Some(PathBuf::from("/elsewhere")),
            ..CoordinatorSettings::default()
        };
        assert_eq!(values(&folder).differences(&started), ["Data folder"]);
        let library = CoordinatorSettings {
            library: Some(PathBuf::from("/designs.sqlite")),
            ..CoordinatorSettings::default()
        };
        assert_eq!(values(&library).differences(&started), ["Library file"]);
        let names = CoordinatorSettings {
            extra_cert_names: vec!["studio.example.com".to_owned()],
            ..CoordinatorSettings::default()
        };
        assert_eq!(values(&names).differences(&started), ["Certificate names"]);
        let limits = CoordinatorSettings {
            max_connections: CoordinatorSettings::default().max_connections + 1,
            ..CoordinatorSettings::default()
        };
        assert_eq!(values(&limits).differences(&started), ["Connection limits"]);
    }
}
