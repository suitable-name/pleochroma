//! Checked catalogue write-back after a native file has reached disk.

use super::{
    catalogue_atomic::{StagedCatalogue, url_collision},
    recovery::ContentRevision,
};
use crate::gui::{
    editor::state::EditorState,
    library::{
        own_writes,
        row_write::{self, RowRevision},
    },
    vault_write::{VaultIdentity, VaultWriter},
};
use anyhow::{Context, Result, ensure};
use pleochroma_vault::{
    db::sqlite::{Database, OwnWrites},
    local::{ImportedAsc, is_native_design_name, primary_design_attachment, stated_design_id},
    model::{entry::FullDiagramRecord, field_set::FieldSet},
};
use sha2::{Digest, Sha256};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex, PoisonError},
};

/// The outcome of [`CatalogueSaves::write`], used for the message of
/// [`finish_save_native_success`]. A plain update gets no extra toast; the other cases
/// are called out.
#[derive(Debug)]
pub(super) enum CatalogueWriteBack {
    /// The bound row, including its derived-cache invalidations, committed in place.
    UpdatedExisting,
    /// This design had no known source row -- a brand-new one was inserted.
    NewRow,
    /// This design's known `source_entry_id` no longer named a real row (deleted
    /// while the design was open) -- a brand-new row was inserted instead of an
    /// update, same as [`Self::NewRow`], but worth telling the cutter about.
    SourceRowGoneNewRowCreated,
    /// The design's catalogue url (`local://<file name>`) already belongs to a different
    /// catalogue design, so nothing was written. The upsert is keyed by url and would have
    /// renamed that design and replaced its angle table and attachments. `title` is that
    /// other design's title. The id returned with this outcome belongs to the other design,
    /// so a caller must not adopt it as this design's source row.
    UrlCollision { title: String },
}

pub(super) type CatalogueResult = Result<(i64, CatalogueWriteBack), String>;

/// The vault and exact row read when the document was installed or last saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::gui::editor) struct CatalogueSource {
    pub(in crate::gui::editor) row: RowRevision,
    vault: Arc<VaultIdentity>,
}

impl CatalogueSource {
    pub(in crate::gui::editor) fn capture(db: &Database, id: i64) -> Result<Option<Self>> {
        let writer = row_write::bind(db)?;
        writer.read(db, |conn| {
            row_write::check_entry_schema(conn)?;
            Ok(RowRevision::read(conn, id)?.map(|row| Self {
                row,
                vault: writer.identity(),
            }))
        })
    }

    /// The entry of `schedule_name`'s name family that holds exactly the design file with these
    /// bytes.
    pub(super) fn holding(
        db: &Database,
        schedule_name: &str,
        file: &[u8; 32],
    ) -> Result<Option<Self>> {
        for id in db.local_family_for_file_name(schedule_name)? {
            let Some(before) = Self::capture(db, id)? else {
                continue;
            };
            let Some(record) = db.get_diagram_with_design_files(id)? else {
                continue;
            };
            let equal = primary_design_attachment(&record.attached_files)
                .filter(|stored| is_native_design_name(&stored.name))
                .is_some_and(|stored| {
                    <[u8; 32]>::from(Sha256::digest(&stored.content)) == *file
                });
            if equal {
                return Ok(same_capture(&before, Self::capture(db, id)?));
            }
        }
        Ok(None)
    }

    pub(in crate::gui::editor) fn belongs_to(&self, vault: &VaultIdentity) -> bool {
        self.vault.as_ref() == vault
    }

    #[cfg(test)]
    pub(super) fn vault_for_test(&self) -> Arc<VaultIdentity> {
        Arc::clone(&self.vault)
    }

    pub(in crate::gui::editor) fn is_current(&self, db: &Database) -> Result<bool> {
        Ok(self.current_row(db)?.is_some())
    }

    /// The row as it is now, while it still holds the design of this revision: unchanged, or
    /// changed only by writes this window recorded as its own (see
    /// `gui::library::own_writes`). `None` for another vault, a row another window, program or
    /// sync wrote, a replaced design and a deleted row.
    pub(in crate::gui::editor) fn current_row(&self, db: &Database) -> Result<Option<RowRevision>> {
        if row_write::bind(db)?.identity() != self.vault {
            return Ok(None);
        }
        own_writes::current_since(db, &self.row)
    }
}

