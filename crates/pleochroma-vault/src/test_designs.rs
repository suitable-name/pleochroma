//! Published designs that tests of the workspace use, read from the design library instead of
//! from files in the repository.
//!
//! The designs are other people's work, published on [facetdiagrams.org](https://facetdiagrams.org/).
//! The repository does not carry them: a test asks for one with [`asc`] and gets its `.asc`
//! text from the design library (`facet_diagrams.sqlite`) of the machine it runs on. Without
//! the library, or with a library that lacks the design, [`asc`] returns `None` and prints a
//! line saying so; the test then skips itself, so a checkout without the library still passes.
//!
//! The skip line of [`asc`] is written to standard error directly, past libtest's capture, so
//! it shows in a passing run too. A line in a log is still easy to miss, so the skip rule has
//! a counterpart: the test `design_library_is_present`
//! (`crates/pleochroma-vault/tests/design_library_present.rs`, built on [`check_library`]) FAILS
//! unless the library is found or the environment variable `PLEOCHROMA_NO_TEST_LIBRARY` is
//! `1`. A machine without the library sets that variable and accepts the skips on purpose;
//! everywhere else a missing library turns one test red instead of silently skipping many.
//!
//! Where the library is looked for, first match wins:
//!
//! 1. the environment variable `PLEOCHROMA_TEST_LIBRARY`;
//! 2. the environment variable `PLEOCHROMA_HARNESS_LIBRARY` (the UI harness's library);
//! 3. `facet_diagrams.sqlite` at the root of the workspace.
//!
//! To run these tests elsewhere, import the designs of [`TestDesign`] from the pages its
//! [`TestDesign::url`] names (the program's Library > Import, or the catalogue download)
//! into a library and point `PLEOCHROMA_TEST_LIBRARY` at it. Each design is matched by its
//! page address and the name of its `.asc` file.
//!
//! A design the owner imported locally has no page: its address is `local://` and the name of
//! its file, and it is imported into the library by its `.asc` file.
//!
//! Only for tests and examples: the module exists with the `test-designs` feature, which no
//! application turns on.

use crate::{
    db::sqlite::Database,
    model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, file::AttachedFile},
};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

/// Takes one consistent read-only snapshot, including committed rows still in the WAL.
///
/// # Errors
///
/// The source cannot be opened, the destination exists or cannot be written, or SQLite
/// cannot represent the destination path as UTF-8.
pub fn snapshot_library(original: &Path, target: &Path) -> Result<(), String> {
    snapshot_library_observed(original, target, |_| Ok(()))
}

/// Takes a snapshot after handing the read-only connection to an observation hook.
///
/// If observation or copying fails, the newly reserved destination is removed.
///
/// # Errors
///
/// Those of [`snapshot_library`], or the hook's error.
pub fn snapshot_library_observed(
    original: &Path,
    target: &Path,
    observe: impl FnOnce(&mut Connection) -> Result<(), String>,
) -> Result<(), String> {
    let target = std::path::absolute(target)
        .map_err(|error| format!("cannot resolve the snapshot path {}: {error}", target.display()))?;
    let destination = target.to_str()
        .ok_or_else(|| format!("the snapshot path {} is not valid UTF-8", target.display()))?;
    let mut source = Connection::open_with_flags(original, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| format!("cannot open {} read-only: {error}", original.display()))?;
    // Building the copied indexes calls the library's SQL functions.
    crate::db::sqlite::register_sql_functions(&source)
        .map_err(|error| format!("cannot read {}: {error:#}", original.display()))?;
    // Reserve the empty destination: SQLite allows an empty file, but callers must never
    // replace an existing one, including an empty file or a link.
    drop(
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|error| format!("cannot create the snapshot {}: {error}", target.display()))?,
    );
    let result = observe(&mut source).and_then(|()| {
        source
            .execute("VACUUM INTO ?1", [destination])
            .map(drop)
            .map_err(|error| format!("cannot snapshot {} into {}: {error}", original.display(), target.display()))
    });
    if let Err(message) = result {
        return match fs::remove_file(&target) {
            Ok(()) => Err(message),
            Err(error) => Err(format!("{message}. Could not remove incomplete snapshot {}: {error}", target.display())),
        };
    }
    Ok(())
}

