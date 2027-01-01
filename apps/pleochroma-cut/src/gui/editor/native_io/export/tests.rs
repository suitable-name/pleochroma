use super::*;

/// Each way a write-time solve ends has its answer and, when there is one, its sentence.
#[test]
fn every_failure_of_a_write_time_solve_has_its_sentence_at_the_export() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("window");
        let flatten = |result| {
            ui.set_toast_visible(false);
            let flat = flatten_export_solve(&ui, result);
            let said = ui
                .get_toast_visible()
                .then(|| ui.get_toast_message().to_string());
            (flat, said)
        };
        let (flat, said) = flatten(Ok(Vec::new()));
        assert!(matches!(flat, Some(Ok(_))) && said.is_none(), "{said:?}");
        let (flat, said) = flatten(Err(SolveFailure::Failed("m".to_owned())));
        assert!(matches!(flat, Some(Err(ref m)) if m == "m") && said.is_none(), "{said:?}");
        for (failure, sentence) in [
            (
                SolveFailure::NotStarted("The design could not be solved: x.".to_owned()),
                "The design could not be solved: x. Nothing was exported; export again.",
            ),
            (
                SolveFailure::WindowClosed,
                "Export was not finished because the window was closed. Nothing was written.",
            ),
            (
                SolveFailure::Superseded,
                "Export was interrupted by a newer save or export. Nothing was written; export \
                 again.",
            ),
        ] {
            let (flat, said) = flatten(Err(failure));
            assert!(flat.is_none());
            assert_eq!(said.as_deref(), Some(sentence));
        }
    });
}
use pleochroma_cut_core::{ConstraintTier, Edit, PreformSpec, ScheduleMeta, TierFrosting};

/// Both formats get the same sentence, and only a real loss adds to it.
#[test]
fn an_export_names_the_file_and_what_it_does_not_keep() {
    for (precision, notes, said) in [
        ("", "", "Exported the edited design to a.gcs."),
        (
            " Two depths were rounded.",
            "",
            "Exported the edited design to a.gcs. Two depths were rounded.",
        ),
        (
            "",
            " One tier is polished in the file.",
            "Exported the edited design to a.gcs. One tier is polished in the file.",
        ),
    ] {
        assert_eq!(exported_text(Path::new("a.gcs"), precision, notes), said);
    }
}

#[test]
fn the_sheet_is_refused_when_the_stored_orientation_cannot_be_read() {
    use crate::gui::optics::crystal_optics::test_libraries::Library;
    use pleochroma_cut_core::{CrystalOrientation, native::CustomMaterialSnapshot};

    let good = Library::with_two_materials();
    let broken = Library::unreadable();
    let mut design = Design::concave_fixture();
    design.material.name = Some("Blue Fan".to_owned());
    let embedded = |azimuth: Option<f32>| {
        let snapshot =
            CustomMaterialSnapshot::new(1.7, 0.02, -0.008, None, "Trigonal", "UniaxialNegative")
                .with_default_orientation(Some(30.0), azimuth, None);
        EmbeddedMaterial {
            selection_name: "Z (from design file)".into(),
            native_name: "Z".into(),
            snapshot: Arc::new(snapshot),
        }
    };

    assert_eq!(
        sheet_default_orientation(&good.db, &design, None),
        Ok(Some(CrystalOrientation::from_angles(0.0, 0.0, None)))
    );
    let sentence =
        sheet_default_orientation(&broken.db, &design, None).expect_err("the table is gone");
    assert!(
        sentence.starts_with(
            "The cutting sheet was not written. The stored crystal orientation of 'Blue Fan' \
             could not be read"
        ) && sentence.ends_with('.'),
        "{sentence}"
    );
    assert_eq!(
        sheet_default_orientation(&broken.db, &design, Some(&embedded(Some(60.0)))),
        Ok(Some(CrystalOrientation::from_angles(30.0, 60.0, None)))
    );
    assert_eq!(
        sheet_default_orientation(&broken.db, &design, Some(&embedded(None))),
        Ok(None)
    );
}

