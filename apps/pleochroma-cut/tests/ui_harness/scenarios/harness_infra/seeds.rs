//! Checks that the two library seeds write what `SeedSource` says into the real library file.

use crate::support::{Ctx, library_designs, seed_catalog, seed_library};
use pleochroma_cut::harness_support;
use rusqlite::{Connection, OpenFlags};

/// Every design address with its vault source, read through a read-only connection of its own.
fn stored_sources() -> rusqlite::Result<Vec<(String, String)>> {
    let db = Connection::open_with_flags(
        harness_support::database_path(),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    db.prepare("SELECT url, source_id FROM diagram_entries ORDER BY url")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

/// An own design and a catalog design are stored under two addresses and two sources.
pub(super) fn the_two_seeds_store_two_sources(ctx: &mut Ctx<'_>) {
    let designs = library_designs();
    let [own, catalog, ..] = designs.as_slice() else {
        ctx.expect(false, "harness-infra", "fewer than two designs to seed");
        return;
    };
    if !ctx.relaunch_seeded("two sources", |profile| {
        seed_library(profile, std::slice::from_ref(own))?;
        seed_catalog(profile, std::slice::from_ref(catalog))
    }) {
        return;
    }
    let expected = vec![
        (
            format!("https://catalog.invalid/{}", catalog.file_name),
            "facetdiagrams.org".to_owned(),
        ),
        (
            format!("local://{}", own.file_name),
            "local-import".to_owned(),
        ),
    ];
    let stored = stored_sources().map_err(|error| error.to_string());
    ctx.expect(
        stored.as_ref() == Ok(&expected),
        "harness-infra",
        format!("the two seeds stored {stored:?}, expected {expected:?}"),
    );
}
