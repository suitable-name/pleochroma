//! Revision fencing for recovery snapshots of one installed editor document.

use super::{
    catalogue::CatalogueSaves,
    design_paths::{epoch_id_of_snapshot, versioned_autosave_file_name},
};
use crate::{
    gui::editor::state::fresh_design_uuid,
    live_marker::LiveMarker,
    publish::{FileVersion, Published, StagedFile, stage_bytes},
};
use pleochroma_vault::db::sqlite::MaterialsRevision;
use std::{
    collections::{BTreeSet, HashMap},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError, TryLockError},
};

/// Both components advance monotonically within an installed document. Metadata edits
/// advance independently of the geometry generation used by solve caches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::gui::editor) struct ContentRevision {
    pub(in crate::gui::editor) geometry: u64,
    pub(in crate::gui::editor) metadata: u64,
}

pub(in crate::gui::editor) struct DocumentEpoch {
    id: String,
    pub(super) catalogue: CatalogueSaves,
    revisions: Mutex<RecoveryRevisions>,
    /// The version of each file this document was opened from or saved to, as it left it.
    own_files: Mutex<HashMap<PathBuf, FileVersion>>,
}

/// What one recovery snapshot holds: the document's content, and the edition of the custom
/// materials its file takes its material data from. A stored material or color pattern moves
/// the edition without any design edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RecoveryKey {
    content: ContentRevision,
    materials: u64,
}

#[derive(Default)]
struct RecoveryRevisions {
    pending: BTreeSet<RecoveryKey>,
    covered: Option<ContentRevision>,
    published: Option<PublishedSnapshot>,
    /// Says that this instance owns its snapshots; held while there is one or one is on its way.
    own_marker: Option<LiveMarker>,
    /// The document is gone: nothing is published any more.
    ended: bool,
    /// The library's materials revision as last seen, and how often it has differed.
    materials_seen: Option<MaterialsRevision>,
    materials_edition: u64,
}

/// The snapshot of a document that is on disk.
struct PublishedSnapshot {
    key: RecoveryKey,
    file: RecoveryFile,
    /// The marker of a leftover this document has taken over; the others have the document's
    /// own. Declared after `file`, which is removed before the marker goes.
    owner: Option<LiveMarker>,
}

impl Default for DocumentEpoch {
    fn default() -> Self {
        Self {
            id: fresh_design_uuid(),
            catalogue: CatalogueSaves::default(),
            revisions: Mutex::default(),
            own_files: Mutex::default(),
        }
    }
}

impl DocumentEpoch {
    pub(super) fn rebind_catalogue_edit(
        &self,
        journal: &pleochroma_vault::db::sqlite::OwnWrites,
        before: &crate::gui::library::row_write::RowRevision,
        after: &crate::gui::library::row_write::RowRevision,
        vault: &crate::gui::vault_write::VaultIdentity,
    ) -> bool {
        self.catalogue.rebind_edit(journal, before, after, vault)
    }

    /// See [`CatalogueSaves::carry`].
    pub(super) fn carry_catalogue_entry(&self, from: ContentRevision, to: ContentRevision) {
        self.catalogue.carry(from, to);
    }

    pub(in crate::gui::editor) fn seed_catalogue_source(
        &self,
        source: super::CatalogueSource,
        loaded: Option<ContentRevision>,
    ) {
        self.catalogue.seed(source, loaded);
    }

    /// See [`CatalogueSaves::seed_if_unbound`].
    pub(in crate::gui::editor) fn seed_catalogue_source_if_unbound(
        &self,
        source: super::CatalogueSource,
        loaded: Option<ContentRevision>,
    ) -> bool {
        self.catalogue.seed_if_unbound(source, loaded)
    }

    /// See [`CatalogueSaves::source`].
    pub(super) fn catalogue_source(&self) -> Option<super::CatalogueSource> {
        self.catalogue.source()
    }

    /// [`Self::carry_catalogue_entry`] for the tests outside `native_io`.
    #[cfg(test)]
    pub(in crate::gui::editor) fn carry_for_test(
        &self,
        from: ContentRevision,
        to: ContentRevision,
    ) {
        self.carry_catalogue_entry(from, to);
    }

    /// See [`CatalogueSaves::entry_in_step`].
    pub(in crate::gui::editor) fn catalogue_entry_in_step(
        &self,
        current: ContentRevision,
        dirty: bool,
    ) -> Option<super::CatalogueSource> {
        self.catalogue.entry_in_step(current, dirty)
    }

    /// The exact source for a saved scene or an unedited scene installed from validated vault geometry.
    pub(in crate::gui::editor) fn measurable_catalogue_entry(
        &self,
        revision: ContentRevision,
    ) -> Option<super::CatalogueSource> {
        self.catalogue.measured_entry_at(revision)
    }

