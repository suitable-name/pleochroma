//! The `coverage` rows of `reached.tsv`, read from the lcov report of one configuration.
//!
//! The report has to include the test files, and it has to come from a run of the one package,
//! target and feature set whose rows are asked for: a merged report would let a line reached in
//! another configuration count. The `reached_rows` example of this crate prints the rows.

use std::collections::BTreeMap;

use super::{
    lex,
    records::{self, Record},
    runs,
    source::Sources,
};

/// What [`reached_rows`] made of a report.
#[derive(Debug, Default)]
pub struct Reached {
    /// Rows of `reached.tsv`, without line ends.
    pub rows: Vec<String>,
    /// The assertions the report gives no row for.
    pub missing: Vec<String>,
}

/// The hits of each line of the source `path` (relative to the workspace root) in `lcov`.
fn hits(lcov: &str, path: &str) -> BTreeMap<usize, u64> {
    let below = format!("/{path}");
    let mut hits = BTreeMap::new();
    let mut inside = false;
    for line in lcov.lines() {
        if let Some(file) = line.strip_prefix("SF:") {
            let file = file.trim_end().replace('\\', "/");
            inside = file == path || file.ends_with(&below);
        } else if line == "end_of_record" {
            inside = false;
        } else if let Some(data) = line.strip_prefix("DA:").filter(|_| inside) {
            let mut fields = data.trim_end().split(',');
            let number = fields.next().and_then(|field| field.parse::<usize>().ok());
            let count = fields.next().and_then(|field| field.parse::<u64>().ok());
            if let (Some(number), Some(count)) = (number, count) {
                *hits.entry(number).or_insert(0) += count;
            }
        }
    }
    hits
}

/// The line of `text` on which `snippet` starts inside the function body `body`.
fn line_of(text: &str, body: &[String], snippet: &str) -> Option<usize> {
    let wanted_tokens = lex::words(snippet);
    let wanted = lex::normalized(&wanted_tokens);
    if body.is_empty() || wanted.is_empty() {
        return None;
    }
    let tokens = lex::words_with_lines(text);
    let start = tokens
        .windows(body.len())
        .position(|window| window.iter().map(|(word, _)| word).eq(body))?;
    let within = &tokens[start..start + body.len()];
    let kept: Vec<(&str, usize)> = within
        .iter()
        .enumerate()
        .filter(|(at, (word, _))| {
            let next = within.get(at + 1).map(|(next, _)| next.as_str());
            !lex::trailing_comma(word, next)
        })
        .map(|(_, (word, line))| (word.as_str(), *line))
        .collect();
    kept.windows(wanted.len())
        .find(|window| window.iter().map(|(word, _)| word).eq(wanted.iter()))
        .map(|window| window[0].1)
}

/// The file and line of each assertion of `record`.
fn assertion_lines(
    record: &Record<'_>,
    sources: &mut Sources,
) -> Result<Vec<(String, usize, String)>, String> {
    let target = sources.target(record.package, record.target, record.features)?;
    let test = sources.test(&target, record.test)?;
    let mut found = Vec::new();
    for snippet in record.assertion.split(" ;; ") {
        let (file, body, inside) = match snippet.split_once("=>") {
            None => (test.file.clone(), test.body.clone(), snippet),
            Some((helper, inside)) => {
                let (file, name) = helper
                    .trim()
                    .split_once("::")
                    .unwrap_or_else(|| (test.file.as_str(), helper.trim()));
                let body = sources.function(file, name, &target.build)?;
                (file.to_owned(), body, inside.trim())
            }
        };
        let whole = sources.text(&file)?;
        let line = line_of(&whole, &body, inside)
            .ok_or_else(|| format!("assertion not found in {file}: {snippet}"))?;
        let written = line
            .checked_sub(1)
            .and_then(|at| whole.lines().nth(at))
            .unwrap_or_default();
        found.push((file, line, written.to_owned()));
    }
    Ok(found)
}

