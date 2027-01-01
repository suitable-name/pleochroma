//! Opening a design file (`.psdd`, `.asc`, `.gem` or `.gcs`) through the same shared entry
//! points the desktop's Open uses.
//!
//! | File | Path |
//! |---|---|
//! | `.psdd` | `pleochroma_cut_core::native::design_from_str` |
//! | `.asc` | `decode_asc_bytes`, then `design_from_asc_text` |
//! | `.gem`, `.gcs` | `pleochroma_editor::files::convert_foreign_design`, then the `.asc` path |
//!
//! A `.psdd` file carries more than the design: the printed proportions of the catalogue
//! row it came from, a custom-material snapshot, a history trail, the `[meta]` table and its
//! attachments. [`Loaded`] keeps all of it, and [`Loaded::design_text`] writes it back
//! unchanged around whatever design a command produced, so `solve --out` and `retarget --out`
//! never drop what the file held. Nothing is minted: no new id and no timestamp, which is what
//! keeps the output deterministic.
//!
//! What the `.psdd` loader set aside or repaired (`LoadedDesign::load_notes`) goes to standard
//! error, one `note: FILE: ...` line each ([`Loaded::with_load_notes`]), so a report on standard
//! output does not change with it.

use crate::{
    materials::Catalogue,
    outcome::{CliError, CommandResult, Outcome},
};
use pleochroma::{geometry::stone_metrics::ExternalProportions, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    Design,
    native::{
        AttachmentBlob, CustomMaterialSnapshot, DesignExtras, DesignMetadata, design_from_str,
        design_to_string, try_gem_material_from_custom_snapshot, unused_snapshot_curves_sentence,
    },
};
use pleochroma_editor::{
    cut_sheet::SheetDetails,
    files::{InputFileKind, convert_foreign_design, converted_refusal},
    loading::design_from_asc_text,
};
use pleochroma_formats::{asc::decode_asc_bytes, native::design::DESIGN_EXTENSION_DOTTED};
use std::{fmt::Write as _, path::Path};

/// How the load note on unused per-axis curves begins. The rest of that sentence is also what
/// the scoring note says of a library material, which is not repeated.
const UNUSED_CURVES_LEAD: &str = "The custom material's per-axis curves are not used. ";

/// What a `.psdd` file holds besides the design itself.
#[derive(Debug, Default)]
struct Kept {
    printed_proportions: Option<ExternalProportions>,
    custom_material: Option<CustomMaterialSnapshot>,
    history_entries: Vec<String>,
    metadata: DesignMetadata,
    attachments: Vec<AttachmentBlob>,
}

/// A design file that has been opened.
#[derive(Debug)]
pub struct Loaded {
    /// The design.
    pub design: Design,
    /// What to call it: its first header line, else the file's name without its extension.
    pub name: String,
    /// The file's own name, without its folder.
    pub file_name: String,
    /// The kind of file it was: `.psdd`, `.asc`, `.gem` or `.gcs`.
    pub source: &'static str,
    /// What the reader noted: a draft flag, converter warnings.
    pub notes: Vec<String>,
    /// The most decimals a facet record of the schedule writes its mast with ([`mast_decimals`]);
    /// `None` for a `.psdd` file, which stores no schedule text.
    pub mast_decimals: Option<usize>,
    /// What the loader set aside or repaired in a `.psdd` file, for standard error.
    load_notes: Vec<String>,
    kept: Kept,
}

/// The most decimals any facet record of the `.asc` text `asc_text` writes its mast with.
///
/// Facet records are the `a` lines: 5 decimals for `GemCad` 4.x, 8 for `GemCad` 5. A five-decimal
/// mast is quantised to `1e-5`, which opens a designed meet by a few millionths of the stone.
/// `None` when there is no facet record.
#[must_use]
pub fn mast_decimals(asc_text: &str) -> Option<usize> {
    asc_text
        .lines()
        .filter_map(|line| {
            let mut tokens = line.split_whitespace();
            if tokens.next()? != "a" {
                return None;
            }
            let mast = tokens.nth(1)?;
            Some(mast.split_once('.').map_or(0, |(_, fraction)| {
                fraction.chars().take_while(char::is_ascii_digit).count()
            }))
        })
        .max()
}