    /// The vault revision produced by saving this exact installed document scene.
    pub(in crate::gui::editor) fn saved_catalogue_entry(
        &self,
        revision: ContentRevision,
    ) -> Option<super::CatalogueSource> {
        self.catalogue.saved_entry_at(revision)
    }

    pub(super) const fn id(&self) -> &str {
        self.id.as_str()
    }

    /// The file at `path` is this document's own, as it is in `version`: opened from it or
    /// saved to it.
    pub(super) fn remember_file(&self, path: &Path, version: FileVersion) {
        self.own_files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.to_path_buf(), version);
    }

    /// The version this document last read or wrote at `path`.
    #[must_use]
    pub(super) fn own_version(&self, path: &Path) -> Option<FileVersion> {
        self.own_files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(path)
            .cloned()
    }

    /// Register the captured revision before launching the writer. Dirty ticks with no
    /// further edits and no stored material share the same pending or published snapshot.
    /// `materials` is the library's materials revision, `None` when it cannot be asked now.
    pub(super) fn snapshot(
        self: &Arc<Self>,
        directory: &Path,
        design_uuid: &str,
        schedule_name: Option<&str>,
        revision: ContentRevision,
        materials: Option<MaterialsRevision>,
    ) -> Option<RecoveryWrite> {
        let mut revisions = self
            .revisions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if materials.is_some() && materials != revisions.materials_seen {
            revisions.materials_seen = materials;
            revisions.materials_edition += 1;
        }
        let key = RecoveryKey {
            content: revision,
            materials: revisions.materials_edition,
        };
        if revisions.is_obsolete(key) || !revisions.pending.insert(key) {
            return None;
        }
        drop(revisions);
        let path = directory.join(versioned_autosave_file_name(
            schedule_name,
            design_uuid,
            &self.id,
            revision,
            key.materials,
        ));
        Some(RecoveryWrite {
            epoch: Arc::clone(self),
            key,
            path,
        })
    }

    /// Called only after the Save's file has been published, or when the design is clean. The
    /// same lock gates autosave's rename and the deletion so an older staged snapshot cannot
    /// reappear. `false` when the file could not be removed.
    pub(super) fn cover(&self, revision: ContentRevision) -> bool {
        let mut revisions = self
            .revisions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        revisions.covered = revisions.covered.max(Some(revision));
        if let Some(published) = &revisions.published
            && published.key.content <= revision
        {
            if !published.file.remove_if_unchanged() {
                return false;
            }
            revisions.published = None;
        }
        revisions.let_marker_go();
        true
    }

    /// The document is gone, saved or discarded: its snapshot goes, and none is written after
    /// this. Touches the disk. `false` when the file could not be removed; call it again then.
    pub(super) fn end(&self) -> bool {
        let mut revisions = self
            .revisions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        revisions.ended = true;
        if let Some(published) = &revisions.published {
            if !published.file.remove_if_unchanged() {
                return false;
            }
            revisions.published = None;
        }
        revisions.let_marker_go();
        true
    }

    /// Whether [`Self::end`] or [`Self::cover`] has something to remove. Does not wait: `true`
    /// while a worker holds the lock.
    pub(super) fn has_snapshot(&self) -> bool {
        let revisions = match self.revisions.try_lock() {
            Ok(revisions) => revisions,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return true,
        };
        revisions.published.is_some() || !revisions.pending.is_empty()
    }

    /// Forgets a published snapshot whose file is gone, so that the next look writes it again.
    /// Reads the disk; for a worker.
    pub(super) fn forget_vanished(&self) -> bool {
        let path = self
            .revisions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .published
            .as_ref()
            .map(|published| published.file.path().to_path_buf());
        let Some(path) = path else {
            return false;
        };
        // The disk is asked without the lock: the window thread waits for it in `snapshot`.
        if !matches!(FileVersion::read(&path), Ok(None)) {
            return false;
        }
        let mut revisions = self
            .revisions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let still_that_one = revisions
            .published
            .as_ref()
            .is_some_and(|published| published.file.path() == path);
        if still_that_one {
            revisions.published = None;
            revisions.let_marker_go();
        }
        still_that_one
    }

    /// Makes the leftover this document was recovered from its published snapshot, so that a
    /// Save, a newer snapshot and the end of the document remove it.
    pub(super) fn adopt(&self, leftover: AdoptedRecovery, revision: ContentRevision) {
        let mut revisions = self
            .revisions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let key = RecoveryKey {
            content: revision,
            materials: revisions.materials_edition,
        };
        revisions.published = Some(PublishedSnapshot {
            key,
            file: leftover.file,
            owner: leftover.owner,
        });
    }
}

impl RecoveryRevisions {
    fn is_obsolete(&self, key: RecoveryKey) -> bool {
        self.ended
            || self.covered.is_some_and(|saved| key.content <= saved)
            || self
                .published
                .as_ref()
                .is_some_and(|published| key <= published.key)
    }

