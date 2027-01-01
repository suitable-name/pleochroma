//! What the pages say about a saved setting that waits for a restart, and which saved value the
//! own render lane's controls show.
//!
//! Nothing here is remembered by a page. "Waits for a restart" is the comparison of the saved
//! settings with what the coordinator runs, made at every refresh:
//!
//! - the settings the coordinator itself compares come in its status
//!   (`CoordinatorStatus::settings_differ`, the same for this computer's coordinator and a remote
//!   one);
//! - the settings only this computer's window edits (ports, who may connect, certificate names,
//!   the data folder, the library file) are compared with the values the running coordinator was
//!   started with, which the coordinator itself keeps from its start
//!   ([`StartValues`], `CoordinatorBackend::start_values`), so a window that looks late, or opens
//!   after the change, still tells what waits;
//! - remote administration is compared with the status's `remote_admin_enabled`.
//!
//! A restart empties the list, because the new start holds the saved values, and a value
//! changed back empties it too. Both pages that show the note (Settings and Render computers)
//! read it from here, so they say the same thing.

use crate::{
    control::{backend::CoordinatorStatus, status::StartValues},
    settings::CoordinatorSettings,
};
use pleochroma_net::admin::status::{RenderMode, SettingField};
use std::path::Path;

/// The words a page uses for a setting that waits for a restart.
#[must_use]
pub const fn field_label(field: SettingField) -> &'static str {
    match field {
        SettingField::MaxJobMemory => "Memory per job",
        SettingField::WholeImageSeconds => "Whole-image seconds",
        SettingField::WholeImagePixels => "Whole-image size",
        SettingField::JobsPerDevice => "Jobs per device",
        SettingField::InteractiveWorkers => "Render computers for previews",
        SettingField::PinnedWorker => "Pinned render computer",
        SettingField::NetworkCompression => "Network compression",
        SettingField::AcceptRenderComputers => "Accept render computers",
        SettingField::CpuThreads => "CPU threads",
        SettingField::JobRetentionDays => "Job retention",
        SettingField::CacheSize => "Cache size",
        SettingField::AllowPairing => "Allow pairing",
        SettingField::Discovery => "Announce on the network",
        SettingField::RenderEnabled => "Render on this computer",
        SettingField::RenderMode => "Render mode",
        SettingField::RenderThreads => "Render threads",
        SettingField::DisplayName => "Name",
    }
}

/// The words for every setting of `fields`, in order.
#[must_use]
pub fn labels(fields: &[SettingField]) -> Vec<&'static str> {
    fields.iter().copied().map(field_label).collect()
}

/// The settings of the own render lane (and the thread count it falls back to).
#[must_use]
pub fn own_lane_fields(fields: &[SettingField]) -> Vec<SettingField> {
    fields
        .iter()
        .copied()
        .filter(|field| {
            matches!(
                field,
                SettingField::RenderEnabled
                    | SettingField::RenderMode
                    | SettingField::RenderThreads
                    | SettingField::CpuThreads
            )
        })
        .collect()
}

/// "Takes effect after a restart of Studio PC: Port, Data folder."; empty when nothing waits.
#[must_use]
pub fn restart_note(name: &str, waiting: &[&str]) -> String {
    if waiting.is_empty() {
        return String::new();
    }
    let name = name.trim();
    let name = if name.is_empty() {
        "this coordinator"
    } else {
        name
    };
    format!(
        "Takes effect after a restart of {name}: {}.",
        waiting.join(", ")
    )
}

/// This computer's own coordinator as the window compares it with the saved settings.
#[derive(Clone, Copy)]
pub struct Local<'a> {
    /// The saved settings.
    pub saved: &'a CoordinatorSettings,
    /// The folder `pki/` lives in when no data folder is chosen (what a start uses).
    pub data_dir: &'a Path,
    /// What the running coordinator was started with; `None` while it does not run.
    pub started: Option<&'a StartValues>,
}