/// The design's display name: its first non-blank header line that is no marker, else
/// `file_name` without its extension.
fn display_name(design: &Design, file_name: &str) -> String {
    design
        .meta
        .headers
        .iter()
        .map(|header| header.trim())
        .find(|header| !header.is_empty() && !pleochroma_formats::asc::is_marker_header(header))
        .map_or_else(
            || {
                Path::new(file_name).file_stem().map_or_else(
                    || file_name.to_string(),
                    |stem| stem.to_string_lossy().into_owned(),
                )
            },
            str::to_string,
        )
}

impl Loaded {
    fn new(
        design: Design,
        file_name: &str,
        source: &'static str,
        notes: Vec<String>,
        kept: Kept,
    ) -> Self {
        Self {
            name: display_name(&design, file_name),
            design,
            file_name: file_name.to_string(),
            source,
            notes,
            mast_decimals: None,
            load_notes: Vec::new(),
            kept,
        }
    }

    /// One `note: FILE: ...` line for each thing the loader set aside or repaired that none
    /// of the texts in `shown` already states.
    #[must_use]
    pub fn load_note_lines(&self, shown: &[&str]) -> String {
        let mut lines = String::new();
        for note in &self.load_notes {
            let said = note.strip_prefix(UNUSED_CURVES_LEAD).unwrap_or(note);
            if !shown.iter().any(|text| text.contains(said)) {
                let _ = writeln!(lines, "note: {}: {note}", self.file_name);
            }
        }
        lines
    }

    /// [`Self::load_note_lines`] after one line for each of [`Self::notes`], for a command
    /// whose output carries no report: nothing else says them.
    #[must_use]
    pub fn all_note_lines(&self) -> String {
        let mut lines = String::new();
        for note in &self.notes {
            let _ = writeln!(lines, "note: {}: {note}", self.file_name);
        }
        let loader = self.load_note_lines(&[&lines]);
        lines.push_str(&loader);
        lines
    }

    /// [`Self::with_load_notes`] for a command without a report: [`Self::all_note_lines`] at
    /// the head of standard error.
    ///
    /// # Errors
    ///
    /// The error of `result`, for a file with no note.
    pub fn with_all_notes(&self, result: CommandResult) -> CommandResult {
        headed(&self.all_note_lines(), result)
    }

    /// `result`, the result of a command on this file, with [`Self::load_note_lines`] at the
    /// head of its standard error. A failed command keeps them ahead of its error line. A file
    /// with no load note leaves `result` as it is.
    ///
    /// # Errors
    ///
    /// The error of `result`, for a file with no load note.
    pub fn with_load_notes(&self, result: CommandResult) -> CommandResult {
        if self.load_notes.is_empty() {
            return result;
        }
        let outcome = result.unwrap_or_else(|error| Outcome::failure(&error));
        let lines = self.load_note_lines(&[&outcome.stdout, &outcome.stderr]);
        headed(&lines, Ok(outcome))
    }

    /// A design that did not come from a file, for the tests.
    #[cfg(test)]
    pub fn in_memory(design: Design, file_name: &str) -> Self {
        Self::new(
            design,
            file_name,
            DESIGN_EXTENSION_DOTTED,
            Vec::new(),
            Kept::default(),
        )
    }

    /// The custom material snapshot the file carried, under the design's own material name;
    /// `None` when the file carried none.
    #[must_use]
    pub fn file_snapshot(&self) -> Option<(&str, &CustomMaterialSnapshot)> {
        Some((
            self.design.material.name.as_deref()?,
            self.kept.custom_material.as_ref()?,
        ))
    }

