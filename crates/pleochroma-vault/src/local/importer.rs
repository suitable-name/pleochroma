//! The bytes-in importer: one picked file's bytes become a parsed, measured
//! [`ImportedAsc`], with no database, no paths and no threads.
//!
//! Desktop, Android and the browser all run this one function. What differs between them
//! stays with the caller: where the bytes come from, the panic guard around the call, the
//! measuring geometry (the two hooks of [`import_bytes`], usually built on
//! [`apply_measured_metadata`](super::apply_measured_metadata)), how a failure reads to the
//! user, and how the row is stored (see
//! [`reconcile_import`](super::reconcile_import)).
//!
//! The function does no panic isolation of its own: measuring reaches into geometry code
//! this crate does not own, so callers wrap the call in the same guard they use elsewhere.

use super::{
    ConvertError, DesignFileKind, ImportError, ImportedAsc, build_import, design_file_to_asc_text,
    import_asc_bytes_noted, import_native_design, is_native_design_name,
    native_design::apply_beside_design_file,
};
use crate::model::{detail::FacetingDiagramDetail, file::AttachedFile};
use pleochroma_formats::native::design::MAX_DESIGN_TEXT_BYTES;

/// The largest `.asc`, `.gem` or `.gcs` file that is read: 16 MiB. A schedule is a few
/// kilobytes; the limit only stops a wrong file from being read into memory.
pub const MAX_SCHEDULE_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// What kind of design file a picked file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportKind {
    /// `.asc` cutting instructions (and any other file the caller does not classify).
    Asc,
    /// A self-contained `.psdd` design file.
    Design,
    /// `GemCAD`'s binary `.gem` save file.
    Gem,
    /// Gem Cut Studio's XML `.gcs` file.
    Gcs,
}

impl ImportKind {
    /// The kind `file_name` names by its extension: a design file, `.gem` or `.gcs`;
    /// anything else reads as `.asc` text.
    #[must_use]
    pub fn from_file_name(file_name: &str) -> Self {
        if is_native_design_name(file_name) {
            return Self::Design;
        }
        match DesignFileKind::from_file_name(file_name) {
            Some(DesignFileKind::Gem) => Self::Gem,
            Some(DesignFileKind::Gcs) => Self::Gcs,
            Some(DesignFileKind::Asc) | None => Self::Asc,
        }
    }

    /// The longest file of this kind that is read, in bytes.
    #[must_use]
    pub const fn size_limit(self) -> u64 {
        match self {
            Self::Design => MAX_DESIGN_TEXT_BYTES,
            Self::Asc | Self::Gem | Self::Gcs => MAX_SCHEDULE_FILE_BYTES,
        }
    }

    /// The conversion this kind needs to become `.asc`; `None` for a kind read directly.
    const fn foreign(self) -> Option<DesignFileKind> {
        match self {
            Self::Gem => Some(DesignFileKind::Gem),
            Self::Gcs => Some(DesignFileKind::Gcs),
            Self::Asc | Self::Design => None,
        }
    }
}

/// Which step of [`import_bytes`] a failure came from, so a caller can word it its own way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportStage {
    /// A design file did not read.
    Design,
    /// An `.asc` file did not parse.
    Asc,
    /// A `.gem` or `.gcs` did not convert to `.asc` cutting instructions.
    Convert,
    /// The `.asc` text a converted `.gem` or `.gcs` produced did not parse.
    ConvertedSchedule,
}

/// The typed error a failed [`import_bytes`] step ended in, so a caller can match on it
/// instead of on the message text.
#[derive(Debug)]
#[non_exhaustive]
pub enum ImportCause {
    /// A design file or an `.asc` text did not read (stages `Design`, `Asc` and
    /// `ConvertedSchedule`).
    Import(ImportError),
    /// A `.gem` or `.gcs` did not convert to `.asc` (stage `Convert`).
    Convert(ConvertError),
}

impl From<ImportError> for ImportCause {
    fn from(error: ImportError) -> Self {
        Self::Import(error)
    }
}

impl From<ConvertError> for ImportCause {
    fn from(error: ConvertError) -> Self {
        Self::Convert(error)
    }
}

