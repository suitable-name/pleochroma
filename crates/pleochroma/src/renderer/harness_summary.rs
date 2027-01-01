//! The pure parts of the GPU equivalence harness's run summary
//! (`examples/gpu_equivalence_harness/summary.rs`): its command line, the verdict of one check
//! and the JSON literals the summary is written with.
//!
//! The recorder itself stays in the example, since it is built on the GPU check result types.
//! These parts need no GPU, so the normal `cargo test` runs their tests.

use std::path::PathBuf;

/// Usage text printed after a command-line error.
pub const USAGE: &str = "usage: gpu_equivalence_harness [--transport-regressions] [--json <path> --date <YYYY-MM-DD>]\n  \
     --transport-regressions   run only the focused transport regression checks\n  \
     --json <path>   write a machine-readable run summary to <path>\n  \
     --date <date>   run date recorded in that summary (required with --json; the harness \
     never reads the clock)";

/// Parsed command line.
#[derive(Debug, Default)]
pub struct CliOptions {
    /// Where to write the JSON summary, if requested.
    pub json_path: Option<PathBuf>,
    /// The run date recorded in the summary (`YYYY-MM-DD`); present exactly when
    /// `json_path` is.
    pub date: Option<String>,
    /// Run the focused transport regression suite rather than the full harness.
    pub transport_regressions: bool,
}

