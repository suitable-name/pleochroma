use pleochroma_cut_core::rough_plan::{CutOrder, CutPlan, RoughLayout};

use super::*;

#[test]
fn each_reason_reads_as_its_own_sentence() {
    const NOTE: &str = "; 1 design could not be measured";
    let rows = [
        (
            LockedOnly::SlotsUsed,
            "The layout keeps the locked stones. They use every stone the limit allows; 1 design \
             could not be measured",
        ),
        (
            LockedOnly::DesignsUsed,
            "The layout keeps the locked stones. Their designs use every design the limit allows, \
             and none of them is a candidate; 1 design could not be measured",
        ),
        (
            LockedOnly::NoUsableDesign,
            "The layout keeps the locked stones: none of the 1,200 selected designs has a usable \
             design file; 1 design could not be measured",
        ),
        (
            LockedOnly::NothingElseFits,
            "The layout keeps the locked stones: no other stone fits beside them; 1 design could \
             not be measured",
        ),
        (
            LockedOnly::StoppedAtLimit,
            "The layout keeps the locked stones: the time limit came before another stone was \
             found; 1 design could not be measured",
        ),
    ];
    for (why, expected) in rows {
        assert_eq!(locked_only_text(why, 1200, NOTE), expected, "{why:?}");
    }
}

/// A layout without stones or slabs.
fn empty_layout() -> RoughLayout {
    RoughLayout {
        cut_order: CutOrder::Xyz,
        cut_plan: CutPlan { slabs: Vec::new() },
        stones: Vec::new(),
        total_carat: 0.0,
        total_volume_mm3: 0.0,
        yield_fraction: 0.0,
        exact_fit: false,
    }
}

/// One case of the summary line: the run, the note, the stop sentence and the line.
type SummaryRow = (JobRun, &'static str, Option<&'static str>, String);

fn summary_rows() -> [SummaryRow; 12] {
    const MEASURED: &str = "; 1 design could not be measured";
    const SECOND: &str = "A second search reserved design slots for the locked stones.";
    const OMITTED: &str = "Layouts exceeding the combined stone or design limit were omitted.";
    let found = |layouts: usize, designs: usize| JobRun {
        layouts: vec![empty_layout(); layouts],
        designs,
        ..JobRun::default()
    };
    let reduced = |run: JobRun| JobRun {
        reduced: true,
        ..run
    };
    let omitted = |run: JobRun| JobRun {
        layouts_omitted: true,
        ..run
    };
    let kept = |why: LockedOnly| JobRun {
        locked_only: Some(why),
        ..found(1, 0)
    };
    let none_fit = "No layout fits: the rough is too small for the minimum girdle width, or no \
                    measured design is small enough; 1 design could not be measured.";
    let three = "3 layouts from 5 designs -- 1.2 s";
    [
        (found(3, 5), "", None, three.to_owned()),
        (reduced(found(3, 5)), "", None, format!("{three}. {SECOND}")),
        (
            reduced(found(3, 5)),
            "",
            Some("Stopped."),
            format!("{three}. {SECOND} Stopped."),
        ),
        (omitted(found(3, 5)), "", None, format!("{three}. {OMITTED}")),
        (
            omitted(reduced(found(3, 5))),
            "",
            None,
            format!("{three}. {SECOND}"),
        ),
        (found(3, 5), "", Some("Stopped."), format!("{three}. Stopped.")),
        (found(0, 5), MEASURED, None, none_fit.to_owned()),
        (
            omitted(found(0, 5)),
            MEASURED,
            None,
            format!("{none_fit} {OMITTED}"),
        ),
        (
            found(0, 0),
            MEASURED,
            None,
            "None of the 5 selected designs has a usable design file; 1 design could not be \
             measured."
                .to_owned(),
        ),
        (
            kept(LockedOnly::SlotsUsed),
            "",
            None,
            "The layout keeps the locked stones. They use every stone the limit allows".to_owned(),
        ),
        (
            reduced(kept(LockedOnly::NothingElseFits)),
            MEASURED,
            None,
            format!(
                "The layout keeps the locked stones: no other stone fits beside them; 1 design \
                 could not be measured. {SECOND}"
            ),
        ),
        (
            kept(LockedOnly::StoppedAtLimit),
            "",
            Some("Stopped."),
            "The layout keeps the locked stones: the time limit came before another stone was \
             found. Stopped."
                .to_owned(),
        ),
    ]
}