/// A published design a test of the workspace uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TestDesign {
    /// PC 05.115 CrackOtto-Step by Ottorino Invernizzi: 103 tiers, the heaviest design.
    CrackOttoStep,
    /// PC 46.019 For Fun by Michiko Huyhn.
    ForFun,
    /// PC 43.001A Shah (Replica): tiers without names.
    ShahReplica,
    /// PC 42.060 Large Texas Star by Charles `McCoy`.
    LargeTexasStar,
    /// PC 45.149 Round Trichecker-12 by Fred W. Van Sant.
    RoundTrichecker12,
    /// PC 45.140 Cam's Portuguese by Greg Ninedorf.
    CamsPortuguese,
    /// PC 13.156 RBC-445 by Richard B Conley.
    Rbc445,
    /// PC 11.020 Octahedron: two tiers.
    Octahedron,
    /// PC 11.051 Mini Square Barion #4.
    MiniSquareBarion4,
    /// PC 01.298 Six Main Hilite LB.
    SixMainHiliteLb,
    /// PC 01.612 Briolette of India Replica by Robert W. Strickland.
    BrioletteOfIndia,
    /// PC 21.086F FVS-44 Octabar-X by Fred W. Van Sant, its `.asc` file.
    OctabarX,
    /// PC 21.086F FVS-44 Octabar-X, its Gem Cut Studio `.gcs` file (the same page).
    OctabarXGcs,
    /// Pentalume Sapphire by Niklas Gussek, imported locally (no facetdiagrams.org page).
    Pentalume,
}

impl TestDesign {
    /// Every design of this list.
    pub const ALL: [Self; 14] = [
        Self::CrackOttoStep,
        Self::ForFun,
        Self::ShahReplica,
        Self::LargeTexasStar,
        Self::RoundTrichecker12,
        Self::CamsPortuguese,
        Self::Rbc445,
        Self::Octahedron,
        Self::MiniSquareBarion4,
        Self::SixMainHiliteLb,
        Self::BrioletteOfIndia,
        Self::OctabarX,
        Self::OctabarXGcs,
        Self::Pentalume,
    ];

