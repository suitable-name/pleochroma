//! Tests for the Library export callbacks: the concave-row notices, the `.gcs` and `.asc`
//! export of a stored record and the names the export dialogs propose.

use super::*;
use crate::{EditorModel, MessageModel, harness_support::refuse_next_thread};
use pleochroma_cut_test_support::app_source::source;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_vault::model::{angle::AngleSetting, entry::FullDiagramRecord, file::AttachedFile};

mod wording;

/// One stored schedule row; a concave row carries a tool name and its tool line.
fn schedule_row(
    order_index: u32,
    facet: &str,
    angle: &str,
    index: &str,
    notes: &str,
    tool: Option<(&str, Option<&str>)>,
) -> AngleSetting {
    AngleSetting {
        order_index,
        facet: facet.to_string(),
        angle: angle.to_string(),
        index: index.to_string(),
        notes: notes.to_string(),
        tool: tool.map(|(name, _)| name.to_string()),
        tool_line: tool.and_then(|(_, line)| line).map(str::to_string),
    }
}

/// The `.asc` export keeps each concave row as a footnote line, as the editor export
/// writes it, and leaves the flat rows as tiers.
#[test]
fn concave_rows_become_the_footnote_pair_the_editor_export_writes() {
    let mut full = record_with(Vec::new());
    full.angle_settings = vec![
        schedule_row(0, "P1", "41.00", "3", "", None),
        schedule_row(
            1,
            "Groove",
            "-62.00",
            "3 11.50 19",
            "cut to depth",
            Some((
                "Cylinder",
                Some("CYL  +90.00°  X = 0.000, Y = 0.120, Z = 0.050  D/W = 0.250, reciprocating"),
            )),
        ),
        // No instructions and no stored tool line: one footnote, no trailing spaces.
        schedule_row(2, "Pit", "40.00", "0", "", Some(("Cone", None))),
        // A line break in the notes must not reach the file.
        schedule_row(3, "Notch", "12.00", "5", "by\r\nhand", Some(("Ball", None))),
    ];
    let (flat, footnotes) = split_concave_rows(&full);
    assert_eq!(flat.len(), 1);
    assert_eq!(flat[0].facet, "P1");
    assert_eq!(
        footnotes,
        vec![
            "Groove  -62.00  3 11.50 19  cut to depth  [concave tier]".to_string(),
            "CYL  +90.00 deg  X = 0.000, Y = 0.120, Z = 0.050  D/W = 0.250, reciprocating  \
             [concave tier]"
                .to_string(),
            "Pit  40.00  0  [concave tier]".to_string(),
            "Notch  12.00  5  by  hand  [concave tier]".to_string(),
        ]
    );
    assert!(footnotes.iter().all(|line| line.is_ascii()));
}

/// The name "Export .asc" proposes for a record titled `title`.
fn proposed(title: &str) -> String {
    let mut full = record_with(Vec::new());
    full.title = title.to_owned();
    asc_default_name(&full)
}

/// The export names follow the editor's rule: forbidden and control characters, reserved device
/// names, trailing dots, blank titles and the 120-character limit.
#[test]
fn an_export_name_is_made_safe_before_the_extension_goes_on() {
    for (title, expected) in [
        ("", "design.asc"),
        ("   ", "design.asc"),
        ("a:b", "a_b.asc"),
        ("Name?", "Name_.asc"),
        ("CON", "_CON.asc"),
        ("Oval...", "Oval.asc"),
        ("a\tb\u{7f}", "a_b_.asc"),
        ("Test Design", "Test Design.asc"),
    ] {
        assert_eq!(proposed(title), expected, "{title:?}");
    }
    assert_eq!(
        proposed(&"é".repeat(300)),
        format!("{}.asc", "é".repeat(120))
    );
    // Attachment and `.gcs` names keep their own extension.
    assert_eq!(export_file_name("CON.gcs"), "_CON.gcs");
    let converted = record_with(vec![AttachedFile {
        name: "a:b.gem".to_string(),
        url: String::new(),
        content: Vec::new(),
    }]);
    assert_eq!(asc_default_name(&converted), "a_b.asc");
}

