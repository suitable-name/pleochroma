//! The settings file as it stands on disk once every waiting change is written.

use crate::settings::SettingsPersister;

/// [`SettingsPersister::flushed_text`] of the window that lives on this thread. UI thread only.
///
/// # Errors
///
/// No window holds a settings writer, or its sentence.
pub fn settings_on_disk() -> Result<String, String> {
    let persister = SettingsPersister::installed_for_this_thread()
        .ok_or_else(|| "no window holds a settings writer".to_owned())?;
    persister.flushed_text(&super::settings_path())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_window_there_is_no_settings_writer() {
        assert_eq!(
            settings_on_disk(),
            Err("no window holds a settings writer".to_owned())
        );
    }
}