/// Every saved setting of this page's coordinator that waits for a restart, in words.
///
/// `local` is `Some` for this computer's own coordinator and `None` for a remote one, whose
/// network, ports and folders are not edited from here.
#[must_use]
pub fn waiting(status: &CoordinatorStatus, local: Option<Local<'_>>) -> Vec<&'static str> {
    let mut out = labels(&status.settings_differ);
    if let Some(local) = local {
        if let (Some(started), Some(saved)) = (
            local.started,
            StartValues::of_settings(local.saved, local.data_dir),
        ) {
            out.extend(saved.differences(started));
        }
        if status.state.is_running()
            && local.saved.sharing.allow_remote_admin != status.remote_admin_enabled
        {
            out.push("Remote administration");
        }
    }
    out
}

/// What the own lane's three controls show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnLane {
    /// "Render on this computer".
    pub enabled: bool,
    /// GPU + CPU, GPU only or CPU only.
    pub mode: RenderMode,
    /// CPU threads of the lane; 0 is automatic.
    pub threads: u32,
}

/// The saved value of the own lane's controls.
///
/// The status's saved settings come first, then (for this
/// computer's coordinator, which may be stopped and then has none in its status) `local`, the
/// settings file, and only then what the lane runs.
///
/// The controls never show a running value in place of a saved one, so a change the owner made
/// stays visible, a stopped coordinator shows its saved settings, and "Automatic" stays
/// "Automatic" instead of becoming the thread count it resolved to.
#[must_use]
pub fn own_lane(status: &CoordinatorStatus, local: Option<&CoordinatorSettings>) -> OwnLane {
    let running = OwnLane {
        enabled: status.own_render.enabled,
        mode: status.own_render.mode,
        threads: status.own_render.threads.unwrap_or(0),
    };
    if let Some(saved) = &status.saved_settings {
        return OwnLane {
            enabled: saved.render_enabled.unwrap_or(running.enabled),
            mode: saved.render_mode.unwrap_or(running.mode),
            threads: saved.render_threads.unwrap_or(running.threads),
        };
    }
    local.map_or(running, |saved| OwnLane {
        enabled: saved.wizard.render,
        mode: RenderMode::from(saved.render_mode),
        threads: saved.render_threads,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        control::backend::CoordinatorState,
        settings::{RenderChoice, WizardSwitches},
    };
    use pleochroma_net::admin::status::SettingsPatch;
    use std::path::PathBuf;

    fn status(state: CoordinatorState) -> CoordinatorStatus {
        CoordinatorStatus::minimal("Studio PC", "0.12.0", 49, state)
    }

    #[test]
    fn every_setting_has_its_own_words() {
        let mut seen = std::collections::HashSet::new();
        for field in SettingField::ALL {
            assert!(seen.insert(field_label(field)), "{field:?} repeats a label");
        }
    }

    #[test]
    fn the_note_names_the_coordinator_and_the_waiting_settings() {
        assert_eq!(restart_note("Studio PC", &[]), "");
        assert_eq!(
            restart_note("Studio PC", &["Ports", "Data folder"]),
            "Takes effect after a restart of Studio PC: Ports, Data folder."
        );
        assert_eq!(
            restart_note("  ", &["Ports"]),
            "Takes effect after a restart of this coordinator: Ports."
        );
    }

    #[test]
    fn the_own_lane_shows_the_saved_value_not_the_running_one() {
        let mut running = status(CoordinatorState::Running);
        running.own_render.enabled = true;
        running.own_render.threads = Some(8);
        running.saved_settings = Some(SettingsPatch {
            render_enabled: Some(false),
            render_mode: Some(RenderMode::CpuOnly),
            render_threads: Some(0),
            ..SettingsPatch::default()
        });
        assert_eq!(
            own_lane(&running, None),
            OwnLane {
                enabled: false,
                mode: RenderMode::CpuOnly,
                threads: 0
            },
            "Automatic stays Automatic, the switch shows what was saved"
        );
    }

    #[test]
    fn a_stopped_coordinator_shows_the_saved_settings_not_the_defaults() {
        let stopped = status(CoordinatorState::Stopped);
        assert_eq!(
            stopped.saved_settings, None,
            "a stopped local status has none"
        );
        let saved = CoordinatorSettings {
            wizard: WizardSwitches {
                render: true,
                ..WizardSwitches::default()
            },
            render_mode: RenderChoice::Gpu,
            render_threads: 12,
            ..CoordinatorSettings::default()
        };
        assert_eq!(
            own_lane(&stopped, Some(&saved)),
            OwnLane {
                enabled: true,
                mode: RenderMode::GpuOnly,
                threads: 12
            }
        );
        assert_eq!(
            own_lane(&stopped, None),
            OwnLane {
                enabled: false,
                mode: RenderMode::GpuAndCpu,
                threads: 0
            },
            "a remote status without saved settings shows what runs"
        );
    }

    fn local<'a>(saved: &'a CoordinatorSettings, started: &'a StartValues) -> Local<'a> {
        Local {
            saved,
            data_dir: Path::new("data"),
            started: Some(started),
        }
    }

    fn started_with_defaults() -> StartValues {
        StartValues::of_settings(&CoordinatorSettings::default(), Path::new("data"))
            .expect("the defaults can start")
    }

    /// The case the earlier snapshot design missed: the coordinator started with port A, the
    /// settings are saved with port B, and the window looks for the first time only now. The
    /// coordinator's own start values say what it runs, so the note names Ports.
    #[test]
    fn a_port_saved_after_the_start_is_named_on_the_first_look() {
        let started = started_with_defaults();
        let saved = CoordinatorSettings {
            port: CoordinatorSettings::default().port + 1,
            ..CoordinatorSettings::default()
        };
        let running = status(CoordinatorState::Running);
        assert_eq!(waiting(&running, Some(local(&saved, &started))), ["Ports"]);
    }

    #[test]
    fn a_restart_only_setting_waits_until_the_restart_and_a_value_changed_back_does_not() {
        let started = started_with_defaults();
        let mut saved = CoordinatorSettings {
            port: CoordinatorSettings::default().port + 1,
            data_folder: Some(PathBuf::from("D:/data")),
            ..CoordinatorSettings::default()
        };
        let mut running = status(CoordinatorState::Running);
        assert_eq!(
            waiting(&running, Some(local(&saved, &started))),
            ["Ports", "Data folder"]
        );
        saved.port = CoordinatorSettings::default().port;
        saved.data_folder = None;
        assert_eq!(
            waiting(&running, Some(local(&saved, &started))),
            [] as [&str; 0]
        );
        // The coordinator's own list and remote administration join the words.
        running.settings_differ = vec![SettingField::MaxJobMemory];
        saved.sharing.allow_remote_admin = true;
        assert_eq!(
            waiting(&running, Some(local(&saved, &started))),
            ["Memory per job", "Remote administration"]
        );
        assert_eq!(waiting(&running, None), ["Memory per job"]);
    }

    #[test]
    fn a_stopped_coordinator_waits_for_nothing_of_its_own() {
        let saved = CoordinatorSettings {
            port: CoordinatorSettings::default().port + 1,
            ..CoordinatorSettings::default()
        };
        let stopped = status(CoordinatorState::Stopped);
        let none = Local {
            saved: &saved,
            data_dir: Path::new("data"),
            started: None,
        };
        assert_eq!(waiting(&stopped, Some(none)), [] as [&str; 0]);
    }

    #[test]
    fn the_own_lane_note_keeps_only_the_lane_settings() {
        let fields = [
            SettingField::MaxJobMemory,
            SettingField::RenderMode,
            SettingField::CpuThreads,
        ];
        assert_eq!(
            own_lane_fields(&fields),
            [SettingField::RenderMode, SettingField::CpuThreads]
        );
    }
}
