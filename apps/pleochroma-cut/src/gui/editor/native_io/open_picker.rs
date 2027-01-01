//! Reads and parses the file the "Open" picker, File > Open Recent or the command line names.
//!
//! The file is a `.psdd` design file, a bare `.asc`, or a `.gem`/`.gcs` converted to `.asc`
//! cutting instructions. The result is a [`PickedNative`] for
//! [`super::open_native`] to dispatch. A design file is routed by its content
//! ([`pleochroma_formats::native::design::detect_kind`]), never by its name alone.
//!
//! Reading, parsing and measuring run on a worker thread ([`read_picked_path_then`]), since a
//! design file with attachments can be large and the solid of a schedule takes a while to
//! measure. Every read ends with a finished design or a sentence. Toasts run back on the UI
//! thread.

use super::{
    autosave::autosave_dir,
    design_paths::is_autosave_design_path,
    recovery::{AdoptedRecovery, adopt_leftover},
};
use crate::{
    MainWindow,
    gui::{
        background::{Lost, run_in_background, settled},
        editor::loading::{LoadedDesign as ScheduleDesign, design_from_asc_text},
        library::local::{ForeignFormat, convert_foreign_design, converted_asc_file_name},
    },
    publish::{FileVersion, version_behind},
};
use pleochroma_cut_core::native::{
    DesignLoadError, FileKind, LoadedDesign, RiRangeChoice, design_from_str,
};
use pleochroma_formats::native::design::{DesignFileError, detect_kind};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// What the "Open" picker returned. The picker also accepts a bare `.asc`, so a plain
/// `GemCAD` file can be viewed without importing it into the catalogue first.
pub(super) enum PickedNative {
    /// A `.psdd` design file, already parsed into a design. Boxed because a parsed design is
    /// much larger than the other variants (`clippy::large_enum_variant`).
    Design {
        native_path: PathBuf,
        loaded: Box<LoadedDesign>,
        /// The file as it was before its text was read; `None` when it could not be asked.
        version: Option<FileVersion>,
        /// The SHA-256 of the file's bytes, as they were read.
        file_digest: [u8; 32],
        /// The leftover recovery file this design is, taken over by this instance. Dropping
        /// it gives the file up again.
        recovery: Option<Box<AdoptedRecovery>>,
    },
    /// A directly-picked bare `.asc`, already built into a design and committed by
    /// `super::open_commit::open_plain_asc`.
    AscOnly {
        asc_path: PathBuf,
        loaded: Box<ScheduleDesign>,
    },
    /// A `.gem` (`GemCAD`) or `.gcs` (Gem Cut Studio) file, converted to `.asc` cutting
    /// instructions by `gui::library::local::convert_foreign_design`, the same conversion
    /// Import uses, and built into a design. Committed by
    /// `super::open_commit::open_converted_design`.
    Converted(Box<ConvertedPick>),
}

/// [`PickedNative::Converted`]'s payload: the picked file and the design its conversion
/// gives.
pub(super) struct ConvertedPick {
    /// The `.gem`/`.gcs` file the cutter picked; named in the toast and the window
    /// title, and never written to.
    pub(super) source_path: PathBuf,
    /// The `.asc` name the design is recorded under (`<stem>.asc`), so Save offers
    /// a new `.psdd` design file rather than the source file.
    pub(super) asc_file_name: String,
    /// The design built from the converted cutting instructions. It already carries what
    /// `.asc` cannot hold: the frosting and the refractive-index range a `.gcs` file states.
    pub(super) loaded: ScheduleDesign,
    /// The reader's and converter's warnings, shown in the open toast.
    pub(super) warnings: Vec<String>,
}

