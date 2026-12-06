//! Tests of the census command.

use super::{
    collect,
    load::{SourceRef, Subject, design_from_record, open_subject},
    measure::{Context, panicked, process, set_misses, set_objection},
    percentiles::summarize,
    rows::Row,
    run,
};
use crate::{
    args::{CensusArgs, CensusBuiltins, CensusOutput, MaterialArg, Mode},
    load::from_bytes,
    materials::Catalogue,
    outcome::{EXIT_IO, EXIT_OK, EXIT_USAGE},
    testing,
};
use pleochroma_cut_core::{
    meet_preservation::{
        GateCheck, GateObjection, MeetMisses, MeetPreservationBaseline, PreservationPolicy,
    },
    templates::TEMPLATES,
};
use pleochroma_editor::retarget::CrownShift;
use pleochroma_vault::model::{FieldSet, entry::FullDiagramRecord, file::AttachedFile};
use serde_json::Value;
use std::path::PathBuf;

const TINY_ASC: &str = "GemCad 5.0\ng 96 0.0\ny 4 y\nI 1.54\na -41.000000 0.64991234 92 n 1 84\n";

/// A `GemCad` 4.51 schedule with five-decimal masts: its designed meets open by a few
/// millionths of the stone, and the capture must still accept it. Shah (Replica) comes from
/// the design library (`pleochroma_vault::test_designs`); `None` when it is missing.
fn shah_asc() -> Option<String> {
    pleochroma_vault::test_designs::asc(pleochroma_vault::test_designs::TestDesign::ShahReplica)
}

/// A census of nothing yet: the tests set what they measure.
fn blank() -> CensusArgs {
    CensusArgs {
        files: Vec::new(),
        builtins: CensusBuiltins::default(),
        db: None,
        all: false,
        ids: Vec::new(),
        limit: None,
        offset: 0,
        targets: vec![MaterialArg::Ri(1.7681)],
        modes: vec![Mode::Shift],
        crown: CrownShift::default(),
        budget: 24,
        identify_ppm: None,
        shift_part: None,
        output: CensusOutput::default(),
        out: None,
        out_dir: None,
    }
}

/// A census of the 1.72 brilliant, written as a design file, retargeted to index 1.7681.
fn brilliant_census(name: &str) -> CensusArgs {
    let path = testing::write_design(name, &testing::brilliant_at_172());
    CensusArgs {
        files: vec![PathBuf::from(path)],
        ..blank()
    }
}

fn run_text(args: &CensusArgs) -> String {
    let outcome = run(args).expect("the census runs");
    assert_eq!(outcome.exit, EXIT_OK);
    outcome.stdout
}

fn collected(args: &CensusArgs) -> (Vec<Row>, Vec<(String, String)>) {
    collect(args, &mut std::io::sink()).expect("the census runs")
}

/// The fields of one CSV line, honoring the quotes `csv_field` writes.
fn csv_fields(line: &str) -> Vec<String> {
    let (mut fields, mut field, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(std::mem::take(&mut field)),
            other => field.push(other),
        }
    }
    fields.push(field);
    fields
}

/// The header and the data lines of a census CSV, comment lines left out.
fn csv_table(text: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let mut lines = text.lines().filter(|line| !line.starts_with('#'));
    let header = csv_fields(lines.next().expect("a header line"));
    (header, lines.map(csv_fields).collect())
}

fn column(header: &[String], name: &str) -> usize {
    header
        .iter()
        .position(|found| found == name)
        .unwrap_or_else(|| panic!("no column {name}"))
}

fn empty_record() -> FullDiagramRecord {
    FullDiagramRecord {
        entry_id: 1,
        title: "Test Design".to_string(),
        url: String::new(),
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
        attached_files: Vec::new(),
        frosting: Vec::new(),
        hand_edits: FieldSet::EMPTY,
        file_fields: FieldSet::EMPTY,
    }
}