    /// The catalogue number and name, as the design's first header line has them.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::CrackOttoStep => "PC 05.115 CrackOtto-Step",
            Self::ForFun => "PC 46.019 For Fun",
            Self::ShahReplica => "PC 43.001A Shah (Replica)",
            Self::LargeTexasStar => "PC 42.060 Large Texas Star",
            Self::RoundTrichecker12 => "PC 45.149 Round Trichecker-12",
            Self::CamsPortuguese => "PC 45.140 Cam's Portuguese",
            Self::Rbc445 => "PC 13.156 RBC-445",
            Self::Octahedron => "PC 11.020 Octahedron",
            Self::MiniSquareBarion4 => "PC 11.051 Mini Square Barion #4",
            Self::SixMainHiliteLb => "PC 01.298 Six Main Hilite LB",
            Self::BrioletteOfIndia => "PC 01.612 Briolette of India Replica",
            Self::OctabarX => "PC 21.086F FVS-44 Octabar-X",
            Self::OctabarXGcs => "PC 21.086F FVS-44 Octabar-X (.gcs)",
            Self::Pentalume => "Pentalume Sapphire",
        }
    }

    /// The design's page on facetdiagrams.org, where it can be downloaded; for a design
    /// imported locally ([`Self::Pentalume`]) its `local://` address in the library.
    #[must_use]
    pub const fn url(self) -> &'static str {
        match self {
            Self::CrackOttoStep => "https://facetdiagrams.org/diagram/05-115-crackotto-step/",
            Self::ForFun => "https://facetdiagrams.org/diagram/46-019-for-fun/",
            Self::ShahReplica => "https://facetdiagrams.org/diagram/43-001a-shah-replica/",
            Self::LargeTexasStar => "https://facetdiagrams.org/diagram/42-060-large-texas-star/",
            Self::RoundTrichecker12 => {
                "https://facetdiagrams.org/diagram/45-149-round-trichecker-12/"
            }
            Self::CamsPortuguese => "https://facetdiagrams.org/diagram/45-140-cams-portuguese/",
            Self::Rbc445 => "https://facetdiagrams.org/diagram/13-156-rbc-445/",
            Self::Octahedron => "https://facetdiagrams.org/diagram/11-020-octahedron/",
            Self::MiniSquareBarion4 => {
                "https://facetdiagrams.org/diagram/11-051-mini-square-barion-4/"
            }
            Self::SixMainHiliteLb => "https://facetdiagrams.org/diagram/01-298-six-main-hilite-lb/",
            Self::BrioletteOfIndia => {
                "https://facetdiagrams.org/diagram/01-612-briolette-of-india-replica/"
            }
            Self::OctabarX | Self::OctabarXGcs => {
                "https://facetdiagrams.org/diagram/21-086f-fvs-44-octabar-x-2/"
            }
            Self::Pentalume => "local://Pentalume_Sapphire.asc",
        }
    }

    /// What to do when the library lacks the design: import it from its page, or, for a design
    /// imported locally, import its `.asc` file.
    #[must_use]
    pub fn import_hint(self) -> String {
        match self {
            Self::Pentalume => {
                "import its .asc file Pentalume_Sapphire.asc (Library > Import)".to_string()
            }
            _ => format!("import it from {}", self.url()),
        }
    }

    /// The name of the design's file on its page (`.asc`, or `.gcs` for [`Self::OctabarXGcs`]).
    #[must_use]
    pub const fn file_name(self) -> &'static str {
        match self {
            Self::Octahedron => "pc11020.asc",
            Self::MiniSquareBarion4 => "pc11051.asc",
            Self::SixMainHiliteLb => "pc01298.asc",
            Self::BrioletteOfIndia => "pc01612.asc",
            Self::OctabarX => "pc21086f.asc",
            Self::OctabarXGcs => {
                "l1000-h0724-f085-i064-b83-ri170-215-octagon-pc21086f-fvs-044-octabar-x-by-van-sant-fred-w.gcs"
            }
            Self::CrackOttoStep => "pc05115.asc",
            Self::ForFun => "pc46019.asc",
            Self::ShahReplica => "pc43001a.asc",
            Self::LargeTexasStar => "pc42060.asc",
            Self::RoundTrichecker12 => "pc45149.asc",
            Self::CamsPortuguese => "pc45140.asc",
            Self::Rbc445 => "pc13156.asc",
            Self::Pentalume => "pentalume_sapphire.asc",
        }
    }
}

/// The `.asc` text of `design`, read from the design library.
///
/// `None`, with a line on standard error, when there is no library or the library lacks the
/// design. A test that gets `None` returns at once: it is skipped, not failed.
#[must_use]
pub fn asc(design: TestDesign) -> Option<String> {
    let mut said = Vec::new();
    let text = asc_reporting(library_path().as_deref(), design, &mut said);
    if text.is_none() {
        let line = String::from_utf8_lossy(&said);
        report_skip(line.trim_end().trim_start_matches("skipped: "));
    }
    text
}

/// [`asc`] against the library at `library` (`None`: there is none), with the skip line
/// written to `report`.
///
/// # Panics
///
/// When the skip line cannot be written: a skip nobody hears of would read as a pass.
#[must_use]
pub fn asc_reporting(
    library: Option<&Path>,
    design: TestDesign,
    report: &mut dyn Write,
) -> Option<String> {
    let skip = match library {
        None => format!(
            "{} needs the design library (set PLEOCHROMA_TEST_LIBRARY); {}",
            design.name(),
            design.import_hint()
        ),
        Some(path) => match read(path, design) {
            Ok(Some(text)) => return Some(text),
            Ok(None) => format!(
                "{} is not in the library {}; {}",
                design.name(),
                path.display(),
                design.import_hint()
            ),
            Err(error) => format!(
                "{} could not be read from {}: {error}",
                design.name(),
                path.display()
            ),
        },
    };
    write_skip(report, &skip);
    None
}

/// The environment variable that names the file a run collects its skips in.
const SKIP_RECORD_VARIABLE: &str = "PLEOCHROMA_SKIP_RECORD";

