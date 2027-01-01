//! Where the library-lesson scenarios get their designs from, and the seeded shuffle that
//! picks which ones.
//!
//! "A database is connected" means the environment variable `PLEOCHROMA_HARNESS_LIBRARY` names
//! a `facet_diagrams.sqlite`. The harness opens that file read-only once, for one snapshot
//! (`VACUUM INTO`), and never writes it; `SQLite` may put its `-wal` and `-shm` files beside a
//! database in WAL mode while it reads. [`relaunch_with_database`] takes the snapshot into the
//! throw-away profile after the profile's own data was wiped and before the app starts, and the
//! app and the harness work on the copy. Without the variable the fixture library of
//! `fixtures::library_designs` is used.
//!
//! The copy holds the designs with their pictures and figures, and nothing the owner saved for
//! himself: no jobs, plans, variants, materials, tags or marks. They must not satisfy a wait,
//! take a click or appear in a picture.
//!
//! Every random choice of the tutorial scenarios comes from [`SeededRng`], seeded by
//! `PLEOCHROMA_HARNESS_SEED`, so a failing run can be repeated.

use super::Ctx;
use crate::{harness_effects::seed::seed_of, harness_privacy::no_file_note, harness_support};
use pleochroma::geometry::meet_solver::SolveStrategy;
use pleochroma_editor::loading::design_from_asc_text;
use pleochroma_vault::db::sqlite::{Database, personal_rows::clear_personal_rows};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub use crate::harness_effects::geometry::{GeometryTier, geometry_label, same_geometry};
pub use crate::harness_effects::seed::DEFAULT_SEED;
pub use crate::harness_privacy::COPY_NOTE;

/// The environment variable that connects an existing library database.
pub const ENV_LIBRARY: &str = "PLEOCHROMA_HARNESS_LIBRARY";
/// The environment variable that seeds every random choice of the tutorial scenarios.
pub const ENV_SEED: &str = "PLEOCHROMA_HARNESS_SEED";

/// Where the designs of the library lessons come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibrarySource {
    /// The designs of `fixtures::library_designs`, written into a fresh library.
    Fixtures,
    /// This database file, copied into the profile before launch.
    Database(PathBuf),
}

/// The configured source: the database named by [`ENV_LIBRARY`] when that file exists, else the
/// fixtures. The second value is a note for the report when the variable was set but unusable.
#[must_use]
pub fn configured_source() -> (LibrarySource, Option<String>) {
    let Some(raw) = std::env::var_os(ENV_LIBRARY).filter(|v| !v.is_empty()) else {
        return (LibrarySource::Fixtures, None);
    };
    let path = PathBuf::from(raw);
    if path.is_file() {
        (LibrarySource::Database(path), None)
    } else {
        (LibrarySource::Fixtures, Some(no_file_note(ENV_LIBRARY)))
    }
}

/// The seed of this run: [`ENV_SEED`] as a number, a hash of it when it is any other text, else
/// [`DEFAULT_SEED`].
#[must_use]
pub fn harness_seed() -> u64 {
    std::env::var(ENV_SEED).map_or(DEFAULT_SEED, |text| seed_of(&text))
}

/// A small deterministic generator (splitmix64). `salt` separates the independent choices made
/// from one seed (which tutorials, which library designs) so they do not mirror each other.
pub struct SeededRng(u64);

impl SeededRng {
    /// A generator for `seed` and `salt`.
    #[must_use]
    pub const fn new(seed: u64, salt: u64) -> Self {
        Self(seed ^ salt.wrapping_mul(0x9e37_79b9_7f4a_7c15))
    }

    /// The next 64 random bits.
    pub const fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Shuffles `items` in place (Fisher-Yates).
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let bound = u64::try_from(i + 1).unwrap_or(u64::MAX);
            let j = usize::try_from(self.next_u64() % bound).unwrap_or(0);
            items.swap(i, j);
        }
    }
}

/// `items` in a seeded random order.
#[must_use]
pub fn shuffled<T>(mut items: Vec<T>, seed: u64, salt: u64) -> Vec<T> {
    SeededRng::new(seed, salt).shuffle(&mut items);
    items
}

/// Relaunches the app on a copy of the library database `original`.
///
/// Shuts the app down, wipes what it persisted, seeds the settings the scenario started with,
/// writes a snapshot of `original` as the profile's library database and launches the app on
/// that copy. Returns the path of the copy.
///
/// # Errors
///
/// The database path would lie outside the profile, the file cannot be copied, or the app
/// does not start.
pub fn relaunch_with_database(ctx: &mut Ctx<'_>, original: &Path) -> Result<PathBuf, String> {
    relaunch_with_database_seeded(ctx, original, false)
}