/// Reads and converts a picked `.gem`/`.gcs` file (`path`'s extension picks the
/// reader) and builds its design.
///
/// # Errors
///
/// A toast-ready message when the file cannot be read, is neither a `.gem` nor a
/// `.gcs`, or does not parse.
pub(super) fn read_foreign_design(path: &Path) -> Result<ConvertedPick, String> {
    let format = ForeignFormat::from_path(path)
        .ok_or_else(|| format!("'{}' is not a .gem or .gcs file.", path.display()))?;
    let bytes =
        std::fs::read(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    let converted = convert_foreign_design(format, &bytes)
        .map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    let file_name = path.file_name().map_or_else(
        || format!("design{}", format.dotted_extension()),
        |n| n.to_string_lossy().into_owned(),
    );
    let asc_file_name = converted_asc_file_name(&file_name);
    let mut loaded = design_from_asc_text(&asc_file_name, &converted.asc_text, None)
        .map_err(|e| format!("Cannot open '{}': {e}", path.display()))?;
    loaded.design.apply_imported_frosting(&converted.frosting);
    // A schedule has no RI range of its own: the range a `.gcs` states travels in the
    // design's `[meta]` (the choice "From File"), kept by the next Save.
    if converted.ri_range != RiRangeChoice::Off {
        loaded.metadata.set_ri_range_choice(converted.ri_range);
    }
    Ok(ConvertedPick {
        source_path: path.to_path_buf(),
        asc_file_name,
        loaded,
        warnings: converted.warnings,
    })
}

/// Reads and parses the design file at `design_path` -- no window access, so it runs on
/// a worker thread. The file is routed by content: anything that is not a design file is
/// refused with a plain message.
///
/// # Errors
///
/// A toast-ready message when the file cannot be read, is not a design file or does not load.
pub(super) fn read_design(design_path: &Path) -> Result<PickedNative, String> {
    // Before the text: from here on no other instance offers a leftover that is being opened.
    let recovery = if is_autosave_design_path(design_path) {
        adopt_leftover(design_path, &autosave_dir()).map(Box::new)
    } else {
        None
    };
    // Before the text: a change during the read then counts as a change by another program.
    let version = version_behind(design_path).ok().flatten();
    let text = std::fs::read_to_string(design_path)
        .map_err(|e| format!("Failed to read {}: {e}", design_path.display()))?;
    if detect_kind(text.as_bytes()) != FileKind::Design {
        return Err(format!(
            "Cannot open '{}': it is not a Pleochroma design file.",
            design_path.display()
        ));
    }
    let loaded = design_from_str(&text).map_err(|e| design_open_error_message(design_path, &e))?;
    Ok(PickedNative::Design {
        native_path: design_path.to_path_buf(),
        loaded: Box::new(loaded),
        version,
        file_digest: Sha256::digest(text.as_bytes()).into(),
        recovery,
    })
}

/// The toast text for a design file that did not open. A file written by a newer
/// version says so plainly, with the versions involved; anything else names the file and
/// what is wrong with it.
pub(super) fn design_open_error_message(path: &Path, error: &DesignLoadError) -> String {
    match error {
        DesignLoadError::File(DesignFileError::UnsupportedVersion { found, supported }) => {
            format!(
                "Cannot open '{}': it was saved by a newer version of Pleochroma (file \
                 version {found}; this version reads up to {supported}). Update Pleochroma \
                 to open it.",
                path.display()
            )
        }
        other => format!("Cannot open '{}': {other}", path.display()),
    }
}

/// Reads the design at `path`, whichever kind it is: a `.asc`, a `.gem`/`.gcs`, or a
/// `.psdd` design file. No window access, so it runs on a worker thread.
///
/// A `.asc` opens as [`PickedNative::AscOnly`]: authored meet constraints and detached facets
/// live only in the design file. Its text goes through
/// [`pleochroma_formats::asc::decode_asc_bytes`] rather than `read_to_string`: `GemCAD` for
/// Windows writes Windows-1252 (a legacy `°` is byte `0xB0`), which `read_to_string` rejects
/// outright, and a UTF-8 byte-order mark or CR-only line endings are normalised on the way in.
///
/// # Errors
///
/// A toast-ready message that names the file and why it did not open.
pub(super) fn read_path(path: &Path) -> Result<PickedNative, String> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("asc"))
    {
        let bytes =
            std::fs::read(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        let text = pleochroma_formats::asc::decode_asc_bytes(&bytes);
        let file_name = path.file_name().map_or_else(
            || "design.asc".to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let loaded = design_from_asc_text(&file_name, &text, None)
            .map_err(|e| format!("Cannot open '{}': {e}", path.display()))?;
        return Ok(PickedNative::AscOnly {
            asc_path: path.to_path_buf(),
            loaded: Box::new(loaded),
        });
    }
    if ForeignFormat::from_path(path).is_some() {
        return read_foreign_design(path)
            .map(|converted| PickedNative::Converted(Box::new(converted)));
    }
    read_design(path)
}

/// What the window is told about one read: the design, the reader's own sentence, or a
/// sentence about a worker that gave no result.
fn open_answer(
    answer: Result<Result<PickedNative, String>, Lost>,
    path: &Path,
) -> Result<PickedNative, String> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    settled(answer, &format!("'{name}' could not be opened"))
}

