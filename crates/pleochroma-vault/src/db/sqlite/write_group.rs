//! One write transaction around several reads and writes of a [`Database`].

use super::Database;
use anyhow::{Context, Result};

impl Database {
    /// Runs `work` inside one write transaction (`BEGIN IMMEDIATE`, see the module docs of
    /// this database), so what it reads cannot change before what it writes is committed.
    ///
    /// The transaction is committed when `work` returns `Ok` and rolled back when it returns
    /// an error. `work` may call only methods that do not open a transaction of their own.
    ///
    /// # Errors
    ///
    /// Returns `work`'s error, or the failure to start or commit the transaction.
    pub fn in_write_transaction<T, E: From<anyhow::Error>>(
        &self,
        work: impl FnOnce(&Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let transaction = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the vault write transaction")?;
        let value = work(self)?;
        transaction
            .commit()
            .context("Failed to commit the vault write transaction")?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{entry::FacetingDiagramEntry, preview::PreviewAxis};

    /// The writes of a group that fails are rolled back, and those of one that
    /// succeeds are kept. Fails when the group runs outside a transaction.
    #[test]
    fn a_failed_write_group_leaves_nothing_behind() {
        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let entry_id = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Grouped".to_string(),
                    url: "local://grouped.asc".to_string(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .expect("the entry saves");
        let axis = PreviewAxis {
            tilt_deg: 30.0,
            azimuth_deg: 120.0,
            second_deg: None,
        };

        let failed: Result<()> = db.in_write_transaction(|db| {
            db.set_preview_axis(entry_id, Some(axis))?;
            anyhow::bail!("the second read failed")
        });
        assert_eq!(
            failed.expect_err("the group fails").to_string(),
            "the second read failed"
        );
        assert_eq!(db.preview_axis(entry_id).expect("reads"), None);

        let stored: Result<()> =
            db.in_write_transaction(|db| db.set_preview_axis(entry_id, Some(axis)));
        stored.expect("the group commits");
        assert_eq!(db.preview_axis(entry_id).expect("reads"), Some(axis));
    }
}
