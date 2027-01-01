//! Where the settings of one running coordinator are saved.
//!
//! A remote administrator's settings patch must go where this coordinator's settings live, not
//! wherever the process happens to keep a store: the window loads the settings store and the
//! coordinator it starts saves to it; a headless `serve` has no store and takes only live
//! changes. The coordinator is told at start ([`SettingsSink::of_process`]) and a session asks
//! the coordinator it serves ([`ServeCore::settings_sink`]), never the process.

use super::ServeCore;

/// Where a coordinator's settings changes go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSink {
    /// Nowhere: no settings file. Only the live knobs can be changed, and only for this run.
    LiveOnly,
    /// The settings store of the process (the window's settings file): a change is validated,
    /// saved, applied live and announced by the store.
    Saved,
}

impl SettingsSink {
    /// The sink of a coordinator started now: the store when this process has loaded one.
    #[must_use]
    pub fn of_process() -> Self {
        if crate::settings::settings_file().is_some() {
            Self::Saved
        } else {
            Self::LiveOnly
        }
    }
}

impl ServeCore {
    /// Where this coordinator's settings changes go.
    #[must_use]
    pub fn settings_sink(&self) -> SettingsSink {
        *crate::blocks::lock::lock(&self.settings_sink)
    }

    /// Changes where this coordinator's settings changes go (a test fixture that must not depend
    /// on what another test loaded into the process).
    #[cfg(test)]
    pub(crate) fn use_settings_sink(&self, sink: SettingsSink) {
        *crate::blocks::lock::lock(&self.settings_sink) = sink;
    }
}