    /// The custom material the file carried, as a `GemMaterial` under the design's own
    /// material name; `None` when the file carried none.
    ///
    /// # Errors
    ///
    /// [`CliError::design`] when the file's snapshot holds a number a material cannot be built
    /// from.
    pub fn file_material(&self) -> Result<Option<GemMaterial>, CliError> {
        let Some((name, snapshot)) = self.file_snapshot() else {
            return Ok(None);
        };
        try_gem_material_from_custom_snapshot(name, snapshot)
            .map(Some)
            .map_err(|error| {
                CliError::design(format!(
                    "the file's custom material \"{name}\" cannot be used: {error}"
                ))
            })
    }

    /// The header words of a printed cutting sheet for this file: the `.psdd` file's own
    /// title, designer, shape and notes where it has them, else the design's `.asc` header and
    /// footnote lines (the only source for any other kind of file). `date_text` is printed as
    /// given; the sheet never reads a clock.
    #[must_use]
    pub fn sheet_details(&self, date_text: &str) -> SheetDetails {
        SheetDetails::from_metadata(&self.design, &self.kept.metadata, date_text)
    }

    /// The catalogue of this file: the library at `db`, and the file's own custom material.
    ///
    /// # Errors
    ///
    /// [`CliError::io`] when the library cannot be opened; [`CliError::design`] when the file's
    /// custom material cannot be used.
    pub fn catalogue(&self, db: Option<&Path>) -> Result<Catalogue, CliError> {
        Catalogue::open(db, self.file_material()?)
    }

    /// The text of a `.psdd` file holding `design` and everything this file held.
    ///
    /// The custom-material snapshot written is the one of the library material `design` names
    /// (`catalogue`, built as the desktop's Save builds it: see [`crate::materials`]), else the
    /// file's own, and the file's own only while `design` still names the material the file
    /// named: after a retarget to another material it would describe the wrong one. A design on
    /// a built-in material carries no snapshot.
    ///
    /// # Errors
    ///
    /// [`CliError::design`] when the design cannot be written (a `[meta]` value or attachment
    /// the file format refuses).
    pub fn design_text(&self, design: &Design, catalogue: &Catalogue) -> Result<String, CliError> {
        let same_material = match (&design.material.name, &self.design.material.name) {
            (Some(now), Some(then)) => now.eq_ignore_ascii_case(then),
            _ => false,
        };
        let library_snapshot = design
            .material
            .name
            .as_deref()
            .and_then(|name| catalogue.library_snapshot(name));
        let extras = DesignExtras {
            custom_material: library_snapshot.or_else(|| {
                same_material
                    .then_some(self.kept.custom_material.as_ref())
                    .flatten()
            }),
            history_entries: &self.kept.history_entries,
            metadata: Some(&self.kept.metadata),
            attachments: &self.kept.attachments,
        };
        design_to_string(design, self.kept.printed_proportions.as_ref(), &extras).map_err(|error| {
            CliError::design(format!(
                "the design cannot be written as a {DESIGN_EXTENSION_DOTTED} file: {error}"
            ))
        })
    }
}

/// `result` with `lines` at the head of its standard error, a failure's error line after
/// them; without lines, `result` as it is.
fn headed(lines: &str, result: CommandResult) -> CommandResult {
    if lines.is_empty() {
        return result;
    }
    let mut outcome = result.unwrap_or_else(|error| Outcome::failure(&error));
    outcome.stderr.insert_str(0, lines);
    Ok(outcome)
}

/// Reads and opens the design file at `path`.
///
/// # Errors
///
/// [`CliError::io`] when the file cannot be read; [`CliError::design`] when it is not a design
/// this tool opens or does not parse.
pub fn load_path(path: &Path) -> Result<Loaded, CliError> {
    let bytes = std::fs::read(path)
        .map_err(|error| CliError::io(format!("cannot read {}: {error}", path.display())))?;
    let file_name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    from_bytes(&file_name, &bytes)
}