/// Reads the design at `path` on a worker thread ([`read_path`]) and calls `on_done` on the
/// UI thread with the result. The shared body of the Open picker, File > Open Recent and the
/// command-line open. `on_done` runs exactly once while the window lives, also when the worker
/// thread could not be started or the reader panicked. An `Err` holds the sentence for the
/// cutter; nothing has been shown yet.
pub(super) fn read_picked_path_then(
    ui: &MainWindow,
    path: PathBuf,
    on_done: impl FnOnce(&MainWindow, Result<PickedNative, String>) + 'static,
) {
    let shown = path.clone();
    run_in_background(
        "open-read",
        ui,
        move || {
            // Harness seam: a panic of the reader, without the panic hook seeing it.
            #[cfg(feature = "ui-harness")]
            if crate::harness_support::take_open_read_panic() {
                std::panic::resume_unwind(Box::new("injected panic of the reader"));
            }
            let read = read_path(&path);
            // Harness seam: the read of a held file waits here before its result goes to the
            // window.
            #[cfg(feature = "ui-harness")]
            crate::harness_support::wait_open_read_gate(&path);
            read
        },
        move |ui, answer| {
            on_done(ui, open_answer(answer, &shown));
            #[cfg(feature = "ui-harness")]
            crate::harness_support::note_open_read_delivered();
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{PickedNative, open_answer};
    use crate::gui::{background::Lost, editor::loading::design_from_asc_text};
    use std::path::{Path, PathBuf};

    const TEXT: &str = "GemCad 5.0\ng 4 0.0\ny 1 n\nI 1.62\na 90.000000 1.00000000 0 1 2 3 G Set stone size.\na 0.000000 0.60000000 G Set stone size.\na -0.000000 0.55000000 G Set stone size.\n";

    #[test]
    fn a_lost_read_is_told_with_the_files_name() {
        let path = Path::new("d/ring.psdd");
        let refused = open_answer(Ok(Err("why".into())), path);
        assert!(matches!(refused, Err(message) if message == "why"));
        let panicked = open_answer(Err(Lost::Panicked), path);
        assert!(matches!(panicked, Err(message) if message
            == "'ring.psdd' could not be opened: the work stopped because of an internal error."));
        let Err(not_started) = open_answer(Err(Lost::NotStarted("no thread".into())), path) else {
            panic!("a refused thread is no design");
        };
        assert!(not_started.starts_with("'ring.psdd' could not be opened"), "{not_started}");
        assert!(not_started.contains("no thread"), "{not_started}");
        let closed = open_answer(Err(Lost::Closed), path);
        assert!(matches!(closed, Err(message) if message
            == "'ring.psdd' could not be opened: the work was stopped before it ended."));
        let picked = PickedNative::AscOnly {
            asc_path: PathBuf::from("d/ring.asc"),
            loaded: Box::new(design_from_asc_text("ring.asc", TEXT, None).expect("loads")),
        };
        assert!(matches!(
            open_answer(Ok(Ok(picked)), path),
            Ok(PickedNative::AscOnly { .. })
        ));
        let root = open_answer(Err(Lost::Panicked), Path::new("/"));
        assert!(matches!(root, Err(message) if message
            == "'/' could not be opened: the work stopped because of an internal error."));
    }
}