    /// Lets the marker go when no snapshot of this document is left and none is on its way.
    fn let_marker_go(&mut self) {
        if self.published.is_none() && self.pending.is_empty() {
            self.own_marker = None;
        }
    }
}

/// Ownership of one pending revision. Failure or unwind lets a later timer tick retry.
pub(super) struct RecoveryWrite {
    epoch: Arc<DocumentEpoch>,
    key: RecoveryKey,
    path: PathBuf,
}

impl RecoveryWrite {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn stage(&self, native_toml: &str) -> Result<StagedFile, String> {
        stage_recovery(&self.path, native_toml)
    }

    pub(super) fn publish(&self, staged: StagedFile) -> Result<(), String> {
        let mut revisions = self
            .epoch
            .revisions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if revisions.is_obsolete(self.key) {
            return Ok(());
        }
        // Held before the file appears: another instance asks only about files it sees.
        if revisions.own_marker.is_none()
            && let Some(folder) = self.path.parent()
        {
            match LiveMarker::hold(folder, self.epoch.id()) {
                Ok(marker) => revisions.own_marker = Some(marker),
                // Recovery is worth more than the marker.
                Err(error) => {
                    tracing::warn!(%error, "The recovery file is not marked as in use");
                }
            }
        }
        let published = staged.publish_new(&self.path).map_err(|error| {
            format!(
                "Failed to publish recovery file {}: {error}",
                self.path.display()
            )
        })?;
        let durable = published.is_durable();
        let previous = revisions.published.replace(PublishedSnapshot {
            key: self.key,
            file: RecoveryFile { published },
            owner: None,
        });
        drop(revisions);
        if durable
            && let Some(older) = previous
        {
            older.file.remove_if_unchanged();
            // The file goes first, the marker of an adopted leftover second.
            drop(older.owner);
        }
        Ok(())
    }
}

impl Drop for RecoveryWrite {
    fn drop(&mut self) {
        let mut revisions = self
            .epoch
            .revisions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        revisions.pending.remove(&self.key);
        // A write that was covered meanwhile or could not be published leaves no snapshot.
        revisions.let_marker_go();
    }
}

pub(super) fn stage_recovery(path: &Path, text: &str) -> Result<StagedFile, String> {
    stage_bytes(path, text.as_bytes())
}

/// What became of a recovery file the cutter asked to delete.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::gui::editor) enum Removal {
    /// Nothing is left under its path.
    Gone,
    /// Another file stands under its path now; it is kept.
    Changed,
    /// A running instance owns it; it is kept.
    InUse,
    /// It could not be removed, for this reason.
    Failed(String),
}

/// The observed file at a published or offered recovery path.
pub(in crate::gui::editor) struct RecoveryFile {
    published: Published,
}

impl RecoveryFile {
    pub(in crate::gui::editor) fn observe(path: PathBuf) -> io::Result<Self> {
        Published::observe(path).map(|published| Self { published })
    }

    pub(in crate::gui::editor) fn path(&self) -> &Path {
        self.published.path()
    }

    /// Removes a file the cutter asked to delete, unless a running instance owns it by now or
    /// another file has taken its place. Touches the disk.
    pub(in crate::gui::editor) fn remove_abandoned(&self) -> Removal {
        if let Some(id) = epoch_id_of_snapshot(self.path())
            && let Some(folder) = self.path().parent()
            && LiveMarker::is_held(folder, id)
        {
            return Removal::InUse;
        }
        match self.published.withdraw() {
            Ok(false) if fs::symlink_metadata(self.path()).is_ok() => Removal::Changed,
            Ok(_) => Removal::Gone,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Removal::Gone,
            Err(error) => Removal::Failed(error.to_string()),
        }
    }

    pub(in crate::gui::editor) fn remove_if_unchanged(&self) -> bool {
        match self.published.withdraw() {
            Ok(_) => true,
            Err(error) => {
                tracing::warn!(path = %self.path().display(), %error, "Could not remove covered recovery");
                false
            }
        }
    }
}

/// A leftover this instance has taken over. No other instance offers it while this lives.
pub(super) struct AdoptedRecovery {
    file: RecoveryFile,
    owner: Option<LiveMarker>,
}

/// Takes over the leftover at `path`. `None` when it lies outside `folder`, a running instance
/// owns it or it cannot be read. For a worker, before the file is read.
pub(super) fn adopt_leftover(path: &Path, folder: &Path) -> Option<AdoptedRecovery> {
    let parent = fs::canonicalize(path.parent()?).ok()?;
    if parent != fs::canonicalize(folder).ok()? {
        return None;
    }
    let owner = match epoch_id_of_snapshot(path) {
        Some(id) => {
            if LiveMarker::is_held(folder, id) {
                return None;
            }
            Some(LiveMarker::hold(folder, id).ok()?)
        }
        None => None,
    };
    let file = RecoveryFile::observe(path.to_path_buf()).ok()?;
    Some(AdoptedRecovery { file, owner })
}