/// Reports that `what` cannot be tested on this machine: `skipped: <what>`.
///
/// Written to standard error itself: the runner hides what `eprintln!` of a passed test prints.
/// When `PLEOCHROMA_SKIP_RECORD` names a file, the skip is also appended to it under the name of
/// the calling thread, which the test runner gives the full path of the test
/// ([`record_skip`]).
///
/// # Panics
///
/// When the line cannot be written: a skip nobody hears of would read as a pass.
pub fn report_skip(what: &str) {
    write_skip(&mut std::io::stderr(), what);
    if let Some(record) = std::env::var_os(SKIP_RECORD_VARIABLE) {
        let thread = std::thread::current();
        record_skip(Path::new(&record), thread.name().unwrap_or_default(), what);
    }
}

/// Appends the line `test<TAB>what` to the skip record at `record`.
///
/// # Panics
///
/// When the record cannot be written.
pub fn record_skip(record: &Path, test: &str, what: &str) {
    let line = format!("{test}\t{}\n", what.replace(['\n', '\r', '\t'], " "));
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(record)
        .and_then(|mut file| file.write_all(line.as_bytes()));
    assert!(written.is_ok(), "{what} (not recorded: {written:?})");
}

/// Writes the line of [`report_skip`] to `report`.
fn write_skip(report: &mut dyn Write, what: &str) {
    let written = writeln!(report, "skipped: {what}");
    assert!(written.is_ok(), "{what} (not reported: {written:?})");
}

/// Writes a library at `path` that holds `content` as the file of `design`.
///
/// For the tests of the skip boundary, which need a library that is there whatever the machine
/// has; the content is the test's own, never a published design.
///
/// # Panics
///
/// When the library cannot be written.
pub fn write_library(path: &Path, design: TestDesign, content: &str) {
    let path = path.to_str().expect("a test library path is UTF-8");
    let db = Database::new(Some(path)).expect("the test library opens");
    let entry = FacetingDiagramEntry {
        title: design.name().to_string(),
        url: design.url().to_string(),
        design_id: String::new(),
    };
    let id = db
        .save_diagram_entry(&entry, "local-import")
        .expect("the test entry saves");
    let detail = FacetingDiagramDetail {
        attached_files: vec![AttachedFile {
            name: design.file_name().to_string(),
            url: String::new(),
            content: content.as_bytes().to_vec(),
        }],
        ..FacetingDiagramDetail::default()
    };
    db.save_diagram_detail(&detail, id)
        .expect("the test detail saves");
}

/// The `.asc` texts of `designs`, in order, or `None` when any one is missing (each missing
/// design is named on standard error).
#[must_use]
pub fn all(designs: &[TestDesign]) -> Option<Vec<String>> {
    // Every design is asked for, also after a missing one, so each missing design is named.
    let texts: Vec<String> = designs.iter().filter_map(|&design| asc(design)).collect();
    (texts.len() == designs.len()).then_some(texts)
}

/// An excerpt of a design's text, made of the lines that begin with `starts`.
///
/// For each of `starts`, in that order, the first line of `text` that begins with it (ignoring
/// the line's leading spaces), each ended by `\n`. `None`, with a line on standard error, when
/// one of them is not found, so a test can skip itself.
///
/// For tests that need only some lines of a design (its file line, gear line and a few tiers):
/// they name the lines by their beginnings, such as `"a -41.000000"` or `"H PC 46.019"`, and
/// the lines themselves come from the library.
#[must_use]
pub fn pick_lines(text: &str, starts: &[&str]) -> Option<String> {
    let mut out = String::new();
    for start in starts {
        let Some(line) = text
            .lines()
            .map(str::trim_start)
            .find(|line| line.starts_with(start))
        else {
            report_skip(&format!(
                "the design in the library has no line that starts with {start:?}"
            ));
            return None;
        };
        out.push_str(line.trim_end_matches('\r'));
        out.push('\n');
    }
    Some(out)
}

/// The environment variable that says a machine has no design library on purpose: with the
/// value `1`, [`check_library`] accepts a missing library.
pub const NO_LIBRARY_VARIABLE: &str = "PLEOCHROMA_NO_TEST_LIBRARY";