/// A file [`import_bytes`] could not read.
///
/// It reads as the reader's own message ([`Display`](std::fmt::Display)); the typed error is
/// its [`cause`](Self::cause) and its [`source`](std::error::Error::source).
#[derive(Debug)]
pub struct ImportFailure {
    /// The step that failed.
    pub stage: ImportStage,
    /// The reader's own message, without the file name.
    pub message: String,
    cause: ImportCause,
}

impl ImportFailure {
    /// The typed error of the step that failed.
    #[must_use]
    pub const fn cause(&self) -> &ImportCause {
        &self.cause
    }

    /// The failure as a sentence for the person who picked the file.
    ///
    /// It starts in lower case, to follow a file name.
    #[must_use]
    pub fn sentence(&self) -> String {
        let message = &self.message;
        match self.stage {
            ImportStage::Design => format!("this design file cannot be read: {message}"),
            ImportStage::Asc => format!("this .asc file cannot be read: {message}"),
            ImportStage::Convert => format!("this file cannot be converted: {message}"),
            ImportStage::ConvertedSchedule => {
                format!("the converted design cannot be read: {message}")
            }
        }
    }
}

impl std::fmt::Display for ImportFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ImportFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.cause {
            ImportCause::Import(error) => Some(error),
            ImportCause::Convert(error) => Some(error),
        }
    }
}

/// The [`ImportFailure`] of a reader's `error` at `stage`: its message is the error's text.
fn failure<E: std::fmt::Display + Into<ImportCause>>(
    stage: ImportStage,
) -> impl FnOnce(E) -> ImportFailure {
    move |error| ImportFailure {
        stage,
        message: error.to_string(),
        cause: error.into(),
    }
}

/// What a measure hook of [`import_bytes`] hands back.
///
/// That is nothing (`()`, a hook that cannot fail) or a `Result<(), String>` whose `Err`
/// sentence becomes a warning of the file, so a parse failure inside a measuring step reaches
/// the caller's import summary instead of only a log.
pub trait MeasureReport {
    /// The warning this outcome stands for, if any.
    fn into_warning(self) -> Option<String>;
}

impl MeasureReport for () {
    fn into_warning(self) -> Option<String> {
        None
    }
}

impl MeasureReport for Result<(), String> {
    fn into_warning(self) -> Option<String> {
        self.err()
    }
}

/// One file read: the parsed design and what the converter noted about it.
pub struct ImportedBytes {
    /// The entry, detail and extras, ready to store.
    pub parsed: ImportedAsc,
    /// What the readers noted about the file: for an `.asc` (and the `.asc` text a `.gem`/`.gcs`
    /// converts to) the lines the reader skipped and the records it saw twice; for a
    /// `.gem`/`.gcs` also what the converter noted (a preform section that is not converted,
    /// hidden or guide tiers, a missing refractive index, ...). Empty for a design file and
    /// for a clean file. A file with a warning was not read completely: the caller shows
    /// them, so the user knows the stored design may lack what the file held.
    pub warnings: Vec<String>,
}