/// A catalogue record with no metadata and the given attachments.
fn record_with(attached_files: Vec<AttachedFile>) -> FullDiagramRecord {
    FullDiagramRecord {
        entry_id: 1,
        title: "Test Design".to_string(),
        url: "local://test.asc".to_string(),
        design_id: None,
        page_url: String::new(),
        diagram_image_name: None,
        diagram_image_data: None,
        competition_diagram: None,
        lw_ratio: None,
        refractive_index: None,
        index_gear: None,
        volume: None,
        facets_count: None,
        shape: None,
        designer_info: None,
        hw_ratio: None,
        tw_ratio: None,
        uw_ratio: None,
        pw_ratio: None,
        cw_ratio: None,
        symmetry_order: None,
        mirror_symmetry: None,
        designer: None,
        source_citation: None,
        pdf_file: None,
        gem_file: None,
        shape_category: None,
        angle_settings: Vec::new(),
        attached_files,
        frosting: Vec::new(),
        hand_edits: pleochroma_vault::model::FieldSet::EMPTY,
        file_fields: pleochroma_vault::model::FieldSet::EMPTY,
    }
}

/// The standard round brilliant's cutting instructions as `.asc` text, from
/// the first New Design template.
fn standard_round_brilliant_asc() -> (String, usize) {
    let spec = pleochroma_cut_core::templates::TEMPLATES
        .first()
        .expect("TEMPLATES is non-empty");
    assert_eq!(spec.name, "Standard Round Brilliant");
    let design = pleochroma_cut_core::design::Design::new(
        pleochroma_cut_core::preform::PreformSpec::cylinder(
            spec.gear_teeth.unsigned_abs() as usize,
            1.5,
            1.0,
            1.5,
        ),
        spec.schedule_meta(),
        spec.tiers(),
    );
    let schedule = design
        .to_asc_schedule()
        .expect("the standard round brilliant solves");
    let text = pleochroma_formats::asc::to_asc_string(&schedule).expect("writes as .asc");
    (text, schedule.tiers.len())
}

/// A `.asc` attachment holding the original Windows-1252 bytes (not valid UTF-8)
/// reads as text through the reader every design-file consumer here shares.
#[test]
fn a_windows_1252_asc_attachment_reads_as_text() {
    let raw =
        b"GemCad 5.0\ng 96 0.0\ny 6 y\nI 1.72\nH Caf\xE9 \xB0\na 41.000000 0.5 92 n T\n".to_vec();
    assert!(std::str::from_utf8(&raw).is_err());
    let full = record_with(vec![AttachedFile {
        name: "cafe.asc".to_string(),
        url: String::new(),
        content: raw,
    }]);
    let file = design_attachment_as_asc(&full)
        .expect("the record has a design file")
        .expect("a .asc always reads as text");
    assert_eq!(file.asc_file_name, "cafe.asc");
    assert!(
        file.asc_text.contains("Caf\u{e9} \u{b0}"),
        "{:?}",
        file.asc_text
    );
}

/// The catalogue `.gcs` export of the standard round brilliant parses back
/// with the `.gcs` reader and keeps every tier.
#[test]
fn gcs_export_of_the_standard_round_brilliant_record_parses_back() {
    let (asc_text, tier_count) = standard_round_brilliant_asc();
    let full = record_with(vec![AttachedFile {
        name: "round.asc".to_string(),
        url: String::new(),
        content: asc_text.into_bytes(),
    }]);
    let export = gcs_export_for_record(&full).expect("a solved design exports");
    assert_eq!(export.file_name, "round.gcs");
    let parsed =
        pleochroma_formats::gcs::parse_gcs_bytes(&export.bytes).expect("the .gcs parses back");
    assert_eq!(parsed.tiers.len(), tier_count);
}

/// Without an attached `.asc` there are no masts, so no `.gcs` is built.
#[test]
fn gcs_export_refuses_a_design_with_no_attached_asc() {
    let err = gcs_export_for_record(&record_with(Vec::new()))
        .expect_err("no attached .asc means no masts");
    assert!(err.contains("no attached .asc"), "{err}");
}