#[test]
fn the_summary_of_a_search_is_whole_sentences() {
    for (row, (run, note, stop_note, expected)) in (1..).zip(summary_rows()) {
        let line = search_summary(&SearchFacts {
            run: &run,
            selected: 5,
            elapsed_secs: 1.2,
            note,
            stop_note,
        });
        assert_eq!(line, expected, "row {row}");
        assert!(!line.contains(".."), "row {row}: {line}");
    }
}

#[test]
fn one_selected_design_without_a_file_is_named_in_the_singular() {
    const MEASURED: &str = "; 1 design could not be measured";
    let run = JobRun::default();
    let line = |selected: usize, note: &str| {
        search_summary(&SearchFacts {
            run: &run,
            selected,
            elapsed_secs: 1.2,
            note,
            stop_note: None,
        })
    };
    let kept = |selected: usize, note: &str| {
        locked_only_text(LockedOnly::NoUsableDesign, selected, note)
    };
    assert_eq!(line(1, ""), "The selected design has no usable design file.");
    assert_eq!(
        line(1, MEASURED),
        "The selected design has no usable design file; 1 design could not be measured."
    );
    assert_eq!(
        line(2, ""),
        "None of the 2 selected designs has a usable design file."
    );
    assert_eq!(
        line(1200, ""),
        "None of the 1,200 selected designs has a usable design file."
    );
    assert_eq!(
        line(0, ""),
        "None of the 0 selected designs has a usable design file."
    );
    assert_eq!(
        kept(1, ""),
        "The layout keeps the locked stones: the selected design has no usable design file"
    );
    assert_eq!(
        kept(1, MEASURED),
        "The layout keeps the locked stones: the selected design has no usable design file; \
         1 design could not be measured"
    );
    assert_eq!(
        kept(2, ""),
        "The layout keeps the locked stones: none of the 2 selected designs has a usable design \
         file"
    );
}

#[test]
fn thousands_are_grouped_by_three() {
    assert_eq!(group_thousands(0), "0");
    assert_eq!(group_thousands(999), "999");
    assert_eq!(group_thousands(3299), "3,299");
    assert_eq!(group_thousands(1_234_567), "1,234,567");
}

#[test]
fn the_excluded_note_is_empty_for_none_and_counts_otherwise() {
    assert_eq!(excluded_note(0), "");
    assert_eq!(excluded_note(1), "; 1 design excluded from planning");
    assert_eq!(excluded_note(2), "; 2 designs excluded from planning");
    assert_eq!(
        excluded_note(1234),
        "; 1,234 designs excluded from planning"
    );
}

#[test]
fn the_unmeasured_note_is_empty_for_none_and_counts_otherwise() {
    assert_eq!(unmeasured_note(0), "");
    assert_eq!(unmeasured_note(1), "; 1 design could not be measured");
    assert_eq!(
        unmeasured_note(1234),
        "; 1,234 designs could not be measured"
    );
}

#[test]
fn the_concave_note_names_the_designs_skipped_for_unresolvable_tiers() {
    assert_eq!(concave_note(0), "");
    assert_eq!(
        concave_note(1),
        "; 1 design skipped: its concave tiers could not be resolved"
    );
    assert_eq!(
        concave_note(1200),
        "; 1,200 designs skipped: their concave tiers could not be resolved"
    );
}

#[test]
fn the_cache_note_names_the_designs_whose_measurement_could_not_be_kept() {
    assert_eq!(cache_note(0), "");
    assert_eq!(cache_note(1), "; cache could not be saved (1 design)");
    assert_eq!(cache_note(2), "; cache could not be saved (2 designs)");
    assert_eq!(
        cache_note(1500),
        "; cache could not be saved (1,500 designs)"
    );
}

#[test]
fn the_outline_note_names_the_designs_planned_as_boxes_only() {
    assert_eq!(outline_note(0), "");
    assert_eq!(
        outline_note(1),
        "; 1 design without an outline was only planned as a box"
    );
    assert_eq!(
        outline_note(12),
        "; 12 designs without an outline were only planned as boxes"
    );
}

#[test]
fn the_summary_names_the_layouts_the_designs_and_the_time() {
    assert_eq!(
        summary_text(10, 2431, 3.2, ""),
        "10 layouts from 2,431 designs -- 3.2 s"
    );
    assert_eq!(
        summary_text(3, 5, 2.5, ""),
        "3 layouts from 5 designs -- 2.5 s"
    );
    assert_eq!(
        summary_text(1, 5, 3.2, "; 1 design could not be measured"),
        "1 layout from 5 designs -- 3.2 s; 1 design could not be measured"
    );
    assert_eq!(
        summary_text(3, 1, 3.2, ""),
        "3 layouts from 1 design -- 3.2 s"
    );
    assert!(summary_text(0, 5, 3.2, "").starts_with("No layout fits"));
}