#[test]
fn the_same_census_prints_the_same_bytes_twice() {
    let wanted = brilliant_census("census-twice.psdd");
    let first = run_text(&wanted);
    let second = run_text(&wanted);
    assert_eq!(first, second);
    assert!(first.starts_with("# census_version = 9\n"), "{first}");
    assert!(
        !first.contains("t_capture_ms"),
        "no timing column without --timings"
    );
}

#[test]
fn every_template_captures() {
    for number in 1..=TEMPLATES.len() {
        let number = i32::try_from(number).expect("a small number");
        let subject = open_subject(&SourceRef::Template(number), None);
        assert_eq!(subject.source, "template");
        let design = subject.design.expect("a template is a design");
        MeetPreservationBaseline::capture(&design)
            .unwrap_or_else(|error| panic!("template {number} does not capture: {error}"));
    }
}

#[test]
fn a_record_without_a_design_file_is_one_row_that_says_so() {
    assert_eq!(
        design_from_record(&empty_record()).err().as_deref(),
        Some("no design file")
    );
    let mut with_asc = empty_record();
    with_asc.attached_files.push(AttachedFile {
        name: "tiny.asc".to_string(),
        url: String::new(),
        content: TINY_ASC.as_bytes().to_vec(),
    });
    let (design, loaded, decimals) =
        design_from_record(&with_asc).expect("the attached schedule reads");
    assert_eq!(design.tiers.len(), 1);
    assert!(loaded.is_none());
    assert_eq!(
        decimals,
        Some(8),
        "a GemCad 5 schedule writes eight decimals"
    );

    let subject = Subject {
        source: "library",
        key: "1".to_string(),
        title: "Test Design".to_string(),
        design: Err("no design file".to_string()),
        loaded: None,
        mast_decimals: None,
    };
    let args = blank();
    let catalogue = Catalogue::default();
    let output = process(
        &subject,
        &Context {
            args: &args,
            catalogue: &catalogue,
        },
    );
    assert_eq!(output.rows.len(), 1);
    let row = &output.rows[0];
    assert_eq!(row.text("capture"), "no design file");
    assert_eq!(row.text("source"), "library");
    assert_eq!(row.text("mode"), "", "no target and no mode for such a row");
}

#[test]
fn a_missing_file_and_a_panic_are_rows_not_errors() {
    let wanted = CensusArgs {
        files: vec![testing::temp_path("census-absent.psdd")],
        ..blank()
    };
    let (rows, _) = collected(&wanted);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].text("capture").contains("cannot read"));

    let subject = open_subject(&SourceRef::Template(1), None);
    let payload: Box<dyn std::any::Any + Send> = Box::new("boom");
    let output = panicked(&subject, &*payload);
    assert_eq!(output.rows[0].text("capture"), "panic: boom");
}

#[test]
fn the_percentile_table_matches_the_rows() {
    // The whole change of the critical angle: the Shift's own plan moves nothing into these
    // two materials, and the table is about stones that moved.
    let wanted = CensusArgs {
        targets: vec![MaterialArg::Ri(1.7681), MaterialArg::Ri(1.9)],
        shift_part: Some(1.0),
        ..brilliant_census("census-percentiles.psdd")
    };
    let text = run_text(&wanted);
    let (header, rows) = csv_table(&text);
    let (mode, status, excess) = (
        column(&header, "mode"),
        column(&header, "census_status"),
        column(&header, "excess_depth"),
    );
    let mut from_csv: Vec<f64> = rows
        .iter()
        .filter(|row| row[mode] == "shift" && row[status] == "valid")
        .filter_map(|row| row[excess].parse().ok())
        .collect();
    from_csv.sort_by(f64::total_cmp);
    assert!(!from_csv.is_empty(), "at least one measurable row:\n{text}");

    let (rows, _) = collected(&wanted);
    let summary = summarize(&rows);
    let depth = summary
        .tables
        .iter()
        .find(|table| table.mode == "shift" && table.figure == "depth")
        .expect("a depth table");
    assert_eq!(depth.n, from_csv.len());
    assert_eq!(depth.p100, from_csv.last().copied());
    assert_eq!(
        depth.p50,
        Some(from_csv[(from_csv.len() * 50).div_ceil(100) - 1])
    );
    assert!(text.contains("# Mode shift against RETARGET"), "{text}");
}

