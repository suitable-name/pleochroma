//! Time and id shapes, stamping, and the metadata/attachment pass-through of a design
//! file opened and saved again.

use super::*;
use pleochroma_cut_core::{
    FreshDesignSpec, MaterialSelection, PreformSpec,
    native::{
        DesignExtras, design_file_to_string, design_from_str, design_to_file, design_to_string,
    },
};
use pleochroma_editor::EditorSession;
use pleochroma_formats::native::design::{AttachmentBlob, AttachmentRole, is_iso8601_utc, is_uuid};

#[test]
fn epoch_milliseconds_become_iso_utc_text() {
    assert_eq!(iso8601_utc_from_epoch_ms(0.0), "1970-01-01T00:00:00Z");
    assert_eq!(
        iso8601_utc_from_epoch_ms(1_700_000_000_999.0),
        "2023-11-14T22:13:20Z"
    );
    // A leap day.
    assert_eq!(
        iso8601_utc_from_epoch_ms(951_782_400_000.0),
        "2000-02-29T00:00:00Z"
    );
    assert_eq!(iso8601_utc_from_epoch_ms(-1000.0), "1969-12-31T23:59:59Z");
    assert_eq!(iso8601_utc_from_epoch_ms(f64::NAN), "1970-01-01T00:00:00Z");
    for ms in [0.0, 86_399_999.0, 1.7e12, 4.1e12] {
        assert!(is_iso8601_utc(&iso8601_utc_from_epoch_ms(ms)));
    }
}

#[test]
fn uuid_text_has_the_version_four_shape() {
    let id = uuid_v4_from_bytes([0xff; 16]);
    assert!(is_uuid(&id));
    assert_eq!(id, "ffffffff-ffff-4fff-bfff-ffffffffffff");
    assert_eq!(
        uuid_v4_from_bytes([0; 16]),
        "00000000-0000-4000-8000-000000000000"
    );
}

/// A design installed without an id (or with a damaged one) gets the version-4 UUID of the
/// given bytes; a design that has an id keeps it, and the save that follows keeps it too.
#[test]
fn a_design_without_an_id_gets_one_and_keeps_it() {
    let mut meta = DesignMetadata::default();
    assert!(ensure_design_id(&mut meta, [0x11; 16]));
    assert_eq!(meta.id, uuid_v4_from_bytes([0x11; 16]));
    assert!(is_uuid(&meta.id));

    // A present id stays, and the bytes offered are not used.
    assert!(!ensure_design_id(&mut meta, [0x22; 16]));
    assert_eq!(meta.id, uuid_v4_from_bytes([0x11; 16]));

    // An id that is not a UUID is replaced like an empty one.
    let mut damaged = DesignMetadata {
        id: "not-a-uuid".to_string(),
        ..DesignMetadata::default()
    };
    assert!(ensure_design_id(&mut damaged, [0x33; 16]));
    assert_eq!(damaged.id, uuid_v4_from_bytes([0x33; 16]));

    // The id the design got at open is the one a save writes (Save Design, Save to Library).
    let stamped = stamped_for_save(&meta, "2026-10-02T09:30:00Z", || {
        panic!("a present id needs no fresh one")
    });
    assert_eq!(stamped.id, meta.id);
}

#[test]
fn stamping_keeps_an_id_and_creation_time_and_sorts_tags() {
    let opened = DesignMetadata {
        id: "0b5f0a8e-5a43-4d52-9c1f-7c8f3a1e2d90".to_string(),
        created_at: "2026-01-01T00:00:00Z".to_string(),
        modified_at: "2026-02-01T00:00:00Z".to_string(),
        tags: vec!["round".to_string(), "classic".to_string()],
        ..DesignMetadata::default()
    };
    let stamped = stamped_for_save(&opened, "2026-10-02T09:30:00Z", || {
        panic!("an existing id needs no fresh one")
    });
    assert_eq!(stamped.id, opened.id);
    assert_eq!(stamped.created_at, "2026-01-01T00:00:00Z");
    assert_eq!(stamped.modified_at, "2026-10-02T09:30:00Z");
    assert_eq!(stamped.tags, ["classic", "round"]);
}

