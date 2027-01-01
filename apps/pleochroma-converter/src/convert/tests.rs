use super::*;
use pleochroma_cut_core::native::DesignMetadata;

const BOX_ASC: &str = "GemCad 5.0\n\
g 4 0.0\n\
y 1 n\n\
I 1.62\n\
H Recorded design\n\
a 90.000000 1.00000000 0 1 2 3 n G G Set girdle thickness\n\
a 0.000000 0.60000000 n T G Meet G\n\
a -0.000000 0.55000000 n C G Set stone size\n";

fn entry() -> Entry {
    Entry {
        id: 42,
        title: "Library title".into(),
        metadata: DesignMetadata {
            title: "Library title".into(),
            designer: "Recorded designer".into(),
            source_url: "https://example.com/cut".into(),
            notes: "Original catalogue notes.".into(),
            ..DesignMetadata::default()
        },
    }
}

fn source(name: &str, bytes: &[u8]) -> Source {
    Source {
        id: 7,
        name: name.into(),
        url: "https://example.com/cut.asc".into(),
        bytes: bytes.to_vec(),
    }
}

#[test]
fn asc_keeps_original_depths_meet_notes_and_source_bytes() {
    let input = source("../unsafe\\design.ASC", BOX_ASC.as_bytes());
    let converted = convert(&entry(), &input, false).unwrap();
    assert!(!converted.draft);
    assert_eq!(converted.adopted_meets, 0);
    let loaded = design_from_str(&converted.text).unwrap();
    let schedule = asc::parse_asc(BOX_ASC).unwrap();
    verify_pinned_masts(&loaded.design, &schedule).unwrap();
    assert!(loaded.design.tiers[1].imported_meet.is_some());
    assert_eq!(
        loaded.design.tiers[1].original_notes.as_deref(),
        Some("Meet G")
    );
    let mut metadata = loaded.metadata.clone();
    assert!(metadata.notes.starts_with("Original catalogue notes.\n\n"));
    assert!(metadata.notes.contains("not measured rough"));
    metadata.notes = entry().metadata.notes;
    assert_eq!(metadata, entry().metadata);
    assert_eq!(loaded.attachments[0].name, "source-7.asc");
    assert_eq!(loaded.attachments[0].data, input.bytes);
    assert_eq!(loaded.attachments[0].source_url, input.url);
    assert!(loaded.design.girdle_diameter_mm.is_none());
    assert!(loaded.design.material.name.is_none());
    assert_eq!(loaded.design.meta.refractive_index, 1.62);
}

#[test]
fn native_without_adoption_is_copied_exactly_including_comments_and_future_keys() {
    let converted = convert(&entry(), &source("box.asc", BOX_ASC.as_bytes()), false).unwrap();
    let native = format!(
        "# Original comment\nfuture_field = 'keep this'\n{}",
        converted.text
    );
    let copied = convert(&entry(), &source("box.psdd", native.as_bytes()), false).unwrap();
    assert_eq!(copied.text, native);
    assert!(!copied.draft);
}