/// `after` when it equals `before`; `None` when a write came between the two captures.
pub(super) fn same_capture(
    before: &CatalogueSource,
    after: Option<CatalogueSource>,
) -> Option<CatalogueSource> {
    after.filter(|after| after == before)
}

/// The library row, at the revision this editor loaded or last saved, that holds the design
/// `state` shows now.
///
/// `None` for a design without a row, one with unsaved design edits, and one whose row was not
/// written by the last save. A library edit of this window marks the design unsaved (its file is
/// behind the row) but leaves the row holding the design, so it still has one.
///
/// A result computed from the open design (its RI range, its tilt curves) is stored only
/// against this revision. The revision is the one of the load or the save, never the
/// one the row has when the computation starts: another window or program may have written the
/// row since, and then the row holds another design.
pub(in crate::gui::editor) fn saved_catalogue_source(
    state: &EditorState,
) -> Option<CatalogueSource> {
    let source = state
        .document_epoch()
        .catalogue_entry_in_step(state.content_revision(), state.is_dirty())?;
    (state.source_entry_id == Some(source.row.id)).then_some(source)
}

/// The library row a save takes the design's title, marks and files from.
#[derive(Clone)]
pub(in crate::gui::editor) enum DesignRow {
    /// The design has no library row.
    None,
    /// It has a row id, but no revision this window has read or written.
    Unconfirmed,
    /// It has a row at a revision this window knows.
    Bound(CatalogueSource),
}

/// The [`DesignRow`] of the design `state` shows. It does no disk work.
pub(in crate::gui::editor) fn design_row(state: &EditorState) -> DesignRow {
    let Some(id) = state.source_entry_id else {
        return DesignRow::None;
    };
    match state.document_epoch().catalogue_source() {
        Some(source) if source.row.id == id => DesignRow::Bound(source),
        _ => DesignRow::Unconfirmed,
    }
}

/// Write-back ordering and publication binding for a single installed document.
#[derive(Default)]
pub(super) struct CatalogueSaves {
    /// Only detached catalogue workers take this gate. UI receivers read state below.
    writer: Mutex<()>,
    state: Mutex<CatalogueSaveState>,
}

#[derive(Default)]
struct CatalogueSaveState {
    newest: u64,
    source: Option<CatalogueSource>,
    saved: Option<SavedCatalogue>,
    loaded: Option<ContentRevision>,
    /// The document revision at which the bound row holds the design. Unlike `saved` and
    /// `loaded` it survives a library edit of this window.
    holds: Option<ContentRevision>,
    /// Checked predecessor of the last Save. Its edit reply may still be in flight.
    predecessor: Option<RowRevision>,
}

#[derive(Clone, Copy)]
struct SavedCatalogue {
    content_revision: ContentRevision,
    file_content: [u8; 32],
}

pub(super) struct SavedFiles<'a> {
    pub(super) asc_filename: &'a str,
    pub(super) asc_text: &'a str,
    pub(super) design_filename: &'a str,
    pub(super) design_text: &'a str,
}

impl SavedFiles<'_> {
    fn fingerprint(&self) -> [u8; 32] {
        let mut digest = Sha256::new();
        for part in [
            self.asc_filename,
            self.asc_text,
            self.design_filename,
            self.design_text,
        ] {
            digest.update(part.len().to_le_bytes());
            digest.update(part.as_bytes());
        }
        digest.finalize().into()
    }
}

