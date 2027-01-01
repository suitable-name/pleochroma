//! The design library as one viewer connection sees it.
//!
//! A read-only [`Database`] that is opened by the connection's first library request, never for
//! render, tilt, final-image, ping or asset traffic.
//!
//! A connection used only to render therefore never pays for opening the library, and never
//! fails because it cannot be opened.
//!
//! A viewer connection can live for days, so the handle remembers WHICH file it opened (its
//! identity: device and inode on Unix, the creation time elsewhere) and reopens when the path
//! names another file, as after a library restore by rename. Without that the connection would
//! keep serving the old file while a new connection sees the new one.
//!
//! A library in a folder this process cannot write to is opened as `immutable=1`
//! ([`Database::is_immutable`]): SQLite then takes the file as unchanging and keeps what it
//! read, so such a connection is opened again for every request and later commits are seen.

use super::{handle_request, handlers};
use crate::serve::socket::open_library_database;
use pleochroma_net::library::{LibraryRequest, LibraryResponse};
use pleochroma_vault::db::sqlite::Database;
use std::{
    cell::RefCell,
    net::SocketAddr,
    path::{Path, PathBuf},
};

/// Which file a path named when it was opened: two reads that differ name two files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FileIdentity(u64, u64);

/// The identity of the file at `path`, or `None` when it cannot be read (the file is gone or the
/// platform gives none): a handle never reopens on an identity it cannot compare.
pub(super) fn file_identity(path: &Path) -> Option<FileIdentity> {
    let meta = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(FileIdentity(meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        let created = meta
            .created()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?;
        Some(FileIdentity(u64::try_from(created.as_nanos()).ok()?, 0))
    }
}

/// An open database and the identity of the file it was opened from.
struct Opened {
    db: Database,
    identity: Option<FileIdentity>,
}

/// One connection's read-only view of the design library, opened on first use.
///
/// Owned by the connection's own thread: `rusqlite::Connection` is `Send` but not
/// `Sync`, and SQLite's concurrency model is many independent reader connections, so
/// every connection opens its own handle rather than sharing one.
pub struct LibraryHandle {
    /// Where the database opens from; empty for a handle built by [`Self::open`], which is
    /// never reopened.
    path: PathBuf,
    /// The connection's peer, named in the log line of a failed open.
    peer: Option<SocketAddr>,
    /// Filled by the first successful open and replaced when the path names another file. A
    /// failed open leaves it empty, so the next library request tries again.
    opened: RefCell<Option<Opened>>,
    /// A coordinator running without a design library (see [`Self::absent`]): nothing is
    /// ever opened and every library request gets the "no library" error.
    absent: bool,
}

impl LibraryHandle {
    /// A handle that opens the read-only database at `path` on its first use. `peer`
    /// only labels the log line of an open that fails.
    #[must_use]
    pub const fn lazy(path: PathBuf, peer: Option<SocketAddr>) -> Self {
        Self {
            path,
            peer,
            opened: RefCell::new(None),
            absent: false,
        }
    }

    /// A handle for a coordinator that has no design library.
    ///
    /// Nothing is opened, and every library request is answered with a plain "no library"
    /// [`LibraryResponse::Error`] (code [`super::LIBRARY_ERROR_CODE`]). The connection stays usable
    /// for everything else, rendering included.
    #[must_use]
    pub const fn absent(peer: Option<SocketAddr>) -> Self {
        Self {
            path: PathBuf::new(),
            peer,
            opened: RefCell::new(None),
            absent: true,
        }
    }

    /// A handle around a database the caller already opened.
    #[must_use]
    pub const fn open(db: Database) -> Self {
        Self {
            path: PathBuf::new(),
            peer: None,
            opened: RefCell::new(Some(Opened { db, identity: None })),
            absent: false,
        }
    }

    /// A handle that already holds `db`, opened from the file at `path`, so a test can start
    /// from an open it chooses.
    #[cfg(test)]
    pub(super) fn holding(path: PathBuf, db: Database) -> Self {
        let identity = file_identity(&path);
        Self {
            path,
            peer: None,
            opened: RefCell::new(Some(Opened { db, identity })),
            absent: false,
        }
    }

    /// Whether the database has been opened yet.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.opened.borrow().is_some()
    }

    /// Runs `use_db` on the database: opened read-only first if no earlier call has, and
    /// opened again when the path now names another file than the one this handle opened, or
    /// when the open one is immutable and so would miss later commits.
    ///
    /// # Errors
    ///
    /// A human-readable message if the database cannot be opened read-only (missing
    /// file, permissions, not a valid SQLite database, a schema too old to serve). Nothing is
    /// remembered then, so a later call opens it again.
    fn with_database<R>(&self, use_db: impl FnOnce(&Database) -> R) -> Result<R, String> {
        if self.absent {
            return Err("this coordinator runs without a design library".to_owned());
        }
        let mut slot = self.opened.borrow_mut();
        let kept = slot.take().filter(|opened| {
            // A handle around a database it was given has no path to open again.
            if self.path.as_os_str().is_empty() {
                return true;
            }
            if opened.db.is_immutable() {
                return false;
            }
            let replaced = opened.identity.is_some()
                && file_identity(&self.path).is_some_and(|now| Some(now) != opened.identity);
            if replaced {
                tracing::info!(
                    "connection {:?}: the library file {} was replaced; opening the new one",
                    self.peer,
                    self.path.display()
                );
            }
            !replaced
        });
        let opened = if let Some(opened) = kept {
            opened
        } else {
            // Taken BEFORE the open: a file swapped in between is seen as changed by the
            // next request and opened again.
            let identity = file_identity(&self.path);
            Opened {
                db: open_library_database(&self.path)?,
                identity,
            }
        };
        let result = use_db(&opened.db);
        *slot = Some(opened);
        Ok(result)
    }

    /// Answers one library request, opening the database first if it is not open yet.
    ///
    /// A database that cannot be opened is logged in full and answered with the same
    /// generic [`LibraryResponse::Error`] a failed query gets; the connection stays
    /// usable for every other request. A handle without a library ([`Self::absent`])
    /// answers the plain "no library" error, without a log line per request.
    #[must_use]
    pub fn handle(&self, request: &LibraryRequest) -> LibraryResponse {
        if self.absent {
            return handlers::no_library();
        }
        match self.with_database(|db| handle_request(request, db)) {
            Ok(response) => response,
            Err(message) => {
                tracing::warn!("connection {:?}: {message}", self.peer);
                handlers::server_error()
            }
        }
    }
}
