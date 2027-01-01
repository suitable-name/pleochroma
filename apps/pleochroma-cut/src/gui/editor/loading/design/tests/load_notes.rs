//! The notes the native loader raises reach the editor's `LoadedDesign` (and so the load toast)
//! instead of stopping at the cut-core loader.

use super::*;

/// A native design file whose `[render_effects.inclusions]` names a preset this build does not
/// know: the loader opens it without inclusions and raises one note.
fn design_file_with_an_unknown_inclusion_preset() -> String {
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta, native::DesignExtras};
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let mut text =
        pleochroma_cut_core::native::design_to_string(&design, None, &DesignExtras::default())
            .expect("serializes");
    text.push_str("\n[render_effects.inclusions]\npreset = \"Future Silk\"\ndensity = 0.5\n");
    text
}

fn record_with(text: String) -> FullDiagramRecord {
    let mut full = empty_full_record();
    full.attached_files.push(AttachedFile {
        name: format!("round{DESIGN_EXTENSION_DOTTED}"),
        url: String::new(),
        content: text.into_bytes(),
    });
    full
}

/// Load notes (lead decision 2): a catalogue design whose file raised a load note carries it to
/// the editor, and the toast text names it.
#[test]
fn a_catalogue_design_with_a_load_note_carries_it_to_the_toast() {
    let full = record_with(design_file_with_an_unknown_inclusion_preset());
    let loaded = design_from_full_record(&full).expect("opens");
    assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
    assert!(
        loaded.warnings[0].contains("Future Silk"),
        "{:?}",
        loaded.warnings
    );
    let toast = load_notes_suffix(&loaded.warnings);
    assert!(toast.starts_with(" Notes: "), "{toast}");
    assert!(toast.contains("Future Silk"), "{toast}");
}

/// A design with no load note adds nothing to its toast, and a rebuilt angle table has no reader.
#[test]
fn a_clean_design_adds_no_note_to_its_toast() {
    let clean = record_with(
        pleochroma_cut_core::native::design_to_string(
            &Design::new(
                pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
                pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
                pleochroma_cut_core::ConstraintTier::standard_round_brilliant(),
            ),
            None,
            &pleochroma_cut_core::native::DesignExtras::default(),
        )
        .expect("serializes"),
    );
    let loaded = design_from_full_record(&clean).expect("opens");
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    assert_eq!(load_notes_suffix(&loaded.warnings), "");
}

/// Several notes are joined in one sentence.
#[test]
fn several_notes_are_joined_in_one_sentence() {
    let notes = ["one".to_owned(), "two".to_owned()];
    assert_eq!(load_notes_suffix(&notes), " Notes: one; two.");
    // A note is a sentence; its full stop is not doubled.
    let sentences = ["One.".to_owned(), "Two.".to_owned()];
    assert_eq!(load_notes_suffix(&sentences), " Notes: One; Two.");
}