/// Whether the design library is found, or its absence was declared.
///
/// `Ok` with the library's path (`None` when the absence was declared with
/// `PLEOCHROMA_NO_TEST_LIBRARY=1`), else an `Err` with the sentence that says how to fix it.
/// Reads [`library_path`] and the environment.
///
/// # Errors
/// The library is not found and the absence was not declared.
pub fn check_library() -> Result<Option<PathBuf>, String> {
    let declared = std::env::var(NO_LIBRARY_VARIABLE).is_ok_and(|value| value == "1");
    check_library_of(library_path(), declared)
}

/// The decision of [`check_library`] for a given lookup result and declaration.
fn check_library_of(
    found: Option<PathBuf>,
    declared_absent: bool,
) -> Result<Option<PathBuf>, String> {
    match found {
        Some(path) => Ok(Some(path)),
        None if declared_absent => Ok(None),
        None => Err(format!(
            "the design library is not found, so every test that reads a published design \
             skips itself. Point PLEOCHROMA_TEST_LIBRARY (or PLEOCHROMA_HARNESS_LIBRARY) at a \
             facet_diagrams.sqlite that holds the designs of test_designs::TestDesign, or put \
             it at the workspace root. On a machine that has no library on purpose, set \
             {NO_LIBRARY_VARIABLE}=1 to accept the skips."
        )),
    }
}

/// The library file, when one is found (see the module documentation for the order).
#[must_use]
pub fn library_path() -> Option<PathBuf> {
    for variable in ["PLEOCHROMA_TEST_LIBRARY", "PLEOCHROMA_HARNESS_LIBRARY"] {
        if let Some(value) = std::env::var_os(variable) {
            let path = PathBuf::from(value);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../facet_diagrams.sqlite");
    root.is_file().then_some(root)
}

/// The design's file from the library at `path`, opened read-only. The design is the entry of
/// its page address; a library that stores the page under the other spelling of its address
/// (with or without the trailing slash) is matched too. Several copies of the file under one
/// entry are the same download; the first is taken.
fn read(path: &Path, design: TestDesign) -> rusqlite::Result<Option<String>> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let url = design.url();
    let bytes: Option<Vec<u8>> = connection
        .query_row(
            "SELECT a.content FROM diagram_entries e \
             JOIN diagram_details d ON d.entry_id = e.id \
             JOIN attached_files a ON a.detail_id = d.id \
             WHERE (e.url = ?1 OR e.url = ?2) AND lower(a.name) = ?3 \
             ORDER BY a.id LIMIT 1",
            (url, url.trim_end_matches('/'), design.file_name()),
            |row| row.get(0),
        )
        .optional()?;
    Ok(bytes.map(|bytes| text_of(&bytes)))
}

/// The text of an `.asc` file: UTF-8, or Latin-1 for the older files that are not.
fn text_of(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec())
        .unwrap_or_else(|_| bytes.iter().map(|&b| char::from(b)).collect())
}

