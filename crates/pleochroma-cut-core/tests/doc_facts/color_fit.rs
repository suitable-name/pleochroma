//! Source-text facts of the points `R2 S_FIT`, `R2 M2_FIT (11-25)` and `R2 M2_SNAP (11-25)` that the
//! follow-up round saw in passing.

const REFINE: &str = include_str!("../../src/rough_plan/colour_fit/zones/refine.rs");
const FITTER: &str = include_str!("../../src/rough_plan/colour_fit/solve/fitter.rs");
const OUTER: &str = include_str!("../../src/rough_plan/colour_fit/solve/outer.rs");
const SOLVE_MOD: &str = include_str!("../../src/rough_plan/colour_fit/solve/mod.rs");
const FIT_MOD: &str = include_str!("../../src/rough_plan/colour_fit/mod.rs");
const CUT_MEETS: &str = include_str!("../../src/design/cut_meets.rs");
const TIMING_WALKS: &str = include_str!("../../src/design/cut_meets/timing_walks.rs");

/// The text of the free function `name`: from its `fn` line to the closing brace in column 0.
fn function_text(text: &str, name: &str) -> String {
    let marker = format!("fn {name}(");
    let lines: Vec<&str> = text.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.contains(&marker))
        .unwrap_or_else(|| panic!("no function {name}"));
    let end = lines[start..]
        .iter()
        .position(|line| *line == "}")
        .unwrap_or_else(|| panic!("{name} has no closing brace"));
    lines[start..=start + end].join("\n")
}

/// The closure type of `refine_with` is spelled out once, in the alias
/// `EvaluateFn<'a>` (which keeps the `'a` bound: an alias to a bare `dyn FnMut` would default to
/// `'static`), and `Run.evaluate` and the `refine_with` parameter both use the alias.
#[test]
fn the_refine_closure_type_is_spelled_out_once_with_its_lifetime() {
    let spelled = REFINE.matches("dyn FnMut(&ZonedAbsorption").count();
    assert_eq!(
        spelled, 1,
        "the evaluation closure type is spelled out {spelled} times"
    );
    assert!(
        REFINE.contains("type EvaluateFn<'a> =")
            && REFINE.contains("Result<Evaluation, RefineError> + 'a;"),
        "the alias lost its lifetime bound"
    );
    assert!(REFINE.contains("evaluate: &'a mut EvaluateFn<'a>,"));
    assert!(REFINE.contains("evaluate: &mut EvaluateFn<'_>,"));
}

/// `fit_records_with` has at most 7 parameters, the limit of
/// `too_many_arguments`, and the crate has no `allow` of that lint.
#[test]
fn fit_records_with_stays_within_the_argument_limit() {
    let text = function_text(FITTER, "fit_records_with");
    let signature = text
        .split(") ->")
        .next()
        .expect("the signature has a return type");
    let parameters = signature
        .lines()
        .skip(1)
        .filter(|line| line.trim_end().ends_with(','))
        .count();
    assert_eq!(parameters, 7, "{signature}");
    assert!(parameters <= 7);
    for source in [FITTER, OUTER, REFINE] {
        assert!(!source.contains("too_many_arguments"));
    }
}

/// `fit_colour` in `outer.rs` has at most 100 code lines (without
/// blank lines and comments).
#[test]
fn fit_colour_is_within_one_hundred_code_lines() {
    let text = function_text(OUTER, "fit_colour");
    let code = text
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            !trimmed.is_empty() && !trimmed.starts_with("//")
        })
        .count();
    assert!(code <= 100, "the fit function has {code} code lines");
}

/// The modules of the fit carry no lint attribute (`allow`, `expect`,
/// also not crate-wide) and no `too_many_lines` waiver.
#[test]
fn the_fit_modules_carry_no_lint_attribute() {
    let allow = format!("#[{}(", "allow");
    let inner = format!("#![{}(", "allow");
    let expect = format!("#[{}(", "expect");
    let inner_expect = format!("#![{}(", "expect");
    for (name, text) in [
        ("mod.rs", FIT_MOD),
        ("solve/mod.rs", SOLVE_MOD),
        ("solve/outer.rs", OUTER),
        ("solve/fitter.rs", FITTER),
    ] {
        for needle in [&allow, &inner, &expect, &inner_expect] {
            assert!(!text.contains(needle.as_str()), "{name} carries {needle}");
        }
        assert!(
            !text.contains("too_many_lines"),
            "{name} waives too_many_lines"
        );
    }
}

/// The doc of `snap_depths_to_meets` says that a move is refused (the
/// tier stays floating, the design and working masts unchanged) when the solve after it fails.
#[test]
fn snap_depths_to_meets_documents_the_refused_move() {
    let doc: String = CUT_MEETS
        .lines()
        .map(|line| line.trim().trim_start_matches("///").trim())
        .collect::<Vec<_>>()
        .join(" ");
    let sentence = "A move is refused when the design cannot be solved again with it (or the \
                    solve does not align): the tier then stays floating \
                    ([`SnapReport::still_floating`]), and the design and the working masts are \
                    unchanged.";
    assert!(
        doc.contains(sentence),
        "the doc of snap_depths_to_meets lost the refusal rule"
    );
}

/// `run_sheet` of `timing_walks.rs` is in the layout rustfmt gives it:
/// the `black_box(` argument on its own lines, the method chain indented one step.
#[test]
fn run_sheet_is_in_rustfmt_layout() {
    let text = function_text(TIMING_WALKS, "run_sheet");
    let expected = "fn run_sheet(case: &Case) {\n    let _ = black_box(\n        case.design\n            \
                    .try_cutting_sheet(&case.solved)\n            \
                    .expect(\"the solve has one entry per tier\"),\n    );\n}";
    assert_eq!(text, expected);
}