#[cfg(test)]
mod tests {
    use super::{ContentRevision, DocumentEpoch, RecoveryWrite};
    use crate::{gui::editor::state::fresh_design_uuid, publish::FileVersion};
    use std::{fs, path::Path, sync::Arc, sync::mpsc, thread};

    const REVISION: ContentRevision = ContentRevision {
        geometry: 1,
        metadata: 0,
    };

    fn pending(epoch: &Arc<DocumentEpoch>, folder: &Path) -> RecoveryWrite {
        epoch
            .snapshot(folder, &fresh_design_uuid(), Some("a.asc"), REVISION, None)
            .expect("a snapshot")
    }

    fn published(folder: &Path) -> Arc<DocumentEpoch> {
        let epoch = Arc::new(DocumentEpoch::default());
        let write = pending(&epoch, folder);
        write
            .publish(write.stage("text").expect("stage"))
            .expect("publish");
        epoch
    }

    fn entries(folder: &Path) -> usize {
        fs::read_dir(folder).expect("list").count()
    }

    #[test]
    fn ending_a_document_answers_whether_the_file_went() {
        let folder = tempfile::tempdir().expect("folder");
        let dir = folder.path();

        let never = Arc::new(DocumentEpoch::default());
        assert!(!never.has_snapshot());
        assert!(never.end());

        let one = published(dir);
        assert!(one.has_snapshot());
        assert!(one.end());
        assert!(!one.has_snapshot());
        assert!(one.end(), "twice");
        assert_eq!(entries(dir), 0);

        let by_hand = published(dir);
        for entry in fs::read_dir(dir).expect("list").flatten() {
            if entry.path().extension().is_some_and(|end| end == "psdd") {
                fs::remove_file(entry.path()).expect("delete");
            }
        }
        assert!(by_hand.end());

        let waiting = Arc::new(DocumentEpoch::default());
        let write = pending(&waiting, dir);
        assert!(waiting.has_snapshot(), "a write is on its way");
        drop(write);
        assert!(!waiting.has_snapshot());

        let locked = Arc::new(DocumentEpoch::default());
        let holder = Arc::clone(&locked);
        let (held, is_held) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let worker = thread::spawn(move || {
            let _revisions = holder.revisions.lock().expect("lock");
            held.send(()).expect("report");
            released.recv().expect("wait");
        });
        is_held.recv().expect("the lock is held");
        assert!(locked.has_snapshot());
        release.send(()).expect("release");
        worker.join().expect("join");
    }

    #[cfg(unix)]
    #[test]
    fn a_removal_that_failed_is_repeated() {
        use crate::gui::editor::native_io::recovery_cleanup;
        use std::os::unix::fs::PermissionsExt as _;

        let folder = tempfile::tempdir().expect("folder");
        let dir = folder.path();
        let mode = |mode| fs::set_permissions(dir, fs::Permissions::from_mode(mode));
        let epoch = published(dir);
        mode(0o500).expect("read only");
        if fs::write(dir.join("probe"), b"x").is_ok() {
            eprintln!("left out: this process writes into a read-only folder");
            mode(0o700).expect("writable");
            return;
        }
        assert!(!epoch.end());
        let duties = recovery_cleanup::Duties::default();
        duties.push(recovery_cleanup::Duty::Ended(Arc::clone(&epoch)));
        recovery_cleanup::run_due(&duties);
        assert!(duties.waits());
        mode(0o700).expect("writable");
        recovery_cleanup::run_due(&duties);
        assert!(!duties.waits());
        assert_eq!(entries(dir), 0);
    }

    fn written(path: &Path, bytes: &str) -> FileVersion {
        fs::write(path, bytes).expect("write");
        FileVersion::read(path).expect("read").expect("a file")
    }

    #[test]
    fn a_document_remembers_each_of_its_files() {
        let folder = tempfile::tempdir().expect("folder");
        let a = folder.path().join("a.psdd");
        let b = folder.path().join("b.psdd");
        let epoch = DocumentEpoch::default();
        let first = written(&a, "a");
        epoch.remember_file(&a, first.clone());
        let other = written(&b, "b");
        epoch.remember_file(&b, other.clone());
        let second = written(&a, "a, longer");
        assert_ne!(first, second);
        epoch.remember_file(&a, second.clone());

        assert_eq!(epoch.own_version(&a), Some(second));
        assert_eq!(epoch.own_version(&b), Some(other));
        assert_eq!(epoch.own_version(&folder.path().join("c.psdd")), None);
        assert_eq!(DocumentEpoch::default().own_version(&a), None);
    }
}
