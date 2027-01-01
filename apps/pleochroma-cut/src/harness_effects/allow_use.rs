//! Whether each entry of the coverage gate's allow list excused something.
//!
//! The "Coverage" section of the finished report lists every item an entry excused, so an entry
//! that is missing there is not needed. A filtered run covers less, so it needs more entries and
//! can never find one unneeded that a full run needs.

use serde_json::Value;

/// The title of the report section the gate writes.
const SECTION: &str = "Coverage";

/// The keys of `allow` that excused no item in the "Coverage" section `section` of a report.
///
/// A key the section lists as stale is left out, for the gate has reported it.
#[must_use]
pub fn entries_without_use<'a>(allow: &[(&'a str, &str)], section: &str) -> Vec<&'a str> {
    let excused: Vec<&str> = section.lines().filter_map(item_head).collect();
    allow
        .iter()
        .map(|&(key, _)| key)
        .filter(|key| !is_stale(section, key))
        .filter(|key| !excused.iter().any(|head| excuses(key, head)))
        .collect()
}

/// The part of a line of the section that names an excused item, without its reason: a reason may
/// name another key.
fn item_head(line: &str) -> Option<&str> {
    let end = if line.starts_with("- callback ") {
        "): "
    } else if line.starts_with("- element ") {
        "] : "
    } else {
        return None;
    };
    line.find(end).map(|at| &line[..at + end.len()])
}

/// Whether the entry `key` is the one that excused the item of `head`.
fn excuses(key: &str, head: &str) -> bool {
    let callback = head.strip_prefix("- callback ");
    key.strip_suffix('*').map_or_else(
        || {
            callback.is_some_and(|rest| {
                rest.strip_prefix(key).is_some_and(|after| after.starts_with(" ("))
            }) || head.ends_with(&format!("[{key}] : "))
        },
        |prefix| {
            callback.is_some_and(|rest| rest.starts_with(prefix))
                || head.contains(&format!("[{prefix}"))
        },
    )
}

/// Whether the section lists `key` among the entries that match nothing at all.
fn is_stale(section: &str, key: &str) -> bool {
    section.lines().any(|line| {
        line.strip_prefix("- ")
            .and_then(|rest| rest.strip_prefix(key))
            .is_some_and(|after| after.starts_with(" : "))
    })
}

/// The body of the "Coverage" section of the report `report_json`.
///
/// `None` for a text that is no JSON, for a report without sections and for one without that
/// title.
#[must_use]
pub fn coverage_section(report_json: &str) -> Option<String> {
    let report: Value = serde_json::from_str(report_json).ok()?;
    report
        .get("sections")?
        .as_array()?
        .iter()
        .find(|section| section.get("title").and_then(Value::as_str) == Some(SECTION))?
        .get("body")?
        .as_str()
        .map(str::to_owned)
}

/// One sentence for each entry of `allow` that the report shows as unneeded.
///
/// Empty without a "Coverage" section: the gate did not run, so there is nothing to check.
#[must_use]
pub fn unneeded_entries(report_json: &str, allow: &[(&str, &str)]) -> Vec<String> {
    coverage_section(report_json).map_or_default(|section| {
        entries_without_use(allow, &section)
            .into_iter()
            .map(|key| {
                format!(
                    "the allow-list entry {key:?} excuses nothing: a pass or a scenario covers \
                     it; delete it"
                )
            })
            .collect()
    })
}

/// Whether a run with `findings` findings ends successfully.
#[must_use]
pub const fn run_succeeds(findings: usize, failures_allowed: bool) -> bool {
    findings == 0 || failures_allowed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_whose_item_is_covered_is_named() {
        let section = r#"- Callbacks: 9 invoked / 11 inventoried (2 allow-listed, 0 uncovered).

#### Stale allow-list entries (1)

- Model.gone : was removed

#### Allow-listed (reason) (4)

- callback Model.explore_again (ui/models/m.slint:7): the same run as `Model.look` ([a.slint|A|"Reason"] : x)
- element a.slint:12 button Button "Dock" [a.slint|A|"Dock"] : inert
- element b/c.slint:3 button TipButton [b/c.slint|C|tip] : long job
- element d.slint:4 button Button "Go" [d.slint|D|"Go"] : long job
"#;
        let allow = [
            ("Model.explore_again", "r"),
            ("Model.explore", "r"),
            ("Model.look", "r"),
            ("Model.gone", "r"),
            (r#"a.slint|A|"Dock""#, "r"),
            (r#"a.slint|A|"Reason""#, "r"),
            (r#"a.slint|A|"Doc"#, "r"),
            ("b/*", "r"),
            ("e/*", "r"),
            (r#"d.slint|D|"Go""#, "r"),
        ];
        assert_eq!(
            entries_without_use(&allow, section),
            [
                "Model.explore",
                "Model.look",
                r#"a.slint|A|"Reason""#,
                r#"a.slint|A|"Doc"#,
                "e/*",
            ]
        );
        let every: Vec<&str> = allow.iter().map(|&(key, _)| key).collect();
        assert_eq!(entries_without_use(&allow, ""), every);
        assert_eq!(entries_without_use(&[], section), [] as [&str; 0]);
    }

    #[test]
    fn the_coverage_section_is_read_from_the_report() {
        let both = r#"{"sections":[{"title":"Other","body":"x"},{"title":"Coverage","body":"b"}]}"#;
        assert_eq!(coverage_section(both).as_deref(), Some("b"));
        for none in [
            r#"{"sections":[]}"#,
            "{}",
            "no json",
            r#"{"sections":[{"title":"Coverage"}]}"#,
        ] {
            assert_eq!(coverage_section(none), None, "{none}");
        }

        let allow = [("Model.a", "why")];
        let used = r#"{"sections":[{"title":"Coverage","body":"- callback Model.a (m.slint:1): why"}]}"#;
        assert_eq!(unneeded_entries(used, &allow), [] as [String; 0]);
        let unused = r#"{"sections":[{"title":"Coverage","body":"- Callbacks: 1 invoked"}]}"#;
        assert_eq!(
            unneeded_entries(unused, &allow),
            ["the allow-list entry \"Model.a\" excuses nothing: a pass or a scenario covers it; \
              delete it"]
        );
        assert_eq!(unneeded_entries(r#"{"sections":[]}"#, &allow), [] as [String; 0]);

        assert!(run_succeeds(0, false));
        assert!(run_succeeds(0, true));
        assert!(!run_succeeds(1, false));
        assert!(run_succeeds(1, true));
    }
}