#[test]
fn a_design_without_an_index_carries_the_stand_in() {
    for (stored, expected, noted) in [
        (None, local::STAND_IN_REFRACTIVE_INDEX, true),
        (Some("1.76"), 1.76, false),
    ] {
        let mut full = record_with(Vec::new());
        full.angle_settings = vec![schedule_row(0, "P1", "41.00", "3", "", None)];
        full.refractive_index = stored.map(str::to_owned);
        let built = build_asc_export(&full).expect("a schedule");
        let text = String::from_utf8(built.bytes).expect("text");
        let schedule = pleochroma_formats::asc::parse_asc(&text).expect("parses");
        assert!(
            (schedule.refractive_index - expected).abs() < 1e-12,
            "{stored:?}"
        );
        let said = (built.success)("out.asc");
        let note = format!(
            " This design has no refractive index; the file carries {}.",
            local::STAND_IN_REFRACTIVE_INDEX
        );
        assert_eq!(said.ends_with(&note), noted, "{said}");
    }
    assert!((local::STAND_IN_REFRACTIVE_INDEX - 1.54).abs() < 1e-12);
}

/// A frosted entry's `.asc` export names the loss, singular and plural; a polished entry says
/// nothing.
#[test]
fn a_frosted_entrys_asc_export_names_the_frosting_it_drops() {
    use pleochroma_vault::model::frosting::StoredTierFrosting;

    let mut full = record_with(Vec::new());
    assert_eq!(asc_frosting_sentence(full.frosting.len()), None);

    full.frosting = vec![StoredTierFrosting::whole(1)];
    let one = asc_frosting_sentence(full.frosting.len()).expect("a frosted entry warns");
    assert!(one.contains("1 frosted tier will"), "{one}");
    assert!(one.contains("no notation for frosting"), "{one}");

    full.frosting.push(StoredTierFrosting {
        tier: 3,
        facets: vec![0, 2],
    });
    let two = asc_frosting_sentence(full.frosting.len()).expect("a frosted entry warns");
    assert!(two.contains("2 frosted tiers will"), "{two}");
}

#[test]
fn a_conversion_that_panics_is_an_error_with_a_message() {
    assert_eq!(converted(|| Ok(7)), Ok(7));
    assert_eq!(
        converted::<()>(|| Err("no schedule".into())),
        Err("no schedule".to_owned())
    );
    assert_eq!(
        converted::<()>(|| panic!("index out of bounds")),
        Err(
            "This design's file could not be converted (internal error: index out of bounds)."
                .to_owned()
        )
    );
}

#[test]
fn every_conversion_of_an_export_is_guarded() {
    let code = pleochroma_rules::flat(&source("src/gui/library/local/export.rs").code());
    for call in ["gcs_export_for_record(", "build_asc_export("] {
        let calls: Vec<usize> = code
            .match_indices(call)
            .map(|(at, _)| at)
            .filter(|&at| !code[..at].ends_with("fn "))
            .collect();
        assert_eq!(calls.len(), 1, "{call}");
        assert!(code[..calls[0]].ends_with("converted(|| "), "{call}");
    }
}

#[test]
fn a_design_file_that_does_not_read_keeps_its_name_in_the_message() {
    let broken = record_with(vec![AttachedFile {
        name: "broken.gem".to_string(),
        url: String::new(),
        content: b"not a gem".to_vec(),
    }]);
    let Err(asc) = build_asc_export(&broken) else {
        panic!("a corrupt .gem cannot be converted");
    };
    let gcs = gcs_export_for_record(&broken).expect_err("no .gcs from a corrupt .gem");
    for message in [asc, gcs] {
        assert!(message.contains("'broken.gem': "), "{message}");
    }
    assert!(design_attachment_as_asc(&record_with(Vec::new())).is_none());
}

/// The message `act` raised and its kind; `None` when it raised none.
fn told(ui: &MainWindow, act: impl FnOnce()) -> Option<(String, String)> {
    ui.set_toast_visible(false);
    act();
    ui.get_toast_visible().then(|| {
        (
            ui.get_toast_message().to_string(),
            ui.global::<MessageModel>().get_kind().to_string(),
        )
    })
}

fn said(text: &str, kind: &str) -> (String, String) {
    (text.to_owned(), kind.to_owned())
}

const MOVED: &str = "The library selection changed. Export the design again.";

