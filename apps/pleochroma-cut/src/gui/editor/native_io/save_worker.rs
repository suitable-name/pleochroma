//! Native save preparation and publication, both detached from the editor.

use super::{
    catalogue::{DesignRow, SavedFiles},
    design_meta::{RowLook, prepare_design_extras, read_design_row},
    recovery::{ContentRevision, DocumentEpoch},
    save_finish::WriteNativeOutcome,
    save_helpers::{
        catalogue_asc_reusing_solve, custom_material_snapshot_for_save,
        design_file_text_remembering, stamp_of_row, stamp_source_entry_footnote,
    },
};
use crate::{
    gui::editor::state::DesignFileExtras,
    publish::{
        FileVersion, FinalTarget, Published, create_parent_folder, destination_problem,
        stage_bytes, version_behind,
        write_queue::{WriteRequest, destination},
    },
};
use pleochroma::{
    geometry::{meet_solver::SolvedTier, stone_metrics::ExternalProportions},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    Design,
    native::{CatalogueAsc, DesignExtras},
};
use pleochroma_editor::{embedded_material::normalize_save_material, session::SavePoint};
use pleochroma_vault::db::sqlite::Database;
use std::{
    fmt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// Where a Save writes.
pub(super) enum SaveDestination {
    /// The document's own file. Nobody is asked while it is as this document left it.
    Own(PathBuf),
    /// A file the cutter picked, as it was when the replacement was approved.
    Approved(FinalTarget),
}

impl SaveDestination {
    /// The file of either kind.
    #[must_use]
    pub(super) fn path(&self) -> &Path {
        match self {
            Self::Own(path) => path,
            Self::Approved(target) => target.path(),
        }
    }
}

/// Why a Save did not land.
pub(super) enum SaveFailure {
    Message(String),
    /// Another program changed the document's own file. Nothing was written.
    ChangedOnDisk {
        job: Box<NativeWriteJob>,
        found: FileVersion,
    },
}

impl From<String> for SaveFailure {
    fn from(message: String) -> Self {
        Self::Message(message)
    }
}

impl fmt::Debug for SaveFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Message(message) => f.debug_tuple("Message").field(message).finish(),
            Self::ChangedOnDisk { job, found } => f
                .debug_struct("ChangedOnDisk")
                .field("path", &job.destination.path())
                .field("found", found)
                .finish_non_exhaustive(),
        }
    }
}

/// Why the writer may not replace the file.
enum ClaimRefused {
    Message(String),
    ChangedOnDisk(FileVersion),
}

/// What the writer may replace now, under the permit of the file.
fn claim(
    destination: &SaveDestination,
    epoch: &DocumentEpoch,
) -> Result<FinalTarget, ClaimRefused> {
    let path = destination.path();
    let now = version_behind(path)
        .map_err(|error| ClaimRefused::Message(destination_problem(path, &error)))?;
    let own = epoch.own_version(path);
    match destination {
        SaveDestination::Own(_) => match (now, own) {
            (Some(now), Some(own)) if !own.same_file(&now) => {
                Err(ClaimRefused::ChangedOnDisk(now))
            }
            (now, _) => Ok(FinalTarget::seen(path.to_path_buf(), now)),
        },
        // An own save that landed after the approval is no foreign change.
        SaveDestination::Approved(target) => Ok(match (now, own) {
            (Some(now), Some(own)) if own.same_file(&now) && !target.saw(&now) => {
                FinalTarget::seen(path.to_path_buf(), Some(now))
            }
            _ => target.clone(),
        }),
    }
}

/// The input of [`prepare_native_save`], as plain `Send` data. The UI thread only takes this
/// snapshot: reading the library row with its attachments and serialising can take seconds,
/// under a DB mutex that other workers wait on.
pub(super) struct SavePrepInput {
    pub(super) design: Design,
    pub(super) solved: Option<Vec<SolvedTier>>,
    pub(super) placeholder_note: Option<&'static str>,
    pub(super) db: Arc<Mutex<Database>>,
    /// The library row the title, marks and files come from.
    pub(super) row: DesignRow,
    pub(super) file_extras: DesignFileExtras,
    pub(super) original_asc_text: Option<String>,
    pub(super) printed_proportions: Option<ExternalProportions>,
    pub(super) history_entries: Vec<String>,
    pub(super) custom_materials: Arc<Vec<GemMaterial>>,
}