/// The rows of the reviewed records of `config` (package, target, features), from `lcov`.
///
/// # Errors
///
/// Every record that cannot be read or whose test or assertion is not in the sources.
pub fn reached_rows(
    records_text: &str,
    config: (&str, &str, &str),
    lcov: &str,
    sources: &mut Sources,
) -> Result<Reached, Vec<String>> {
    let mut reached = Reached::default();
    let mut problems = Vec::new();
    for line in records_text.lines() {
        let record = match records::parse(line) {
            Ok(record) => record,
            Err(why) => {
                problems.push(why);
                continue;
            }
        };
        if record.status != "reviewed"
            || (record.package, record.target, record.features) != config
        {
            continue;
        }
        let id = format!("{}/{}", record.leaf, record.key);
        let found = match assertion_lines(&record, sources) {
            Ok(found) => found,
            Err(why) => {
                problems.push(format!("{id}: {why}"));
                continue;
            }
        };
        for (file, number, written) in found {
            if !runs::holds_assertion(&written) {
                reached
                    .missing
                    .push(format!("{id}: {file}:{number} holds no assertion word"));
                continue;
            }
            let Some(count) = hits(lcov, &file).get(&number).copied() else {
                reached
                    .missing
                    .push(format!("{id}: no line data for {file}:{number}"));
                continue;
            };
            let (package, target, features) = config;
            reached.rows.push(format!(
                "{}\t{}\t{package}\t{target}\t{features}\tcoverage\t{file}:{number} hits={count}",
                record.leaf, record.key
            ));
        }
    }
    if problems.is_empty() {
        Ok(reached)
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::fixture::{A, B, CODE, CODE_FILE, changed, records, sources},
        *,
    };

    const CONFIG: (&str, &str, &str) = ("fixture-worker", "lib", "default");

    /// A report of the fixture source with `data`, after a section of another file that must
    /// not be read for it.
    fn report(data: &str) -> String {
        format!(
            "SF:/ws/apps/fixture-worker/src/other.rs\nDA:14,9\nend_of_record\n\
             SF:/ws/{CODE_FILE}\n{data}end_of_record\n"
        )
    }

    fn row(leaf: &str, key: &str, line: usize, count: u64) -> String {
        format!(
            "{leaf}\t{key}\tfixture-worker\tlib\tdefault\tcoverage\t{CODE_FILE}:{line} hits={count}"
        )
    }

    /// Each assertion gets its own line and hits; a line the report lacks is named and gets no
    /// row. Fails when another file's data is used or a missing line counts as reached.
    #[test]
    fn rows_name_the_assertion_lines_and_hits_of_one_configuration() {
        let records = records().join("\n");
        let lcov = report("DA:8,3\nDA:9,0\n");
        let reached = reached_rows(&records, CONFIG, &lcov, &mut sources()).unwrap();
        assert_eq!(
            reached.rows,
            [
                row(A, "both-engines-trace", 8, 3),
                row(A, "both-engines-trace", 9, 0),
            ]
        );
        assert_eq!(
            reached.missing,
            [format!(
                "{B}/cpu-only-has-no-gpu-samples: no line data for {CODE_FILE}:14"
            )]
        );

        let other = ("fixture-worker", "lib", "none");
        let none = reached_rows(&records, other, &lcov, &mut sources()).unwrap();
        assert_eq!(none.rows, [] as [String; 0]);
        assert_eq!(none.missing, [] as [String; 0]);
    }

    /// An assertion in a helper is reported on the helper's line, not on the call.
    #[test]
    fn a_helper_assertion_is_reported_on_its_own_line() {
        // A helper is declared directly in the file, outside the test module.
        let called = changed(CODE, "assert_eq!(serve().gpu, 0);", "super::check();");
        let code = format!("{called}fn check() {{\n    assert_eq!(serve().gpu, 0);\n}}\n");
        let mut reader = sources();
        reader.replace(CODE_FILE, &code);
        let [_, control] = records();
        let control = changed(
            &control,
            "assert_eq!(serve().gpu, 0)",
            "check=>assert_eq!(serve().gpu, 0)",
        );
        let reached = reached_rows(&control, CONFIG, &report("DA:18,2\n"), &mut reader).unwrap();
        assert_eq!(reached.rows, [row(B, "cpu-only-has-no-gpu-samples", 18, 2)]);
    }
}