/// Opens a design from `bytes` under the name `file_name` (which decides what kind of file it
/// is, except that a `.toml` is judged by its header).
///
/// # Errors
///
/// [`CliError::design`] when the kind is not a design this tool opens or the content does not
/// parse.
pub fn from_bytes(file_name: &str, bytes: &[u8]) -> Result<Loaded, CliError> {
    let Some(kind) = InputFileKind::classify(file_name, bytes) else {
        return Err(CliError::design(format!(
            "{file_name}: not a design file this tool opens (expected {DESIGN_EXTENSION_DOTTED}, .asc, .gem or .gcs)"
        )));
    };
    match kind {
        InputFileKind::Asc => from_asc(file_name, bytes),
        InputFileKind::Design => from_native(file_name, bytes),
        InputFileKind::Gem | InputFileKind::Gcs => from_foreign(file_name, kind, bytes),
        InputFileKind::Hdr => Err(CliError::design(format!(
            "{file_name}: a Radiance .hdr file is an HDR map, not a design"
        ))),
    }
}

fn from_asc(file_name: &str, bytes: &[u8]) -> Result<Loaded, CliError> {
    let text = decode_asc_bytes(bytes);
    let loaded = design_from_asc_text(file_name, &text, None).map_err(|error| {
        CliError::design(format!(
            "{file_name}: not readable .asc cutting instructions: {error}"
        ))
    })?;
    let mut opened = Loaded::new(
        loaded.design,
        file_name,
        ".asc",
        Vec::new(),
        Kept::default(),
    );
    opened.mast_decimals = mast_decimals(&text);
    Ok(opened)
}

fn from_foreign(file_name: &str, kind: InputFileKind, bytes: &[u8]) -> Result<Loaded, CliError> {
    let converted = convert_foreign_design(file_name, kind, bytes)
        .map_err(|error| CliError::design(format!("{file_name}: {error}")))?;
    let mut loaded = design_from_asc_text(&converted.asc_file_name, &converted.asc_text, None)
        .map_err(|error| {
            CliError::design(format!("{file_name}: {}", converted_refusal(&error)))
        })?;
    loaded.design.apply_imported_frosting(&converted.frosting);
    let notes = converted
        .warnings
        .iter()
        .map(|warning| format!("converter: {warning}"))
        .collect();
    let source = if kind == InputFileKind::Gem {
        ".gem"
    } else {
        ".gcs"
    };
    let mut opened = Loaded::new(loaded.design, file_name, source, notes, Kept::default());
    opened.mast_decimals = mast_decimals(&converted.asc_text);
    Ok(opened)
}