#[test]
fn native_adoption_preserves_custom_material_history_attachments_and_unknown_fields() {
    let input = "GemCad 5.0\ng 96 0\ny 1 n\nI 1.62\n\
a 45 0.5 0 n C0 G Set stone size\n\
a 45 0.5 24 n C1 G Meet C0, C2, C3\n\
a 45 0.5 48 n C2 G Set stone size\n\
a 45 0.5 72 n C3 G Set stone size\n\
a -45 0.5 0 24 48 72 n P G Set stone size\n";
    let converted = convert(&entry(), &source("octahedron.asc", input.as_bytes()), false).unwrap();
    let mut file = native_format::parse(&converted.text).unwrap();
    file.material.name = Some("Original custom material".into());
    file.material.custom = Some(pleochroma_formats::native::CustomMaterialSnapshot::new(
        1.62,
        0.02,
        0.0,
        Some(3.0),
        "Cubic",
        "Isotropic",
    ));
    file.history = Some(pleochroma_formats::native::HistoryTable::new(
        (0..300)
            .map(|index| format!("Original edit {index}"))
            .collect(),
    ));
    file.unknown
        .insert("future_document_key".into(), "retain".into());
    file.tiers[1]
        .unknown
        .insert("future_tier_key".into(), "retain".into());
    file.tiers[1].frosted = true;
    let text = native_format::to_string(&file).unwrap();
    let converted = convert(&entry(), &source("octahedron.psdd", text.as_bytes()), true).unwrap();
    assert_eq!(converted.adopted_meets, 1, "{:?}", converted.warnings);
    assert!(!converted.draft);
    let output = native_format::parse(&converted.text).unwrap();
    assert_eq!(output.tiers[1].unknown, file.tiers[1].unknown);
    assert!(output.tiers[1].frosted);
    // The entire document must be unchanged apart from the adopted constraint.
    file.tiers[1].constraint = output.tiers[1].constraint.clone();
    file.raise_version_to_needed();
    assert_eq!(file.version(), output.version());
    assert_eq!(output, file);
}

/// FX43 pt 1: a native design whose attachment names the writer refuses is converted
/// with its adopted meets, and the output carries the writable names.
#[test]
fn native_adoption_writes_legacy_attachment_names_made_writable() {
    let input = "GemCad 5.0\ng 96 0\ny 1 n\nI 1.62\n\
a 45 0.5 0 n C0 G Set stone size\n\
a 45 0.5 24 n C1 G Meet C0, C2, C3\n\
a 45 0.5 48 n C2 G Set stone size\n\
a 45 0.5 72 n C3 G Set stone size\n\
a -45 0.5 0 24 48 72 n P G Set stone size\n";
    let converted = convert(&entry(), &source("octahedron.asc", input.as_bytes()), false).unwrap();
    let mut file = native_format::parse(&converted.text).unwrap();
    file.attachments = native_format::attachment_tables(&[
        AttachmentBlob::new("notes_v2.txt", AttachmentRole::Other, b"one".to_vec()),
        AttachmentBlob::new("_CON.gem", AttachmentRole::Other, b"two".to_vec()),
    ]);
    let text = native_format::to_string(&file)
        .unwrap()
        .replace("\"notes_v2.txt\"", "\"notes:v2.txt\"")
        .replace("\"_CON.gem\"", "\"CON.gem\"");
    assert!(text.contains("notes:v2.txt") && text.contains("\"CON.gem\""));
    let converted = convert(&entry(), &source("legacy.psdd", text.as_bytes()), true).unwrap();
    assert_eq!(converted.adopted_meets, 1, "{:?}", converted.warnings);
    let names: Vec<String> = design_from_str(&converted.text)
        .unwrap()
        .attachments
        .into_iter()
        .map(|blob| blob.name)
        .collect();
    assert_eq!(names, ["notes_v2.txt", "_CON.gem"]);
}

#[test]
fn incomplete_schedule_is_kept_as_a_draft_instead_of_closed_by_guessed_rough() {
    let asc = "GemCad 5.0\ng 4 0\ny 1 n\nI 1.62\na 0 0.6 G Set stone size\n";
    let converted = convert(&entry(), &source("incomplete.asc", asc.as_bytes()), true).unwrap();
    assert!(converted.draft);
    assert!(design_from_str(&converted.text).unwrap().draft);
    assert_eq!(converted.adopted_meets, 0);
}

#[test]
fn unsolvable_native_is_marked_as_a_draft_without_discarding_other_fields() {
    let converted = convert(&entry(), &source("box.asc", BOX_ASC.as_bytes()), false).unwrap();
    let mut file = native_format::parse(&converted.text).unwrap();
    for tier in &mut file.tiers {
        tier.constraint = pleochroma_formats::native::NativeMeetConstraint::MeetExisting;
    }
    let input = native_format::to_string(&file).unwrap();
    let converted = convert(&entry(), &source("unsolved.psdd", input.as_bytes()), true).unwrap();
    assert!(converted.draft);
    assert_eq!(converted.adopted_meets, 0);
    let output = native_format::parse(&converted.text).unwrap();
    file.draft = true;
    assert_eq!(output, file);
}