/// Template 2 (the shallow round brilliant) to the index of diamond, with the pavilion moved by
/// the whole change of the critical angle (the census's switch; the Shift's own plan moves
/// nothing into a smaller critical angle): that stone is valid and changes the look (the
/// lower-girdle share falls by two fifths; the census of 2026-11-25 measured it, and that a
/// search from that stone finds none that keeps the look). The search then starts again from the
/// largest part of the change that keeps the look, and its first option keeps it.
#[test]
fn a_search_leaves_a_shift_result_that_changes_the_look_for_the_part_that_keeps_it() {
    let subject = open_subject(&SourceRef::Template(2), None);
    let args = CensusArgs {
        targets: vec![MaterialArg::Ri(2.417_259)],
        modes: vec![Mode::Shift, Mode::Optimize],
        shift_part: Some(1.0),
        ..blank()
    };
    let catalogue = Catalogue::default();
    let output = process(
        &subject,
        &Context {
            args: &args,
            catalogue: &catalogue,
        },
    );
    let row_of = |mode: &str| {
        output
            .rows
            .iter()
            .find(|row| row.text("mode") == mode)
            .unwrap_or_else(|| panic!("no {mode} row"))
    };
    let shift = row_of("shift");
    assert_eq!(
        shift.text("status"),
        "valid",
        "the case this test stands on"
    );
    assert_eq!(
        shift.text("look_status"),
        "changed",
        "the case this test stands on"
    );

    let search = row_of("optimize");
    assert_eq!(search.text("status"), "valid");
    assert_eq!(
        search.num("look_start"),
        Some(1.0),
        "the search left the Shift result for a part that keeps the look"
    );
    assert_eq!(search.num("look_fallback"), Some(0.0));
    assert_eq!(
        search.text("look_status"),
        "kept",
        "the first option keeps the look"
    );
    let listed = search.num("look_options").expect("the options counted");
    let kept = search
        .num("look_options_kept")
        .expect("the kept ones counted");
    assert!((1.0..=listed).contains(&kept), "{kept} of {listed}");
}

