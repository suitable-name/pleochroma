//! Applies a typed vault import from a private staging database to one checked live row.

use anyhow::{Context, Result, ensure};
use pleochroma_vault::{
    db::sqlite::Database,
    local::{ExtrasStated, ImportedAsc, LOCAL_SOURCE_ID, file_name_key},
    model::field_set::FieldSet,
};
use rusqlite::{Connection, OptionalExtension, params};

use crate::gui::library::row_write::{self, RowRevision};

pub(super) struct StagedCatalogue {
    _directory: tempfile::TempDir,
    path: String,
    id: i64,
    detail_id: i64,
}

impl StagedCatalogue {
    pub(super) fn write(parsed: &ImportedAsc, supplied: FieldSet) -> Result<Self> {
        // Use the vault's typed import to get the same columns, numerical fields,
        // angle text, attachments, and side data as an ordinary import.
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("catalogue.sqlite");
        let path = path
            .to_str()
            .context("The temporary library path is invalid")?
            .to_owned();
        let db = Database::new(Some(&path))?;
        let id = db.save_design_with_extras(
            &parsed.entry,
            &parsed.detail,
            &parsed.extras,
            supplied,
            LOCAL_SOURCE_ID,
        )?;
        drop(db);
        let conn = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let detail_id = conn.query_row(
            "SELECT id FROM diagram_details WHERE entry_id = ?1",
            [id],
            |r| r.get(0),
        )?;
        Ok(Self {
            _directory: directory,
            path,
            id,
            detail_id,
        })
    }

    pub(super) fn attach(&self, conn: &Connection) -> Result<()> {
        conn.execute("ATTACH DATABASE ?1 AS staged", [&self.path])?;
        Ok(())
    }

    pub(super) fn apply(
        &self,
        conn: &Connection,
        parsed: &ImportedAsc,
        own: Option<&RowRevision>,
    ) -> Result<RowRevision> {
        row_write::check_entry_schema(conn)?;
        row_write::check_cascades(
            conn,
            "diagram_details",
            &[
                ("angle_settings", "detail_id"),
                ("attached_files", "detail_id"),
            ],
        )?;
        // Never move the AUTOINCREMENT row or touch fields the import does not own.
        let id = if let Some(row) = own {
            row.require(conn)?;
            conn.execute(
                "UPDATE diagram_entries SET url = ?1, design_id = ?2, source_id = ?3,
                 file_fields = (SELECT file_fields FROM staged.diagram_entries WHERE id = ?4)
                 WHERE id = ?5",
                params![
                    parsed.entry.url,
                    parsed.entry.design_id,
                    LOCAL_SOURCE_ID,
                    self.id,
                    row.id
                ],
            )?;
            conn.execute("DELETE FROM diagram_details WHERE entry_id = ?1", [row.id])?;
            row.id
        } else {
            conn.execute(
                "INSERT INTO diagram_entries (title, url, design_id, source_id, file_fields, created_at, updated_at)
                 SELECT title, url, design_id, source_id, file_fields, unixepoch(), unixepoch()
                 FROM staged.diagram_entries WHERE id = ?1",
                [self.id],
            )?;
            conn.last_insert_rowid()
        };
        let details = StageTable {
            name: "diagram_details",
            owner: "entry_id",
            generated_id: true,
        };
        ensure!(
            details.copy(conn, id, self.id)? == 1,
            "The library detail was not staged"
        );
        let detail_id = conn.last_insert_rowid();
        for table in ["angle_settings", "attached_files"] {
            StageTable {
                name: table,
                owner: "detail_id",
                generated_id: true,
            }
            .copy(conn, detail_id, self.detail_id)?;
        }
        self.apply_extras(conn, parsed, id)?;
        row_write::invalidate_caches(conn, id)?;
        row_write::advance_revision(conn, id)?;
        RowRevision::read(conn, id)?.context("The library write did not create its row")
    }