#[test]
fn a_moved_selection_ends_an_export_with_a_sentence() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        CommittedDetail::show_for_test(&ui, 7, "https://example.com/7", Vec::new());
        let target = CommittedDetail::capture(&ui).expect("committed");
        let ask = || {
            let mut selected = false;
            let message = told(&ui, || selected = still_selected(&ui, &target));
            (selected, message)
        };

        assert_eq!(ask(), (true, None));
        CommittedDetail::show_for_test(&ui, 8, "https://example.com/8", Vec::new());
        assert_eq!(ask(), (false, Some(said(MOVED, "warning"))));
    });
}

#[test]
fn every_answer_of_the_read_goes_on_or_says_why_not() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        CommittedDetail::show_for_test(&ui, 7, "https://example.com/7", Vec::new());
        let target = CommittedDetail::capture(&ui).expect("committed");
        let read = |answer: Result<anyhow::Result<Option<i32>>, Lost>| {
            let mut value = None;
            let message = told(&ui, || value = read_answer(&ui, &target, answer));
            (value, message)
        };
        let missing = || {
            let text = "This design is no longer in the library.";
            (None, Some(said(text, "error")))
        };
        let failed = || {
            let text = "The design could not be read from the library: disk I/O error";
            (None, Some(said(text, "error")))
        };
        let lost = || {
            (
                None,
                Some(said(
                    "The design could not be exported: the work stopped because of an \
                     internal error.",
                    "error",
                )),
            )
        };
        let disk = || Ok(Err(anyhow::anyhow!("disk I/O error")));
        // A context of the read that says the sentence itself is not said twice.
        let wrapped = || {
            let cause = anyhow::anyhow!("disk I/O error");
            Ok(Err(
                cause.context("The design could not be read from the library")
            ))
        };

        assert_eq!(read(Ok(Ok(Some(5)))), (Some(5), None));
        assert_eq!(read(Ok(Ok(None))), missing());
        assert_eq!(read(disk()), failed());
        assert_eq!(read(wrapped()), failed());
        assert_eq!(read(Err(Lost::Panicked)), lost());

        CommittedDetail::show_for_test(&ui, 8, "https://example.com/8", Vec::new());
        assert_eq!(read(Ok(Ok(Some(5)))), (None, Some(said(MOVED, "warning"))));
        assert_eq!(read(Ok(Ok(None))), missing());
        assert_eq!(read(disk()), failed());
        assert_eq!(read(Err(Lost::Panicked)), lost());
    });
}

#[test]
fn a_refused_click_starts_nothing() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let db = Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("an in-memory library"),
        ));
        let source = Arc::new(Mutex::new(LibrarySource::Local));
        setup_export_asc_callback(&ui, &db, &source);
        CommittedDetail::show_for_test(&ui, 7, "https://example.com/7", Vec::new());
        let turn = begin(&ui).expect("no export is open");
        let fault = refuse_next_thread("library-export-read");
        let library = ui.global::<LibraryModel>();
        let open = Some(said(
            "A library export is still open. Finish or cancel it first.",
            "info",
        ));

        assert_eq!(told(&ui, || library.invoke_export_asc()), open);
        assert_eq!(told(&ui, || library.invoke_export_gcs()), open);
        let card = || {
            crate::gui::library::detail::export_diagram_file_via_source(
                &ui, &db, &source, 7, "11",
            );
        };
        assert_eq!(told(&ui, card), open);
        assert!(!fault.reached());

        drop(turn);
        library.invoke_export_gcs();
        assert!(fault.reached());
    });
}

#[test]
fn no_export_of_the_library_starts_its_own_thread() {
    let code = |path: &str| source(path).code();
    let export = code("src/gui/library/local/export.rs");
    let write = code("src/gui/library/local/export_write.rs");
    let attachments = code("src/gui/library/detail/attachments.rs");
    for text in [&export, &write, &attachments] {
        assert!(!text.contains("start_thread("));
        assert!(!text.contains("upgrade_in_event_loop("));
    }
    // Both header callbacks take their turn in one place, the file cards in another.
    assert_eq!(export.matches("begin(").count(), 1);
    assert_eq!(attachments.matches("begin_export(").count(), 1);
}

