//! Published designs that tests of the workspace use, read from the design library instead of
//! from files in the repository.
//!
//! The designs are other people's work, published on [facetdiagrams.org](https://facetdiagrams.org/).
//! The repository does not carry them: a test asks for one with [`asc`] and gets its `.asc`
//! text from the design library (`facet_diagrams.sqlite`) of the machine it runs on. Without
//! the library, or with a library that lacks the design, [`asc`] returns `None` and prints a
//! line saying so; the test then skips itself, so a checkout without the library still passes.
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
//! Only for tests and examples: the module exists with the `test-designs` feature, which no
//! application turns on.

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::path::{Path, PathBuf};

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
}

impl TestDesign {
    /// Every design of this list.
    pub const ALL: [Self; 13] = [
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
        }
    }

    /// The design's page on facetdiagrams.org, where it can be downloaded.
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
        }
    }
}

/// The `.asc` text of `design`, read from the design library.
///
/// `None`, with a line on standard error, when there is no library or the library lacks the
/// design. A test that gets `None` returns at once: it is skipped, not failed.
#[must_use]
pub fn asc(design: TestDesign) -> Option<String> {
    let Some(path) = library_path() else {
        eprintln!(
            "skipped: {} needs the design library (set PLEOCHROMA_TEST_LIBRARY); the design is at {}",
            design.name(),
            design.url()
        );
        return None;
    };
    match read(&path, design) {
        Ok(Some(text)) => Some(text),
        Ok(None) => {
            eprintln!(
                "skipped: {} is not in the library {}; import it from {}",
                design.name(),
                path.display(),
                design.url()
            );
            None
        }
        Err(error) => {
            eprintln!(
                "skipped: {} could not be read from {}: {error}",
                design.name(),
                path.display()
            );
            None
        }
    }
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
            eprintln!("skipped: the design in the library has no line that starts with {start:?}");
            return None;
        };
        out.push_str(line.trim_end_matches('\r'));
        out.push('\n');
    }
    Some(out)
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
