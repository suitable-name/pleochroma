//! Counts for existing breaches that each have a planned change. A breach that remains
//! for a reason belongs in an `Allow` or `AllowFile` entry before this comparison.

use std::collections::{BTreeMap, BTreeSet};

use crate::Breach;

/// The sorted path counts of one rule.
#[derive(Debug)]
pub struct KnownBreaches {
    rule: &'static str,
    rows: BTreeMap<String, usize>,
}

impl KnownBreaches {
    /// Reads sorted `path<TAB>count` rows, empty lines and lines beginning with `#`.
    ///
    /// # Errors
    ///
    /// Refuses malformed rows, zero counts, duplicate paths and unsorted rows.
    pub fn parse(rule: &'static str, list: &str) -> Result<Self, String> {
        let mut rows = BTreeMap::new();
        let mut previous = None;
        for (index, line) in list.lines().enumerate() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let bad = |reason| format!("{}: {line}: {reason}", index + 1);
            let Some((path, count)) = line.split_once('\t') else {
                return Err(bad("expected path and count separated by a tab"));
            };
            if path.trim() != path || path.is_empty() {
                return Err(bad("expected a file path"));
            }
            if !count.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(bad("expected a positive count"));
            }
            let count: usize = count.parse().ok().filter(|&value| value != 0)
                .ok_or_else(|| bad("expected a positive count"))?;
            if rows.contains_key(path) {
                return Err(bad("path is listed twice"));
            }
            if previous.is_some_and(|last| last > path) {
                return Err(bad("paths are out of order"));
            }
            rows.insert(path.to_owned(), count);
            previous = Some(path);
        }
        Ok(Self { rule, rows })
    }

    /// Lists path count differences for this rule, then any excess above its ceiling.
    #[must_use]
    pub fn problems(&self, breaches: &[Breach], ceiling: usize) -> Vec<String> {
        let mut actual: BTreeMap<&str, Vec<&Breach>> = BTreeMap::new();
        for hit in breaches.iter().filter(|hit| hit.rule == self.rule) {
            actual.entry(&hit.path).or_default().push(hit);
        }
        let paths: BTreeSet<&str> = self.rows.keys().map(String::as_str)
            .chain(actual.keys().copied()).collect();
        let mut problems = Vec::new();
        for path in paths {
            let allowed = self.rows.get(path).copied().unwrap_or_default();
            let hits = actual.remove(path).unwrap_or_default();
            report_path(path, allowed, hits, &mut problems);
        }
        let sum: u128 = self.rows.values().map(|&count| count as u128).sum();
        if sum > ceiling as u128 {
            problems.push(format!("the list of {} grew from {ceiling} to {sum}; it only shrinks", self.rule));
        }
        problems
    }
}

fn report_path(path: &str, allowed: usize, mut hits: Vec<&Breach>, out: &mut Vec<String>) {
    let count = hits.len();
    match count.cmp(&allowed) {
        std::cmp::Ordering::Greater => {
            hits.sort_unstable();
            out.extend(hits.iter().map(ToString::to_string));
            out.push(format!("the list allows {allowed}, the file has {count}; fix the new one, do not raise the number"));
        }
        std::cmp::Ordering::Less if count == 0 => out.push(format!("{path}: delete the row")),
        std::cmp::Ordering::Less => out.push(format!("{path}: write the row \"{path}\t{count}\"")),
        std::cmp::Ordering::Equal => {}
    }
}