impl CatalogueSaves {
    pub(super) fn seed(&self, source: CatalogueSource, loaded: Option<ContentRevision>) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.source = Some(source);
        state.loaded = loaded;
        state.holds = loaded;
        state.saved = None;
        state.predecessor = None;
    }

    /// Seeds the binding unless there is one already or a save has begun: that save would not
    /// record its new row revision over a binding that appeared meanwhile.
    pub(super) fn seed_if_unbound(
        &self,
        source: CatalogueSource,
        loaded: Option<ContentRevision>,
    ) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.source.is_some() || state.newest > 0 {
            return false;
        }
        state.source = Some(source);
        state.loaded = loaded;
        state.holds = loaded;
        state.saved = None;
        true
    }

    /// The library row this document is bound to, at the revision last read or written.
    pub(super) fn source(&self) -> Option<CatalogueSource> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.source.clone()
    }

    /// The bound row while it holds the design of revision `current`, or (for a design without
    /// unsaved edits, `dirty` false) the loaded or the last saved design; `None` after a save
    /// that did not write it.
    pub(super) fn entry_in_step(
        &self,
        current: ContentRevision,
        dirty: bool,
    ) -> Option<CatalogueSource> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state
            .holds
            .is_some_and(|held| held == current || !dirty)
            .then(|| state.source.clone())
            .flatten()
    }

    /// A library edit of this window moved the document from revision `from` to `to` without
    /// changing the design: a row that held it at `from` holds it at `to`.
    pub(super) fn carry(&self, from: ContentRevision, to: ContentRevision) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.holds == Some(from) {
            state.holds = Some(to);
        }
    }

    pub(super) fn measured_entry_at(&self, revision: ContentRevision) -> Option<CatalogueSource> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        (state.loaded == Some(revision)
            || state
                .saved
                .as_ref()
                .is_some_and(|saved| saved.content_revision == revision))
        .then(|| state.source.clone())
        .flatten()
    }

    pub(super) fn rebind_edit(
        &self,
        journal: &OwnWrites,
        before: &RowRevision,
        after: &RowRevision,
        vault: &VaultIdentity,
    ) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(binding) = state.source.as_mut().filter(|binding| binding.belongs_to(vault)) else {
            return false;
        };
        if own_writes::follows_in(journal, &binding.row, before) {
            binding.row = after.clone();
            state.predecessor = None;
        } else if !state
            .predecessor
            .as_ref()
            .is_some_and(|prior| own_writes::follows_in(journal, after, prior))
        {
            return false;
        }
        // A late reply for the checked predecessor still dirties the file. The Save has
        // installed its successor, so leave that newer binding in place.
        state.saved = None;
        state.loaded = None;
        true
    }

    pub(super) fn saved_entry_at(&self, revision: ContentRevision) -> Option<CatalogueSource> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state
            .saved
            .as_ref()
            .filter(|saved| saved.content_revision == revision)?;
        state.source.clone()
    }

    pub(super) fn write(
        &self,
        db: &Arc<Mutex<Database>>,
        order: u64,
        revision: ContentRevision,
        source_id: Option<i64>,
        files: &SavedFiles<'_>,
    ) -> Option<CatalogueResult> {
        let _writer_order = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        let fingerprint = files.fingerprint();
        let (source, retry, same_design) = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.newest >= order {
                return None;
            }
            state.newest = order;
            (
                state.source.clone(),
                state
                    .saved
                    .as_ref()
                    .is_some_and(|saved| saved.file_content == fingerprint),
                state.holds == Some(revision),
            )
        };
        let saved = SavedCatalogue { content_revision: revision, file_content: fingerprint };
        let result = catch_unwind(AssertUnwindSafe(|| {
            if let Some(source) = &source {
                if retry {
                    let db = db.lock().unwrap_or_else(PoisonError::into_inner);
                    if source.is_current(&db).map_err(|error| error.to_string())? {
                        return Ok(self.land_commit(
                            Some(source), None, saved,
                            Ok(((source.row.id, CatalogueWriteBack::UpdatedExisting),
                                Some(source.clone()))),
                        ));
                    }
                }
            } else if source_id.is_some() {
                return Err("The library design this file belongs to could not be confirmed. Load it again before saving".to_owned());
            }
            // A new own revision requires fresh staging. Limit the work if edits keep arriving.
            for _ in 0..3 {
                let staged = StagedWriteBack::prepare(db, source.as_ref(), files)?;
                let result = {
                    let db = db.lock().unwrap_or_else(PoisonError::into_inner);
                    self.commit_staged(&db, &staged, source.as_ref(), same_design, saved)?
                };
                if let Some(result) = result {
                    return Ok(result);
                }
            }
            Err("This window is still editing the library design. Save again once its edits finish".to_owned())
        })).unwrap_or_else(|_| Err("The update stopped unexpectedly. Save again to repeat it".to_owned()));
        Some(result.unwrap_or_else(|error| {
            self.land_commit(source.as_ref(), None, saved, Err(error))
        }))
    }

    fn commit_staged(
        &self,
        db: &Database,
        staged: &StagedWriteBack,
        source: Option<&CatalogueSource>,
        same_design: bool,
        saved: SavedCatalogue,
    ) -> Result<Option<CatalogueResult>, String> {
        if source.is_some() && staged.has_own_successor(db)? {
            return Ok(None);
        }
        let result = staged.commit(db, source, same_design);
        let predecessor = staged.own.clone().map(|row| (row, db.own_writes()));
        // A later edit can only acquire the shared vault once the committed binding is installed.
        Ok(Some(self.land_commit(source, predecessor, saved, result)))
    }

    fn land_commit(
        &self,
        source: Option<&CatalogueSource>,
        predecessor: Option<(RowRevision, OwnWrites)>,
        saved: SavedCatalogue,
        result: BoundCatalogueResult,
    ) -> CatalogueResult {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let rebound_to_predecessor = matches!(
            (&state.source, &predecessor, &result),
            (Some(current), Some((before, journal)), Ok((_, Some(after))))
                if current.belongs_to(&after.vault)
                    && own_writes::follows_in(journal, &current.row, before)
        );
        if state.source.as_ref() != source && !rebound_to_predecessor {
            return result.map(|(outcome, _)| outcome);
        }
        // Invalidate a prior scene binding on failure or collision. Keep its source so a
        // failed Save cannot later attach itself to a different row.
        state.saved = None;
        state.loaded = None;
        state.holds = None;
        state.predecessor = None;
        let outcome = result.map(|(outcome, binding)| {
            if let Some(binding) = binding {
                state.source = Some(binding);
                state.holds = Some(saved.content_revision);
                state.saved = Some(saved);
                // Only a Save over its already bound row can accept that row's late edit.
                if source.is_some() {
                    state.predecessor = predecessor.map(|(row, _)| row);
                }
            }
            outcome
        });
        drop(state);
        outcome
    }
}