/// The look of the known-good sapphire shift of the 1.72 brilliant, and of the search from it.
#[test]
fn a_valid_row_says_how_its_result_keeps_the_look() {
    let wanted = CensusArgs {
        modes: vec![Mode::Shift, Mode::Optimize],
        ..brilliant_census("census-look.psdd")
    };
    let (rows, _) = collected(&wanted);
    let shift = rows
        .iter()
        .find(|row| row.text("mode") == "shift")
        .expect("a shift row");
    assert_eq!(
        shift.text("status"),
        "valid",
        "the known-good sapphire case"
    );
    let valid: Vec<&Row> = rows
        .iter()
        .filter(|row| row.text("status") == "valid")
        .collect();
    for row in &valid {
        let mode = row.text("mode");
        let status = row.text("look_status");
        if mode == "optimize" && status.is_empty() {
            // The search listed no option: the row's verdict is the Shift's own.
            assert_eq!(row.num("look_options"), None);
            continue;
        }
        assert!(matches!(status, "kept" | "changed"), "{mode}: {status:?}");
        let ratio = row.num("look_share_ratio").expect("a largest share change");
        let swaps = row.num("look_order_swaps").expect("a swap count");
        assert!(ratio >= 0.0 && swaps >= 0.0, "{mode}: {ratio} {swaps}");
        assert_eq!(
            status == "kept",
            ratio <= 1.0 && swaps <= 0.0,
            "{mode}: {status} with ratio {ratio} and {swaps} swaps"
        );
        assert!(
            !row.text("look_share_tier").is_empty(),
            "{mode}: a tier name"
        );
        if mode == "optimize" {
            let listed = row.num("look_options").expect("the options counted");
            let kept = row.num("look_options_kept").expect("the kept ones counted");
            assert!(listed >= 1.0 && kept <= listed, "{kept} of {listed}");
            let fallback = row.num("look_fallback").expect("the second run counted");
            assert!((0.0..=1.0).contains(&fallback), "{fallback}");
            // A search whose options come from its second start (a part of the Shift change
            // that keeps the look) lists an option that keeps it; one that found none there
            // either ran without the gate and reports the first start.
            let look_start = row.num("look_start").expect("the look start counted");
            assert!((0.0..=1.0).contains(&look_start), "{look_start}");
            assert!(
                look_start < 1.0 || (fallback < 1.0 && kept >= 1.0),
                "started for the look, {kept} options keep it, ran again: {fallback}"
            );
            // An option that keeps the look is listed before one that changes it.
            assert!(
                kept < 1.0 || status == "kept",
                "{kept} of {listed} options keep the look, the first one does not"
            );
        } else {
            assert_eq!(
                row.num("look_options"),
                None,
                "a shift row lists no options"
            );
        }
    }

    let summary = summarize(&rows);
    let table = summary
        .look
        .iter()
        .find(|table| table.mode == "shift")
        .expect("a look table of the shift rows");
    assert_eq!(table.n, 1);
    assert_eq!(table.kept, usize::from(shift.text("look_status") == "kept"));
    let text = run_text(&wanted);
    assert!(
        text.contains("# Look of the result against the design"),
        "{text}"
    );
    let (header, _) = csv_table(&text);
    assert!(header.iter().any(|name| name == "look_share_ratio"));
}

/// The probe columns carry the misses in millionths of the stone, and stay empty without any.
#[test]
fn the_probe_columns_carry_the_misses_of_a_refused_shift() {
    let mut row = Row::new();
    set_misses(&mut row, None);
    assert_eq!(row.num("probe_miss_ppm"), None);
    assert_eq!(row.num("probe_meets_missed"), None);
    set_misses(
        &mut row,
        Some(MeetMisses {
            open: 2.5e-4,
            cut_away: 0.0,
            meets_missed: 3,
            meets: 40,
        }),
    );
    let miss = row.num("probe_miss_ppm").expect("a miss");
    assert!((miss - 250.0).abs() < 1e-6, "{miss}");
    assert_eq!(row.num("probe_cut_ppm"), Some(0.0));
    assert_eq!(row.num("probe_meets_missed"), Some(3.0));
}

/// The gate columns name the check and carry its distances in millionths of the stone; a
/// figure that does not apply to the check stays empty.
#[test]
fn the_gate_columns_name_the_check_a_refused_shift_fails() {
    let mut row = Row::new();
    set_objection(&mut row, None);
    assert_eq!(row.text("probe_gate"), "");
    set_objection(
        &mut row,
        Some(GateObjection {
            junction_excess: Some(4.0e-6),
            junction_cut: Some(-1.0e-6),
            junction_slack: Some(2.0e-5),
            junction_planes: Some(4),
            junction_extra_planes: Some(1),
            junction_basis_gap: Some(3.0e-5),
            junction_row: Some(1.0e-6),
            ..GateObjection::of(GateCheck::JunctionUnmatched, 3.0e-4)
        }),
    );
    assert_eq!(row.text("probe_gate"), "junction_unmatched");
    let near = |name: &str, wanted: f64| {
        let value = row.num(name).unwrap_or_else(|| panic!("{name} is empty"));
        assert!((value - wanted).abs() < 1e-6, "{name}: {value}");
    };
    near("probe_gate_excess_ppm", 4.0);
    near("probe_gate_cut_ppm", -1.0);
    near("probe_gate_slack_ppm", 20.0);
    near("probe_gate_gap_ppm", 30.0);
    near("probe_gate_row_ppm", 1.0);
    near("probe_min_edge_ppm", 300.0);
    assert_eq!(row.num("probe_gate_planes"), Some(4.0));
    assert_eq!(row.num("probe_gate_extra_planes"), Some(1.0));
    assert_eq!(row.num("probe_facet_corners"), None);

    let mut gone = Row::new();
    set_objection(
        &mut gone,
        Some(GateObjection {
            facet_corners: Some(2),
            ..GateObjection::of(GateCheck::FacetGone, f64::INFINITY)
        }),
    );
    assert_eq!(gone.text("probe_gate"), "facet_gone");
    assert_eq!(gone.num("probe_facet_corners"), Some(2.0));
    assert_eq!(gone.num("probe_gate_excess_ppm"), None);
    assert_eq!(gone.num("probe_gate_planes"), None);
    assert_eq!(gone.num("probe_gate_gap_ppm"), None);
    assert_eq!(gone.num("probe_min_edge_ppm"), None, "no edge, no figure");
}

