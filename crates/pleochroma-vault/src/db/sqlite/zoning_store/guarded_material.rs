//! The checked writer of everything stored under one custom material's name.
//!
//! A caller reads [`StoredMaterial`] ([`Database::stored_material`]), works without any lock and
//! hands the value back with its write. [`Database::swap_material_if_unchanged`] reads again
//! inside its own `IMMEDIATE` transaction, so no other connection can commit between the
//! comparison and the write; a difference writes nothing. Saved color variants of the name are
//! not part of the value and are not touched.

use crate::{
    db::sqlite::{CustomMaterialParams, Database},
    model::zoning::{MaterialSwap, StoredMaterial},
};
use anyhow::{Context, Result};
use rusqlite::{Transaction, TransactionBehavior, params};

/// Refuses parts of `new` that are stored under another name than `name` (ASCII case ignored).
fn check_swap_names(name: &str, new: &StoredMaterial) -> Result<()> {
    let zones = new.zoning.as_ref().map(|zoning| &zoning.material_name);
    let pattern = new.pattern.as_ref().map(|pattern| &pattern.material_name);
    let stray = [Some(&new.row.name), zones, pattern]
        .into_iter()
        .flatten()
        .find(|other| !other.eq_ignore_ascii_case(name));
    if let Some(stray) = stray {
        anyhow::bail!("A part of the material '{stray}' cannot be stored under '{name}'");
    }
    Ok(())
}

impl Database {
    /// What the library holds under `name` (compared ASCII case-insensitively), read in one
    /// picture, or `None` when there is no material of that name.
    ///
    /// # Errors
    ///
    /// Returns an error if a read fails.
    pub fn stored_material(&self, name: &str) -> Result<Option<StoredMaterial>> {
        self.in_read_snapshot(|db| db.read_stored_material(name))?
    }

    /// [`Self::stored_material`] without a transaction of its own.
    fn read_stored_material(&self, name: &str) -> Result<Option<StoredMaterial>> {
        let Some(row) = self.get_custom_material(name)? else {
            return Ok(None);
        };
        Ok(Some(StoredMaterial {
            row,
            zoning: self.load_material_zoning(name)?,
            pattern: self.load_material_pattern(name)?,
            adopted: self.material_zoning_adopted(name)?,
        }))
    }

    /// Puts `new` under `name` in one transaction, only while the library still holds
    /// `expected` there.
    ///
    /// Compared are the material row, its zones, its Color Pattern and the mark that Use Color
    /// made it; `None` stands for "no material of that name". On a difference nothing is written
    /// and the answer is [`MaterialSwap::Changed`]. Otherwise the material, zones and pattern of
    /// the name become exactly those of `new` (`None` removes all three); saved color variants
    /// stay. The caller must hold no transaction on this connection.
    ///
    /// # Errors
    ///
    /// Returns an error if a part of `new` carries another name than `name`, if the caller
    /// already holds a transaction, or if any read or write fails (the transaction is then
    /// rolled back and nothing is changed).
    pub fn swap_material_if_unchanged(
        &self,
        name: &str,
        expected: Option<&StoredMaterial>,
        new: Option<&StoredMaterial>,
    ) -> Result<MaterialSwap> {
        if let Some(new) = new {
            check_swap_names(name, new)?;
        }
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .context("Failed to start the checked material write")?;
        if self.read_stored_material(name)?.as_ref() != expected {
            return Ok(MaterialSwap::Changed);
        }
        // Removed in every case: an upsert would keep the old spelling of the name and the
        // old mark.
        self.delete_material_zoning(name)?;
        transaction
            .execute(
                "DELETE FROM material_pattern WHERE material_name = ?1 COLLATE NOCASE",
                params![name],
            )
            .with_context(|| format!("Failed to delete the color pattern of '{name}'"))?;
        if let Some(new) = new {
            self.write_stored_material(new)?;
        } else {
            self.delete_custom_material(name)?;
        }
        let written = self.read_stored_material(name)?;
        transaction
            .commit()
            .context("Failed to commit the checked material write")?;
        self.bump_materials_revision();
        Ok(MaterialSwap::Written(written.map(Box::new)))
    }

    /// Writes the material row, zones, mark and pattern of `new`, inside the caller's
    /// transaction, where no zone or pattern row of the name exists.
    fn write_stored_material(&self, new: &StoredMaterial) -> Result<()> {
        self.save_custom_material(&CustomMaterialParams::from(&new.row))?;
        if let Some(zoning) = &new.zoning {
            self.save_material_zoning(zoning)?;
            if new.adopted {
                self.conn
                    .execute(
                        "UPDATE material_zoning SET adopted = 1
                         WHERE material_name = ?1 COLLATE NOCASE",
                        params![zoning.material_name],
                    )
                    .with_context(|| {
                        format!("Failed to mark the zones of '{}'", zoning.material_name)
                    })?;
            }
        }
        if let Some(pattern) = &new.pattern {
            self.save_material_pattern(pattern)?;
        }
        Ok(())
    }
}