/// [`relaunch_with_database`]; with `rough_color_plan` the saved plan with a stored rough color
/// (`rough_color_seed`) is written into the copy before the app starts, so the original is never
/// touched.
///
/// The order is: shut down, wipe, settings, copy, launch. What the shutdown found wrong is
/// reported by the next health check.
///
/// # Errors
///
/// Those of [`relaunch_with_database`], and a failed seed.
pub fn relaunch_with_database_seeded(
    ctx: &mut Ctx<'_>,
    original: &Path,
    rough_color_plan: bool,
) -> Result<PathBuf, String> {
    let mut copied = None;
    ctx.app.relaunch_with(ctx.profile, &ctx.seed, |profile| {
        // The wipe can change the working directory where the new app looks for the database.
        let target = harness_support::database_path();
        if !profile.contains(&target) {
            return Err(format!(
                "the library database would be {} which is outside the profile",
                target.display()
            ));
        }
        copy_database(original, &target)?;
        if rough_color_plan {
            super::rough_color_seed::seed(profile)?;
        }
        copied = Some(target);
        Ok(())
    })?;
    copied.ok_or_else(|| "the library database was not installed".to_owned())
}

/// Copies the database `original` to `target` as one consistent snapshot and empties the personal
/// rows of the copy.
///
/// The copy holds the designs with their pictures and figures, and nothing the owner saved for
/// himself: no jobs, plans, variants, materials, tags or marks. They must not satisfy a wait,
/// take a click or appear in a picture.
///
/// # Errors
///
/// The copy would overwrite its source, the snapshot fails, or the copy cannot be emptied.
pub fn copy_database(original: &Path, target: &Path) -> Result<(), String> {
    copy_database_observed(original, target, |_| Ok(()))
}

/// [`copy_database`] with `observe` given the source connection just before the snapshot.
///
/// The harness's own check registers a hook there to commit to the source while the copy runs.
///
/// # Errors
///
/// Those of [`copy_database`], and the error of `observe`.
pub fn copy_database_observed(
    original: &Path,
    target: &Path,
    observe: impl FnOnce(&mut rusqlite::Connection) -> Result<(), String>,
) -> Result<(), String> {
    if let (Ok(a), Ok(b)) = (fs::canonicalize(original), fs::canonicalize(target))
        && a == b
    {
        return Err("the library copy would overwrite its own source".to_owned());
    }
    pleochroma_vault::test_designs::snapshot_library_observed(original, target, observe)?;
    clear_personal_rows(target)
        .map_err(|error| format!("cannot empty the personal rows of the copy: {error:#}"))
}

/// How many tier rows the design of fixture or attachment text `asc` has when the editor opens
/// it (flat plus concave), or `None` when it does not parse.
#[must_use]
pub fn tier_rows_of_asc(file_name: &str, asc: &str, lw_ratio: Option<&str>) -> Option<usize> {
    let loaded = design_from_asc_text(file_name, asc, lw_ratio).ok()?;
    Some(loaded.design.tiers.len() + loaded.design.concave_tiers.len())
}

/// One flat tier of the original design with its solved mast.
#[derive(Clone, Debug)]
pub struct OriginalTier {
    /// The tier's signed angle and raw index positions.
    pub geometry: GeometryTier,
    /// The solved mast, or `None` when the solve did not give this tier one.
    pub mast: Option<f64>,
}

/// The original design's flat tiers, for comparing a built design with it.
pub struct OriginalGeometry {
    /// The original's gear tooth count.
    pub gear_teeth: u32,
    /// Each flat tier with its solved mast; `mast` is `None` when the solve did not give that
    /// tier a mast.
    pub tiers: Vec<OriginalTier>,
}

/// The flat tiers of fixture or attachment text `asc` (see [`OriginalGeometry`]).
///
/// `None` when it does not parse. A built design is compared with these, not only by
/// count. The masts come from the core solver (`Design::solve`) on the original itself.
#[must_use]
pub fn tier_geometry_of_asc(
    file_name: &str,
    asc: &str,
    lw_ratio: Option<&str>,
) -> Option<OriginalGeometry> {
    let loaded = design_from_asc_text(file_name, asc, lw_ratio).ok()?;
    let solved = loaded.design.solve().ok();
    let gear_teeth = loaded.design.meta.gear_teeth_abs();
    let mut tiers: Vec<OriginalTier> = loaded
        .design
        .tiers
        .iter()
        .enumerate()
        .map(|(at, tier)| {
            let mast = solved
                .as_ref()
                .and_then(|all| all.get(at))
                .filter(|tier| !matches!(tier.strategy, SolveStrategy::Failed))
                .map(|tier| tier.mast);
            OriginalTier {
                geometry: GeometryTier {
                    angle_deg: tier.angle_deg,
                    indices: tier.indices.clone(),
                },
                mast,
            }
        })
        .collect();
    tiers.sort_by(|a, b| {
        a.geometry
            .angle_deg
            .total_cmp(&b.geometry.angle_deg)
            .then_with(|| geometry_label(&a.geometry).cmp(&geometry_label(&b.geometry)))
    });
    Some(OriginalGeometry { gear_teeth, tiers })
}

