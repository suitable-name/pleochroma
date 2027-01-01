use super::{
    confirm::{FinalApproval, PickedDestination, on_replace_accepted, plan_final_path},
    design_paths::ensure_design_extension,
    export::{ScheduleFormat, write_schedule_file},
};
use crate::{
    gui::editor::cut_sheet::{
        SheetFormat, sheet_details, write_cutting_sheet_with, write_diagram_png_to,
    },
    publish::{FinalTarget, SHORT_WRITE_PREFIX, backup_sibling, stage_bytes},
};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    native::{DesignMetadata, RiRangeChoice},
};
use pleochroma_editor::cut_sheet::SheetMaterials;
use std::fs;

#[test]
fn a_design_is_saved_exported_and_snapshotted_where_hard_links_are_refused() {
    let directory = tempfile::tempdir().expect("export directory");
    let links = pleochroma_net::atomic_write::refuse_hard_links_in(directory.path());
    let target = directory.path().join("a.asc");
    let destination = FinalTarget::observe(target.clone(), false).expect("approve new export");
    assert_eq!(destination.write(b"asc"), Ok(()));
    assert_eq!(fs::read(target).expect("read exported schedule"), b"asc");
    assert!(links.refused() > 0);
    assert_eq!(fs::read_dir(directory.path()).expect("list outputs").count(), 1);
}

/// `path` as picked in a build whose dialog asks nothing.
fn unasked(path: &std::path::Path) -> PickedDestination {
    PickedDestination {
        picked: path.to_path_buf(),
        path: path.to_path_buf(),
        native_backup: false,
        library: None,
        dialog_asked: false,
    }
}

#[test]
fn decline_after_extension_resolution_keeps_both_final_targets() {
    let folder = tempfile::tempdir().expect("export directory");
    let directory = folder.path();
    let typed = directory.join("foo");
    for path in [
        ensure_design_extension(typed.clone()),
        SheetFormat::Pdf.path_for(typed.clone()),
    ] {
        fs::write(&path, "original").expect("existing resolved file");
        // The decision the export flow (`approve_final_path`) takes: an existing file asks.
        let FinalApproval::Ask {
            message,
            target: approved,
            ..
        } = plan_final_path(&unasked(&path))
        else {
            panic!("an existing destination must ask before it is replaced");
        };
        assert!(message.contains(&path.display().to_string()), "{message}");
        assert_eq!(approved.path(), path);
        // Declining drops the continuation, and with it the target, without a write.
        drop(approved);
        assert_eq!(fs::read_to_string(&path).expect("old bytes"), "original");
        // Observing stages nothing and backs nothing up: only the resolved files exist.
        let names: Vec<_> = fs::read_dir(directory)
            .expect("directory reads")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert!(
            names
                .iter()
                .all(|name| !name.to_string_lossy().starts_with(".pleochroma-stage-")),
            "{names:?}"
        );
        assert!(
            names
                .iter()
                .all(|name| !name.to_string_lossy().ends_with(".bak")),
            "{names:?}"
        );
    }
    assert!(!typed.exists());
}

/// The two answers of "Replace Existing File?", run through the
/// continuation `approve_final_path` stashes. A decline drops it unrun: the writer never runs, the
/// file and its backup stay, and no stage appears. An accept runs the writer once, which replaces
/// the file.
#[test]
fn declining_the_replace_question_never_reaches_the_writer() {
    use std::{cell::Cell, rc::Rc};
    let folder = tempfile::tempdir().expect("export directory");
    let directory = folder.path();
    let path = directory.join("sheet.pdf");
    fs::write(&path, "original").expect("existing file");
    let ask = |ran: &Rc<Cell<u32>>| {
        let FinalApproval::Ask { target, .. } = plan_final_path(&unasked(&path)) else {
            panic!("an existing destination must ask");
        };
        let ran = Rc::clone(ran);
        on_replace_accepted(target, move |&(): &(), target: FinalTarget| {
            ran.set(ran.get() + 1);
            target.write(b"replacement").expect("the approved write");
        })
    };
    let ran = Rc::new(Cell::new(0));
    drop(ask(&ran));
    assert_eq!(ran.get(), 0, "a decline never runs the writer");
    assert_eq!(fs::read_to_string(&path).expect("bytes"), "original");
    assert_eq!(
        fs::read_dir(directory).expect("directory").count(),
        1,
        "no stage or backup"
    );
    ask(&ran)(&());
    assert_eq!(ran.get(), 1);
    assert_eq!(fs::read_to_string(&path).expect("bytes"), "replacement");
}