/// What [`prepare_native_save`] hands back to the UI thread.
pub(super) struct PreparedNativeSave {
    /// The library row's cutting instructions and the draft verdict.
    pub(super) asc: CatalogueAsc,
    pub(super) design_text: String,
    pub(super) recovery_notice: Option<String>,
    /// The save message's sentence when the `.asc` could not take the material's own index.
    pub(super) material_note: Option<String>,
    /// The save message's sentence when the library row was left out.
    pub(super) row_note: Option<&'static str>,
    /// Remembered on the editor state so the next Save starts from what this one wrote --
    /// above all the generated `id`, which must not change from one Save to the next.
    pub(super) file_extras: DesignFileExtras,
}

/// What a Save says when the library row holds something else than its design.
const FOREIGN_ROW_NOTE: &str = "The design in the library was changed elsewhere, so the file \
    keeps its own title, marks and attached files.";

/// The library row of the design and its stamp, from one look under one lock.
fn look_at_row(
    db: &Mutex<Database>,
    row: &DesignRow,
) -> Result<(RowLook, Option<pleochroma_vault::local::SourceStamp>), String> {
    let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let look = read_design_row(&db, row)?;
    let stamp = match &look {
        RowLook::Held { id, .. } => Some(stamp_of_row(&db, *id)),
        RowLook::NoRow | RowLook::Foreign => None,
    };
    drop(db);
    Ok((look, stamp))
}

/// The worker half of a Save: reads the custom-material row and the library row (locking the
/// DB mutex here, never on the UI thread), then builds the `.asc` and the design file's text.
/// It does not write to disk.
///
/// # Errors
///
/// A ready-to-toast message: the row could not be read, the attachments exceed the file's
/// limit, or the serialiser refused a value.
pub(super) fn prepare_native_save(input: SavePrepInput) -> Result<PreparedNativeSave, String> {
    let SavePrepInput {
        mut design,
        solved,
        placeholder_note,
        db,
        row,
        file_extras,
        original_asc_text,
        printed_proportions,
        history_entries,
        mut custom_materials,
    } = input;
    // Harness seam: records the thread that is about to read the vault.
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_save_preparation_reading();
    // The source row's stamp, so a re-import links back to it (see `stamp_source_entry_footnote`).
    // Read here, on the preparation's thread: the window thread does not wait for this read.
    let (look, stamp) = look_at_row(&db, &row)?;
    stamp_source_entry_footnote(&mut design.meta.footnotes, stamp.as_ref());
    // See `custom_material_snapshot_for_save`'s own doc comment.
    let custom_material = custom_material_snapshot_for_save(&design, &file_extras, &db)?;
    // The `[meta]` table and attachments: the design's loaded ones overlaid with its
    // library row. Oversize attachments end the save here with a message.
    let prepared_extras = prepare_design_extras(look, &file_extras)?;
    let row_note = prepared_extras.row_is_foreign.then_some(FOREIGN_ROW_NOTE);
    let design_extras = DesignExtras {
        custom_material: custom_material.as_ref(),
        history_entries: &history_entries,
        metadata: Some(&prepared_extras.metadata),
        attachments: &prepared_extras.attachments,
    };
    let embedded = file_extras.embedded_material_for(&design);
    // A Save must keep the file's data also when this build cannot use it: the cutting
    // instructions are then written as for a design with no known material.
    let unusable = embedded
        .filter(|held| {
            !custom_materials
                .iter()
                .any(|gem| gem.name == held.selection_name)
        })
        .map(|held| held.native_name.clone());
    normalize_save_material(&mut design, &mut custom_materials, embedded);
    // A typed index is the cutter's own and is written as always.
    let material_note = unusable
        .filter(|_| design.material.refractive_index_override.is_none())
        .map(|name| {
            format!(
                "The .asc states index {:.3}, the one recorded in the design, because this \
                 version cannot use the material data of '{name}'.",
                design.effective_refractive_index_with(&custom_materials)
            )
        });
    let asc = catalogue_asc_reusing_solve(
        &design,
        solved.as_deref(),
        original_asc_text.as_deref(),
        placeholder_note,
        &custom_materials,
    )
    .map_err(|e| e.to_string())?;
    let design_text = design_file_text_remembering(
        &design,
        printed_proportions.as_ref(),
        &design_extras,
        asc.draft_reason.is_some(),
        &file_extras.compat_color,
    )?;
    Ok(PreparedNativeSave {
        asc,
        design_text,
        recovery_notice: crate::gui::editor::loading::recovery_notice(&design)
            .map(crate::gui::editor::loading::RecoveryNotice::sentence),
        material_note,
        row_note,
        file_extras: file_extras
            .with_prepared_data(prepared_extras.metadata, prepared_extras.attachments),
    })
}