#[test]
fn stamping_an_empty_table_creates_an_id_and_both_times() {
    let stamped = stamped_for_save(&DesignMetadata::default(), "2026-10-02T09:30:00Z", || {
        [7; 16]
    });
    assert!(is_uuid(&stamped.id));
    assert_eq!(stamped.created_at, "2026-10-02T09:30:00Z");
    assert_eq!(stamped.modified_at, "2026-10-02T09:30:00Z");
}

fn template_design() -> pleochroma_cut_core::Design {
    EditorSession::from_template(
        FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        },
        0,
    )
    .design
}

#[test]
fn a_design_files_printed_figures_arrive_in_the_session_to_the_bit() {
    let printed = pleochroma::geometry::stone_metrics::ExternalProportions {
        lw: Some(1.05),
        ..pleochroma::geometry::stone_metrics::ExternalProportions::default()
    };
    let text = design_to_string(&template_design(), Some(&printed), &DesignExtras::default())
        .expect("the design file serialises");
    let opened = design_from_str(&text).expect("the design file opens");
    let mut session =
        EditorSession::with_history(opened.design, pleochroma_cut_core::History::new());
    session.seed_printed_proportions(opened.printed_proportions);
    let held = session.printed_proportions().and_then(|p| p.lw);
    assert_eq!(held.map(f64::to_bits), Some(1.05_f64.to_bits()));
    assert!(!session.is_dirty());
    assert_eq!(session.history_position(), 0);
}

#[test]
fn metadata_and_attachments_survive_open_and_save_with_unknown_keys() {
    let design = template_design();
    let meta = DesignMetadata {
        title: "Round brilliant".to_string(),
        designer: "Capps, Jerry".to_string(),
        notes: "Cut in quartz first".to_string(),
        license: "CC BY-NC 4.0".to_string(),
        tags: vec!["round".to_string(), "classic".to_string()],
        planner_excluded: true,
        ..DesignMetadata::default()
    };
    let blobs = [
        AttachmentBlob::new("round.pdf", AttachmentRole::Pdf, b"%PDF".to_vec()),
        AttachmentBlob::new("round.gem", AttachmentRole::Gem, vec![0, 1, 2, 255]),
    ];
    let first = design_to_string(
        &design,
        None,
        &DesignExtras {
            metadata: Some(&meta),
            attachments: &blobs,
            ..DesignExtras::default()
        },
    )
    .expect("the design file serialises");
    // A key a newer build wrote into `[meta]`.
    let first = first.replacen("[meta]\n", "[meta]\nfuture_key = 7\n", 1);

    // Open, stamp as a save does, write back.
    let opened = design_from_str(&first).expect("the design file opens");
    assert_eq!(opened.metadata.unknown.len(), 1);
    assert_eq!(opened.metadata.title, meta.title);
    assert_eq!(opened.attachments, blobs);
    let stamped = stamped_for_save(&opened.metadata, "2026-10-02T09:30:00Z", || [3; 16]);
    let second = design_to_string(
        &opened.design,
        opened.printed_proportions.as_ref(),
        &DesignExtras {
            metadata: Some(&stamped),
            attachments: &opened.attachments,
            ..DesignExtras::default()
        },
    )
    .expect("the stamped file serialises");

    let reopened = design_from_str(&second).expect("the saved file opens");
    assert_eq!(reopened.attachments, blobs);
    assert_eq!(reopened.metadata.unknown, opened.metadata.unknown);
    assert_eq!(reopened.metadata.title, meta.title);
    assert_eq!(reopened.metadata.designer, meta.designer);
    assert_eq!(reopened.metadata.notes, meta.notes);
    assert_eq!(reopened.metadata.license, meta.license);
    assert!(reopened.metadata.planner_excluded);
    assert_eq!(reopened.metadata.tags, ["classic", "round"]);
    assert_eq!(reopened.metadata.modified_at, "2026-10-02T09:30:00Z");
    assert!(is_uuid(&reopened.metadata.id));
}