/// A window with a library file and the export callbacks wired, on a thread of its own: without
/// an event loop the answer of a refused start never lands, so its turn stays taken.
fn on_export_window(body: impl FnOnce(&MainWindow) + Send + 'static) {
    on_ui_thread(move || {
        let ui = MainWindow::new().expect("the window is built");
        let directory = tempfile::tempdir().expect("private vault");
        let db = Database::new(directory.path().join("vault.db").to_str()).expect("vault");
        let db = Arc::new(Mutex::new(db));
        crate::gui::vault_desk::install(&db);
        let source = Arc::new(Mutex::new(LibrarySource::Local));
        setup_export_asc_callback(&ui, &db, &source);
        body(&ui);
    });
}

/// Commits design 7 with the files `names` and `frosted` frosted tiers.
fn commit_files(ui: &MainWindow, names: &[&str], frosted: i32) {
    let files: Vec<FileItem> = names
        .iter()
        .zip(["11", "12"])
        .map(|(name, id)| FileItem {
            id: id.into(),
            name: (*name).into(),
            ..FileItem::default()
        })
        .collect();
    CommittedDetail::show_for_test(ui, 7, "https://example.com/7", files);
    ui.global::<LibraryModel>()
        .set_detail_frosted_tiers(frosted);
}

#[test]
fn the_header_export_goes_the_way_of_the_stored_file() {
    const REASON: &str = "This remote design has no .asc file of its own.";
    for gcs in [false, true] {
        let press = move |ui: &MainWindow| {
            let library = ui.global::<LibraryModel>();
            if gcs {
                library.invoke_export_gcs();
            } else {
                library.invoke_export_asc();
            }
        };
        let stored = if gcs { "round.gcs" } else { "round.asc" };

        // (a) a reason: said, and nothing starts.
        on_export_window(move |ui| {
            commit_files(ui, &["round.gem"], 0);
            let library = ui.global::<LibraryModel>();
            library.set_asc_export_reason(REASON.into());
            library.set_gcs_export_reason(REASON.into());
            let fault = refuse_next_thread("library-export-read");
            assert_eq!(told(ui, || press(ui)), Some(said(REASON, "warning")));
            assert!(!fault.reached());
        });
        // (b) a stored file goes the way of the file cards.
        on_export_window(move |ui| {
            commit_files(ui, &[stored], 0);
            let fault = refuse_next_thread("library-attachment-check");
            press(ui);
            assert!(fault.reached(), "{stored}");
        });
        // (d) without one, the whole record is read.
        on_export_window(move |ui| {
            commit_files(ui, &["round.gem"], 0);
            let fault = refuse_next_thread("library-export-read");
            press(ui);
            assert!(fault.reached(), "{stored}");
        });
        // (e) nothing committed.
        on_export_window(move |ui| {
            assert_eq!(
                told(ui, || press(ui)),
                Some(said("Select a design in the library first.", "error"))
            );
        });
    }
    // (c) a stored .asc of a frosted design asks before anything starts.
    on_export_window(|ui| {
        commit_files(ui, &["round.asc"], 1);
        let fault = refuse_next_thread("library-attachment-check");
        ui.global::<LibraryModel>().invoke_export_asc();
        let editor = ui.global::<EditorModel>();
        assert!(!fault.reached());
        assert!(editor.get_write_confirm_open());
        assert_eq!(
            editor.get_write_confirm_heading(),
            "Frosting Is Not Part of This Format"
        );
    });
}

/// The `.asc` of an export is built (and a refusal found) before any
/// file is touched, in a function that needs no window or destination. A record with no
/// schedule is refused with its sentence, so the writer is never reached with nothing.
#[test]
fn an_asc_export_without_schedule_data_is_refused_before_anything_is_written() {
    let Err(message) = build_asc_export(&record_with(Vec::new())) else {
        panic!("a record with no schedule has nothing to export");
    };
    assert_eq!(
        message,
        "This design has no cutting instructions to export."
    );
}