#[test]
fn final_approval_rejects_an_inserted_or_changed_file_and_changed_backup() {
    let folder = tempfile::tempdir().expect("export directory");
    let directory = folder.path();
    let path = directory.join("foo.psdd");
    let changed = |path: &std::path::Path| {
        format!("{} changed after it was selected. Choose the destination again.", path.display())
    };
    let absent = FinalTarget::observe(path.clone(), true).expect("observe absent target");
    fs::write(&path, "late arrival").expect("file arrived");
    assert_eq!(absent.write(b"new"), Err(changed(&path)));
    assert_eq!(
        fs::read_to_string(&path).expect("new file remains"),
        "late arrival"
    );

    let existing = FinalTarget::observe(path.clone(), true).expect("observe existing target");
    fs::write(&path, "replacement with a different length").expect("target modified");
    assert_eq!(existing.write(b"new"), Err(changed(&path)));
    assert_eq!(
        fs::read_to_string(&path).expect("modified file remains"),
        "replacement with a different length"
    );

    let backup = backup_sibling(&path);
    fs::write(&backup, "backup").expect("existing backup");
    let target = FinalTarget::observe(path.clone(), true).expect("observe both targets");
    assert_eq!(target.confirmed_backup().as_ref(), Some(&backup));
    fs::write(&backup, "replacement backup").expect("backup modified");
    let stage = stage_bytes(&path, b"stage").expect("stage native file");
    assert_eq!(target.publish(stage, true).map(|_| ()), Err(changed(&backup)));
    assert_eq!(
        fs::read_to_string(&backup).expect("modified backup remains"),
        "replacement backup"
    );
    assert_eq!(
        fs::read_to_string(&path).expect("modified file remains"),
        "replacement with a different length"
    );
    fs::remove_file(&backup).expect("remove the old backup");
    let no_backup = FinalTarget::observe(path.clone(), true).expect("observe absent backup");
    fs::write(&backup, "late backup").expect("backup arrived");
    let stage = stage_bytes(&path, b"would overwrite").expect("stage native file");
    assert_eq!(no_backup.publish(stage, true).map(|_| ()), Err(changed(&backup)));
    assert_eq!(fs::read_to_string(&backup).expect("late backup stays"), "late backup");

    let vanished = FinalTarget::observe(path.clone(), false).expect("observe existing target");
    fs::remove_file(&path).expect("remove approved file");
    assert_eq!(vanished.write(b"new"), Err(changed(&path)));
    assert!(!path.exists());
    assert_eq!(fs::read_dir(directory).expect("list outputs").count(), 1);
}

/// Reads `written`, the output of the `suffix` exporter, with that format's own reader.
fn assert_export_reopens(suffix: &str, written: &[u8], tiers: usize) {
    match suffix {
        "asc" => {
            let text = std::str::from_utf8(written).expect("UTF-8 .asc");
            let read = pleochroma_formats::asc::parse_asc(text).expect("reopens");
            assert_eq!(read.tiers.len(), tiers);
        }
        "gcs" => {
            let read = pleochroma_formats::gcs::parse_gcs_bytes(written).expect("reopens");
            assert_eq!(read.tiers.len(), tiers);
        }
        "png" => {
            image::load_from_memory(written).expect("a complete image");
        }
        "pdf" => assert!(written.starts_with(b"%PDF-")),
        _ => {
            let html = std::str::from_utf8(written).expect("UTF-8 HTML");
            assert!(html.contains("<title>Short write</title>"));
        }
    }
}