/// All data the writer needs after it is detached from the window.
pub(super) struct NativeWriteJob {
    pub(super) request: WriteRequest,
    pub(super) revision: ContentRevision,
    pub(super) save_point: SavePoint,
    pub(super) epoch: Arc<DocumentEpoch>,
    pub(super) destination: SaveDestination,
    pub(super) asc_filename: String,
    pub(super) db: Arc<Mutex<Database>>,
    pub(super) source_entry_id: Option<i64>,
    pub(super) prepared: PreparedNativeSave,
}

impl NativeWriteJob {
    /// Publishes the file and writes the library row. `Ok(None)`: a newer save took over.
    ///
    /// # Errors
    ///
    /// Nothing was written: a sentence for the cutter, or the job back with the version of a
    /// file that another program changed.
    pub(super) fn run(self) -> Result<Option<WriteNativeOutcome>, SaveFailure> {
        let native_path = self.destination.path().to_path_buf();
        create_parent_folder(&native_path)?;
        let queued = destination(&native_path);
        let Some(permit) = queued.acquire(&self.request)? else {
            return Ok(None);
        };
        let target = match claim(&self.destination, &self.epoch) {
            Ok(target) => target,
            Err(ClaimRefused::Message(message)) => return Err(message.into()),
            Err(ClaimRefused::ChangedOnDisk(found)) => {
                // Another save of the file may go on while the cutter is asked.
                drop(permit);
                return Err(SaveFailure::ChangedOnDisk {
                    job: Box::new(self),
                    found,
                });
            }
        };
        let Self {
            request,
            revision,
            save_point,
            epoch,
            destination: _,
            asc_filename,
            db,
            source_entry_id,
            prepared:
                PreparedNativeSave {
                    asc,
                    design_text,
                    file_extras,
                    recovery_notice,
                    material_note,
                    row_note,
                },
        } = self;
        let order = request.order();
        let stage = stage_bytes(&native_path, design_text.as_bytes())?;
        let outcome = permit.publish(
            || target.publish(stage, true),
            |published| {
                if let Some(version) = published.version() {
                    epoch.remember_file(&native_path, version.clone());
                }
                cover_if_durable(&epoch, &published, revision);
                let design_filename = native_path
                    .file_name()
                    .map_or_default(|name| name.to_string_lossy().into_owned());
                let catalogue = if recovery_notice.is_none() {
                    epoch.catalogue.write(
                        &db,
                        order,
                        revision,
                        source_entry_id,
                        &SavedFiles {
                            asc_filename: &asc_filename,
                            asc_text: &asc.asc_text,
                            design_filename: &design_filename,
                            design_text: &design_text,
                        },
                    )
                } else {
                    None
                };
                WriteNativeOutcome {
                    native_path,
                    asc_filename,
                    asc,
                    catalogue,
                    recovery_notice,
                    material_note,
                    row_note,
                    revision,
                    save_point: Some(save_point),
                    epoch,
                    order,
                    file_extras,
                }
            },
        )?;
        Ok(outcome)
    }
}

pub(super) fn cover_if_durable(
    epoch: &DocumentEpoch,
    published: &Published,
    revision: ContentRevision,
) {
    if published.is_durable() {
        epoch.cover(revision);
    }
}

#[cfg(test)]
mod tests {
    use super::{ClaimRefused, DocumentEpoch, SaveDestination, claim};
    use crate::publish::{FileVersion, FinalTarget, backup_sibling, stage_bytes};
    use std::{fs, path::Path};

    fn version(path: &Path) -> FileVersion {
        FileVersion::read(path).expect("read").expect("a file")
    }

    fn known(epoch: &DocumentEpoch, path: &Path, bytes: &str) {
        fs::write(path, bytes).expect("write");
        epoch.remember_file(path, version(path));
    }

    fn approved(path: &Path) -> SaveDestination {
        SaveDestination::Approved(
            FinalTarget::observe(path.to_path_buf(), true).expect("observe"),
        )
    }

    /// Claims, publishes "new" through the claimed target and returns what that answered.
    fn publish_new_bytes(
        destination: &SaveDestination,
        epoch: &DocumentEpoch,
    ) -> Result<(), String> {
        let target = match claim(destination, epoch) {
            Ok(target) => target,
            Err(ClaimRefused::Message(text)) => panic!("refused: {text}"),
            Err(ClaimRefused::ChangedOnDisk(_)) => panic!("refused: changed on disk"),
        };
        let stage = stage_bytes(destination.path(), b"new").expect("stage");
        target.publish(stage, true).map(|_| ())
    }

    fn folder() -> (tempfile::TempDir, std::path::PathBuf) {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("design.psdd");
        (folder, path)
    }