/// The radius switch is an experiment of the census: the capture identifies meets at the
/// radius it is given, at the product's 300 millionths without it, and the switch ends with the
/// census that asked for it.
#[test]
fn the_radius_switch_captures_at_the_radius_it_is_given() {
    let radius = |args: &CensusArgs| {
        let (rows, _) = collected(args);
        rows.first()
            .and_then(|row| row.num("identify_ppm"))
            .expect("a captured row says its radius")
    };
    let plain = brilliant_census("census-radius-plain.psdd");
    assert!((radius(&plain) - 300.0).abs() < 1e-6);
    let wide = CensusArgs {
        identify_ppm: Some(1000.0),
        ..brilliant_census("census-radius-wide.psdd")
    };
    assert!((radius(&wide) - 1000.0).abs() < 1e-6);
    assert!((radius(&plain) - 300.0).abs() < 1e-6);
}

/// The Shift moves the pavilion only as far as safety asks: for the 1.72 brilliant to 1.7681 (a
/// smaller critical angle) that is no angle at all, and the row says a part of 0. The part
/// switch is an experiment of the census: it moves the pavilion by the part it is given of the
/// whole change of the critical angle (1 is all of it), so the plan's pavilion lies that part of
/// the way from the design's angle to the whole change's, and the row says which part it ran.
#[test]
fn the_part_switch_moves_the_pavilion_by_that_part_of_the_whole_change() {
    let figures = |args: &CensusArgs| {
        let (rows, _) = collected(args);
        let row = rows.first().expect("a row");
        let number = |name: &str| {
            row.num(name)
                .unwrap_or_else(|| panic!("the row has no {name}"))
        };
        (
            number("shift_part"),
            number("pavilion_deg"),
            number("pavilion_plan_deg"),
        )
    };
    let (own_part, design_deg, own_deg) = figures(&brilliant_census("census-part-own.psdd"));
    assert!(own_part.abs() < 1e-9, "{own_part}");
    assert!(
        (own_deg - design_deg).abs() < 1e-9,
        "the Shift's own plan moves nothing here ({design_deg} to {own_deg})"
    );
    let whole = CensusArgs {
        shift_part: Some(1.0),
        ..brilliant_census("census-part-whole.psdd")
    };
    let (whole_part, _, whole_deg) = figures(&whole);
    assert!((whole_part - 1.0).abs() < 1e-9, "{whole_part}");
    assert!(
        (whole_deg - design_deg).abs() > 0.5,
        "the case this test stands on: the whole change moves the pavilion ({design_deg} to {whole_deg})"
    );
    let half = CensusArgs {
        shift_part: Some(0.5),
        ..brilliant_census("census-part-half.psdd")
    };
    let (half_part, same_design_deg, half_deg) = figures(&half);
    assert!((half_part - 0.5).abs() < 1e-9, "{half_part}");
    assert!((same_design_deg - design_deg).abs() < 1e-9);
    // Each figure is rounded to six decimals when it is stored.
    assert!(
        (half_deg - f64::midpoint(design_deg, whole_deg)).abs() < 2e-6,
        "half of the change: {design_deg} to {half_deg}, the whole to {whole_deg}"
    );
}