#[test]
fn sheet_writes_report_pdf_boxes_alongside_any_recovery_warning() {
    use pleochroma_editor::cut_sheet::{SheetDetails, SheetMaterials};

    const BOXES: &str =
        "The PDF's font has no letters for 漢, so they print as boxes. The HTML sheet shows them.";
    const RECOVERY: &str = "RECONSTRUCTED -- original masts unavailable";
    let directory = tempfile::tempdir().expect("export directory");
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let solved = design.solve().expect("the round brilliant solves");
    let mut recovered = design.clone();
    recovered.meta.headers.push(RECOVERY.to_owned());
    let sentence = crate::gui::editor::loading::RecoveryNotice::DerivedMasts.sentence();
    for (name, title, expected_notice, kind) in [
        ("missing.pdf", "A漢B", Some(BOXES), MessageKind::Warning),
        ("supported.pdf", "Грань Ä1", None, MessageKind::Success),
        ("sheet.html", "A漢B", None, MessageKind::Success),
    ] {
        let path = directory.path().join(name);
        let target = FinalTarget::observe(path.clone(), false).expect("approve target");
        let details = SheetDetails {
            title: title.to_owned(),
            ..SheetDetails::default()
        };
        let notice = write_cutting_sheet_with(
            &design,
            &solved,
            &target,
            SheetMaterials::default(),
            None,
            &details,
        )
        .expect("write the sheet");
        assert_eq!(notice.as_deref(), expected_notice, "{name}");
        let bytes = std::fs::read(&path).expect("read the saved sheet");
        if std::path::Path::new(name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
        {
            assert!(bytes.starts_with(b"%PDF-"));
        } else {
            let html = std::str::from_utf8(&bytes).expect("UTF-8 HTML");
            assert!(html.contains("<title>A漢B</title>"));
        }

        let saved = format!("Wrote cutting sheet to {}.", path.display());
        let suffix = expected_notice.map_or_else(String::new, |text| format!(" {text}"));
        assert_eq!(
            sheet_write_toast(&design, &target, notice.as_deref()),
            (format!("{saved}{suffix}"), kind)
        );
        assert_eq!(
            sheet_write_toast(&recovered, &target, notice.as_deref()),
            (format!("{saved} {sentence}{suffix}"), MessageKind::Warning)
        );
    }
}

#[test]
fn an_export_and_a_sheet_note_the_recovery() {
    use pleochroma_editor::cut_sheet::SheetDetails;

    let plain = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let mut recovered = plain.clone();
    recovered
        .meta
        .headers
        .push("RECONSTRUCTED -- original masts unavailable".to_owned());
    let sentence = crate::gui::editor::loading::RecoveryNotice::DerivedMasts.sentence();

    assert_eq!(
        export_notes_text(&recovered),
        format!("{} {sentence}", export_notes_text(&plain))
    );
    assert!(!export_notes_text(&plain).contains(&sentence));

    let mut details = SheetDetails {
        comments: vec!["Cut dry.".to_owned()],
        ..SheetDetails::default()
    };
    add_recovery_to_sheet(&plain, &mut details);
    assert_eq!(details.comments, ["Cut dry."]);
    add_recovery_to_sheet(&recovered, &mut details);
    assert_eq!(details.comments, [sentence.as_str(), "Cut dry."]);
}

/// Pins that both refusals of an export call the design a design.
#[test]
fn a_refused_export_names_the_design_and_the_format() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("fixture solves");
    let fresh = || schedule_from_export_solve(&design, &solved, &[], None, false);
    let written = |schedule: &pleochroma_formats::asc::AscSchedule, format| {
        schedule_file_text_with_frosting(
            schedule,
            format,
            &[],
            pleochroma_cut_core::native::RiRangeChoice::Off,
        )
    };

    let mut bad_header = fresh();
    bad_header.headers = vec!["a\nb".to_owned()];
    let refused = written(&bad_header, ScheduleFormat::Asc).expect_err("a header of two lines");
    assert!(
        refused.starts_with("Cannot write this design as .asc: header #0 "),
        "{refused}"
    );

    let mut bare = fresh();
    bare.tiers.clear();
    assert_eq!(
        written(&bare, ScheduleFormat::Gcs),
        Err(
            "Cannot write this design as .gcs: the cutting instructions have no tiers".to_owned()
        )
    );

    assert!(written(&fresh(), ScheduleFormat::Asc).is_ok());
}

#[test]
fn exported_instructions_use_the_given_solve_without_recomputing_masts() {
    let design = Design::concave_fixture();
    let mut solved = design.solve().expect("fixture solves");
    let before = schedule_from_export_solve(&design, &solved, &[], None, false);
    for tier in &mut solved {
        tier.mast *= 1.125;
    }
    let after = schedule_from_export_solve(&design, &solved, &[], None, false);
    assert!(
        before
            .tiers
            .iter()
            .zip(after.tiers)
            .any(|(before, after)| before.mast != after.mast)
    );
}

/// An export handed a solve runs no solve of its own, so Save plus Export of
/// one geometry solve it once (the caller's).
#[test]
fn an_export_with_a_given_solve_runs_no_solve() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("fixture solves");
    let before = Design::solve_call_count();
    let _ = schedule_from_export_solve(&design, &solved, &[], None, false);
    assert_eq!(Design::solve_call_count(), before);
}