    fn assert_own_claims() {
        let epoch = DocumentEpoch::default();
        let (_dir, path) = folder();
        let own = SaveDestination::Own(path.clone());
        publish_new_bytes(&own, &epoch).expect("no file");
        assert_eq!(fs::read(&path).expect("file"), b"new");
        assert!(!backup_sibling(&path).exists());

        let (_dir, path) = folder();
        fs::write(&path, "never remembered").expect("write");
        publish_new_bytes(&SaveDestination::Own(path.clone()), &epoch).expect("unknown");
        assert_eq!(fs::read(&path).expect("file"), b"new");
        assert_eq!(
            fs::read(backup_sibling(&path)).expect("backup"),
            b"never remembered"
        );

        let (_dir, path) = folder();
        known(&epoch, &path, "mine");
        publish_new_bytes(&SaveDestination::Own(path.clone()), &epoch).expect("unchanged");
        assert_eq!(fs::read(&path).expect("file"), b"new");

        let (_dir, path) = folder();
        known(&epoch, &path, "mine");
        fs::write(&path, "written by somebody else").expect("foreign");
        let Err(ClaimRefused::ChangedOnDisk(found)) =
            claim(&SaveDestination::Own(path.clone()), &epoch)
        else {
            panic!("a foreign change is refused");
        };
        assert_eq!(found, version(&path));
        assert_eq!(fs::read(&path).expect("file"), b"written by somebody else");

        let (_dir, path) = folder();
        known(&epoch, &path, "mine");
        fs::remove_file(&path).expect("delete");
        publish_new_bytes(&SaveDestination::Own(path.clone()), &epoch).expect("deleted");
        assert_eq!(fs::read(&path).expect("file"), b"new");
    }

    fn assert_approved_claims() {
        let epoch = DocumentEpoch::default();
        let (_dir, path) = folder();
        fs::write(&path, "mine").expect("write");
        let destination = approved(&path);
        known(&epoch, &path, "mine, later");
        publish_new_bytes(&destination, &epoch).expect("an own save in between");
        assert_eq!(fs::read(&path).expect("file"), b"new");

        let (_dir, path) = folder();
        fs::write(backup_sibling(&path), "older").expect("backup");
        known(&epoch, &path, "mine");
        let destination = approved(&path);
        fs::write(backup_sibling(&path), "older, changed").expect("backup");
        let error = publish_new_bytes(&destination, &epoch).expect_err("the approved backup");
        assert!(error.contains("changed after it was selected"), "{error}");

        let (_dir, path) = folder();
        fs::write(&path, "mine").expect("write");
        publish_new_bytes(&approved(&path), &epoch).expect("unknown and unchanged");
        assert_eq!(fs::read(&path).expect("file"), b"new");

        let (_dir, path) = folder();
        fs::write(&path, "mine").expect("write");
        let destination = approved(&path);
        fs::write(&path, "written by somebody else").expect("foreign");
        let error = publish_new_bytes(&destination, &epoch).expect_err("a foreign change");
        assert!(error.contains("changed after it was selected"), "{error}");
    }

    #[test]
    fn the_writer_claims_only_what_the_document_may_replace() {
        assert_own_claims();
        assert_approved_claims();

        let epoch = DocumentEpoch::default();
        let (_dir, path) = folder();
        fs::create_dir(&path).expect("a folder in the way");
        for destination in [
            SaveDestination::Own(path.clone()),
            SaveDestination::Approved(FinalTarget::seen(path.clone(), None)),
        ] {
            let Err(ClaimRefused::Message(text)) = claim(&destination, &epoch) else {
                panic!("a folder cannot be claimed");
            };
            assert!(text.contains(&path.display().to_string()), "{text}");
        }
    }

    #[test]
    fn a_folder_in_the_way_is_named_as_a_folder() {
        let (_dir, path) = folder();
        fs::create_dir(&path).expect("a folder in the way");
        let claimed = claim(
            &SaveDestination::Own(path.clone()),
            &DocumentEpoch::default(),
        );
        let Err(ClaimRefused::Message(text)) = claimed else {
            panic!("a folder cannot be claimed");
        };
        assert_eq!(
            text,
            format!("{} is a folder. Choose another name.", path.display())
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_own_file_with_a_new_change_time_is_no_foreign_change() {
        use std::os::unix::fs::PermissionsExt;

        let epoch = DocumentEpoch::default();
        let (_dir, path) = folder();
        known(&epoch, &path, "mine");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).expect("permissions");
        assert!(claim(&SaveDestination::Own(path), &epoch).is_ok());
    }
}