    fn apply_extras(&self, conn: &Connection, parsed: &ImportedAsc, id: i64) -> Result<()> {
        if parsed.extras.stated >= ExtrasStated::Frosting {
            self.replace_extra(conn, id, "diagram_frosting")?;
        }
        if parsed.extras.stated >= ExtrasStated::Design {
            for table in [
                "diagram_preview_axes",
                "diagram_surface_finish",
                "diagram_edge_abrasion",
                "diagram_inclusion_effects",
            ] {
                self.replace_extra(conn, id, table)?;
            }
        }
        if !parsed.extras.tags.is_empty() {
            row_write::check_columns(conn, "tags", &[("id", "INTEGER"), ("name", "TEXT")])?;
            row_write::check_columns(
                conn,
                "diagram_tag_links",
                &[("entry_id", "INTEGER"), ("tag_id", "INTEGER")],
            )?;
            conn.execute(
                "INSERT OR IGNORE INTO tags (name) SELECT name FROM staged.tags",
                [],
            )?;
            let count = conn.query_row(
                "SELECT COUNT(*) FROM staged.tags AS s JOIN main.tags AS m ON m.name = s.name COLLATE NOCASE",
                [],
                |row| row.get::<_, i64>(0),
            )?;
            let expected = conn.query_row("SELECT COUNT(*) FROM staged.tags", [], |row| {
                row.get::<_, i64>(0)
            })?;
            ensure!(count == expected, "The library tags could not be matched");
            conn.execute(
                "INSERT OR IGNORE INTO diagram_tag_links (entry_id, tag_id)
                 SELECT ?1, m.id FROM staged.tags AS s JOIN main.tags AS m ON m.name = s.name COLLATE NOCASE",
                [id],
            )?;
        }
        if parsed.extras.ignored {
            row_write::check_columns(conn, "diagram_entries", &[("ignored", "BOOLEAN")])?;
            conn.execute("UPDATE diagram_entries SET ignored = 1 WHERE id = ?1", [id])?;
        }
        if parsed.extras.planner_excluded {
            self.replace_extra(conn, id, "diagram_planner_exclusions")?;
        }
        Ok(())
    }

    fn replace_extra(&self, conn: &Connection, id: i64, name: &'static str) -> Result<()> {
        let table = StageTable {
            name,
            owner: "entry_id",
            generated_id: false,
        };
        table.validate(conn)?;
        row_write::check_cascades(conn, name, &[])?;
        conn.execute(&format!("DELETE FROM {name} WHERE entry_id = ?1"), [id])?;
        table.copy(conn, id, self.id)?;
        Ok(())
    }
}

struct StageTable {
    name: &'static str,
    owner: &'static str,
    generated_id: bool,
}

impl StageTable {
    fn validate(&self, conn: &Connection) -> Result<Vec<String>> {
        let read = |schema: &str| -> Result<Vec<(String, String, i64)>> {
            let mut query = conn.prepare(
                "SELECT name, upper(type), pk FROM pragma_table_xinfo(?1, ?2) WHERE hidden = 0 ORDER BY name"
            )?;
            Ok(query
                .query_map([self.name, schema], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?
                .collect::<rusqlite::Result<_>>()?)
        };
        let staged = read("staged")?;
        let main = read("main")?;
        ensure!(
            !staged.is_empty() && staged == main,
            "Unsupported library layout for {}",
            self.name
        );
        let column_types: Vec<_> = staged
            .iter()
            .map(|(name, ty, _)| (name.as_str(), ty.as_str()))
            .collect();
        row_write::check_columns(conn, self.name, &column_types)?;
        Ok(staged.into_iter().map(|(name, _, _)| name).collect())
    }

    fn copy(&self, conn: &Connection, id: i64, source_id: i64) -> Result<usize> {
        let columns = self.validate(conn)?;
        let (names, expressions): (Vec<_>, Vec<_>) = columns
            .iter()
            .filter(|name| !(self.generated_id && *name == "id"))
            .map(|column| {
                let name = format!("\"{}\"", column.replace('"', "\"\""));
                let expression = if column == self.owner {
                    "?1".to_owned()
                } else {
                    name.clone()
                };
                (name, expression)
            })
            .unzip();
        let table = self.name;
        let owner = self.owner;
        let order = if self.generated_id {
            " ORDER BY id"
        } else {
            ""
        };
        Ok(conn.execute(
            &format!(
                "INSERT INTO main.{table} ({}) SELECT {} FROM staged.{table} WHERE {owner} = ?2{order}",
                names.join(", "), expressions.join(", "),
            ),
            params![id, source_id],
        )?)
    }
}

pub(super) fn url_collision(
    conn: &Connection,
    url: &str,
    own_id: Option<i64>,
) -> Result<Option<(i64, String)>> {
    conn.query_row(
        "SELECT id, title FROM diagram_entries WHERE name_key(url) = ?1 AND id IS NOT ?2
         ORDER BY (url = ?3) DESC, id LIMIT 1",
        params![file_name_key(url), own_id, url],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
    .context("Could not check the library for this file name")
}
