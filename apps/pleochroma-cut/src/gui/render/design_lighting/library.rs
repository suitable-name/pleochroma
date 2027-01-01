//! The library database side of a design's lighting.

use super::{
    opening::{Lookup, lookup_from_row},
    stored::LightingValues,
};
use crate::gui::background::Lost;
use pleochroma_vault::db::sqlite::Database;
use std::time::{SystemTime, UNIX_EPOCH};

/// What the library holds for design `uuid`. A disk read: for a thread of the vault desk, or
/// a test.
pub(super) fn read_lookup(db: &Database, uuid: &str) -> Lookup {
    match db.design_lighting(uuid) {
        Ok(row) => lookup_from_row(row.as_ref().map(|row| row.settings_json.as_str())),
        Err(err) => Lookup::Unreadable(format!("{err:#}")),
    }
}

/// The row the desk answered with, or why there is none.
pub(super) fn lookup_or_why(answer: Result<Lookup, Lost>) -> Lookup {
    answer.unwrap_or_else(|lost| {
        Lookup::Unreadable(lost.sentence("The saved lighting could not be read"))
    })
}

/// Stores `values` as design `uuid`'s lighting. `now` is Unix seconds.
pub(super) fn store_values(
    db: &Database,
    uuid: &str,
    values: &LightingValues,
    now: i64,
) -> Result<(), String> {
    #[cfg(feature = "ui-harness")]
    if crate::harness_support::take_design_lighting_write_fault() {
        return Err("refused by the UI harness".to_owned());
    }
    let json = values.to_json()?;
    db.set_design_lighting(uuid, &values.lighting_rig, &json, now)
        .map_err(|err| format!("{err:#}"))
}

/// Removes design `uuid`'s stored lighting. Nothing stored is not an error.
pub(super) fn forget_values(db: &Database, uuid: &str) -> Result<(), String> {
    #[cfg(feature = "ui-harness")]
    if crate::harness_support::take_design_lighting_write_fault() {
        return Err("refused by the UI harness".to_owned());
    }
    db.clear_design_lighting(uuid)
        .map(|_| ())
        .map_err(|err| format!("{err:#}"))
}

pub(super) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            LookupUse, begin_generation, begin_write, end_write, lookup::ask_lookup, tests::tent,
            void_lookups, writes::write_problem,
        },
        Lookup, Lost, forget_values, lookup_or_why, read_lookup, store_values,
    };
    use pleochroma_vault::db::sqlite::Database;

    const UUID: &str = "0b9e6a4e-5f1d-4c7a-9a52-1e3f7d8c2b10";
    const SAVING: &str = "Could not save the lighting for this design";

    /// Pins: what a look-up over the desk, its loss, a stale one and a lost write say.
    #[test]
    fn a_saved_lighting_that_cannot_be_read_says_why() {
        assert_eq!(lookup_or_why(Ok(Lookup::NoRow)), Lookup::NoRow);
        assert_eq!(
            lookup_or_why(Err(Lost::Panicked)),
            Lookup::Unreadable(
                "The saved lighting could not be read: the work stopped because of an internal \
                 error."
                    .to_owned()
            )
        );

        let db = Database::new(Some(":memory:")).expect("an in-memory library");
        store_values(&db, UUID, &tent(), 5).expect("stores");
        assert_eq!(read_lookup(&db, UUID), Lookup::Row(tent()));
        forget_values(&db, UUID).expect("forgets");
        assert_eq!(read_lookup(&db, UUID), Lookup::NoRow);
        db.set_design_lighting(UUID, "Office", "{", 5)
            .expect("the library keeps the text as given");
        assert!(!matches!(read_lookup(&db, UUID), Lookup::Row(_)));

        let asked = ask_lookup(LookupUse::Open);
        void_lookups();
        assert!(!asked.still_wanted());
        let asked = ask_lookup(LookupUse::Open);
        begin_generation();
        assert!(!asked.still_wanted());

        assert!(begin_write());
        assert!(!begin_write());
        end_write();
        assert!(begin_write());
        end_write();

        assert_eq!(write_problem(SAVING, Ok(Ok(()))), None);
        assert_eq!(
            write_problem(SAVING, Ok(Err("disk full".into()))).as_deref(),
            Some("Could not save the lighting for this design: disk full")
        );
        assert_eq!(
            write_problem(SAVING, Err(Lost::Closed)).as_deref(),
            Some(
                "Could not save the lighting for this design: the work was stopped before it \
                 ended."
            )
        );
    }
}