type CommittedCatalogue = ((i64, CatalogueWriteBack), Option<CatalogueSource>);
type BoundCatalogueResult = std::result::Result<CommittedCatalogue, String>;

pub(super) fn prepare_catalogue(files: &SavedFiles<'_>) -> std::result::Result<ImportedAsc, String> {
    let SavedFiles {
        asc_filename,
        asc_text,
        design_filename,
        design_text,
    } = *files;
    // Parse and measure run inside `background::guarded`, as in a `.asc` import, because the
    // measurement reaches into `pleochroma`'s geometry code. A catalogue error is reported
    // separately from the already published file.
    let parsed =
        match crate::gui::background::guarded("measuring a saved design for the library", || {
            pleochroma_vault::local::import_asc(
                asc_filename,
                asc_text,
                Some((design_filename, design_text.as_bytes())),
            )
            .map_err(|e| e.to_string())
            .and_then(|mut parsed| {
                // The design file just written carries the descriptive metadata and
                // the attachments (PDF, `.gem`, diagram image, ...): the row gets them
                // the way a re-import of the file would give them.
                let (file, blobs) = pleochroma_formats::native::design::parse_verified(design_text)
                    .map_err(|e| e.to_string())?;
                pleochroma_vault::local::apply_verified_design_file_meta(
                    &mut parsed,
                    design_filename,
                    &file,
                    &blobs,
                );
                crate::gui::library::local::apply_measured_metadata(&mut parsed.detail);
                Ok(parsed)
            })
        }) {
            Ok(Ok(parsed)) => parsed,
            Ok(Err(e)) => return Err(e),
            Err(panic_msg) => {
                return Err(format!(
                    "The design could not be measured ({panic_msg}). Save again to repeat the update"
                ));
            }
        };

    Ok(parsed)
}

struct CheckedWriteBack {
    parsed: ImportedAsc,
    supplied: FieldSet,
    identity: Arc<VaultIdentity>,
    own: Option<RowRevision>,
}