/// Parses the harness's command line (without the program name).
///
/// `--json <path>` and `--date <YYYY-MM-DD>` must be given together or not at all, so a
/// committed summary always carries the date of the run it records.
///
/// # Errors
///
/// Returns a one-line message for an unknown argument, a missing value, a malformed date,
/// or an unpaired `--json` / `--date`.
pub fn parse_cli(args: impl IntoIterator<Item = String>) -> Result<CliOptions, String> {
    let mut options = CliOptions::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--transport-regressions" => options.transport_regressions = true,
            "--json" => {
                let path = args.next().ok_or("--json needs a path")?;
                options.json_path = Some(PathBuf::from(path));
            }
            "--date" => {
                let date = args.next().ok_or("--date needs a YYYY-MM-DD value")?;
                if !is_iso_date(&date) {
                    return Err(format!("--date must look like YYYY-MM-DD, got `{date}`"));
                }
                options.date = Some(date);
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    if options.json_path.is_some() && options.date.is_none() {
        return Err("--json needs --date <YYYY-MM-DD>".to_owned());
    }
    if options.json_path.is_none() && options.date.is_some() {
        return Err("--date only applies together with --json".to_owned());
    }
    Ok(options)
}

/// Whether `text` has the shape `YYYY-MM-DD` (digits and two dashes; not a calendar check).
fn is_iso_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| {
            if index == 4 || index == 7 {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
}

/// Whether a check that compared `comparisons` values and `passed` its own gate counts as passed:
/// a check that compared nothing proves nothing.
#[must_use]
pub const fn check_verdict(comparisons: usize, passed: bool) -> bool {
    passed && comparisons > 0
}

/// The tuple of one ULP comparison as the harness records it.
#[derive(Clone, Copy, Debug)]
pub struct UlpTuple {
    /// How many values were compared.
    pub comparisons: u64,
    /// Maximum genuine ULP distance (exempted comparisons excluded).
    pub max_genuine_ulp: u64,
    /// Maximum ULP distance over every comparison, exempted or not.
    pub max_raw_ulp: u64,
    /// How many comparisons the absolute floor exempted.
    pub exempted: u64,
    /// The check's ULP budget, when it reports one.
    pub budget: Option<u64>,
    /// Whether the check passed.
    pub passed: bool,
}

/// Checks that a ULP tuple can come from one accumulator.
///
/// Something was compared, the raw maximum is at least the genuine one, no exemption means the
/// two maxima are equal, no more values are exempted than were compared, and a passed check
/// stays within its budget.
///
/// # Errors
///
/// A one-line text naming the violated invariant.
pub fn ulp_tuple_invariant(tuple: &UlpTuple) -> Result<(), String> {
    if tuple.comparisons == 0 {
        return Err("an empty population (no comparisons)".to_owned());
    }
    if tuple.max_raw_ulp < tuple.max_genuine_ulp {
        return Err(format!(
            "max raw ULP {} is below max genuine ULP {}",
            tuple.max_raw_ulp, tuple.max_genuine_ulp
        ));
    }
    if tuple.exempted == 0 && tuple.max_raw_ulp != tuple.max_genuine_ulp {
        return Err(format!(
            "no comparison was exempted but max raw ULP {} differs from max genuine ULP {}",
            tuple.max_raw_ulp, tuple.max_genuine_ulp
        ));
    }
    if tuple.exempted > tuple.comparisons {
        return Err(format!(
            "{} exempted comparisons of {}",
            tuple.exempted, tuple.comparisons
        ));
    }
    let over_budget = tuple
        .budget
        .is_some_and(|budget| tuple.max_genuine_ulp > budget);
    if tuple.passed && over_budget {
        return Err(format!(
            "passed with max genuine ULP {} over the budget {:?}",
            tuple.max_genuine_ulp, tuple.budget
        ));
    }
    Ok(())
}

/// One named check as the rows of the summary carry it: its name, how many values it compared and
/// whether it passed.
pub type CheckRow = (String, usize, bool);

/// The rows of the specialisation check from its cases `(material, pixels compared, passed)`.
///
/// The first row, "specialisation cases ran", says only that cases ran: its pass
/// flag is `true`, so a check that compared nothing fails through [`check_verdict`], and a failing
/// case fails exactly one row, its own, not this one as well.
#[must_use]
pub fn specialisation_rows(cases: &[CheckRow]) -> Vec<CheckRow> {
    let mut rows = vec![("specialisation cases ran".to_owned(), cases.len(), true)];
    rows.extend(cases.iter().map(|(material, pixels, passed)| {
        (
            format!("specialisation self-determinism: {material}"),
            *pixels,
            *passed,
        )
    }));
    rows
}

/// The `checks` array of the summary: one object per row, in order, as the text that follows
/// `"checks": `. An empty list is an empty array.
#[must_use]
pub fn checks_array_json(rows: &[(String, u64, bool)]) -> String {
    let objects: Vec<String> = rows
        .iter()
        .map(|(name, comparisons, passed)| {
            format!(
                "    {{ \"name\": {}, \"comparisons\": {comparisons}, \"passed\": {passed} }}",
                json_string(name)
            )
        })
        .collect();
    format!("[\n{}\n  ]", objects.join(",\n"))
}

/// The `shader_unit_digests` array of the summary from `(unit, digest)` pairs.
#[must_use]
pub fn unit_digests_array_json<'a>(units: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let objects: Vec<String> = units
        .into_iter()
        .map(|(unit, digest)| {
            format!(
                "{{ \"unit\": {}, \"digest\": {} }}",
                json_string(unit),
                json_string(digest)
            )
        })
        .collect();
    format!("[{}]", objects.join(", "))
}

/// `text` as a JSON string literal. Control characters become spaces: none occurs in the
/// labels this harness produces, and dropping them keeps the output valid.
#[must_use]
pub fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `value` as a JSON number, or `null` when it is NaN or infinite.
#[must_use]
pub fn json_number(value: f64) -> String {
    if value.is_finite() {
        value.to_string()
    } else {
        "null".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
    }

    /// `--json` and `--date` are given together or not at all, and the date has the
    /// shape `YYYY-MM-DD`.
    #[test]
    fn json_and_date_must_be_paired_and_the_date_well_formed() {
        let options = parse_cli(args(&["--json", "run.json", "--date", "2026-12-11"]))
            .expect("a paired --json and --date parse");
        assert_eq!(options.json_path, Some(PathBuf::from("run.json")));
        assert_eq!(options.date.as_deref(), Some("2026-12-11"));
        assert!(!options.transport_regressions);
        assert!(parse_cli(args(&[])).is_ok());
        for bad in [
            &["--json", "run.json"][..],
            &["--date", "2026-12-11"],
            &["--json"],
            &["--date"],
            &["--json", "run.json", "--date", "2026-1-11"],
            &["--json", "run.json", "--date", "2026/12/11"],
            &["--json", "run.json", "--date", "20261211xx"],
            &["--nonsense"],
        ] {
            assert!(parse_cli(args(bad)).is_err(), "{bad:?} must be refused");
        }
    }

    /// The focused suite flag stands alone and does not break the pairing.
    #[test]
    fn the_focused_transport_flag_is_explicit() {
        assert!(
            parse_cli(args(&["--transport-regressions"]))
                .expect("the flag alone parses")
                .transport_regressions
        );
        assert!(
            parse_cli(args(&["--transport-regressions", "--json", "run.json"])).is_err(),
            "--json still needs --date"
        );
    }

    /// A check that compared nothing fails, whatever its own gate says.
    #[test]
    fn a_check_with_zero_comparisons_fails() {
        assert!(check_verdict(1, true));
        assert!(!check_verdict(0, true));
        assert!(!check_verdict(5, false));
    }

    /// Quotes, backslashes and control characters cannot break a JSON string, and
    /// a non-finite number is written as `null`.
    #[test]
    fn json_literals_are_escaped_and_non_finite_numbers_are_null() {
        assert_eq!(json_string("a\"b\\c\nd"), "\"a\\\"b\\\\c d\"");
        assert_eq!(json_number(1.5), "1.5");
        assert_eq!(json_number(f64::NAN), "null");
        assert_eq!(json_number(f64::INFINITY), "null");
    }

    /// The `checks` array has one object per row, with the name, the count and the
    /// verdict of that row, and no committed file is needed to know it.
    #[test]
    fn the_checks_array_has_one_object_per_row() {
        let rows = vec![
            ("layout echo".to_owned(), 3_u64, true),
            ("say \"hi\"".to_owned(), 0, false),
        ];
        let text = checks_array_json(&rows);
        assert!(text.starts_with("[\n") && text.ends_with("\n  ]"), "{text}");
        let objects: Vec<&str> = text.lines().filter(|l| l.contains("\"name\"")).collect();
        assert_eq!(objects.len(), rows.len());
        assert!(objects[0].contains("\"name\": \"layout echo\""));
        assert!(objects[0].contains("\"comparisons\": 3, \"passed\": true"));
        assert!(objects[1].contains("\"name\": \"say \\\"hi\\\"\""));
        assert!(objects[1].contains("\"comparisons\": 0, \"passed\": false"));
        assert_eq!(text.matches('{').count(), text.matches('}').count());
        assert_eq!(checks_array_json(&[]), "[\n\n  ]");
    }

    /// A failing case fails its own row only; "cases ran" fails only when no case ran.
    #[test]
    fn a_failing_specialisation_case_is_recorded_once() {
        let cases = vec![
            ("Diamond".to_owned(), 100, true),
            ("Zircon".to_owned(), 100, false),
        ];
        let verdicts: Vec<(String, bool)> = specialisation_rows(&cases)
            .into_iter()
            .map(|(name, count, passed)| (name, check_verdict(count, passed)))
            .collect();
        assert_eq!(
            verdicts,
            [
                ("specialisation cases ran".to_owned(), true),
                ("specialisation self-determinism: Diamond".to_owned(), true),
                ("specialisation self-determinism: Zircon".to_owned(), false),
            ]
        );
        let none = specialisation_rows(&[]);
        assert!(
            !check_verdict(none[0].1, none[0].2),
            "no case ran, the check fails"
        );
    }

    fn tuple(genuine: u64, raw: u64, exempted: u64) -> UlpTuple {
        UlpTuple {
            comparisons: 10,
            max_genuine_ulp: genuine,
            max_raw_ulp: raw,
            exempted,
            budget: Some(64),
            passed: true,
        }
    }

    /// A pair 29 ULP apart with no exemption gives both maxima 29, an
    /// exempted pair keeps the larger raw maximum, and an impossible tuple or an empty population
    /// is refused.
    #[test]
    fn an_impossible_ulp_tuple_is_refused() {
        assert!(ulp_tuple_invariant(&tuple(29, 29, 0)).is_ok());
        assert!(ulp_tuple_invariant(&tuple(29, 5000, 1)).is_ok());
        assert!(
            ulp_tuple_invariant(&tuple(29, 5000, 0)).is_err(),
            "no exemption, maxima differ"
        );
        assert!(
            ulp_tuple_invariant(&tuple(30, 29, 1)).is_err(),
            "raw below genuine"
        );
        assert!(
            ulp_tuple_invariant(&tuple(29, 29, 11)).is_err(),
            "more exempted than compared"
        );
        assert!(
            ulp_tuple_invariant(&tuple(65, 65, 0)).is_err(),
            "passed over its budget"
        );
        let failed = UlpTuple {
            passed: false,
            ..tuple(65, 65, 0)
        };
        assert!(
            ulp_tuple_invariant(&failed).is_ok(),
            "a failed check may exceed its budget"
        );
        let empty = UlpTuple {
            comparisons: 0,
            ..tuple(0, 0, 0)
        };
        assert!(ulp_tuple_invariant(&empty).is_err());
    }

    /// The usage text names every flag the parser accepts.
    #[test]
    fn the_usage_names_every_flag() {
        for flag in ["--transport-regressions", "--json", "--date"] {
            assert!(USAGE.contains(flag), "the usage lacks {flag}");
        }
    }
}