/// Asserts that the rule's breaches and its list agree, with the sum at or below the ceiling.
///
/// # Panics
///
/// Panics with every list problem if a comparison fails.
pub fn assert_only_known(breaches: &[Breach], known: &KnownBreaches, ceiling: usize) {
    let problems = known.problems(breaches, ceiling);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[cfg(test)]
mod tests {
    use super::{KnownBreaches, assert_only_known};
    use crate::{Allow, AllowFile, Breach, check::breach, uncovered};

    const RULE: &str = "R";

    fn list(rows: &str) -> KnownBreaches {
        KnownBreaches::parse(RULE, rows).unwrap_or_else(|error| panic!("{error}"))
    }

    fn breaches() -> [Breach; 2] {
        [breach("a.rs", 3, RULE, "x"), breach("a.rs", 9, RULE, "y")]
    }

    #[test]
    fn the_known_list_fails_when_it_is_too_high_too_low_or_grows() {
        let [first, second] = breaches();
        let breaches = [first, second, breach("b.rs", 6, "OTHER", "z")];
        let cases: &[(&str, usize, &[&str])] = &[
            ("a.rs\t2", 2, &[]),
            ("a.rs\t1", 1, &["a.rs:3: R: x", "a.rs:9: R: y",
                "the list allows 1, the file has 2; fix the new one, do not raise the number"]),
            ("", 0, &["a.rs:3: R: x", "a.rs:9: R: y",
                "the list allows 0, the file has 2; fix the new one, do not raise the number"]),
            ("a.rs\t3", 3, &["a.rs: write the row \"a.rs\t2\""]),
            ("a.rs\t2\ngone.rs\t1", 3, &["gone.rs: delete the row"]),
            ("a.rs\t2", 1, &["the list of R grew from 1 to 2; it only shrinks"]),
            ("a.rs\t2", 3, &[]),
        ];
        for &(rows, ceiling, expected) in cases {
            assert_eq!(list(rows).problems(&breaches, ceiling), expected, "{rows}");
        }
    }

    #[test]
    fn a_malformed_known_list_is_refused() {
        for (text, line, row) in [
            ("a.rs 2", 1, "a.rs 2"), ("a.rs\tx", 1, "a.rs\tx"),
            ("a.rs\t", 1, "a.rs\t"), ("a.rs\t0", 1, "a.rs\t0"),
            ("\t2", 1, "\t2"), ("a.rs\t1\na.rs\t1", 2, "a.rs\t1"),
            ("b.rs\t1\na.rs\t1", 2, "a.rs\t1"),
        ] {
            let problem = KnownBreaches::parse(RULE, text).err();
            assert!(problem.is_some_and(|error| error.starts_with(&format!("{line}: {row}: "))), "{text}");
        }
        assert_eq!(list("# existing\r\n\r\na.rs\t1\r\n").problems(&[], 1), ["a.rs: delete the row"]);
        assert_eq!(list("").problems(&[], 0), Vec::<String>::new());
    }

    #[test]
    fn only_known_breaches_pass_and_entries_take_theirs_out_first() {
        let breaches = breaches();
        assert_only_known(&breaches, &list("a.rs\t2"), 2);
        let failure = std::panic::catch_unwind(|| assert_only_known(&breaches, &list(""), 0));
        assert!(failure.err().and_then(|error| error.downcast::<String>().ok())
            .is_some_and(|message| message.starts_with("a.rs:3: R: x\na.rs:9: R: y\n")));
        let allowed = Allow { path: "a.rs", rule: RULE, text: "x", reason: "sample stays" };
        let empty = Vec::<String>::new();
        let only_y = vec![breaches[1].clone()];
        assert_eq!(uncovered(&breaches, &[allowed], &[]), (only_y.clone(), empty.clone()));
        assert_eq!(uncovered(&breaches, &[Allow { reason: " ", ..allowed }], &[]),
            (only_y, vec!["allow-list entry without a reason: a.rs: R: x".to_owned()]));
        assert_eq!(uncovered(&breaches, &[Allow { text: "z", ..allowed }], &[]),
            (breaches.to_vec(), vec!["allow-list entry matches no breach: a.rs: R: z".to_owned()]));
        let allowed_file = AllowFile { path: "a.rs", rule: RULE, term: "y", reason: "sample stays" };
        assert_eq!(uncovered(&breaches, &[], &[allowed_file]), (vec![breaches[0].clone()], empty.clone()));
        assert_eq!(uncovered(&breaches, &[], &[]), (breaches.to_vec(), empty));
    }
}