#[cfg(test)]
mod tests {
    use super::{
        NO_LIBRARY_VARIABLE, TestDesign, asc_reporting, check_library_of, record_skip,
        snapshot_library, snapshot_library_observed, write_library, write_skip,
    };
    use crate::db::sqlite::{register_sql_functions, tests::fixtures::{TempDir, temp_db_path}};
    use rusqlite::Connection;
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn a_snapshot_holds_the_rows_that_wait_in_the_log() {
        let dir = TempDir::new("wal-snapshot");
        let source = dir.join("source.sqlite");
        let target = dir.join("target.sqlite");
        let writer = Connection::open(&source).expect("open source");
        register_sql_functions(&writer).expect("register library functions");
        writer
            .execute_batch(
                "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
\
                 CREATE TABLE designs(title TEXT);
\
                 CREATE INDEX by_title ON designs(name_key(title));
\
                 PRAGMA wal_checkpoint(TRUNCATE);
\
                 INSERT INTO designs VALUES ('Only in the log');",
            )
            .expect("leave a committed row in the WAL");
        let log = dir.join("source.sqlite-wal");
        let original = fs::read(&source).expect("read source bytes");
        let wal = fs::read(&log).expect("read WAL bytes");
        assert_ne!(wal, [] as [u8; 0]);

        let detached = dir.join("detached.sqlite");
        fs::write(&detached, &original).expect("copy main file only for the control");
        let main_only = Connection::open(&detached).expect("open the main-file-only control");
        register_sql_functions(&main_only).expect("register library functions");
        let count: i64 = main_only.query_row("SELECT COUNT(*) FROM designs", [], |row| row.get(0))
            .expect("read the checkpointed table");
        assert_eq!(count, 0, "the main file must not already hold the test row");

        snapshot_library(&source, &target).expect("snapshot the live source");
        assert_eq!(fs::read(&source).expect("reread source"), original);
        assert_eq!(fs::read(&log).expect("reread WAL"), wal);
        assert!(!dir.join("target.sqlite-wal").exists());
        assert!(!dir.join("target.sqlite-shm").exists());
        let copy = Connection::open(&target).expect("open standalone snapshot");
        register_sql_functions(&copy).expect("register library functions");
        let title: String = copy.query_row("SELECT title FROM designs", [], |row| row.get(0))
            .expect("read the row from the snapshot");
        assert_eq!(title, "Only in the log");

        let missing = dir.join("missing.sqlite");
        let unused = dir.join("unused.sqlite");
        let error = snapshot_library(&missing, &unused).expect_err("missing source");
        assert!(error.contains(missing.to_str().expect("UTF-8 path")), "{error}");
        assert!(!missing.exists());
        assert!(!unused.exists());

        let occupied = dir.join("occupied.sqlite");
        fs::write(&occupied, b"").expect("create an empty existing destination");
        let error = snapshot_library(&source, &occupied).expect_err("existing destination");
        assert!(error.contains(occupied.to_str().expect("UTF-8 path")), "{error}");
        assert_eq!(
            fs::read(occupied).expect("read preserved destination"),
            [] as [u8; 0]
        );
    }

    #[test]
    fn snapshot_failure_releases_only_the_reserved_destination() {
        let dir = TempDir::new("snapshot-rollback");
        let source = dir.join("source.sqlite");
        Connection::open(&source)
            .expect("open source")
            .execute_batch("CREATE TABLE designs(title TEXT); INSERT INTO designs VALUES ('Kept');")
            .expect("write the source");
        let original = fs::read(&source).expect("read source bytes");
        let occupied = dir.join("occupied.sqlite");
        let marker = b"existing destination";
        fs::write(&occupied, marker).expect("write unrelated bytes");

        for (target_name, fail_in_hook) in [("before-vacuum.sqlite", true), ("in-vacuum.sqlite", false)] {
            let target = dir.join(target_name);
            let error = snapshot_library_observed(&source, &target, |connection| {
                assert_eq!(fs::read(&target).expect("the destination was reserved"), [] as [u8; 0]);
                if fail_in_hook {
                    return Err("observation refused the snapshot".to_owned());
                }
                // SQLite refuses VACUUM inside a transaction, including on this read-only connection.
                connection.execute_batch("BEGIN").expect("start a read transaction");
                Ok(())
            })
            .expect_err("snapshot fails");
            if fail_in_hook {
                assert_eq!(error, "observation refused the snapshot");
            } else {
                assert!(
                    error.starts_with("cannot snapshot ")
                        && error.contains("cannot VACUUM from within a transaction"),
                    "{error}"
                );
            }
            assert!(!target.exists(), "incomplete snapshot {target_name} remains");
            assert_eq!(fs::read(&source).expect("reread source"), original);
            assert_eq!(fs::read(&occupied).expect("reread unrelated file"), marker);

            snapshot_library(&source, &target).expect("retry on the same destination");
            let copy = Connection::open(&target).expect("open the retried snapshot");
            let title: String = copy.query_row("SELECT title FROM designs", [], |row| row.get(0))
                .expect("read the copied row");
            assert_eq!(title, "Kept");
        }

        let error = snapshot_library_observed(&source, &occupied, |_| {
            panic!("an occupied destination must be refused before observation");
        })
        .expect_err("refuse an occupied destination");
        assert!(error.starts_with("cannot create the snapshot "), "{error}");
        assert_eq!(fs::read(&source).expect("reread source"), original);
        assert_eq!(fs::read(&occupied).expect("reread occupied destination"), marker);
    }