impl CheckedWriteBack {
    fn reconcile(
        db: &Database,
        source: Option<&CatalogueSource>,
        mut parsed: ImportedAsc,
    ) -> Result<Self, String> {
        let supplied = pleochroma_vault::local::supplied_fields(&parsed.entry, &parsed.detail);
        let (identity, own) =
            reconcile_source(db, source, &mut parsed).map_err(|error| format!("{error:#}"))?;
        if source.is_some() && own.is_some() {
            // These marks belong to the existing row. The file's snapshot predates any
            // removal made after preparation and must not put a removed mark back.
            parsed.extras.tags.clear();
            parsed.extras.ignored = false;
            parsed.extras.planner_excluded = false;
        }
        Ok(Self { parsed, supplied, identity, own })
    }

    fn stage(self) -> Result<StagedWriteBack, String> {
        let Self { parsed, supplied, identity, own } = self;
        let staged = StagedCatalogue::write(&parsed, supplied)
            .map_err(|error| format!("{error:#}"))?;
        Ok(StagedWriteBack { parsed, identity, own, staged })
    }
}

struct StagedWriteBack {
    parsed: ImportedAsc,
    identity: Arc<VaultIdentity>,
    own: Option<RowRevision>,
    staged: StagedCatalogue,
}

impl StagedWriteBack {
    fn prepare(
        db: &Mutex<Database>,
        source: Option<&CatalogueSource>,
        files: &SavedFiles<'_>,
    ) -> Result<Self, String> {
        let parsed = prepare_catalogue(files)?;
        let checked = {
            let db = db.lock().unwrap_or_else(PoisonError::into_inner);
            CheckedWriteBack::reconcile(&db, source, parsed)?
        };
        checked.stage()
    }

    fn has_own_successor(&self, db: &Database) -> Result<bool, String> {
        let Some(before) = &self.own else {
            return Ok(false);
        };
        let find = || {
            let writer = row_write::bind(db)?;
            if writer.identity().as_ref() != self.identity.as_ref() {
                return Ok(false);
            }
            let now = writer.read(db, |conn| RowRevision::read(conn, before.id))?;
            Ok(now.is_some_and(|now| now != *before && own_writes::follows(db, before, &now)))
        };
        find().map_err(|error: anyhow::Error| format!("{error:#}"))
    }

    fn commit(
        &self,
        db: &Database,
        source: Option<&CatalogueSource>,
        same_design: bool,
    ) -> BoundCatalogueResult {
        self.commit_checked(db, source, same_design).map_err(|error| format!("{error:#}"))
    }

    fn commit_checked(
        &self,
        db: &Database,
        source: Option<&CatalogueSource>,
        same_design: bool,
    ) -> Result<CommittedCatalogue> {
        let Self { parsed, identity, own, staged } = self;
        let mut writer = row_write::bind(db)?;
        ensure!(
            writer.identity().as_ref() == identity.as_ref(),
            "The library was replaced while the save was prepared"
        );
        let result = writer.write(db, |tx| {
            row_write::check_entry_schema(tx)?;
            if let Some(row) = own {
                row.require(tx)?;
            } else if let Some(source) = source {
                ensure!(
                    RowRevision::read(tx, source.row.id)?.is_none(),
                    "The design in the library changed"
                );
            }
            if let Some((existing_id, title)) =
                url_collision(tx, &parsed.entry.url, own.as_ref().map(|row| row.id))?
            {
                return Ok((
                    (
                        existing_id,
                        CatalogueWriteBack::UrlCollision { title },
                    ),
                    None,
                ));
            }
            staged.attach(tx)?;
            let row = staged.apply(tx, parsed, own.as_ref())?;
            let outcome = if own.is_some() {
                CatalogueWriteBack::UpdatedExisting
            } else if source.is_some() {
                CatalogueWriteBack::SourceRowGoneNewRowCreated
            } else {
                CatalogueWriteBack::NewRow
            };
            Ok((
                (row.id, outcome),
                Some(CatalogueSource {
                    row,
                    vault: Arc::clone(identity),
                }),
            ))
        });
        drop(writer);
        // Saving the unchanged design again leaves the row holding the same design.
        if same_design && let (Some(before), Ok((_, Some(after)))) = (own, &result) {
            own_writes::note(db, before, &after.row);
        }
        result
    }
}