/// Reads one file's `bytes` as a `kind` design into an [`ImportedAsc`].
///
/// - `Asc`: the vault's [`import_asc_bytes`](super::import_asc_bytes) (the original bytes are
///   the attachment).
/// - `Design`: [`import_native_design`]; `design_file` is not used.
/// - `Gem` / `Gcs`: converted to `.asc` cutting instructions
///   ([`design_file_to_asc_text`]) and parsed like any `.asc`. The generated text is the
///   entry's design file, renamed to the converted `.asc` name; the ORIGINAL file is attached
///   beside it under `file_name` (a `.gem` also fills `gem_file`), then `design_file`. A
///   `.gcs`'s frosting travels in the extras. The title falls back to the file stem, not the
///   full `file_name`, when the design carries no title header.
///
/// `design_file` is the `<stem>.psdd` design file a caller with
/// a file system found beside the file, as `(name, bytes)`; a caller with only the picked bytes
/// passes `None`. It is attached to the row, and parsed once: a readable one fills the row as a
/// stand-alone design file does (its `[meta]` fields, tags and marks, frosting, crystal axis,
/// surface finish and inclusion choice, in [`ImportedAsc::extras`]), so the row of a schedule
/// imported with its design file is the one the file alone would give. One that does not read
/// stays attached and sets nothing.
///
/// `after_parse` runs on the detail right after the file is parsed (for an `.asc`, with the
/// design file beside it already attached and read; for a `.gem` or `.gcs`, before any
/// attachment is added or renamed); `after_attach` runs last, when the attachments are as they
/// will be stored. A caller measures in the one that matches where its geometry reads from (the
/// angle table: either; the stored design file: `after_attach`). A hook returns `()` or a
/// `Result<(), String>` ([`MeasureReport`]); an `Err` is added to [`ImportedBytes::warnings`].
///
/// # Errors
///
/// An [`ImportFailure`] naming the step that failed and the reader's own message.
pub fn import_bytes<A, B>(
    file_name: &str,
    kind: ImportKind,
    bytes: &[u8],
    design_file: Option<(&str, &[u8])>,
    after_parse: impl FnOnce(&mut FacetingDiagramDetail) -> A,
    after_attach: impl FnOnce(&mut FacetingDiagramDetail) -> B,
) -> Result<ImportedBytes, ImportFailure>
where
    A: MeasureReport,
    B: MeasureReport,
{
    let Some(foreign) = kind.foreign() else {
        let (mut parsed, warnings) = if kind == ImportKind::Design {
            let parsed =
                import_native_design(file_name, bytes).map_err(failure(ImportStage::Design))?;
            (parsed, Vec::new())
        } else {
            let (mut parsed, warnings) = import_asc_bytes_noted(file_name, bytes, design_file)
                .map_err(failure(ImportStage::Asc))?;
            // The design file is already attached; a readable one also states the row's meta
            // and extras, an unreadable one sets nothing.
            if let Some((design_name, design_bytes)) = design_file {
                apply_beside_design_file(&mut parsed, design_name, design_bytes);
            }
            (parsed, warnings)
        };
        let mut warnings = warnings;
        warnings.extend(after_parse(&mut parsed.detail).into_warning());
        warnings.extend(after_attach(&mut parsed.detail).into_warning());
        return Ok(ImportedBytes { parsed, warnings });
    };

    let converted = design_file_to_asc_text(file_name, foreign, bytes)
        .map_err(failure(ImportStage::Convert))?;
    let (mut parsed, schedule_warnings) = build_import(
        file_name,
        &converted.asc_text,
        converted.asc_text.as_bytes(),
        None,
    )
    .map_err(failure(ImportStage::ConvertedSchedule))?;
    let parse_warning = after_parse(&mut parsed.detail).into_warning();
    // `.asc` has no notation for frosting, so what a `.gcs` states is stored with the row. A
    // `.gem` states none, and leaves the row's own alone.
    let mut parsed = if kind == ImportKind::Gcs {
        parsed.with_frosting(&converted.frosting)
    } else {
        parsed
    };
    let asc_name = converted.asc_file_name;
    // `import_asc` names its one attachment after `file_name` but holds the generated `.asc`
    // text: rename it, and keep the original file beside it.
    if let Some(generated) = parsed.detail.attached_files.first_mut() {
        generated.name.clone_from(&asc_name);
    }
    parsed.detail.attached_files.push(AttachedFile {
        name: file_name.to_owned(),
        url: String::new(),
        content: bytes.to_vec(),
    });
    if let Some((name, content)) = design_file {
        parsed.detail.attached_files.push(AttachedFile {
            name: name.to_owned(),
            url: String::new(),
            content: content.to_vec(),
        });
        apply_beside_design_file(&mut parsed, name, content);
    }
    if kind == ImportKind::Gem {
        parsed.detail.gem_file = Some(file_name.to_owned());
    }
    if parsed.entry.title == file_name {
        asc_name
            .trim_end_matches(".asc")
            .clone_into(&mut parsed.entry.title);
    }
    let attach_warning = after_attach(&mut parsed.detail).into_warning();
    let mut warnings = converted.warnings;
    warnings.extend(schedule_warnings);
    warnings.extend(parse_warning);
    warnings.extend(attach_warning);
    Ok(ImportedBytes { parsed, warnings })
}

#[cfg(test)]
mod tests {
    use super::{super::tests::SAMPLE_ASC, *};
    use std::cell::RefCell;

