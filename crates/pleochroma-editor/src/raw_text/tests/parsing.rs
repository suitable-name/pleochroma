//! Tests of generating and parsing the raw text: line numbers, problems and normalizing.

use super::*;

/// The parser and editor both identify the symmetry line when the order exceeds the bound.
#[test]
fn a_symmetry_order_above_the_bound_is_reported_with_its_line() {
    let error = AscParseError::SymmetryOrderTooLarge {
        line: 3,
        order: 4_000_000_000,
    };
    assert_eq!(error.line(), Some(3));

    let text = "GemCad 5.0\ng 96 0.0\ny 4000000000 n\nI 1.54\nH Test\na -41.000000 0.5 92 n P1\n";
    let problem = parse_text(text).expect_err("an order above the bound is refused");
    assert_eq!(problem.line, Some(3), "{problem}");
}

/// The parser and editor both identify the line with the oversized angle.
#[test]
fn a_number_beyond_the_magnitude_bound_is_reported_with_its_line() {
    let error = AscParseError::ValueTooLarge {
        line: 6,
        field: "angle",
        token: "1e300".to_owned(),
        value: 1e300,
    };
    assert_eq!(error.line(), Some(6));

    let text = "GemCad 5.0\ng 96 0.0\ny 4 y\nI 1.54\nH Test\na 1e300 0.5 92 n P1\n";
    let problem = parse_text(text).expect_err("a number beyond 1e6 is refused");
    assert_eq!(problem.line, Some(6), "{problem}");
    assert!(problem.to_string().contains("1e6"), "{problem}");
}

#[test]
fn generated_text_is_what_export_writes_without_cheater_offsets() {
    let design = fixture();
    let text = text_of(&design);
    assert!(text.starts_with("GemCad 5.0\n"), "{text}");
    assert!(!text.contains('\r'), "line feeds only");
    let solved = design.solve().expect("pinned tiers");
    let mut export = design
        .try_to_asc_schedule_for_export_with(&solved, &[])
        .expect("export schedule");
    export.line_ending = AscLineEnding::Lf;
    assert_eq!(text, to_asc_string(&export).expect("the export writes"));
    let parsed = parse_text(&text).expect("the generated text parses");
    assert_eq!(parsed.schedule.tiers.len(), 5);
    assert_eq!(parsed.tier_lines, vec![6, 7, 8, 9, 10]);
    assert_eq!(parsed.schedule.footnotes, vec!["Hand cut only".to_owned()]);
    assert_eq!(parsed.schedule.headers, vec!["Test stone".to_owned()]);
    assert!(
        text.contains("a 41 0.67 12 n C2 36 60 84 G Cut to TCP\n"),
        "{text}"
    );
}

#[test]
fn generating_with_the_wrong_number_of_masts_says_so() {
    let design = fixture();
    assert!(generate_text(&design, &[], &[]).is_err());
}

#[test]
fn tier_lines_skip_comments_blank_lines_and_wrapped_lines() {
    let text = "GemCad 5.0\ng 96 0\ny 4 y\nI 1.54\n\n; a note\na 34.5 0.59 0 24\n 48 72 n C1\na -41 0.67 0 24 48 72 n P1\n";
    let parsed = parse_text(text).expect("parses");
    assert_eq!(parsed.tier_lines, vec![7, 9]);
    assert_eq!(
        parsed.schedule.tiers[0].indices,
        vec![0.0, 24.0, 48.0, 72.0]
    );
}

// The last token on line 6 asks for a name, so the first token on line 7 supplies it.
// P1 starts on line 8 and its indices continue after a comment.
const DANGLING_NAME: &str = "\u{feff}GemCad 5.0\n\
        g 96 0\n\
        y 4 y\n\
        I 1.54\n\
        H Test stone\n\
        a 0 0.32 n\n\
        a 34.5 0.59 0 24 48 72 n C1\n\
        a -41 0.67 0 n P1 24\n\
        ; remaining indices\n\
        48 72\n";

#[test]
fn a_dangling_name_consumes_the_next_a_line_without_starting_a_tier() {
    let parsed = parse_text(DANGLING_NAME).expect("a name can wrap onto the next line");
    assert_eq!(parsed.schedule.tiers.len(), 2);
    let table = &parsed.schedule.tiers[0];
    assert_eq!(table.name(), "a/C1");
    assert_eq!(table.angle_deg, 0.0);
    assert_eq!(table.mast, 0.32);
    assert_eq!(table.indices, [34.5, 0.59, 0.0, 24.0, 48.0, 72.0]);
    let pavilion = &parsed.schedule.tiers[1];
    assert_eq!(pavilion.name(), "P1");
    assert_eq!(pavilion.angle_deg, -41.0);
    assert_eq!(pavilion.indices, [0.0, 24.0, 48.0, 72.0]);
    assert_eq!(parsed.tier_lines, [6, 8]);
}