#[test]
fn inferred_rough_encloses_a_cut_larger_than_the_editor_default() {
    let asc = BOX_ASC.replace("1.00000000", "12.00000000");
    let converted = convert(&entry(), &source("large.asc", asc.as_bytes()), false).unwrap();
    assert!(!converted.draft);
    let loaded = design_from_str(&converted.text).unwrap();
    assert!(loaded.design.preform.half_width > 12.0);
    assert!(loaded.design.preform.half_width * loaded.design.preform.length_over_width > 12.0);
}

/// The converter writes through the checked writer. A custom-material
/// snapshot with a refractive index below 1 is refused (the plain writer would write it, and the
/// editor could not open the file), and a draft file's text reads back as a draft.
#[test]
fn the_converter_writes_through_the_checked_writer() {
    let converted = convert(&entry(), &source("box.asc", BOX_ASC.as_bytes()), false).unwrap();
    let loaded = design_from_str(&converted.text).unwrap();
    let mut file = native_format::parse(&converted.text).unwrap();
    file.material.custom = Some(pleochroma_formats::native::CustomMaterialSnapshot::new(
        0.5,
        0.02,
        0.0,
        None,
        "Cubic",
        "Isotropic",
    ));
    assert!(checked_text(&file, &loaded.design).is_err());
    file.material.custom = None;
    file.draft = true;
    let draft = checked_text(&file, &loaded.design).unwrap();
    assert!(design_from_str(&draft).unwrap().draft);
}

/// The plain native writer writes a custom-material
/// snapshot with a refractive index below 1, the checked writer the converter uses refuses it
/// with `InvalidField`, and `checked_text` fails at the writing step (the context
/// "cannot write native design"), before the document is parsed or restored: the old re-read
/// through `design_from_str` failed with the later "cannot be restored" context instead.
#[test]
fn the_checked_writer_refuses_what_the_plain_writer_writes_and_checked_text_stops_there() {
    use pleochroma_cut_core::native::DesignFileError;

    let converted = convert(&entry(), &source("box.asc", BOX_ASC.as_bytes()), false).unwrap();
    let loaded = design_from_str(&converted.text).unwrap();
    let mut file = native_format::parse(&converted.text).unwrap();
    file.material.custom = Some(pleochroma_formats::native::CustomMaterialSnapshot::new(
        0.5,
        0.02,
        0.0,
        None,
        "Cubic",
        "Isotropic",
    ));
    assert!(
        native_format::to_string(&file).is_ok(),
        "the plain writer writes it"
    );
    assert!(matches!(
        design_file_to_string(&file),
        Err(DesignFileError::InvalidField { .. })
    ));
    let error = format!("{:#}", checked_text(&file, &loaded.design).unwrap_err());
    assert!(error.contains("cannot write native design"), "{error}");
    assert!(!error.contains("cannot be restored"), "{error}");
}

/// What the loader sets aside in a native source is a warning of its conversion; a whole file
/// raises none.
#[test]
fn a_native_sources_load_notes_are_warnings_of_the_conversion() {
    let clean = convert(&entry(), &source("box.asc", BOX_ASC.as_bytes()), false).unwrap();
    let whole = convert(&entry(), &source("box.psdd", clean.text.as_bytes()), false).unwrap();
    assert!(
        !whole.warnings.iter().any(|w| w.contains("inclusion")),
        "{:?}",
        whole.warnings
    );
    let damaged = format!(
        "{}\n[render_effects.inclusions]\npreset = \"Future Silk\"\ndensity = 0.5\n",
        clean.text
    );
    let converted = convert(&entry(), &source("box.psdd", damaged.as_bytes()), false).unwrap();
    let named = converted
        .warnings
        .iter()
        .filter(|w| w.contains("Future Silk"))
        .count();
    assert_eq!(named, 1, "{:?}", converted.warnings);
}