    #[cfg(unix)]
    #[test]
    fn a_snapshot_refuses_a_non_utf8_destination() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};

        let dir = TempDir::new("non-utf8-snapshot");
        let source = dir.join("source.sqlite");
        let target = dir.join(OsString::from_vec(b"invalid-\xff.sqlite".to_vec()));
        let _writer = Connection::open(&source).expect("open source");
        let error = snapshot_library(&source, &target).expect_err("unrepresentable SQLite path");
        assert!(error.contains("not valid UTF-8"), "{error}");
        assert!(!target.exists());
        assert!(!dir.join("invalid-\u{fffd}.sqlite").exists());
    }

    /// Each skip is one appended line under its test's name. Fails when the record is
    /// overwritten or a reason breaks the line.
    #[test]
    fn a_recorded_skip_is_appended_under_its_test() {
        let record = temp_db_path("skip-record");
        record_skip(&record, "gpu::a", "gpu::a: no adapter");
        record_skip(&record, "gpu::b", "two\nlines\tand a tab");
        assert_eq!(
            std::fs::read_to_string(&record).expect("the record reads"),
            "gpu::a\tgpu::a: no adapter\ngpu::b\ttwo lines and a tab\n"
        );
    }

    /// A report that refuses every write.
    struct Closed;

    impl std::io::Write for Closed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_reported_skip_is_one_line_the_summary_can_read() {
        let mut out = Vec::new();
        write_skip(&mut out, "a_test: no Pentalume Sapphire");
        assert_eq!(
            String::from_utf8(out).expect("the skip line is UTF-8"),
            "skipped: a_test: no Pentalume Sapphire\n"
        );
    }

    #[test]
    #[should_panic(expected = "a_test: no design")]
    fn a_skip_that_cannot_be_reported_fails() {
        write_skip(&mut Closed, "a_test: no design");
    }

    /// A missing library, and a library without the design, are reported as
    /// a skip that names it; a library with the design hands out its text and reports nothing.
    /// Fails when the skip line is dropped or `None` is returned before it.
    #[test]
    fn a_missing_pentalume_is_reported_as_a_named_skip() {
        let mut report = Vec::new();
        assert_eq!(
            asc_reporting(None, TestDesign::Pentalume, &mut report),
            None
        );
        let line = String::from_utf8(report).expect("the skip line is UTF-8");
        assert!(
            line.starts_with("skipped: Pentalume Sapphire needs the design library")
                && line.contains("Pentalume_Sapphire.asc"),
            "{line}"
        );

        let path = temp_db_path("skip_boundary");
        write_library(&path, TestDesign::Pentalume, "the test's own text");
        let mut report = Vec::new();
        let present = asc_reporting(Some(&path), TestDesign::Pentalume, &mut report);
        let other = asc_reporting(Some(&path), TestDesign::Octahedron, &mut report);
        assert_eq!(present.as_deref(), Some("the test's own text"));
        assert_eq!(other, None);
        let line = String::from_utf8(report).expect("the skip line is UTF-8");
        assert!(
            line.starts_with("skipped: PC 11.020 Octahedron is not in the library"),
            "only the absent design is reported: {line}"
        );
        assert_eq!(line.lines().count(), 1, "{line}");
    }

    /// A found library passes, whatever the declaration says.
    #[test]
    fn a_found_library_passes() {
        let path = PathBuf::from("facet_diagrams.sqlite");
        assert_eq!(
            check_library_of(Some(path.clone()), false),
            Ok(Some(path.clone()))
        );
        assert_eq!(check_library_of(Some(path.clone()), true), Ok(Some(path)));
    }

    /// A missing library that was not declared fails, and the message says how to fix it.
    #[test]
    fn a_missing_library_fails_and_says_how_to_fix_it() {
        let message = check_library_of(None, false).expect_err("a missing library must fail");
        assert!(message.contains("PLEOCHROMA_TEST_LIBRARY"), "{message}");
        assert!(message.contains(NO_LIBRARY_VARIABLE), "{message}");
    }

    /// A missing library declared absent passes, with no path.
    #[test]
    fn a_declared_absence_passes() {
        assert_eq!(check_library_of(None, true), Ok(None));
    }
}
