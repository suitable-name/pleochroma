//! One loader per design file kind, each producing a [`DesignState`] and the notes its open
//! message carries. Every loader goes through a shared-crate entry point:
//!
//! | Kind | Path |
//! |---|---|
//! | `.asc` | `pleochroma_formats::asc::decode_asc_bytes` -> `loading::design_from_asc_text` |
//! | `.psdd` | `pleochroma_cut_core::native::design_from_str` (keeps `[meta]` and attachments) |
//! | `.gem` / `.gcs` | `pleochroma_editor::files::convert_foreign_design` -> the `.asc` path |
//!
//! Nothing here panics on bad input: every failure is a readable `Err(String)`.

use crate::app::state::{DesignSource, DesignState, WebApp};
use pleochroma_cut_core::native::{LoadedDesign, MaterialResolution, design_from_str};
use pleochroma_editor::{
    EditorSession,
    files::{InputFileKind, convert_foreign_design, converted_refusal},
    loading::design_from_asc_text,
};
use pleochroma_formats::asc::decode_asc_bytes;
use pleochroma_web_core::{
    design_meta::uuid_v4_from_bytes,
    design_state::SavedFile,
    document_material::{carry_file_material, load_notes_sentence},
    open_route::asc_name_for_design_file,
};

/// A loaded design and what the open message should add about it.
pub struct Opened {
    /// The design, ready for `WebApp::replace_design`.
    pub design: DesignState,
    /// Extra sentences (material restored, draft, converter warnings).
    pub notes: Vec<String>,
    /// Whether a note is something the user must look at (a warning, not success).
    pub needs_attention: bool,
    /// The file a picked or dropped `.psdd` or `.asc` was opened from, for "Edit as Text"'s
    /// Compare With...; `None` for a converted or restored design. `commit_opened` puts it
    /// on the design; the design library's own open path ignores it.
    pub saved_file: Option<SavedFile>,
}

/// A session over a freshly loaded design, with an empty undo history.
fn session(design: pleochroma_cut_core::Design) -> EditorSession {
    EditorSession::opened(design)
}

/// A bare `.asc` file.
///
/// # Errors
///
/// The `.asc` parser's message when the text does not hold readable cutting instructions.
pub fn load_asc(file_name: &str, bytes: &[u8]) -> Result<Opened, String> {
    let text = decode_asc_bytes(bytes);
    let loaded = design_from_asc_text(file_name, &text, None)
        .map_err(|e| format!("\"{file_name}\" does not hold readable .asc cutting instructions: {e}"))?;
    let source = DesignSource::Asc;
    let saved_file = DesignState::saved_file_for_opening(&source, file_name, &text);
    let mut design = DesignState::new(session(loaded.design), source);
    design.asc_filename = loaded.asc_filename;
    Ok(Opened {
        design,
        notes: Vec::new(),
        needs_attention: false,
        saved_file,
    })
}

/// A `.gem` or `.gcs` design, converted to `.asc` and loaded along the `.asc`
/// path; recorded under `<stem>.asc` so a save never proposes the source name.
///
/// # Errors
///
/// The converter's message, or the `.asc` parser's for the converted text.
pub fn load_converted(
    file_name: &str,
    kind: InputFileKind,
    bytes: &[u8],
) -> Result<Opened, String> {
    let converted = convert_foreign_design(file_name, kind, bytes)
        .map_err(|e| format!("Cannot open \"{file_name}\": {e}"))?;
    let mut loaded = design_from_asc_text(&converted.asc_file_name, &converted.asc_text, None)
        .map_err(|e| {
            format!("Cannot open \"{file_name}\": {}", converted_refusal(&e))
        })?;
    loaded.design.apply_imported_frosting(&converted.frosting);
    let source = if kind == InputFileKind::Gem {
        DesignSource::Converted(".gem")
    } else {
        DesignSource::Converted(".gcs")
    };
    let mut design = DesignState::new(session(loaded.design), source);
    design.asc_filename = loaded.asc_filename;
    let needs_attention = !converted.warnings.is_empty();
    let notes = converted
        .warnings
        .into_iter()
        .map(|w| format!("Converter: {w}"))
        .collect();
    Ok(Opened {
        design,
        notes,
        needs_attention,
        saved_file: None,
    })
}