/// Every row of a target says where the design and the plan have the pavilion; only a Valid row
/// says where its result has it, because without one there is no stone to read.
#[test]
fn only_a_valid_row_says_where_its_result_has_the_pavilion() {
    // The whole change of the critical angle, so that a target far away is refused.
    let wanted = CensusArgs {
        targets: vec![MaterialArg::Ri(1.7681), MaterialArg::Ri(2.2)],
        shift_part: Some(1.0),
        ..brilliant_census("census-pavilion-after.psdd")
    };
    let (rows, _) = collected(&wanted);
    let mut valid = 0;
    for row in &rows {
        assert!(
            row.num("pavilion_deg").is_some(),
            "the design has a pavilion"
        );
        assert!(row.num("pavilion_plan_deg").is_some());
        if row.text("status") == "valid" {
            valid += 1;
            assert!(row.num("pavilion_after_deg").is_some_and(|deg| deg > 0.0));
        } else {
            assert_eq!(
                row.num("pavilion_after_deg"),
                None,
                "{}",
                row.text("status")
            );
        }
    }
    assert!(valid > 0, "the known-good sapphire case is valid");
}

/// A shift row has the probe columns exactly when it was refused and its projection reached
/// a state: a valid row has none, and a miss never counts more meets than the design has.
#[test]
fn only_a_refused_shift_has_probe_columns() {
    // The whole change of the critical angle, so that a target far away is refused.
    let wanted = CensusArgs {
        targets: vec![
            MaterialArg::Ri(1.7681),
            MaterialArg::Ri(2.2),
            MaterialArg::Ri(1.35),
        ],
        shift_part: Some(1.0),
        ..brilliant_census("census-probe.psdd")
    };
    let (rows, _) = collected(&wanted);
    assert_ne!(rows.len(), 0);
    for row in &rows {
        let missed = row.num("probe_meets_missed");
        if row.text("status") == "valid" {
            assert_eq!(
                row.num("probe_miss_ppm"),
                None,
                "a valid row was not refused"
            );
            assert_eq!(missed, None);
            assert_eq!(row.text("probe_gate"), "", "a valid row passed the gate");
        } else if let Some(missed) = missed {
            let meets = row.num("junctions").expect("a refused row was captured");
            assert!(missed <= meets, "{missed} of {meets} meets");
            let miss = row
                .num("probe_miss_ppm")
                .expect("the miss comes with the count");
            let cut = row
                .num("probe_cut_ppm")
                .expect("the cut comes with the count");
            assert!(miss >= 0.0 && cut >= 0.0, "{miss} {cut}");
            // The same state was put to the gate's checks.
            assert_ne!(row.text("probe_gate"), "", "{miss}");
        }
        // Every captured design has its shortest edge, refused or not.
        if row.text("capture") == "ok" {
            let edge = row
                .num("min_edge_ppm")
                .expect("a captured design has edges");
            assert!(edge > 0.0, "{edge}");
        }
    }
}

/// A row without a Valid result has no look: there is nothing a cutter could apply.
#[test]
fn a_row_without_a_valid_result_has_no_look() {
    let wanted = CensusArgs {
        targets: vec![MaterialArg::Ri(1.7681), MaterialArg::Ri(2.2)],
        shift_part: Some(1.0),
        ..brilliant_census("census-no-look.psdd")
    };
    let (rows, _) = collected(&wanted);
    for row in rows.iter().filter(|row| row.text("status") != "valid") {
        assert_eq!(row.text("look_status"), "", "{}", row.text("status"));
        assert_eq!(row.num("look_share_ratio"), None);
    }
}

