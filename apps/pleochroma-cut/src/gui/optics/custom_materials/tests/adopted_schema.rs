//! The `adopted` column of `material_zoning` and the schema check every custom-material write
//! makes: a save passes on a fresh library and on one whose column was added by the vault's
//! migration.

use super::*;
use rusqlite::Connection;

const SOURCE: &str = "Mark Source";

/// The `material_zoning` table as a library from before the mark stored it.
const OLD_ZONING_TABLE: &str = "DROP TABLE material_zoning;
    CREATE TABLE IF NOT EXISTS material_zoning (
        material_name TEXT PRIMARY KEY COLLATE NOCASE,
        relative_to_stone INTEGER NOT NULL DEFAULT 0,
        version INTEGER NOT NULL,
        zoned_json TEXT NOT NULL
    );";

/// The migration the vault runs on such a file.
const ADD_COLUMN: &str =
    "ALTER TABLE material_zoning ADD COLUMN adopted INTEGER NOT NULL DEFAULT 0";

/// A saved edit of a material passes the schema check on a fresh library.
#[test]
fn a_normal_save_passes_the_schema_check_on_a_fresh_library() {
    let (_dir, db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form(SOURCE, 0, "")).unwrap();
    apply_custom_material_save(&db, &ctx, form(SOURCE, 0, "")).unwrap();
}

/// The same save passes once the vault's `ALTER` added the column: the stored text differs only
/// in white space.
#[test]
fn a_normal_save_passes_the_schema_check_on_a_migrated_old_library() {
    let (dir, db, ctx) = setup();
    {
        let sql = Connection::open(dir.path().join("vault.sqlite")).unwrap();
        sql.execute_batch(OLD_ZONING_TABLE).unwrap();
        sql.execute_batch(ADD_COLUMN).unwrap();
    }
    apply_custom_material_save(&db, &ctx, form(SOURCE, 0, "")).unwrap();
    apply_custom_material_save(&db, &ctx, form(SOURCE, 0, "")).unwrap();
}