/// An export carries the whole stamp (entry id, catalogue and design
/// identity), replaces an older stamp of any form, and a design with no source row carries none.
#[test]
fn an_export_stamp_carries_the_identity_and_replaces_an_older_stamp() {
    use pleochroma_vault::local::{
        SourceStamp, format_source_entry_footnote, is_source_stamp_footnote, parse_source_stamp,
    };
    let design = Design::concave_fixture();
    let solved = design.solve().expect("fixture solves");
    let stamp = SourceStamp {
        entry_id: 5,
        catalogue_id: Some("catalogue-a".to_owned()),
        design_uuid: Some("design-a".to_owned()),
    };
    let schedule = schedule_from_export_solve(&design, &solved, &[], Some(&stamp), false);
    assert_eq!(parse_source_stamp(&schedule.footnotes), Some(stamp));

    let mut footnotes = vec![format_source_entry_footnote(9), "Cut to TCP".to_owned()];
    let newer = SourceStamp {
        entry_id: 6,
        catalogue_id: Some("catalogue-b".to_owned()),
        design_uuid: Some("design-b".to_owned()),
    };
    stamp_source_entry_footnote(&mut footnotes, Some(&newer));
    assert_eq!(parse_source_stamp(&footnotes), Some(newer));
    assert_eq!(
        footnotes
            .iter()
            .filter(|f| is_source_stamp_footnote(f))
            .count(),
        3
    );
    stamp_source_entry_footnote(&mut footnotes, None);
    assert_eq!(footnotes, vec!["Cut to TCP".to_owned()]);
}

#[test]
fn a_closure_warning_and_a_format_loss_have_independent_decisions() {
    let design = Design::concave_fixture();
    let status = decide_write_status(&design, Err("closure problem"));
    assert!(matches!(status, StatusDecision::NeedsConfirm(_)));
    let warning = export_notice(&design, ScheduleFormat::Asc).expect("concave loss warning");
    assert!(warning.0.contains("Concave"));
    assert!(export_notice(&design, ScheduleFormat::Gcs).is_some());
}

#[test]
fn the_diagram_is_named_after_the_design_like_the_sheet() {
    for (name, proposed) in [
        ("recorded.ASC", "recorded_diagram.png"),
        ("x.asc.asc", "x.asc_diagram.png"),
        ("round.asc", "round_diagram.png"),
        ("plain", "plain_diagram.png"),
    ] {
        let PickKind::SaveDiagram { default_name } = diagram_pick(name) else {
            panic!("{name}: not the diagram dialog");
        };
        assert_eq!(default_name, proposed, "{name}");
        assert_eq!(
            default_name.strip_suffix("_diagram.png"),
            cutting_sheet_file_name(name).strip_suffix("_cutting_sheet.html"),
            "{name}"
        );
    }
}

#[test]
fn an_export_is_remembered_beside_the_save_and_not_as_one() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("window");
        let exported = || ui.global::<ExportModel>().get_last_export_path();
        let editor = ui.global::<EditorModel>();
        record_last_export(&ui, Path::new("d/ring.asc"));
        assert_eq!(exported(), "d/ring.asc");
        assert!(editor.get_last_saved_path().is_empty());
        assert!(editor.get_last_saved_label().is_empty());

        super::super::save_finish::record_last_saved_path(&ui, Path::new("d/ring.psdd"));
        record_last_export(&ui, Path::new("e/ring.gcs"));
        assert_eq!(exported(), "e/ring.gcs");
        assert_eq!(editor.get_last_saved_path(), "d/ring.psdd");
        assert_eq!(editor.get_last_saved_label(), "ring.psdd");

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt as _;
            let unreadable = std::ffi::OsStr::from_bytes(b"e/\xff.asc");
            record_last_export(&ui, Path::new(unreadable));
            assert_eq!(exported(), "e/ring.gcs");
        }
    });
}

/// A design that is frosted and nothing else (planar, closed) loses only
/// its frosting in an `.asc`, and nothing in a `.gcs`, which keeps it.
#[test]
fn a_frosted_only_design_warns_for_asc_and_not_for_gcs() {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    assert!(
        export_notice(&design, ScheduleFormat::Asc).is_none(),
        "a polished planar design loses nothing"
    );
    design
        .apply_edit(Edit::SetTierFrosting {
            index: 0,
            frosting: Some(TierFrosting::Tier),
        })
        .expect("frost the first tier");
    let (title, notice) =
        export_notice(&design, ScheduleFormat::Asc).expect("frosting loss warning");
    assert_eq!(title, "Frosting Is Not Part of This Format");
    assert!(notice.contains("frosted"), "{notice}");
    assert!(
        export_notice(&design, ScheduleFormat::Gcs).is_none(),
        "a .gcs keeps the frosting"
    );
}