#[test]
fn empty_and_malformed_attachments_fail_without_a_native_document() {
    assert!(convert(&entry(), &source("empty.asc", &[]), false).is_err());
    assert!(convert(&entry(), &source("bad.psdd", b"not a document"), false).is_err());
    let malformed = source("broken.asc", b"not cutting instructions");
    let error = convert(&entry(), &malformed, false)
        .err()
        .expect("malformed cutting instructions");
    assert_eq!(error.to_string(), "invalid cutting instructions");
    assert!(format!("{error:#}").starts_with("invalid cutting instructions: "));
}

#[test]
fn a_file_without_tiers_is_refused_in_the_cutters_words() {
    let bare = source("bare.asc", b"GemCad 5.0\ng 96 0.0\ny 1 n\nI 1.54\n");
    let error = convert(&entry(), &bare, false).err().expect("no tiers");
    let expected = "The cutting instructions hold no tiers, so there is no stone to convert.";
    assert_eq!(error.to_string(), expected);
    assert_eq!(format!("{error:#}"), expected);
    let result = crate::selection::select(&entry(), &[bare], false);
    assert!(result.selected.is_none());
    assert_eq!(result.records[0].notes, [expected]);
}

#[test]
fn the_converter_error_literals_use_cutters_words() {
    use pleochroma_rules::{SourceText, production_files};

    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let files = production_files(base, &[]).expect("converter sources");
    assert!(!files.is_empty(), "no converter sources");
    let mut counted = 0;
    for file in files {
        let text = file.text().expect("UTF-8");
        let source = SourceText::new(&file.path, text)
            .expect("Rust source")
            .without_test_items(&[]);
        for literal in error_literals(&source) {
            counted += 1;
            let forbidden_word = literal.text.split(|ch: char| !ch.is_ascii_alphabetic())
                .any(|word| matches!(word, "schedule" | "parse" | "parsed" | "parsing" | "parser"));
            assert!(
                !forbidden_word && !literal.text.contains("facet tier"),
                "{}:{} uses a code term in {:?}",
                file.path, literal.line, literal.text,
            );
        }
    }
    assert!(counted > 0, "no converter error literals");
}

#[test]
fn the_error_literal_rule_finds_direct_and_formatted_errors() {
    use pleochroma_rules::SourceText;

    let source = SourceText::new(
        "sample.rs",
        r#"
        fn f() {
            anyhow!("schedule");
            ensure!(ready(), "facet tier");
            bail!("parse");
            work().context("parsed");
            work().with_context(|| format!("parser"));
            let _ = ".context(\"not an error\")";
            // anyhow!("not an error");
            show("not an error");
        }
        #[cfg(test)]
        fn example() { anyhow!("not a production error"); }
        "#,
    )
    .expect("sample Rust")
    .without_test_items(&[]);
    let found: Vec<_> = error_literals(&source).into_iter().map(|literal| literal.text).collect();
    assert_eq!(found, ["schedule", "facet tier", "parse", "parsed", "parser"]);
}

fn error_literals(source: &pleochroma_rules::SourceText) -> Vec<pleochroma_rules::Literal> {
    let code = source.code();
    let mut calls = Vec::new();
    for marker in ["anyhow!", "ensure!", "bail!", ".context", ".with_context"] {
        for (start, _) in code.match_indices(marker) {
            let suffix = &code[start + marker.len()..];
            let after_space = suffix.trim_start();
            if let Some(arguments) = after_space.strip_prefix('(') {
                let first = code.len() - arguments.len();
                let mut depth = 1;
                if let Some(end) = arguments.find(|ch| {
                    match ch {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        _ => {}
                    }
                    depth == 0
                }) {
                    calls.push(first..first + end);
                }
            }
        }
    }
    source.literals().into_iter()
        .filter(|literal| calls.iter().any(|call| call.contains(&literal.span.start)))
        .collect()
}