#[test]
fn an_angle_error_after_a_dangling_name_cites_the_start_of_p1() {
    let design = fixture();
    let base = text_of(&design);
    let plan = plan_apply(&design, &base, DANGLING_NAME, &[]).expect("both tiers are valid");
    assert_eq!(names(&plan.state), ["a/C1", "P1"]);

    let edited = DANGLING_NAME.replace("a -41", "a 95");
    let problem = plan_apply(&design, &base, &edited, &[]).expect_err("95 degrees is out of range");
    assert!(problem.message.contains("angle 95"), "{problem}");
    assert_eq!(problem.line, Some(8), "{problem}");
}

#[test]
fn crlf_bom_and_tabs_keep_the_tier_lines() {
    let text = "\u{feff}GemCad 5.0\r\n\
        g\t96\t0.0\r\n\
        y\t4\ty\r\n\
        I\t1.54\r\n\
        H\tTest stone\r\n\
        a\t0\t0.32\tn\tTable\r\n\
        a\t34.5\t0.59\t0\t24\t48\t72\tn\tC1\r\n\
        a\t41\t0.67\t12\t36\t60\t84\tn\tC2\tG Cut to TCP\r\n\
        a\t-41\t0.67\t0\t24\t48\t72\tn\tP1\r\n\
        a\t-0\t-0.88\tn\tCulet\r\n\
        F\tHand cut only\r\n";
    let parsed = parse_text(text).expect("BOM, CRLF and tabs parse");
    assert_eq!(parsed.tier_lines, vec![6, 7, 8, 9, 10]);
    assert_eq!(
        normalize_text(text).expect("normalizes"),
        normalize_text(FIXTURE).expect("normalizes"),
        "the same schedule as the plain text"
    );
    let bad = text.replace("34.5", "x");
    let problem = parse_text(&bad).expect_err("x is not an angle");
    assert_eq!(problem.line, Some(7));
    assert!(problem.to_string().starts_with("Line 7: "), "{problem}");
}

#[test]
fn a_bad_number_names_its_line_and_the_parsers_words() {
    let text = text_of(&fixture()).replace("a 34.5 0.59", "a x 0.59");
    let problem = parse_text(&text).expect_err("x is not an angle");
    assert_eq!(problem.line, Some(7));
    assert!(problem.message.contains("not numeric"), "{problem}");
    assert!(problem.message.ends_with('.'), "{problem}");
    assert_eq!(problem.message, "Angle \"x\" is not numeric.");
    assert_eq!(problem.to_string(), "Line 7: Angle \"x\" is not numeric.");
    assert!(problem.to_string().starts_with("Line 7: "), "{problem}");
}

#[test]
fn a_missing_header_line_is_a_problem_without_a_line() {
    let text = text_of(&fixture()).replace("g 96 0\n", "");
    let problem = parse_text(&text).expect_err("no gear line");
    assert_eq!(problem.line, None);
    assert!(problem.message.contains("gear"), "{problem}");
    assert_eq!(problem.to_string(), problem.message);
    let empty = parse_text("  \n").expect_err("empty");
    assert_eq!(empty.line, None);
    assert_eq!(empty.message, "The text is empty.");
    assert_eq!(
        problem.message,
        "There is no gear line. Add one such as: g 96 0.0"
    );

    for (input, message) in [
        (
            "GemCad 5.0\ng 96 0\nI 1.54\na 41 1\n",
            "There is no symmetry line. Add one such as: y 8 y",
        ),
        (
            "GemCad 5.0\ng 96 0\ny 4 y\na 41 1\n",
            "There is no refractive index line. Add one such as: I 1.54",
        ),
        (
            "GemCad 5.0\ng 96 0\ny 4 y\nI 1.54\n",
            "There are no facet tiers. Every tier is a line that starts with a.",
        ),
    ] {
        let missing = parse_text(input).expect_err("incomplete schedule");
        assert_eq!(missing.line, None);
        assert_eq!(missing.message, message);
        assert_eq!(missing.to_string(), message);
    }
}

#[test]
fn normalizing_rewrites_line_endings_and_layout() {
    let crlf = "GemCad 5.0\r\ng 96 0.0\r\ny 4 y\r\nI 1.54\r\na 0 0.32 n Table\r\n";
    let text = normalize_text(crlf).expect("normalizes");
    assert!(!text.contains('\r'));
    assert!(text.contains("g 96 0\n"), "{text}");
    assert!(normalize_text("not an asc file").is_err());
}

#[test]
fn a_text_problem_prints_its_line() {
    let problem = TextProblem::at(Some(3), "Something is wrong.");
    assert_eq!(problem.to_string(), "Line 3: Something is wrong.");
    assert_eq!(
        TextProblem::general("Nothing here.").to_string(),
        "Nothing here."
    );
}