#[test]
fn the_planner_names_the_girdle_width_when_no_layout_fits() {
    assert_eq!(
        summary_text(0, 5, 3.2, ""),
        "No layout fits: the rough is too small for the minimum girdle width, or no measured \
         design is small enough."
    );
    assert_eq!(
        summary_text(0, 5, 3.2, "; 2 designs excluded from planning"),
        "No layout fits: the rough is too small for the minimum girdle width, or no measured \
         design is small enough; 2 designs excluded from planning."
    );
}

#[test]
fn the_excluded_clause_leads_the_notes_of_every_summary() {
    let note = format!("{}{}", excluded_note(2), unmeasured_note(1));
    assert_eq!(
        summary_text(3, 40, 3.2, &note),
        "3 layouts from 40 designs -- 3.2 s; 2 designs excluded from planning\
         ; 1 design could not be measured"
    );
    let none_fit = summary_text(0, 40, 3.2, &note);
    assert!(none_fit.starts_with("No layout fits"), "{none_fit}");
    assert!(
        none_fit.ends_with(
            "small enough; 2 designs excluded from planning; 1 design could not be measured."
        ),
        "{none_fit}"
    );
}

#[test]
fn the_plan_note_reads_the_skipped_design_counts_once_each() {
    let skipped = SkippedDesigns {
        excluded: 9,
        unmeasured: 0,
        concave: 1,
        no_outline: 2,
    };
    let scan = ScanNotes {
        incomplete: 1,
        save_failures: 1,
        ..ScanNotes::default()
    };
    let note = plan_note(0, &skipped, &scan);
    assert!(!note.contains("could not be measured"), "{note}");
    let with_unmeasured = SkippedDesigns {
        unmeasured: 1,
        ..skipped
    };
    let note = plan_note(0, &with_unmeasured, &scan);
    assert!(note.contains("; 1 design could not be measured"), "{note}");
    assert!(
        note.contains("; 1 design skipped: its concave tiers could not be resolved"),
        "{note}"
    );
    assert!(
        note.contains("; reconstruction did not finish for 1 design"),
        "{note}"
    );
    assert!(
        note.contains("; cache could not be saved (1 design)"),
        "{note}"
    );
    assert!(
        note.contains("; 2 designs without an outline were only planned as boxes"),
        "{note}"
    );
    assert!(!note.contains("excluded from planning"), "{note}");
}

/// The words of the note about files that do not solve, and its place among the others.
#[test]
fn the_plan_note_names_a_design_file_that_does_not_solve() {
    assert_eq!(unresolved_note(0), "");
    assert_eq!(
        unresolved_note(1),
        "; 1 design skipped: its design file could not be solved"
    );
    assert_eq!(
        unresolved_note(1200),
        "; 1,200 designs skipped: their design files could not be solved"
    );
    let skipped = SkippedDesigns {
        excluded: 9,
        unmeasured: 1,
        concave: 1,
        no_outline: 1,
    };
    let scan = ScanNotes {
        unresolved: 2,
        incomplete: 1,
        save_failures: 1,
    };
    assert_eq!(
        plan_note(2, &skipped, &scan),
        "; 2 designs excluded from planning; 1 design could not be measured; 1 design skipped: \
         its concave tiers could not be resolved; 2 designs skipped: their design files could not \
         be solved; reconstruction did not finish for 1 design; cache could not be saved \
         (1 design); 1 design without an outline was only planned as a box"
    );
    assert_eq!(
        plan_note(0, &SkippedDesigns::default(), &ScanNotes::default()),
        ""
    );
}

/// The weight check for a model of `model_ct` against a 10 ct rough (SG 2, so the
/// volume is `model_ct * 100` mm³).
fn check(model_ct: f64) -> (String, i32) {
    format_weight_check(model_ct * 100.0, 2.0, Some(10.0))
}

#[test]
fn no_weighed_carat_means_no_check() {
    assert_eq!(format_weight_check(1000.0, 2.0, None), (String::new(), 0));
    assert_eq!(
        format_weight_check(1000.0, 2.0, Some(0.0)),
        (String::new(), 0)
    );
}