/// A regular file takes the place of the destination's folder after the
/// destination was approved, so the export reaches the folder creation and fails there. Fails if
/// the message drops the refused folder or the failure is reported as success. The same export
/// into a folder that can be created succeeds.
#[test]
fn a_file_in_place_of_the_export_folder_is_reported_by_name_and_nothing_is_lost() {
    use super::super::export_write::{publish_bound, tests::bound_vault};
    use crate::gui::editor::native_io::AttachmentDestination;

    let directory = tempfile::tempdir().expect("private vault");
    let (db, binding) = bound_vault(&directory);
    let mut full = record_with(Vec::new());
    full.angle_settings = vec![schedule_row(0, "P1", "41.00", "3", "", None)];
    assert!(
        build_asc_export(&full).is_ok(),
        "the fixture has a schedule to export"
    );

    let folder = directory.path().join("out");
    std::fs::create_dir(&folder).expect("export folder");
    let destination = folder.join("out.asc");
    std::fs::write(&destination, b"old bytes").expect("existing export");
    let approved = AttachmentDestination::approved(&destination, None).expect("approved");
    let kept = directory.path().join("kept");
    std::fs::rename(&folder, &kept).expect("the folder is moved away");
    std::fs::write(&folder, b"blocker").expect("a file takes its place");

    let error = publish_bound(
        &approved.name(),
        &binding,
        &db,
        || build_asc_export(&full),
        |bytes| approved.write(bytes),
    )
    .expect_err("a folder cannot be created over a file");
    assert!(
        error.starts_with(&format!("Could not create {} (", folder.display())),
        "{error}"
    );
    assert_eq!(std::fs::read(&folder).expect("blocker"), b"blocker");
    assert_eq!(
        std::fs::read(kept.join("out.asc")).expect("existing export"),
        b"old bytes"
    );

    let healthy = directory.path().join("fresh").join("out.asc");
    let approved = AttachmentDestination::approved(&healthy, None).expect("approved");
    let message = publish_bound(
        &approved.name(),
        &binding,
        &db,
        || build_asc_export(&full),
        |bytes| approved.write(bytes),
    )
    .expect("a folder that can be created");
    assert!(
        message.contains(&healthy.display().to_string()),
        "{message}"
    );
    let text = std::fs::read_to_string(&healthy).expect("the export");
    let read = pleochroma_formats::asc::parse_asc(&text).expect("reopens");
    assert_eq!(read.tiers.len(), 1);
}

/// The library export fails when the shared staging step stops after half
/// of the bytes; the previous file stays byte for byte and no stage is left. Fails if the staging
/// error is ignored.
#[test]
fn a_partly_staged_library_export_fails_and_keeps_the_previous_file() {
    use super::super::export_write::{publish_bound, tests::bound_vault};
    use crate::gui::editor::native_io::{AttachmentDestination, SHORT_WRITE_PREFIX};

    let vault = tempfile::tempdir().expect("private vault");
    let (db, binding) = bound_vault(&vault);
    let mut full = record_with(Vec::new());
    full.angle_settings = vec![schedule_row(0, "P1", "41.00", "3", "", None)];
    let directory = tempfile::tempdir().expect("export folder");
    let destination = directory
        .path()
        .join(format!("{SHORT_WRITE_PREFIX}out.asc"));
    std::fs::write(&destination, b"old bytes").expect("existing export");
    let approved = AttachmentDestination::approved(&destination, None).expect("approved");
    let error = publish_bound(
        &approved.name(),
        &binding,
        &db,
        || build_asc_export(&full),
        |bytes| approved.write(bytes),
    )
    .expect_err("a partial stage fails the export");
    assert_eq!(
        error,
        format!(
            "Could not write {} (injected short write). Nothing was saved.",
            destination.display()
        )
    );
    assert_eq!(std::fs::read(&destination).expect("old file"), b"old bytes");
    assert_eq!(
        std::fs::read_dir(directory.path())
            .expect("listing")
            .count(),
        1,
        "no stage is left"
    );
}

/// A stored design file that does not read is a build error naming
/// it, never an empty or partial file for the writer.
#[test]
fn an_unreadable_gem_attachment_is_a_build_error_not_a_file() {
    let broken = record_with(vec![AttachedFile {
        name: "broken.gem".to_string(),
        url: String::new(),
        content: b"not a gem file".to_vec(),
    }]);
    let Err(message) = build_asc_export(&broken) else {
        panic!("a corrupt .gem cannot be converted");
    };
    assert!(
        message.starts_with("This design's file could not be read:"),
        "{message}"
    );
}