/// Takes the material data a design file carries for its (custom) material and returns the
/// note to show, plus whether the material needs attention.
///
/// A name the stored library holds with equal data uses the library's material. Any other
/// data is the document's own: the design selects it as "<name> (from design file)", and a
/// save writes it back under `name`. A design naming a material nobody holds, without data,
/// stays unresolved.
fn restore_material(
    app: &WebApp,
    design: &mut DesignState,
    resolution: MaterialResolution,
    snapshot: Option<pleochroma_cut_core::native::CustomMaterialSnapshot>,
) -> (Option<String>, bool) {
    let name = design.session.design.material.name.clone();
    if let (Some(snapshot), Some(name)) = (snapshot, name) {
        let Some(carried) = carry_file_material(
            name,
            snapshot,
            &app.custom_records,
            &app.catalogue_without_carried(),
            design.session.design.girdle_diameter_mm,
            || uuid_v4_from_bytes(crate::platform::random_bytes()),
        ) else {
            return (None, false);
        };
        design.session.design.material.name =
            Some(carried.material.embedded.selection_name.clone());
        design.carried.push(carried.material);
        (Some(carried.note), carried.problem)
    } else {
        // A custom material name the stored library holds resolves from the library, with or
        // without a snapshot in the file.
        let in_library = design
            .session
            .design
            .material
            .name
            .as_deref()
            .is_some_and(|name| app.custom_record(name).is_some());
        let unresolved = matches!(resolution, MaterialResolution::Unresolved) && !in_library;
        (unresolved.then(|| resolution.to_string()), unresolved)
    }
}

/// A design file already parsed by `design_from_str` (an opened `.psdd` file,
/// or this tab's own restored session). The notes name a material that could not be
/// restored, a file saved as a draft and what the loader set aside or repaired.
pub fn design_from_design_file(
    app: &WebApp,
    loaded: LoadedDesign,
    asc_filename: Option<String>,
    source: DesignSource,
) -> (DesignState, Vec<String>, bool) {
    let draft = loaded.draft;
    let load_notes = loaded.load_notes;
    let mut design = DesignState::new(session(loaded.design), source);
    design.asc_filename = asc_filename;
    design
        .session
        .seed_printed_proportions(loaded.printed_proportions);
    design.metadata = loaded.metadata;
    design.attachments = loaded.attachments;
    let (material_note, unresolved) = restore_material(
        app,
        &mut design,
        loaded.material_resolution,
        loaded.restorable_custom_material,
    );
    let file_notes = load_notes_sentence(&load_notes, material_note.as_deref());
    let mut notes: Vec<String> = material_note.into_iter().collect();
    if draft {
        notes.push(
            "It was saved as a draft because it did not solve at the time; solve it again \
             before exporting."
                .to_string(),
        );
    }
    notes.extend(file_notes);
    (design, notes, unresolved || draft || !load_notes.is_empty())
}

/// A self-contained design file: `.psdd`.
///
/// # Errors
///
/// The codec's message: not a design file, damaged, or written by a newer Pleochroma
/// than this build reads (the message says to update).
pub fn load_design_file(app: &WebApp, file_name: &str, text: &str) -> Result<Opened, String> {
    let loaded = design_from_str(text).map_err(|e| format!("Cannot open \"{file_name}\": {e}"))?;
    let source = DesignSource::DesignFile;
    let saved_file = DesignState::saved_file_for_opening(&source, file_name, text);
    let (design, notes, needs_attention) = design_from_design_file(
        app,
        loaded,
        Some(asc_name_for_design_file(file_name)),
        source,
    );
    Ok(Opened {
        design,
        notes,
        needs_attention,
        saved_file,
    })
}