#[test]
fn exactly_five_percent_still_matches_and_just_over_is_close() {
    assert_eq!(
        check(10.5),
        ("matches weighed 10.00 ct (+5.0 %)".to_string(), 1)
    );
    assert_eq!(
        check(9.5),
        ("matches weighed 10.00 ct (-5.0 %)".to_string(), 1)
    );
    assert_eq!(
        check(10.0),
        ("matches weighed 10.00 ct (+0.0 %)".to_string(), 1)
    );
    assert_eq!(check(10.51), ("close to weighed (+5.1 %)".to_string(), 2));
    assert_eq!(check(9.49), ("close to weighed (-5.1 %)".to_string(), 2));
}

#[test]
fn exactly_fifteen_percent_is_still_close_and_just_over_needs_a_check() {
    assert_eq!(check(11.5), ("close to weighed (+15.0 %)".to_string(), 2));
    assert_eq!(check(8.5), ("close to weighed (-15.0 %)".to_string(), 2));
    assert_eq!(
        check(11.51),
        ("check the model: 15 % heavier than weighed".to_string(), 3)
    );
    assert_eq!(
        check(13.1),
        ("check the model: 31 % heavier than weighed".to_string(), 3)
    );
    assert_eq!(
        check(6.0),
        ("check the model: 40 % lighter than weighed".to_string(), 3)
    );
}

#[test]
fn the_readout_names_volume_weight_material_and_gravity() {
    // 1284 * 2.65 / 200 = 17.013.
    assert_eq!(
        format_model_readout(1284.0, 2.65, "Quartz"),
        "Model 1,284 mm³ · 17.01 ct (Quartz, SG 2.65)"
    );
    // The documented example: 256.6 * 2.65 / 200 = 3.39995, shown as 3.40 ct.
    assert_eq!(
        format_model_readout(256.6, 2.65, "Quartz"),
        "Model 257 mm³ · 3.40 ct (Quartz, SG 2.65)"
    );
}

#[test]
fn a_model_without_a_material_has_no_weight_to_check() {
    assert_eq!(
        format_weight_check(1000.0, 0.0, Some(5.0)),
        (String::new(), 0)
    );
    assert_eq!(
        format_weight_check(1000.0, -2.65, Some(5.0)),
        (String::new(), 0)
    );
}

/// The weight check of a model of `model_ct` against a rough weighing `weighed_ct`
/// (SG 2, so the volume is `model_ct * 100` mm³).
fn check_against(model_ct: f64, weighed_ct: f64) -> (String, i32) {
    format_weight_check(model_ct * 100.0, 2.0, Some(weighed_ct))
}

#[test]
fn a_decimal_five_percent_matches_whatever_the_binary_division_says() {
    // model = weighed * 1.05 (and * 0.95), written out in decimals.
    for (weighed, over, under) in [
        (0.7, 0.735, 0.665),
        (3.0, 3.15, 2.85),
        (9.54, 10.017, 9.063),
    ] {
        let (text, level) = check_against(over, weighed);
        assert_eq!((level, text.ends_with("(+5.0 %)")), (1, true), "{text}");
        let (text, level) = check_against(under, weighed);
        assert_eq!((level, text.ends_with("(-5.0 %)")), (1, true), "{text}");
    }
    // 0.7 * 1.0514 is 5.14 % over: shown as 5.1 %, so it is close, not a match.
    assert_eq!(
        check_against(0.7 * 1.0514, 0.7),
        ("close to weighed (+5.1 %)".to_string(), 2)
    );
}

#[test]
fn a_decimal_fifteen_percent_is_still_close() {
    // 0.7 * 1.15 = 0.805 and 0.7 * 0.85 = 0.595.
    assert_eq!(
        check_against(0.805, 0.7),
        ("close to weighed (+15.0 %)".to_string(), 2)
    );
    assert_eq!(
        check_against(0.595, 0.7),
        ("close to weighed (-15.0 %)".to_string(), 2)
    );
}

#[test]
fn the_weight_check_uses_the_weighed_text_and_names_a_bad_field() {
    assert_eq!(
        weight_check_lines("", "close".to_string(), 2),
        ("close".to_string(), 2)
    );
    assert_eq!(
        weight_check_lines("8,9", "matches".to_string(), 1),
        ("matches".to_string(), 1)
    );
    for typed in ["abc", "0", "-1", "inf"] {
        let (text, level) = weight_check_lines(typed, "matches".to_string(), 1);
        assert_eq!(level, 3, "{typed}");
        assert!(text.contains("Weighed carat"), "{typed}: {text}");
    }
}

#[test]
fn the_removed_line_names_volume_and_carats() {
    // 84 * 2.6 / 200 = 1.092 ct.
    assert_eq!(removed_text(84.0, 2.6), "removes 84 mm³ (1.09 ct)");
}
