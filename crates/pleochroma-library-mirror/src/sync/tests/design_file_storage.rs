//! A mirrored design file is stored without the attachments its row holds as files of their own.

use crate::{
    options::{MirrorContent, MirrorOptions, MirrorOutcome},
    sync::run_mirror_sync,
    testing::{FakeTransport, design_record, design_summary, temp_db},
};
use pleochroma_formats::native::{
    MaterialTable, NativeMeetConstraint, NativePreformShape, PreformTable, TierTable,
    design::{self, AttachmentBlob, AttachmentRole, DesignFile, ScheduleTable},
};
use pleochroma_net::library::AttachedFileMeta;
use std::sync::atomic::AtomicBool;

/// The text of a one-tier design file that carries `blobs` inside it, as an older mirror or
/// worker stored it.
fn whole_design_text(blobs: &[AttachmentBlob]) -> Vec<u8> {
    let mut tier = TierTable::new(
        "P1",
        NativeMeetConstraint::ScaleReference { mast: 0.5 },
        Vec::new(),
    );
    tier.angle_deg = Some(-41.0);
    tier.indices = Some(vec![0.0, 24.0, 48.0, 72.0]);
    let schedule = ScheduleTable {
        gemcad_version: "5.0".to_string(),
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 4,
        mirror: true,
        refractive_index: 1.54,
        headers: Vec::new(),
        footnotes: Vec::new(),
        unknown: std::iter::empty().collect(),
    };
    let file = DesignFile::new(
        PreformTable::new(NativePreformShape::Block, 1.0, 1.0, 2.0),
        MaterialTable::new(None, None, None),
        schedule,
        None,
        vec![tier],
    )
    .with_attachments(blobs);
    design::to_string(&file).expect("serializes").into_bytes()
}

/// a design-files-only mirror of a design whose file still carries its PDF inside
/// stores the design file without that payload: the PDF is held once, as a file of the row. The
/// mirror fetched the one file and no PDF of its own. Before the save chokepoint stripped
/// design files, the stored `.psdd` held the PDF a second time (`[[attachments]]`).
#[test]
fn design_files_only_mirrors_no_pdf_inside_the_design_file() {
    let (db, path) = temp_db();
    let url = "https://example.test/1";
    let pdf = vec![b'%'; 4096];
    let whole = whole_design_text(&[AttachmentBlob::new(
        "round.pdf",
        AttachmentRole::Pdf,
        pdf.clone(),
    )]);
    let mut record = design_record(1, "Round Brilliant", url, "v1");
    record.attachments = vec![AttachedFileMeta {
        id: 100,
        name: "round.psdd".to_string(),
        url: String::new(),
        size: whole.len() as u64,
    }];
    let transport = FakeTransport::new(
        vec![design_summary(1, "Round Brilliant", url, "v1")],
        vec![record],
    )
    .with_attachment(100, "round.psdd", whole.clone());

    let outcome = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        MirrorOptions {
            content: MirrorContent::DesignFilesOnly,
            ..MirrorOptions::default()
        },
        &AtomicBool::new(false),
        |_| {},
    );
    let MirrorOutcome::Completed(counts) = outcome else {
        panic!("expected Completed, got {outcome:?}");
    };
    assert_eq!(counts.attachments_fetched, 1, "the design file only");
    assert_eq!(counts.attachment_bytes_fetched, whole.len() as u64);

    let guard = db.lock().unwrap();
    let id = guard.diagram_entry_id_for_url(url).unwrap().unwrap();
    let full = guard.get_diagram_full(id).unwrap().unwrap();
    let stored = full
        .attached_files
        .iter()
        .find(|f| f.name == "round.psdd")
        .expect("the design file is stored");
    let text = std::str::from_utf8(&stored.content).unwrap();
    assert!(
        !text.contains("[[attachments]]"),
        "the stored design file holds no attachment payload"
    );
    assert!(stored.content.len() < whole.len() - 4096);
    let lifted = full
        .attached_files
        .iter()
        .find(|f| f.name == "round.pdf")
        .expect("the PDF is held as a file of the row");
    assert_eq!(lifted.content, pdf);
    drop(guard);
    std::fs::remove_file(&path).ok();
}
