//! The design library reached off the window thread.
//!
//! A callback of a window asks here and returns: [`read`] for a short read, [`write`] for a
//! write. The work gets a [`Vault`] on a thread of the desk, and `done` runs on the window
//! thread with the answer. One thread serves all writes, so they run in the order they were
//! asked for; a second one serves the short reads, each through a connection of its own, so a
//! read never waits for a writer. A worker that runs anyway takes a [`Vault`] of its own with
//! [`vault`].
//!
//! The desk belongs to the window: [`install`] puts it up where the library handle is made,
//! and it goes with the window. It also holds the identity of the library file behind that
//! handle ([`expected_identity`]), which every checked edit compares with.

use crate::gui::{
    background::{Asked, Lost, OrderedWorker, Reply},
    vault_write::{VaultIdentity, VaultWriter},
    window_local::window_local,
    window_thread,
};
use anyhow::Context as _;
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex, PoisonError};

/// The identity of the library file behind a handle, or why it has none.
type Identity = Result<Arc<VaultIdentity>, String>;

fn identify(db: &Database) -> Identity {
    VaultWriter::bind(db)
        .map(|writer| writer.identity())
        .map_err(|error| format!("{error:#}"))
}

/// The library as a worker sees it. There is no guard to hold.
#[derive(Clone)]
pub struct Vault {
    db: Arc<Mutex<Database>>,
    read_path: Option<String>,
    /// Shared by the clones.
    identity: Arc<Mutex<Identity>>,
}

impl Vault {
    fn opened(db: Arc<Mutex<Database>>, read_path: Option<String>) -> Self {
        let mut vault = Self {
            db,
            read_path,
            identity: Arc::new(Mutex::new(Err(String::new()))),
        };
        // Not [`Vault::write`]: the handle was just made and no worker has it yet, so nothing
        // can be waited for here.
        let found = vault.with_handle(identify);
        vault.identity = Arc::new(Mutex::new(found));
        vault
    }

    fn held(&self) -> Identity {
        self.identity
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Keeps the identity of `db`, or why it has none, unless an identity is held.
    fn identify_from(&self, db: &Database) {
        if self.held().is_err() {
            let found = identify(db);
            *self
                .identity
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = found;
        }
    }

    /// Looks again for the identity of a library that has none yet. It may wait, so it runs
    /// on a worker only.
    pub(in crate::gui) fn identify_again(&self) {
        if self.held().is_err() {
            self.write(|db| self.identify_from(db));
        }
    }

    /// A connection of its own for this one call: never waits for a writer. Do not ask it for
    /// a revision, which has a meaning on the shared handle only.
    pub(crate) fn read<T>(&self, work: impl FnOnce(&Database) -> T) -> T {
        window_thread::note_blocking("a library read");
        Database::with_read_connection_for(self.read_path.as_deref(), &self.db, work)
    }

    /// The shared handle: may wait for a worker that holds it, and takes over a poisoned
    /// lock.
    pub(crate) fn write<T>(&self, work: impl FnOnce(&Database) -> T) -> T {
        window_thread::note_blocking("a library write");
        self.with_handle(work)
    }

    fn with_handle<T>(&self, work: impl FnOnce(&Database) -> T) -> T {
        work(&self.db.lock().unwrap_or_else(PoisonError::into_inner))
    }

    #[cfg(test)]
    pub(crate) fn for_test(db: Arc<Mutex<Database>>, read_path: Option<String>) -> Self {
        Self::opened(db, read_path)
    }
}

/// The library of one window and the two threads that serve it.
struct Desk {
    vault: Option<Vault>,
    reads: OrderedWorker,
    writes: OrderedWorker,
}

impl Default for Desk {
    fn default() -> Self {
        Self {
            vault: None,
            reads: OrderedWorker::new_for_view("vault-read"),
            writes: OrderedWorker::new_for_view("vault-write"),
        }
    }
}

impl Desk {
    /// Queues a read; it is skipped, and answered with `None`, when `asked` is not wanted any
    /// more by the time its turn comes.
    fn read<T: Send + 'static>(
        &self,
        asked: Asked,
        work: impl FnOnce(&Vault) -> T + Send + 'static,
        reply: Reply<Option<T>>,
    ) {
        let Some(vault) = self.vault.clone() else {
            reply.fail(Lost::Closed);
            return;
        };
        self.reads
            .submit(reply, move || asked.still_wanted().then(|| work(&vault)));
    }

    /// Queues a write behind the ones asked for before it.
    fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Vault) -> T + Send + 'static,
        reply: Reply<T>,
    ) {
        let Some(vault) = self.vault.clone() else {
            reply.fail(Lost::Closed);
            return;
        };
        self.writes.submit(reply, move || work(&vault));
    }
}

/// What the answer of a read is for the one who asked: nothing when it is not wanted any more
/// or was skipped.
fn wanted_answer<T>(asked: &Asked, answer: Result<Option<T>, Lost>) -> Option<Result<T, Lost>> {
    if !asked.still_wanted() {
        return None;
    }
    answer.transpose()
}

window_local! {
    static DESK: Desk, holds: |desk| desk.vault.is_some();
}

/// Puts the desk up for the window's library handle `db`.
pub fn install(db: &Arc<Mutex<Database>>) {
    let vault = Vault::opened(Arc::clone(db), crate::gui::reader_path());
    DESK.with_mut(|desk| desk.vault = Some(vault));
}

/// The library for a worker of its own; `None` before [`install`].
pub fn vault() -> Option<Vault> {
    DESK.with(|desk| desk.vault.clone())
}

/// The identity of the library file the window works on.
///
/// # Errors
///
/// Why it has none, or that no library is open.
pub(in crate::gui) fn expected_identity() -> anyhow::Result<Arc<VaultIdentity>> {
    let vault = vault().context("No library is open")?;
    vault.held().map_err(anyhow::Error::msg)
}

/// A short read. `done` is not called when `asked` is not wanted any more.
pub fn read<W, T>(
    window: &W,
    asked: Asked,
    work: impl FnOnce(&Vault) -> T + Send + 'static,
    done: impl FnOnce(&W, Result<T, Lost>) + 'static,
) where
    W: ComponentHandle + 'static,
    T: Send + 'static,
{
    let check = asked.clone();
    let reply = Reply::expect(window, move |window: &W, answer| {
        if let Some(answer) = wanted_answer(&check, answer) {
            done(window, answer);
        }
    });
    DESK.with(|desk| desk.read(asked, work, reply));
}

/// A write. All writes run in the order they were asked for, none is skipped, and `done`
/// comes while the window lives.
pub fn write<W, T>(
    window: &W,
    work: impl FnOnce(&Vault) -> T + Send + 'static,
    done: impl FnOnce(&W, Result<T, Lost>) + 'static,
) where
    W: ComponentHandle + 'static,
    T: Send + 'static,
{
    DESK.with(|desk| desk.write(work, Reply::expect(window, done)));
}

#[cfg(test)]
mod tests;