#[test]
fn json_and_csv_agree_row_for_row() {
    let csv_args = brilliant_census("census-formats.psdd");
    let json_args = CensusArgs {
        output: CensusOutput {
            json: true,
            ..csv_args.output
        },
        ..csv_args.clone()
    };
    let (header, csv_rows) = csv_table(&run_text(&csv_args));
    let document: Value = serde_json::from_str(&run_text(&json_args)).expect("valid JSON");
    assert_eq!(document["census_version"], 9);
    let json_rows = document["rows"].as_array().expect("rows");
    assert_eq!(json_rows.len(), csv_rows.len());
    for (json_row, csv_row) in json_rows.iter().zip(&csv_rows) {
        for name in ["key", "mode", "status", "census_status", "branch"] {
            let text = json_row[name].as_str().unwrap_or_default();
            assert_eq!(text, csv_row[column(&header, name)], "{name}");
        }
        for name in ["junction_disp", "excess_depth", "d_aspect"] {
            let cell = &csv_row[column(&header, name)];
            match (json_row[name].as_f64(), cell.parse::<f64>().ok()) {
                (Some(json), Some(csv)) => assert!((json - csv).abs() < 1e-9, "{name}"),
                (None, None) => {}
                other => panic!("{name} differs: {other:?}"),
            }
        }
    }
}

#[test]
fn out_dir_writes_only_valid_rows_and_they_reopen_and_validate() {
    let folder = testing::temp_path("census-stones");
    std::fs::create_dir_all(&folder).expect("a folder");
    // The whole change of the critical angle: the stones written are stones that moved.
    let wanted = CensusArgs {
        targets: vec![MaterialArg::Ri(1.7681), MaterialArg::Ri(2.2)],
        out_dir: Some(folder),
        shift_part: Some(1.0),
        ..brilliant_census("census-stones.psdd")
    };
    let (rows, files) = collected(&wanted);
    let valid = rows
        .iter()
        .filter(|row| row.text("status") == "valid")
        .count();
    assert_eq!(
        files.len(),
        valid,
        "one stone for each Valid row, none for the others"
    );
    assert!(valid > 0, "the known-good sapphire case is valid");
    let baseline = MeetPreservationBaseline::capture(&testing::brilliant_at_172())
        .expect("the original meets are trustworthy");
    for (name, text) in &files {
        assert!(name.ends_with("__shift.psdd"), "{name}");
        let again = from_bytes(name, text.as_bytes()).expect("the stone reopens");
        baseline
            .validate(&again.design, PreservationPolicy::RETARGET)
            .unwrap_or_else(|error| panic!("{name} does not validate: {error}"));
    }
    let outcome = run(&wanted).expect("the census runs");
    assert_eq!(outcome.files.len(), files.len());
    assert!(outcome.files.iter().all(|file| {
        file.path
            .starts_with(wanted.out_dir.as_deref().expect("a folder"))
    }));
}

#[test]
fn bad_targets_and_bad_folders_are_refused_before_anything_runs() {
    let unknown = CensusArgs {
        targets: vec![MaterialArg::Named("Unobtainium".to_string())],
        ..brilliant_census("census-unknown.psdd")
    };
    assert_eq!(
        run(&unknown).expect_err("unknown material").code,
        EXIT_USAGE
    );
    let folder = CensusArgs {
        out_dir: Some(testing::temp_path("census-no-such-folder")),
        ..brilliant_census("census-folder.psdd")
    };
    assert_eq!(run(&folder).expect_err("not a folder").code, EXIT_IO);
}