fn from_native(file_name: &str, bytes: &[u8]) -> Result<Loaded, CliError> {
    let text = std::str::from_utf8(bytes).map_err(|_| {
        CliError::design(format!(
            "{file_name}: a {DESIGN_EXTENSION_DOTTED} file is UTF-8 text, and this one is not"
        ))
    })?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let loaded =
        design_from_str(text).map_err(|error| CliError::design(format!("{file_name}: {error}")))?;
    let mut notes = Vec::new();
    if loaded.draft {
        notes.push(
            "the file was saved as a draft because the design did not solve at the time"
                .to_string(),
        );
    }
    notes.extend(
        loaded
            .restorable_custom_material
            .as_ref()
            .and_then(unused_snapshot_curves_sentence),
    );
    let kept = Kept {
        printed_proportions: loaded.printed_proportions,
        custom_material: loaded.restorable_custom_material,
        history_entries: loaded.history_entries,
        metadata: loaded.metadata,
        attachments: loaded.attachments,
    };
    let mut opened = Loaded::new(
        loaded.design,
        file_name,
        DESIGN_EXTENSION_DOTTED,
        notes,
        kept,
    );
    opened.load_notes = loaded.load_notes;
    Ok(opened)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        outcome::{EXIT_DESIGN, EXIT_IO},
        testing,
    };

    const TINY_ASC: &str =
        "GemCad 5.0\ng 96 0.0\ny 4 y\nI 1.54\na -41.000000 0.64991234 92 n 1 84\n";

    #[test]
    fn an_asc_file_opens_and_is_named_after_its_file() {
        let loaded = from_bytes("tiny.asc", TINY_ASC.as_bytes()).expect("opens");
        assert_eq!(loaded.design.tiers.len(), 1);
        assert_eq!(loaded.name, "tiny");
        assert_eq!(loaded.source, ".asc");
        assert_eq!(loaded.file_name, "tiny.asc");
        assert_eq!(loaded.notes.len(), 0);
    }

    #[test]
    fn a_header_line_names_the_design() {
        let mut design = testing::template();
        design.meta.headers = vec!["  ".to_string(), "  My Stone ".to_string()];
        assert_eq!(display_name(&design, "x.asc"), "My Stone");
        design.meta.headers.clear();
        assert_eq!(display_name(&design, "stones/x.asc"), "x");
    }

    #[test]
    fn a_file_is_shown_under_its_title_and_not_under_a_marker() {
        let mut design = testing::template();
        design.meta.headers = vec![
            "RECONSTRUCTED -- x".to_string(),
            "  My Stone ".to_string(),
        ];
        assert_eq!(display_name(&design, "stones/x.asc"), "My Stone");
        design.meta.headers.truncate(1);
        assert_eq!(display_name(&design, "stones/x.asc"), "x");
    }

    #[test]
    fn a_bad_asc_names_the_file() {
        let error = from_bytes("junk.asc", b"this is not a schedule").expect_err("not a schedule");
        assert_eq!(error.code, EXIT_DESIGN);
        assert!(error.message.starts_with("junk.asc:"), "{}", error.message);
    }

    #[test]
    fn an_unreadable_asc_file_is_called_by_its_name() {
        let error = from_bytes("stone.asc", b"this is not a schedule").expect_err("not readable");
        assert!(
            error
                .message
                .starts_with("stone.asc: not readable .asc cutting instructions: "),
            "{}",
            error.message
        );
    }

    #[test]
    fn a_design_file_round_trips_its_tiers_and_material() {
        let design = testing::template();
        let first = Loaded::in_memory(design.clone(), "stone.psdd");
        let none = Catalogue::default();
        let text = first.design_text(&design, &none).expect("writes");
        let again = from_bytes("stone.psdd", text.as_bytes()).expect("opens");
        assert_eq!(again.source, DESIGN_EXTENSION_DOTTED);
        assert_eq!(testing::shape(&again.design), testing::shape(&design));
        assert_eq!(again.design.material.name, design.material.name);
        // Writing it again gives the same bytes: nothing is minted.
        let second = again
            .design_text(&again.design, &none)
            .expect("writes again");
        assert_eq!(text, second);
    }

    #[test]
    fn a_byte_order_mark_is_tolerated() {
        let design = testing::template();
        let text = Loaded::in_memory(design.clone(), "s.psdd")
            .design_text(&design, &Catalogue::default())
            .expect("writes");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(text.as_bytes());
        let loaded = from_bytes("s.psdd", &bytes).expect("opens with a BOM");
        assert_eq!(testing::shape(&loaded.design), testing::shape(&design));
    }

    #[test]
    fn a_design_file_that_is_not_text_is_refused() {
        let error = from_bytes("bad.psdd", &[0xFF, 0xFE, 0x00, 0x01]).expect_err("not text");
        assert_eq!(error.code, EXIT_DESIGN);
    }

    #[test]
    fn files_the_tool_does_not_open_are_refused_by_kind() {
        let unknown = from_bytes("notes.txt", b"hello").expect_err("unknown kind");
        assert!(
            unknown.message.contains("not a design file"),
            "{}",
            unknown.message
        );
        let hdr = from_bytes("sky.hdr", b"#?RADIANCE").expect_err("an HDR map");
        assert!(hdr.message.contains("is an HDR map"), "{}", hdr.message);
        for error in [unknown, hdr] {
            assert_eq!(error.code, EXIT_DESIGN);
        }
    }

    #[test]
    fn a_missing_file_is_an_io_error() {
        let error = load_path(&testing::temp_path("absent.psdd")).expect_err("absent");
        assert_eq!(error.code, EXIT_IO);
        assert!(error.message.contains("cannot read"), "{}", error.message);
    }

    #[test]
    fn a_file_on_disk_opens_like_its_bytes() {
        let path = testing::temp_path("on-disk.asc");
        std::fs::write(&path, TINY_ASC).expect("write the fixture");
        let loaded = load_path(&path).expect("opens");
        assert_eq!(loaded.design.tiers.len(), 1);
        assert_eq!(loaded.file_name, "on-disk.asc");
        let _ = std::fs::remove_file(&path);
    }

    /// A file whose per-axis curves lie in the wrong order opens, and a note says that the
    /// curves are not used.
    #[test]
    fn a_files_unused_per_axis_curves_are_noted() {
        let mut snapshot =
            CustomMaterialSnapshot::new(1.76, 0.02, -0.008, None, "Trigonal", "UniaxialNegative");
        snapshot.dispersion_model_e =
            Some(pleochroma_formats::native::DispersionModelDto::Cauchy {
                a: 1.8,
                b: 0.0105,
                c: 0.0,
            });
        let mut design = testing::template();
        design.material.name = Some("Crossed".to_string());
        let extras = DesignExtras {
            custom_material: Some(&snapshot),
            ..DesignExtras::default()
        };
        let text = design_to_string(&design, None, &extras).expect("writes");
        let loaded = from_bytes("crossed.psdd", text.as_bytes()).expect("opens");
        assert!(
            loaded.notes.iter().any(|note| note
                .starts_with("The custom material's per-axis curves are not used. At 380 nm")),
            "{:?}",
            loaded.notes
        );
        assert!(
            loaded
                .file_material()
                .is_ok_and(|material| material.is_some())
        );
    }

    /// Every command that opens a design says what the loader set aside, once, on standard
    /// error under the file's name; a whole file gets no line, and standard output is the
    /// same with the damaged value as without it.
    #[test]
    fn load_notes_go_to_standard_error_and_leave_standard_output_alone() {
        let path = testing::write_design("load-notes.psdd", &testing::template());
        let target = testing::temp_path("load-notes-out.asc")
            .to_string_lossy()
            .into_owned();
        let commands: [&[&str]; 6] = [
            &["info", &path],
            &["info", &path, "--json"],
            &["solve", &path],
            &["validate", &path],
            &["metrics", &path, "--ri", "1.76", "--csv"],
            &["export", &path, "--out", &target],
        ];
        let clean: Vec<_> = commands.iter().map(|words| testing::run(words)).collect();
        let mut text = std::fs::read_to_string(&path).expect("the fixture");
        text.push_str("\n[render_effects.inclusions]\npreset = \"Future Silk\"\ndensity = 0.5\n");
        std::fs::write(&path, text).expect("the fixture folder is writable");
        for (words, clean) in commands.iter().zip(clean) {
            let damaged = testing::run(words);
            assert!(!clean.stderr.contains("note: load-notes.psdd"), "{words:?}");
            assert_eq!(damaged.stdout, clean.stdout, "{words:?}");
            assert_eq!(damaged.exit, clean.exit, "{words:?}");
            assert!(
                damaged
                    .stderr
                    .starts_with("note: load-notes.psdd: The inclusion preset \"Future Silk\""),
                "{words:?}: {}",
                damaged.stderr
            );
            assert_eq!(
                damaged.stderr.matches("Future Silk").count(),
                1,
                "{words:?}"
            );
        }
    }

    /// The sentence on unused per-axis curves stands in a report's own notes, or goes to
    /// standard error, never both.
    #[test]
    fn the_unused_curves_sentence_is_said_once() {
        let mut snapshot =
            CustomMaterialSnapshot::new(1.76, 0.02, -0.008, None, "Trigonal", "UniaxialNegative");
        snapshot.dispersion_model_e =
            Some(pleochroma_formats::native::DispersionModelDto::Cauchy {
                a: 1.8,
                b: 0.0105,
                c: 0.0,
            });
        let mut design = testing::template();
        design.material.name = Some("Crossed".to_string());
        let extras = DesignExtras {
            custom_material: Some(&snapshot),
            ..DesignExtras::default()
        };
        let path = testing::temp_path("load-notes-curves.psdd");
        let text = design_to_string(&design, None, &extras).expect("writes");
        std::fs::write(&path, text).expect("the fixture folder is writable");
        let path = path.to_string_lossy().into_owned();
        let target = testing::temp_path("load-notes-curves.asc")
            .to_string_lossy()
            .into_owned();
        // `info` lists the sentence in its report; `export` has no report.
        for words in [vec!["info", &path], vec!["export", &path, "--out", &target]] {
            let outcome = testing::run(&words);
            let said = format!("{}{}", outcome.stdout, outcome.stderr);
            assert_eq!(
                said.matches("per-axis curves are not used").count(),
                1,
                "{words:?}: {said}"
            );
        }
    }

    /// `export` and `census` print no report, so a draft flag goes to standard error; the
    /// written file is the one of a finished design.
    #[test]
    fn a_draft_is_noted_by_the_commands_without_a_report() {
        let path = testing::temp_path("draft-notes.psdd");
        let target = testing::temp_path("draft-notes-out.asc")
            .to_string_lossy()
            .into_owned();
        let design = testing::template();
        let write = |draft| {
            let text = pleochroma_cut_core::native::design_to_string_with_draft(
                &design,
                None,
                &DesignExtras::default(),
                draft,
            )
            .expect("writes");
            std::fs::write(&path, text).expect("the fixture folder is writable");
        };
        let input = path.to_string_lossy().into_owned();
        let line = "note: draft-notes.psdd: the file was saved as a draft because the design did \
                    not solve at the time\n";

        write(false);
        let clean = testing::run(&["export", &input, "--out", &target]);
        assert_eq!(clean.stderr, "");
        write(true);
        let draft = testing::run(&["export", &input, "--out", &target]);
        assert_eq!(draft.stderr, line);
        assert_eq!(draft.stdout, clean.stdout);
        assert_eq!(draft.files, clean.files);
        let census = testing::run(&["census", &input, "--targets", "1.8", "--modes", "shift"]);
        assert_eq!(census.stderr.matches(line).count(), 1, "{}", census.stderr);
    }

    /// What the `.gcs` converter says is printed once each by `export`, which has no report.
    #[test]
    fn converter_warnings_are_noted_by_export() {
        let whole = testing::write_design("converter-notes.psdd", &testing::template());
        let gcs = testing::temp_path("converter-notes.gcs")
            .to_string_lossy()
            .into_owned();
        let exported = testing::run(&["export", &whole, "--out", &gcs]);
        let text = testing::file_text(&exported, &gcs).expect("a .gcs file");
        // An element the reader does not know, ahead of the first one it does.
        let text = text.replacen("<index", "<unhandled/>\n<index", 1);
        std::fs::write(&gcs, &text).expect("the fixture folder is writable");
        let expected = from_bytes("converter-notes.gcs", text.as_bytes())
            .expect("opens")
            .notes
            .iter()
            .map(|note| format!("note: converter-notes.gcs: {note}\n"))
            .collect::<Vec<_>>()
            .concat();
        assert!(expected.contains("unhandled"), "{expected}");

        let target = testing::temp_path("converter-notes-out.asc")
            .to_string_lossy()
            .into_owned();
        let outcome = testing::run(&["export", &gcs, "--out", &target]);
        assert_eq!(outcome.stderr, expected);
        assert_eq!(outcome.stdout, "");
    }

    #[test]
    fn the_file_material_is_only_there_when_the_file_had_a_snapshot() {
        let loaded = Loaded::in_memory(testing::template(), "s.psdd");
        assert!(
            loaded
                .file_material()
                .is_ok_and(|material| material.is_none())
        );
        assert_eq!(
            loaded.catalogue(None).expect("no library").custom().len(),
            0
        );
    }
}