fn reconcile_source(
    db: &Database,
    source: Option<&CatalogueSource>,
    parsed: &mut ImportedAsc,
) -> Result<(Arc<VaultIdentity>, Option<RowRevision>)> {
    let writer = row_write::bind(db)?;
    let identity = writer.identity();
    let Some(source) = source else {
        let own = own_entry_of(db, &writer, parsed)?;
        return Ok((identity, own));
    };
    ensure!(
        source.vault == identity,
        "The library was replaced since this design was opened"
    );
    let Some(row) = writer.read(db, |conn| RowRevision::read(conn, source.row.id))? else {
        return Ok((identity, None));
    };
    ensure!(
        own_writes::follows(db, &source.row, &row),
        "The design in the library was changed elsewhere. Load it again before saving to the library"
    );
    let existing = db
        .get_diagram_with_design_files(row.id)?
        .context("The design in the library changed")?;
    settle_on_row(parsed, &existing, &row)?;
    Ok((identity, Some(row)))
}

/// The entry of this file's name family that holds the same design, settled as a re-import;
/// `None` when there is none.
pub(super) fn own_entry_of(
    db: &Database,
    writer: &VaultWriter,
    parsed: &mut ImportedAsc,
) -> Result<Option<RowRevision>> {
    let Some(wanted) = stated_design_id(&parsed.detail.attached_files) else {
        return Ok(None);
    };
    let Some(file_name) = parsed.entry.url.strip_prefix("local://").map(str::to_owned) else {
        return Ok(None);
    };
    for id in db.local_family_for_file_name(&file_name)? {
        if let Some((row, existing)) = own_row(db, writer, id, &wanted)? {
            settle_on_row(parsed, &existing, &row)?;
            return Ok(Some(row));
        }
    }
    Ok(None)
}

/// Entry `id` with its design files, when its stored `.psdd` states the id `wanted`; `None`
/// for a row that is gone, has no `.psdd`, or states another id or none.
pub(super) fn own_row(
    db: &Database,
    writer: &VaultWriter,
    id: i64,
    wanted: &str,
) -> Result<Option<(RowRevision, FullDiagramRecord)>> {
    // The revision is read before the record: a write between the two fails the later
    // `require` of the row.
    let Some(row) = writer.read(db, |conn| RowRevision::read(conn, id))? else {
        return Ok(None);
    };
    let Some(existing) = db.get_diagram_with_design_files(id)? else {
        return Ok(None);
    };
    let found = stated_design_id(&existing.attached_files);
    Ok(found
        .is_some_and(|found| found.eq_ignore_ascii_case(wanted))
        .then_some((row, existing)))
}

/// Settles `parsed` against the entry it replaces, by the rules of a re-import. The entry
/// keeps its title.
fn settle_on_row(
    parsed: &mut ImportedAsc,
    existing: &FullDiagramRecord,
    row: &RowRevision,
) -> Result<()> {
    let outcome = pleochroma_vault::local::reconcile_import(
        &mut parsed.entry,
        &mut parsed.detail,
        Some(existing),
        false,
    );
    ensure!(
        outcome != pleochroma_vault::local::ImportTarget::OtherDesign,
        "The library holds a different design in this place now"
    );
    parsed.entry.title.clone_from(&row.title);
    Ok(())
}

#[cfg(test)]
pub(super) fn write_back_to_catalogue(
    db: &Arc<Mutex<Database>>,
    source_entry_id: Option<i64>,
    asc_filename: &str,
    asc_text: &str,
    design_filename: &str,
    design_text: &str,
) -> CatalogueResult {
    let source = if let Some(id) = source_entry_id {
        let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
        CatalogueSource::capture(&guard, id).map_err(|error| error.to_string())?
    } else {
        None
    };
    let staged = StagedWriteBack::prepare(
        db,
        source.as_ref(),
        &SavedFiles {
            asc_filename,
            asc_text,
            design_filename,
            design_text,
        },
    )?;
    staged
        .commit(&db.lock().unwrap_or_else(PoisonError::into_inner), source.as_ref(), false)
        .map(|(outcome, _)| outcome)
}

#[cfg(test)]
mod tests;