/// FX43 point 1: the doc of `DesignState::attachments` says the loader makes the names
/// writable and does not call the attachments byte for byte.
#[test]
fn the_attachments_field_doc_says_the_loader_makes_names_writable() {
    let source = include_str!("../design_state.rs");
    let lines: Vec<&str> = source.lines().collect();
    let at = lines
        .iter()
        .position(|line| {
            line.trim_start()
                .starts_with("pub attachments: Vec<AttachmentBlob>")
        })
        .expect("DesignState has the attachments field");
    let mut doc_lines: Vec<&str> = lines[..at]
        .iter()
        .rev()
        .map(|line| line.trim())
        .take_while(|line| line.starts_with("///"))
        .collect();
    doc_lines.reverse();
    let doc = doc_lines.join(" ");
    let doc = doc
        .replace("///", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        doc.contains("the loader makes every name writable"),
        "{doc}"
    );
    assert!(!doc.contains("byte for byte"), "{doc}");
}

/// FX43 point 1: a design file whose attachment names the writer refuses (a colon, a device
/// name) opens in the browser core, and both the Save path and the export path write it again
/// under the writable names the loader gave.
#[test]
fn a_design_with_legacy_attachment_names_opens_and_saves_in_the_browser_core() {
    let design = template_design();
    let blobs = [
        AttachmentBlob::new("round.pdf", AttachmentRole::Pdf, b"%PDF".to_vec()),
        AttachmentBlob::new("round.gem", AttachmentRole::Gem, vec![0, 1, 2, 255]),
    ];
    let written = design_to_string(
        &design,
        None,
        &DesignExtras {
            attachments: &blobs,
            ..DesignExtras::default()
        },
    )
    .expect("the design file serialises");
    let legacy = written
        .replacen("name = \"round.pdf\"", "name = \"notes:v2.txt\"", 1)
        .replacen("name = \"round.gem\"", "name = \"CON.gem\"", 1);
    assert_ne!(legacy, written, "the names were replaced in the text");

    let opened = design_from_str(&legacy).expect("the legacy file opens");
    assert_eq!(opened.attachments.len(), 2);
    assert_eq!(opened.attachments[0].data, blobs[0].data);
    assert_eq!(opened.attachments[1].data, blobs[1].data);

    // The Save path.
    let stamped = stamped_for_save(&opened.metadata, "2026-10-02T09:30:00Z", || [3; 16]);
    let saved = design_to_string(
        &opened.design,
        opened.printed_proportions.as_ref(),
        &DesignExtras {
            metadata: Some(&stamped),
            attachments: &opened.attachments,
            ..DesignExtras::default()
        },
    )
    .expect("the opened attachments save again");
    // The export path, built as `export_psdd` builds it.
    let record = design_to_file(
        &opened.design,
        opened.printed_proportions.as_ref(),
        &DesignExtras {
            custom_material: opened.restorable_custom_material.as_ref(),
            history_entries: &opened.history_entries,
            metadata: Some(&stamped),
            attachments: &opened.attachments,
        },
    )
    .with_draft(opened.draft);
    let exported = design_file_to_string(&record).expect("the opened attachments export");

    for text in [&saved, &exported] {
        let reopened = design_from_str(text).expect("the written file opens");
        let names: Vec<&str> = reopened
            .attachments
            .iter()
            .map(|b| b.name.as_str())
            .collect();
        assert_eq!(names, ["notes_v2.txt", "_CON.gem"]);
        assert_eq!(reopened.attachments[0].data, blobs[0].data);
        assert_eq!(reopened.attachments[1].data, blobs[1].data);
    }
    // A name that was already writable is untouched.
    let control = design_from_str(&written).expect("the control opens");
    assert_eq!(control.attachments[0].name, "round.pdf");
}