    #[test]
    fn the_kind_follows_the_extension_case_insensitively_and_defaults_to_asc() {
        assert_eq!(ImportKind::from_file_name("a.asc"), ImportKind::Asc);
        assert_eq!(ImportKind::from_file_name("a.ASC"), ImportKind::Asc);
        assert_eq!(ImportKind::from_file_name("a.psdd"), ImportKind::Design);
        assert_eq!(ImportKind::from_file_name("a.GEM"), ImportKind::Gem);
        assert_eq!(ImportKind::from_file_name("a.gcs"), ImportKind::Gcs);
        assert_eq!(ImportKind::from_file_name("a.txt"), ImportKind::Asc);
        assert_eq!(ImportKind::from_file_name("noextension"), ImportKind::Asc);
    }

    #[test]
    fn every_design_file_the_app_can_write_can_be_read() {
        assert_eq!(ImportKind::Design.size_limit(), MAX_DESIGN_TEXT_BYTES);
        for kind in [ImportKind::Asc, ImportKind::Gem, ImportKind::Gcs] {
            assert_eq!(kind.size_limit(), 16 * 1024 * 1024, "{kind:?}");
        }
    }

    /// Pins the sentence of each stage of a failed import.
    #[test]
    fn each_stage_of_a_failed_import_has_its_sentence() {
        let mut failed = import_bytes("bad.asc", ImportKind::Asc, b"nope", None, |_| {}, |_| {})
            .err()
            .expect("no design");
        "x".clone_into(&mut failed.message);
        for (stage, said) in [
            (ImportStage::Design, "this design file cannot be read: x"),
            (ImportStage::Asc, "this .asc file cannot be read: x"),
            (ImportStage::Convert, "this file cannot be converted: x"),
            (
                ImportStage::ConvertedSchedule,
                "the converted design cannot be read: x",
            ),
        ] {
            failed.stage = stage;
            assert_eq!(failed.sentence(), said, "{stage:?}");
            assert_eq!(failed.to_string(), "x");
        }
    }

    /// For an `.asc` the beside design file is already attached when `after_parse` runs
    /// (`parse:2`), as the `import_bytes` doc states.
    #[test]
    fn an_asc_imports_with_its_bytes_a_beside_design_file_and_both_hooks_in_order() {
        let order = RefCell::new(Vec::new());
        let imported = import_bytes(
            "trichecker.asc",
            ImportKind::Asc,
            SAMPLE_ASC.as_bytes(),
            Some(("trichecker.psdd", b"design".as_slice())),
            |detail| {
                order
                    .borrow_mut()
                    .push(format!("parse:{}", detail.attached_files.len()));
            },
            |detail| {
                order
                    .borrow_mut()
                    .push(format!("attach:{}", detail.attached_files.len()));
            },
        )
        .unwrap_or_else(|failure| panic!("{failure}"));
        assert_eq!(imported.parsed.entry.title, "Round Trichecker-12");
        assert_eq!(imported.parsed.entry.url, "local://trichecker.asc");
        assert_eq!(imported.warnings, [] as [String; 0]);
        let names: Vec<&str> = imported
            .parsed
            .detail
            .attached_files
            .iter()
            .map(|f| f.name.as_str())
            .collect();
        assert_eq!(names, ["trichecker.asc", "trichecker.psdd"]);
        assert_eq!(*order.borrow(), ["parse:2", "attach:2"]);
    }

    /// The reader's notes about skipped lines reach the caller for an `.asc`.
    #[test]
    fn an_asc_with_a_line_the_reader_skipped_imports_with_a_warning() {
        let text = format!("{SAMPLE_ASC}this line is not a record\n");
        let imported = import_bytes(
            "noisy.asc",
            ImportKind::Asc,
            text.as_bytes(),
            None,
            |_| {},
            |_| {},
        )
        .unwrap_or_else(|failure| panic!("{failure}"));
        assert!(
            !imported.warnings.is_empty(),
            "the import reports a warning"
        );
        let clean = import_bytes(
            "clean.asc",
            ImportKind::Asc,
            SAMPLE_ASC.as_bytes(),
            None,
            |_| {},
            |_| {},
        )
        .unwrap_or_else(|failure| panic!("{failure}"));
        assert!(clean.warnings.is_empty(), "a clean import has no warning");
    }