#[test]
fn the_out_file_gets_the_report_and_the_screen_the_summary() {
    let wanted = CensusArgs {
        out: Some(PathBuf::from("census.csv")),
        ..brilliant_census("census-out.psdd")
    };
    let outcome = run(&wanted).expect("the census runs");
    assert!(
        outcome.stdout.starts_with("Census Summary"),
        "{}",
        outcome.stdout
    );
    assert_eq!(outcome.files.len(), 1);
    assert_eq!(outcome.files[0].path, PathBuf::from("census.csv"));
    assert!(outcome.files[0].text.starts_with("# census_version = 9\n"));
}

#[test]
fn the_fixtures_are_measured_and_the_timing_columns_are_opt_in() {
    let wanted = CensusArgs {
        builtins: CensusBuiltins {
            fixtures: true,
            ..CensusBuiltins::default()
        },
        output: CensusOutput {
            timings: true,
            ..CensusOutput::default()
        },
        ..blank()
    };
    let (header, rows) = csv_table(&run_text(&wanted));
    assert!(header.iter().any(|name| name == "t_projection_ms"));
    let keys: Vec<&str> = rows
        .iter()
        .map(|row| row[column(&header, "key")].as_str())
        .collect();
    assert!(keys.contains(&"concave_fixture"), "{keys:?}");
    assert!(keys.contains(&"brilliant_172"), "{keys:?}");
}

/// The diamond-to-sapphire brilliant with the pavilion moved by the whole change of the
/// critical angle (the census's switch; the Shift's own plan leaves this pavilion where it is,
/// 4 degrees over the floor): a ten-degree pavilion shift that deepens the stone past the
/// Retarget constant, which only the turn's travel can admit.
#[test]
fn the_diamond_to_sapphire_brilliant_is_measured_under_the_census_policy() {
    let path = testing::write_design("census-sapphire.psdd", &testing::template());
    let wanted = CensusArgs {
        files: vec![PathBuf::from(path)],
        targets: vec![MaterialArg::Named("Sapphire".to_string())],
        shift_part: Some(1.0),
        ..blank()
    };
    let (rows, _) = collected(&wanted);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.text("mode"), "shift");
    assert!(!row.text("census_status").is_empty(), "the row is measured");
    if row.text("status") == "valid" {
        assert_eq!(row.text("census_status"), "valid");
        let deepening = row.num("d_pavilion").map_or(0.0, f64::abs);
        assert!(
            deepening > PreservationPolicy::RETARGET.max_depth_change,
            "the pavilion moves by more than the constant: {deepening}"
        );
        assert!(
            row.num("travel_width").unwrap_or(0.0) > 0.0,
            "and the turn's travel is what admits it"
        );
    }
}

#[test]
fn a_five_decimal_schedule_captures_and_reports_its_quantisation() {
    let Some(text) = shah_asc() else {
        return;
    };
    let loaded = from_bytes("shah.asc", text.as_bytes()).expect("the schedule reads");
    assert_eq!(loaded.mast_decimals, Some(5));
    let subject = Subject {
        source: "file",
        key: "shah.asc".to_string(),
        title: loaded.name.clone(),
        design: Ok(loaded.design.clone()),
        mast_decimals: loaded.mast_decimals,
        loaded: Some(loaded),
    };
    let args = blank();
    let catalogue = Catalogue::default();
    let output = process(
        &subject,
        &Context {
            args: &args,
            catalogue: &catalogue,
        },
    );
    let row = &output.rows[0];
    assert_eq!(row.text("capture"), "ok");
    assert_eq!(row.text("gemcad_version"), "4.51");
    assert_eq!(row.num("mast_decimals"), Some(5.0));
    // The slack stays within the identification radius (300 millionths of the stone).
    let slack = row
        .num("max_slack_ppm")
        .expect("a captured network has a slack");
    assert!(slack <= 300.0, "{slack}");
    assert!(row.num("faces").is_some_and(|faces| faces >= 4.0));
    assert!(row.num("valence").is_some_and(|valence| valence >= 3.0));
    assert!(row.num("split_ratio").is_some_and(|ratio| ratio > 0.0));
}