/// The editor's live design gear tooth count and flat tiers, in stored order, signed as the
/// design holds them; `None` without a live design.
#[must_use]
pub fn built_geometry() -> Option<(u32, Vec<GeometryTier>)> {
    harness_support::editor_tiers().map(|(gear_teeth, tiers)| {
        let tiers = tiers
            .into_iter()
            .map(|tier| GeometryTier {
                angle_deg: tier.angle_deg,
                indices: tier.indices,
            })
            .collect();
        (gear_teeth, tiers)
    })
}

/// The geometry of the first `.asc` attachment of library entry `entry_id`, see
/// [`tier_geometry_of_asc`]; read from the profile's COPY of the database.
#[must_use]
pub fn tier_geometry_in_database(copy: &Path, entry_id: i64) -> Option<OriginalGeometry> {
    let db = Database::open_read_only(copy.to_str()?).ok()?;
    let full = db.get_diagram_full(entry_id).ok()??;
    let file = full
        .attached_files
        .iter()
        .find(|file| file.name.to_ascii_lowercase().ends_with(".asc"))?;
    let text = String::from_utf8_lossy(&file.content);
    tier_geometry_of_asc(&file.name, &text, full.lw_ratio.as_deref())
}

/// The tier-row count of the first `.asc` attachment of library entry `entry_id`, read from the
/// profile's COPY of the database (never the original) through a read-only connection.
#[must_use]
pub fn tier_rows_in_database(copy: &Path, entry_id: i64) -> Option<usize> {
    let db = Database::open_read_only(copy.to_str()?).ok()?;
    let full = db.get_diagram_full(entry_id).ok()??;
    let file = full
        .attached_files
        .iter()
        .find(|file| file.name.to_ascii_lowercase().ends_with(".asc"))?;
    let text = String::from_utf8_lossy(&file.content);
    tier_rows_of_asc(&file.name, &text, full.lw_ratio.as_deref())
}

#[cfg(test)]
mod tests {
    use pleochroma_vault::test_designs::snapshot_library;
    use crate::harness_effects::siblings::database_siblings;
    use std::fs;

    #[test]
    fn the_snapshot_is_one_file_with_the_rows_of_the_live_wal() {
        let dir = tempfile::tempdir().expect("temporary folder");
        let source = dir.path().join("source.sqlite");
        let target = dir.path().join("target.sqlite");
        // The writer stays open, so the rows live only in its -wal file.
        let writer = rusqlite::Connection::open(&source).expect("open the source");
        writer
            .execute_batch(
                "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; \
                 CREATE TABLE t(x INTEGER); INSERT INTO t VALUES (1),(2),(3);",
            )
            .expect("fill the source");
        assert_eq!(
            database_siblings(&source),
            ["source.sqlite-wal", "source.sqlite-shm"]
        );

        assert_eq!(snapshot_library(&source, &target), Ok(()));
        // Before any connection to the copy exists: the last one to close removes both files.
        assert_eq!(database_siblings(&target), [] as [String; 0]);
        let copy = rusqlite::Connection::open(&target).expect("open the copy");
        let rows: i64 = copy
            .query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0))
            .expect("count the rows");
        assert_eq!(rows, 3);

        // An index as the library has it calls a function of the application.
        pleochroma_vault::db::sqlite::register_sql_functions(&writer)
            .expect("register the functions");
        writer
            .execute_batch(
                "CREATE TABLE d(name TEXT); CREATE INDEX d_name ON d(name_key(name));",
            )
            .expect("index the source");
        let indexed = dir.path().join("indexed.sqlite");
        assert_eq!(snapshot_library(&source, &indexed), Ok(()));
    }

    #[test]
    fn the_snapshot_reads_the_original_and_never_writes_it() {
        let dir = tempfile::tempdir().expect("temporary folder");
        let source = dir.path().join("source.sqlite");
        let log = dir.path().join("source.sqlite-wal");
        let target = dir.path().join("target.sqlite");
        // The writer stays open, so the rows live only in the log.
        let writer = rusqlite::Connection::open(&source).expect("open the source");
        writer
            .execute_batch(
                "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; \
                 CREATE TABLE t(x INTEGER); INSERT INTO t VALUES (1),(2),(3);",
            )
            .expect("fill the source");
        let read = || {
            (
                fs::read(&source).expect("read the database"),
                fs::read(&log).expect("read the log"),
            )
        };
        let before = read();
        assert!(!before.1.is_empty(), "the log holds the rows");

        assert_eq!(snapshot_library(&source, &target), Ok(()));
        assert_eq!(read(), before);
        let copy = rusqlite::Connection::open(&target).expect("open the copy");
        let rows: i64 = copy
            .query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0))
            .expect("count the rows");
        assert_eq!(rows, 3);

        let missing = dir.path().join("missing.sqlite");
        let unused = dir.path().join("unused.sqlite");
        let error = snapshot_library(&missing, &unused)
            .expect_err("a missing source gives no snapshot");
        assert!(error.starts_with("cannot open "), "{error}");
        assert!(error.contains("read-only"), "{error}");
        assert!(!missing.exists(), "{}", missing.display());
    }
}
