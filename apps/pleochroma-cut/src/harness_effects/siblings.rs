//! The files `SQLite` keeps beside a database.

use std::path::{Path, PathBuf};

/// The names of the `-wal` and `-shm` files that lie beside `database`.
///
/// Ask before any connection to `database` is opened: `SQLite` deletes both when the last one closes.
#[must_use]
pub fn database_siblings(database: &Path) -> Vec<String> {
    ["-wal", "-shm"]
        .into_iter()
        .map(|suffix| {
            let mut name = database.to_path_buf().into_os_string();
            name.push(suffix);
            PathBuf::from(name)
        })
        .filter(|sibling| sibling.exists())
        .filter_map(|sibling| {
            sibling
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::database_siblings;
    use std::fs;

    #[test]
    fn files_copied_one_by_one_are_seen_until_the_copy_is_opened() {
        let dir = tempfile::tempdir().expect("temporary folder");
        let plain = dir.path().join("a.sqlite");
        assert_eq!(database_siblings(&plain), [] as [String; 0]);

        fs::write(&plain, b"x").expect("write the database file");
        fs::write(dir.path().join("a.sqlite-shm"), b"x").expect("write the shm file");
        assert_eq!(database_siblings(&plain), ["a.sqlite-shm"]);

        let source = dir.path().join("source.sqlite");
        let writer = rusqlite::Connection::open(&source).expect("open the source");
        writer
            .execute_batch(
                "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; \
                 CREATE TABLE t(x INTEGER); INSERT INTO t VALUES (1),(2),(3);",
            )
            .expect("fill the source");
        for suffix in ["", "-wal", "-shm"] {
            fs::copy(
                dir.path().join(format!("source.sqlite{suffix}")),
                dir.path().join(format!("copy.sqlite{suffix}")),
            )
            .expect("copy one file of the source");
        }
        let copy = dir.path().join("copy.sqlite");
        assert_eq!(
            database_siblings(&copy),
            ["copy.sqlite-wal", "copy.sqlite-shm"]
        );

        let reader = rusqlite::Connection::open(&copy).expect("open the copy");
        let rows: i64 = reader
            .query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0))
            .expect("count the rows");
        drop(reader);
        assert_eq!(rows, 3);
        assert_eq!(database_siblings(&copy), [] as [String; 0]);
    }
}
