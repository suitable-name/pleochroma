//! The folder pictures, videos and render jobs go to.

use std::path::PathBuf;

/// The folder that pictures, videos and render jobs go to without a question: the one stored at
/// the first export.
///
/// `None` while none is stored; then the caller asks once.
pub(in crate::gui) fn chosen_export_dir(directory: &str) -> Option<PathBuf> {
    (!directory.is_empty()).then(|| PathBuf::from(directory))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::chosen_export_dir;
    use crate::settings::model::AppSettings;

    #[test]
    fn a_folder_once_chosen_is_not_asked_for_again() {
        assert_eq!(
            chosen_export_dir(&AppSettings::default().export_directory),
            None
        );
        assert_eq!(
            chosen_export_dir("C:/stones"),
            Some(PathBuf::from("C:/stones"))
        );
    }
}
