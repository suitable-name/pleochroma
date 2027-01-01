//! Abstraction over "where designs come from" for the viewer's library UI: the local
//! `pleochroma_vault` database, or a remote `pleochroma-worker`'s design library reached
//! over the network.
//!
//! # Why an enum, not a trait object
//!
//! There are exactly two sources with genuinely different shapes (a local call is a
//! synchronous, already-open `rusqlite::Connection`; a remote call is a blocking
//! network round trip that must never run on the UI thread), so a closed enum fits.
//!
//! # Where the calls run
//!
//! [`LibrarySource::Local`] is a thin marker: the local library is asked through
//! `pleochroma_vault::db::sqlite::Database`.
//!
//! [`LibrarySource::Remote`] calls are network I/O and run off the UI thread: the list, its
//! filter options and the other browse requests go through `gui::library::remote::ask_remote`,
//! a design's record through the detail loader.

use crate::settings::WorkerSettings;

/// Where the viewer's library UI is currently reading designs from.
///
/// [`Default`] is [`Self::Local`]: an app with no remote worker configured is in this state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LibrarySource {
    #[default]
    Local,
    /// Browsing `worker`'s design library instead of the local database. Does not imply
    /// anything has been mirrored locally -- see `bridge::library::mirror` for that
    /// separate operation.
    Remote(WorkerSettings),
}

impl LibrarySource {
    /// Whether the source is a remote worker.
    #[must_use]
    pub const fn is_remote(&self) -> bool {
        matches!(self, Self::Remote(_))
    }

    /// The configured worker this source reads from, or `None` for [`Self::Local`].
    #[must_use]
    pub const fn worker(&self) -> Option<&WorkerSettings> {
        match self {
            Self::Remote(w) => Some(w),
            Self::Local => None,
        }
    }

    /// A short label for the "which library am I looking at" badge the UI shows. Never
    /// empty, so a caller can always display it directly with no fallback logic.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Local => "Local library".to_string(),
            Self::Remote(w) => {
                let name = if w.name.trim().is_empty() {
                    w.address.as_str()
                } else {
                    w.name.as_str()
                };
                format!("Remote: {name}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_source_is_local() {
        assert_eq!(LibrarySource::default(), LibrarySource::Local);
        assert!(!LibrarySource::default().is_remote());
    }

    #[test]
    fn local_has_no_worker_and_a_plain_label() {
        let src = LibrarySource::Local;
        assert_eq!(src.worker(), None);
        assert_eq!(src.label(), "Local library");
    }

    #[test]
    fn remote_reports_its_worker_and_is_remote() {
        let worker = WorkerSettings {
            name: "Office workstation".to_string(),
            address: "10.0.0.5:9443".to_string(),
            ..WorkerSettings::default()
        };
        let src = LibrarySource::Remote(worker.clone());
        assert!(src.is_remote());
        assert_eq!(src.worker(), Some(&worker));
        assert_eq!(src.label(), "Remote: Office workstation");
    }

    #[test]
    fn remote_label_falls_back_to_address_when_unnamed() {
        let worker = WorkerSettings {
            name: String::new(),
            address: "10.0.0.5:9443".to_string(),
            ..WorkerSettings::default()
        };
        let src = LibrarySource::Remote(worker);
        assert_eq!(src.label(), "Remote: 10.0.0.5:9443");
    }
}
