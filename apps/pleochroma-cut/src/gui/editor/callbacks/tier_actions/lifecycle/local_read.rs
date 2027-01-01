//! The read of one library design for a load, off the window thread.

use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_vault::model::entry::FullDiagramRecord;

use super::messages::{CHANGED_WHILE_LOADING, ROW_CHANGED, ROW_GONE, with_full_stop};
use crate::gui::{
    editor::{
        loading::{self, AttachedDesign},
        native_io::CatalogueSource,
    },
    library::{
        detail::target::{CommittedDetail, local_revision},
        row_write::LIBRARY_REPLACED,
    },
    vault_desk::Vault,
    vault_write::VaultIdentity,
};

/// What a load reads from the library and parses.
pub(super) struct LocalDesign {
    pub full: FullDiagramRecord,
    pub loaded: AttachedDesign,
    pub printed: Option<ExternalProportions>,
    /// The material the library keeps for the design, which the library shows.
    pub preview_material: Option<String>,
    /// The row as it was read, for the writes of a later Save.
    pub source: Option<CatalogueSource>,
}

/// Reads library entry `entry_id` as the window shows it (`target`) and parses it.
///
/// `window` is the identity of the library the window was opened on: the row must belong to it.
///
/// # Errors
///
/// A sentence: the row is gone or changed, the library was replaced, or nothing of the record can
/// be opened.
pub(super) fn read_local_design(
    vault: &Vault,
    entry_id: i64,
    target: &CommittedDetail,
    window: Option<&VaultIdentity>,
) -> Result<LocalDesign, String> {
    let (full, preview_material, source) = vault
        .read(|db| -> anyhow::Result<_> {
            let before = CatalogueSource::capture(db, entry_id).ok().flatten();
            // The row comes before its revision: a deleted row has none to ask for.
            let Some(full) = db.get_diagram_full(entry_id)? else {
                anyhow::bail!(ROW_GONE);
            };
            let revision = db.entry_updated_at(entry_id)?;
            anyhow::ensure!(
                full.url == target.url.as_str()
                    && local_revision(revision) == target.revision.as_str(),
                ROW_CHANGED
            );
            if let Some(window) = window {
                anyhow::ensure!(
                    before
                        .as_ref()
                        .is_some_and(|binding| binding.belongs_to(window)),
                    LIBRARY_REPLACED
                );
            }
            let preview_material = db.get_preview_material(entry_id).ok().flatten();
            unchanged(revision, db.entry_updated_at(entry_id)?).map_err(anyhow::Error::msg)?;
            let source = before.filter(|binding| binding.row.updated_at == revision);
            Ok((full, preview_material, source))
        })
        .map_err(|error| format!("{error:#}"))?;
    let loaded = loading::load_catalogue_design(&full)
        .map_err(|error| with_full_stop(&error).into_owned())?;
    let printed = loading::external_proportions_from_full_record(&full);
    Ok(LocalDesign {
        full,
        loaded,
        printed,
        preview_material,
        source,
    })
}

/// Refuses a read whose row was written between its first and its last look at the revision.
fn unchanged(before: Option<i64>, after: Option<i64>) -> Result<(), String> {
    if before == after {
        Ok(())
    } else {
        Err(CHANGED_WHILE_LOADING.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use pleochroma_cut_core::{ConstraintTier, material::MaterialSelection};
    use pleochroma_vault::{db::sqlite::Database, model::preview::PreviewMaterialSource};

    use super::{
        CHANGED_WHILE_LOADING, CommittedDetail, LIBRARY_REPLACED, ROW_CHANGED, ROW_GONE, Vault,
        VaultIdentity, local_revision, read_local_design, unchanged,
    };
    use crate::gui::{
        batch::test_records::{design_file_text, store_design_file, store_titled_design_file},
        vault_write::VaultWriter,
    };

    fn open(path: &str) -> Database {
        Database::new(Some(path)).expect("a vault file")
    }

    fn target_of(db: &Database, id: i64, url: &str) -> CommittedDetail {
        let revision = local_revision(db.entry_updated_at(id).expect("the row is there"));
        CommittedDetail::for_test(id, &revision, url)
    }

    #[test]
    fn a_changed_row_is_refused_by_the_read() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("library.db").to_string_lossy().into_owned();
        let other_path = folder.path().join("other.db").to_string_lossy().into_owned();
        let db = Arc::new(Mutex::new(open(&path)));
        let text =
            || design_file_text(MaterialSelection::none(), None, None).into_bytes();
        let (stored, preview, broken, window, other) = {
            let db = db.lock().expect("unpoisoned");
            let id = store_design_file(&db, "stored.psdd", text());
            let preview = store_titled_design_file(&db, "Preview", "preview.psdd", text());
            db.set_preview_material(
                preview,
                "Sapphire",
                None,
                PreviewMaterialSource::RefractiveIndex,
            )
            .expect("the material is stored");
            let broken = store_design_file(&db, "broken.psdd", b"not a design".to_vec());
            let window = VaultWriter::bind(&db).expect("a vault").identity();
            let other = VaultWriter::bind(&open(&other_path))
                .expect("a vault")
                .identity();
            let rows = (
                (id, target_of(&db, id, "local://stored.psdd")),
                (preview, target_of(&db, preview, "local://preview.psdd")),
                (broken, target_of(&db, broken, "local://broken.psdd")),
                window,
                other,
            );
            drop(db);
            rows
        };
        let vault = Vault::for_test(Arc::clone(&db), Some(path));
        let read = |id: i64, target: &CommittedDetail, window: &VaultIdentity| {
            read_local_design(&vault, id, target, Some(window))
        };
        let refused = |id: i64, target: &CommittedDetail, window: &VaultIdentity| {
            read(id, target, window).err()
        };

        let (id, target) = &stored;
        let design = read(*id, target, &window).expect("the stored design reads");
        assert_eq!(design.full.title, "Stored Design");
        assert_eq!(
            design.loaded.loaded.design.tiers.len(),
            ConstraintTier::standard_round_brilliant().len()
        );
        assert!(design.source.is_some());
        assert!(read_local_design(&vault, *id, target, None).is_ok());

        let old = CommittedDetail::for_test(*id, "1", "local://stored.psdd");
        assert_eq!(refused(*id, &old, &window).as_deref(), Some(ROW_CHANGED));
        let mut moved = target.clone();
        moved.url = "local://elsewhere.psdd".into();
        assert_eq!(refused(*id, &moved, &window).as_deref(), Some(ROW_CHANGED));
        assert_eq!(refused(9999, target, &window).as_deref(), Some(ROW_GONE));
        assert_eq!(refused(*id, target, &other).as_deref(), Some(LIBRARY_REPLACED));

        let (id, target) = &broken;
        let sentence = refused(*id, target, &window).expect("the text does not parse");
        assert!(
            sentence.starts_with("'broken.psdd' could not be opened (") && sentence.ends_with('.'),
            "{sentence}"
        );

        let (id, target) = &preview;
        let design = read(*id, target, &window).expect("the design reads");
        assert_eq!(design.preview_material.as_deref(), Some("Sapphire"));

        assert_eq!(unchanged(Some(1), Some(1)), Ok(()));
        assert_eq!(unchanged(None, None), Ok(()));
        assert_eq!(
            unchanged(Some(1), Some(2)),
            Err(CHANGED_WHILE_LOADING.to_owned())
        );
    }
}
