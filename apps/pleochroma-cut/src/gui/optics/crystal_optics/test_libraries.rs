//! A library on disk for the tests of what reads a material's stored default orientation.

use super::{MaterialSaveFields, save_gem_material};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_vault::db::sqlite::Database;
use std::sync::Mutex;

/// A library file holding "Blue Fan" (uniaxial negative, default tilt 0) and "Plain" (no
/// default).
pub struct Library {
    /// The app's connection to the file.
    pub db: Mutex<Database>,
    directory: tempfile::TempDir,
}

impl Library {
    /// The library with both materials, readable.
    ///
    /// # Panics
    ///
    /// Panics when the library cannot be written.
    #[must_use]
    pub fn with_two_materials() -> Self {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("vault.sqlite");
        let db = Database::new(Some(path.to_str().expect("UTF-8 path")))
            .expect("create the library");
        for (name, default) in [("Blue Fan", Some(0.0)), ("Plain", None)] {
            save_gem_material(
                &db,
                &GemMaterial::new_custom(name, 1.7, 0.02, -0.008, [0.0; 3]),
                &MaterialSaveFields {
                    ri: 1.7,
                    dispersion: 0.02,
                    birefringence: -0.008,
                    c_axis_tilt_deg: default,
                    c_axis_azimuth_deg: default,
                    ..MaterialSaveFields::default()
                },
            )
            .expect("save the material");
        }
        Self {
            db: Mutex::new(db),
            directory,
        }
    }

    /// Runs `sql` over a second connection to the file.
    ///
    /// # Panics
    ///
    /// Panics when the statement cannot run.
    pub fn damage(&self, sql: &str) {
        let second = rusqlite::Connection::open(self.directory.path().join("vault.sqlite"))
            .expect("open a second connection");
        pleochroma_vault::db::sqlite::register_sql_functions(&second).expect("the functions");
        second
            .execute_batch(sql)
            .expect("damage the library");
    }

    /// The library with its table of custom materials renamed away, so every read fails.
    ///
    /// # Panics
    ///
    /// Panics when the library cannot be written.
    #[must_use]
    pub fn unreadable() -> Self {
        let library = Self::with_two_materials();
        library.damage("ALTER TABLE custom_gem_materials RENAME TO gone");
        library
    }
}