    #[test]
    fn a_bad_asc_fails_at_the_asc_stage_and_a_bad_design_at_the_design_stage() {
        let asc = import_bytes("bad.asc", ImportKind::Asc, b"nope", None, |_| {}, |_| {})
            .err()
            .expect("not an .asc");
        assert_eq!(asc.stage, ImportStage::Asc);
        assert_ne!(asc.message, "");
        assert_eq!(asc.to_string(), asc.message);

        let design = import_bytes(
            "bad.psdd",
            ImportKind::Design,
            b"\xFF\xFE",
            None,
            |_| {},
            |_| {},
        )
        .err()
        .expect("not UTF-8");
        assert_eq!(design.stage, ImportStage::Design);
        assert!(design.message.contains("UTF-8"), "{}", design.message);
    }

    /// A caller matches the typed cause of a failed import instead of its text, and the
    /// message stays the reader's own.
    #[test]
    fn a_failed_import_carries_the_typed_cause_of_its_stage() {
        use std::error::Error;

        let asc = import_bytes("bad.asc", ImportKind::Asc, b"nope", None, |_| {}, |_| {})
            .err()
            .expect("not an .asc");
        assert!(
            matches!(asc.cause(), ImportCause::Import(ImportError::Asc(_))),
            "{:?}",
            asc.cause()
        );
        assert!(asc.source().expect("cause").is::<ImportError>());
        assert_eq!(asc.to_string(), asc.message);

        let design = import_bytes(
            "bad.psdd",
            ImportKind::Design,
            b"\xFF\xFE",
            None,
            |_| {},
            |_| {},
        )
        .err()
        .expect("not UTF-8");
        assert!(matches!(
            design.cause(),
            ImportCause::Import(ImportError::DesignNotUtf8(_))
        ));

        let gem = import_bytes("x.gem", ImportKind::Gem, &[1, 2, 3], None, |_| {}, |_| {})
            .err()
            .expect("three bytes are no design");
        assert!(matches!(
            gem.cause(),
            ImportCause::Convert(ConvertError::Gem(_))
        ));
        assert!(gem.source().expect("cause").is::<ConvertError>());
    }

    #[test]
    fn a_design_file_imports_without_converting_and_ignores_a_beside_file() {
        let text = super::super::oriented_design_text(true);
        let imported = import_bytes(
            "axis.psdd",
            ImportKind::Design,
            text.as_bytes(),
            Some(("other.psdd", b"ignored".as_slice())),
            |_| {},
            |_| {},
        )
        .unwrap_or_else(|failure| panic!("{failure}"));
        assert_eq!(imported.parsed.entry.url, "local://axis.psdd");
        assert!(imported.parsed.extras.preview_axis.is_some());
        assert!(
            imported
                .parsed
                .detail
                .attached_files
                .iter()
                .all(|file| file.name != "other.psdd")
        );
    }

    #[test]
    fn an_unreadable_gem_or_gcs_fails_at_the_convert_stage_before_either_hook_runs() {
        for (name, kind) in [("x.gem", ImportKind::Gem), ("x.gcs", ImportKind::Gcs)] {
            let ran = RefCell::new(false);
            let failure = import_bytes(
                name,
                kind,
                &[1, 2, 3],
                None,
                |_| *ran.borrow_mut() = true,
                |_| *ran.borrow_mut() = true,
            )
            .err()
            .expect("three bytes are no design");
            assert_eq!(failure.stage, ImportStage::Convert, "{name}");
            assert!(
                failure.message.contains("not a readable"),
                "{}",
                failure.message
            );
            assert!(!*ran.borrow());
        }
    }

    /// A measure hook that fails hands its sentence back through the
    /// hook's `Result`, and it becomes a warning of the imported file (both hooks, any kind);
    /// a hook that cannot fail adds none.
    #[test]
    fn a_failing_measure_hook_becomes_a_warning_of_the_file() {
        let imported = import_bytes(
            "x.asc",
            ImportKind::Asc,
            SAMPLE_ASC.as_bytes(),
            None,
            |_| -> Result<(), String> { Err("first measure failed".to_owned()) },
            |_| -> Result<(), String> { Err("second measure failed".to_owned()) },
        )
        .expect("the file itself reads");
        assert!(
            imported
                .warnings
                .contains(&"first measure failed".to_owned())
        );
        assert!(
            imported
                .warnings
                .contains(&"second measure failed".to_owned())
        );
        let quiet = import_bytes(
            "x.asc",
            ImportKind::Asc,
            SAMPLE_ASC.as_bytes(),
            None,
            |_| {},
            |_| {},
        )
        .expect("reads");
        assert_eq!(quiet.warnings, [] as [String; 0]);
    }
}
