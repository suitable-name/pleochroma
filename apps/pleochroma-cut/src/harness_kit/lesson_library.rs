//! The library of a run, read for the choice of a lesson's design.

use crate::harness_effects::lesson_designs::LessonDesign;
use pleochroma_vault::db::sqlite::Database;
use std::path::Path;

/// The library of a run, opened read-only.
pub struct LessonLibrary(Database);

impl LessonLibrary {
    /// Opens the library database `database` read-only.
    ///
    /// # Errors
    ///
    /// The path is not text, or the library cannot be opened.
    pub fn open(database: &Path) -> Result<Self, String> {
        let text = database
            .to_str()
            .ok_or_else(|| "the library path is not text".to_owned())?;
        Database::open_read_only(text)
            .map(Self)
            .map_err(|error| format!("cannot open the library read-only: {error:#}"))
    }

    /// The design of the entry `id`; `None` when it cannot be read or built.
    #[must_use]
    pub fn design(&self, id: i32) -> Option<LessonDesign> {
        let record = self.0.get_diagram_full(i64::from(id)).ok().flatten()?;
        Some(LessonDesign {
            design: crate::gui::harness_design_from_record(&record).ok()?,
            printed: crate::gui::harness_printed_proportions(&record),
        })
    }
}