/// The `.asc`, `.gcs`, PDF, HTML and PNG exporters each fail when the
/// shared staging step stops after half of the bytes. The previous file stays byte for byte and
/// no stage is left. Fails if the staging error is ignored (the export then succeeds and publishes
/// half a file). The same exporter on an unmarked name replaces its file with a readable one.
#[test]
fn each_real_exporter_fails_a_partly_staged_write_and_keeps_the_previous_file() {
    const PRIOR: &[u8] = b"previous complete bytes";
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let solved = design.solve().expect("the standard round brilliant solves");
    let schedule = design.to_asc_schedule().expect("a schedule to export");
    let mut details = sheet_details(&design, &DesignMetadata::default(), "", None);
    details.title = "Short write".to_owned();
    let directory = tempfile::tempdir().expect("export directory");
    let suffixes = ["asc", "gcs", "pdf", "html", "png"];
    for suffix in suffixes {
        let export = |target: &FinalTarget| -> Result<(), String> {
            let text = |format| {
                write_schedule_file(&schedule, format, &[], RiRangeChoice::Off, target).map(drop)
            };
            match suffix {
                "asc" => text(ScheduleFormat::Asc),
                "gcs" => text(ScheduleFormat::Gcs),
                "png" => write_diagram_png_to(&design, &solved, target),
                _ => write_cutting_sheet_with(
                    &design,
                    &solved,
                    target,
                    SheetMaterials::default(),
                    None,
                    &details,
                )
                .map(drop),
            }
        };
        let faulted = directory
            .path()
            .join(format!("{SHORT_WRITE_PREFIX}prior.{suffix}"));
        fs::write(&faulted, PRIOR).expect("existing output");
        let approved = FinalTarget::observe(faulted.clone(), false).expect("approve the output");
        let error = export(&approved).expect_err("a partial stage fails the export");
        assert_eq!(
            error,
            format!(
                "Could not write {} (injected short write). Nothing was saved.",
                faulted.display()
            ),
            "{suffix}"
        );
        assert_eq!(fs::read(&faulted).expect("old bytes"), PRIOR, "{suffix}");

        let healthy = directory.path().join(format!("prior.{suffix}"));
        fs::write(&healthy, PRIOR).expect("existing output");
        let approved = FinalTarget::observe(healthy.clone(), false).expect("approve the output");
        export(&approved).expect("the unfaulted export replaces the file");
        let written = fs::read(&healthy).expect("new bytes");
        assert_export_reopens(suffix, &written, schedule.tiers.len());
    }
    assert_eq!(
        fs::read_dir(directory.path()).expect("listing").count(),
        2 * suffixes.len(),
        "no stage and no backup is left"
    );
}

/// The PDF, HTML and PNG writers publish through the approved
/// `FinalTarget`. A destination that changed after the approval makes each of them fail, and the
/// bytes that are there stay as they are, with no stage left beside them.
#[test]
fn the_real_export_writers_leave_a_destination_that_changed_after_approval_alone() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let solved = design.solve().expect("the standard round brilliant solves");
    let mut details = sheet_details(&design, &DesignMetadata::default(), "", None);
    // A PDF font notice must never replace a write failure.
    details.title = "A漢B".to_owned();
    let folder = tempfile::tempdir().expect("export directory");
    let directory = folder.path();
    for suffix in ["pdf", "html", "png"] {
        let path = directory.join(format!("prior.{suffix}"));
        fs::write(&path, "prior bytes").expect("existing output");
        let approved = FinalTarget::observe(path.clone(), false).expect("observe the output");
        let newer = "written by somebody else after the approval";
        fs::write(&path, newer).expect("the file changed");
        let result = if suffix == "png" {
            write_diagram_png_to(&design, &solved, &approved).map(|()| None)
        } else {
            write_cutting_sheet_with(
                &design,
                &solved,
                &approved,
                SheetMaterials::default(),
                None,
                &details,
            )
        };
        let error = result.expect_err("a changed destination must be refused");
        assert!(
            error.contains("changed after it was selected"),
            "{suffix}: refused for another reason: {error}"
        );
        assert_eq!(fs::read_to_string(&path).expect("bytes"), newer, "{suffix}");
    }
    assert_eq!(
        fs::read_dir(directory).expect("remaining files").count(),
        3,
        "no stage is left"
    );
}
