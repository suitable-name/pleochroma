//! Run records, kept apart from the mapping: discovery, results and reached assertions.

use std::collections::{BTreeMap, BTreeSet};

use super::{records::Reviewed, source::Sources};

/// A kind of run evidence that a ledger can demand beyond coverage and fault runs.
#[derive(Clone, Copy, Debug)]
pub struct RunKind {
    /// The name in the demands and in the kind column of `reached.tsv`.
    pub name: &'static str,
    /// Whether an observation shows it.
    pub check: fn(&str) -> Result<(), String>,
}

/// One request, welcomed by a GPU, in which the GPU and the CPU engine traced samples.
pub const ENGINES: RunKind = RunKind {
    name: "engines",
    check: both_engines,
};

/// Package, target and features of a run.
type Config = (String, String, String);

#[derive(Default)]
struct Run {
    listed: BTreeSet<String>,
    /// The result of each test or check the run names.
    results: BTreeMap<String, String>,
    skipped: BTreeSet<String>,
    /// Names in explicit skip reports, which can use just a test's last path part.
    reported: BTreeSet<String>,
    ran: usize,
    filtered: usize,
    /// The output shows what passing tests printed, so a skip line cannot hide.
    shows_output: bool,
}

/// The evidence of each stage of one scenario. `None` means the stage was not shown.
#[derive(Debug, Default)]
pub struct Outcome {
    /// The listing names the test.
    pub discovered: Option<String>,
    /// The run selected it.
    pub selected: Option<String>,
    /// It ran and passed.
    pub executed: Option<String>,
    /// Its assertion was reached.
    pub reached: Option<String>,
}

fn header<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|line| line.strip_prefix("# ")?.split_once('='))
        .find_map(|(key, value)| (key == name).then_some(value.trim()))
}

/// The number before `label` in a libtest summary part such as ` 3 filtered out`.
fn summary_count(line: &str, label: &str) -> usize {
    line.split([';', '.'])
        .find_map(|part| part.trim().strip_suffix(label)?.trim().parse().ok())
        .unwrap_or(0)
}

/// A line a test prints when it returns without its assertions.
fn skip_line(line: &str) -> bool {
    ["SKIPPED", "SKIP ", "skipping", "Skipping"]
        .iter()
        .any(|start| line.starts_with(start))
}

/// The name and status of a libtest result line, without the expected-panic annotation.
fn libtest_result(line: &str) -> Option<(&str, &str)> {
    let (name, status) = line.strip_prefix("test ")?.split_once(" ... ")?;
    let name = name.strip_suffix(" - should panic").unwrap_or(name);
    Some((name, status.trim()))
}

/// The name on a reported skip, whether alone or after the runner's open result line.
fn reported_skip(line: &str) -> Option<&str> {
    let text = libtest_result(line).map_or(line, |(_, status)| status);
    let name_and_reason = text.strip_prefix("skipped: ")?;
    let name = name_and_reason
        .split_once(": ")
        .map_or(name_and_reason, |(name, _)| name)
        .trim();
    (!name.is_empty()).then_some(name)
}

/// The output of one result file. The section for captured output is independent of a
/// libtest result line interrupted by a skip report written directly to stderr.
#[derive(Default)]
struct ResultOutput<'a> {
    section: Option<&'a str>,
    open_test: Option<&'a str>,
    reported_lines: Vec<(&'a str, &'a str)>,
}

/// Reads one line of a result file.
fn result_line<'a>(
    run: &mut Run,
    output: &mut ResultOutput<'a>,
    line: &'a str,
) -> Result<(), String> {
    if let Some(name) = reported_skip(line) {
        run.reported.insert(name.to_owned());
        output.reported_lines.push((name, line));
        if let Some((test, _)) = libtest_result(line)
            && let Some(previous) = output.open_test.replace(test)
        {
            return Err(format!("a test has no result after its reported skip: {previous}"));
        }
    } else if matches!(line.trim(), "ok" | "FAILED" | "ignored")
        && let Some(test) = output.open_test.take()
    {
        run.results.insert(test.to_owned(), line.trim().to_owned());
    } else if let Some(name) = line
        .strip_prefix("---- ")
        .and_then(|rest| rest.strip_suffix(" stdout ----"))
    {
        output.section = Some(name);
    } else if let Some(name) = line.strip_prefix("uiprobe: scenario ") {
        let name = name.trim();
        output.section = Some(name);
        run.ran += 1;
        run.results.insert(name.to_owned(), String::new());
    } else if let Some(found) = line.strip_prefix("uiprobe:   -> ") {
        let name = output.section.take().ok_or("a finding count without a check")?;
        let result = if found.starts_with("0 finding") {
            "ok"
        } else {
            "FAILED"
        };
        run.results.insert(name.to_owned(), result.to_owned());
    } else if let Some((name, result)) = libtest_result(line) {
        run.results.insert(name.to_owned(), result.to_owned());
    } else if line.starts_with("test result:") {
        run.filtered += summary_count(line, "filtered out");
        output.section = None;
    } else if matches!(line, "successes:" | "failures:") {
        output.section = None;
    } else if let Some(count) = line
        .strip_prefix("running ")
        .and_then(|rest| rest.split_whitespace().next()?.parse::<usize>().ok())
    {
        run.ran += count;
    } else if skip_line(line) {
        let name = output
            .section
            .ok_or_else(|| format!("a skip line outside any test: {line}"))?;
        run.skipped.insert(name.to_owned());
    }
    Ok(())
}

fn last_part(name: &str) -> &str {
    name.rsplit_once("::").map_or(name, |(_, last)| last)
}

/// Read and validate a result file before combining it with other files of its configuration.
fn read_results(run: &mut Run, file: &str, text: &str, problems: &mut Vec<String>) {
    let mut part = Run::default();
    let mut output = ResultOutput::default();
    for line in text.lines() {
        if let Err(why) = result_line(&mut part, &mut output, line) {
            problems.push(format!("{file}: {why}"));
        }
    }

    if let Some(test) = output.open_test {
        problems.push(format!("{file}: a test has no result after its reported skip: {test}"));
    }
    for (name, line) in output.reported_lines {
        let mut known = part.results.keys().map(String::as_str).chain(output.open_test);
        if !known.any(|test| test == name || last_part(test) == name) {
            problems.push(format!("{file}: a reported skip that names no test: {line}"));
        }
    }

    run.results.extend(part.results);
    run.skipped.extend(part.skipped);
    run.reported.extend(part.reported);
    run.ran += part.ran;
    run.filtered += part.filtered;
    run.shows_output |= header(text, "flags")
        .is_some_and(|flags| flags.contains("--show-output") || flags == "uiprobe");
}

/// Parses the run files; each starts with `# name=value` headers.
fn parse(files: &[(&str, &str)]) -> Result<BTreeMap<Config, Run>, Vec<String>> {
    let mut runs: BTreeMap<Config, Run> = BTreeMap::new();
    let mut problems = Vec::new();
    for &(name, text) in files {
        let parts = ["package", "target", "features", "kind"].map(|key| header(text, key));
        let [Some(package), Some(target), Some(features), Some(kind)] = parts else {
            problems.push(format!(
                "{name}: a run file names package, target, features, kind"
            ));
            continue;
        };
        let config = (package.to_owned(), target.to_owned(), features.to_owned());
        let run = runs.entry(config).or_default();
        if kind == "list" {
            let listed = text.lines().filter_map(|line| line.strip_suffix(": test"));
            run.listed.extend(listed.map(str::to_owned));
        } else if kind == "run" {
            read_results(run, name, text, &mut problems);
        } else {
            problems.push(format!("{name}: unknown kind {kind}"));
        }
    }
    if problems.is_empty() {
        Ok(runs)
    } else {
        Err(problems)
    }
}

/// Stages one to three: discovered, selected, executed.
fn executed(scenario: &Reviewed, run: &Run, outcome: &mut Outcome) -> Result<(), String> {
    let test = scenario.test.as_str();
    let result = run.results.get(test);
    // A target with its own `main` has no listing: what it prints is what it has.
    let listed = if scenario.libtest {
        run.listed.contains(test)
    } else {
        result.is_some()
    };
    if scenario.libtest && !listed {
        return Err("not discovered by the listing".to_owned());
    }
    let Some(result) = result else {
        return Err(if run.ran == 0 {
            "zero-match: the run executed no test".to_owned()
        } else if run.filtered > 0 {
            "filtered out of the run".to_owned()
        } else {
            "not selected by the run".to_owned()
        });
    };
    outcome.discovered = Some(test.to_owned());
    outcome.selected = Some(test.to_owned());
    if run.skipped.contains(test)
        || run.reported.contains(test)
        || run.reported.contains(last_part(test))
    {
        return Err("skipped: the test reported a skip".to_owned());
    }
    if result.starts_with("ignored") {
        return Err("ignored by the run".to_owned());
    }
    if result != "ok" {
        return Err(format!("did not pass: {result}"));
    }
    if !run.shows_output {
        return Err("the run hides test output, so a skip cannot be seen".to_owned());
    }
    outcome.executed = Some(result.clone());
    Ok(())
}

/// The value of `name=` in a space-separated observation.
fn observed<'a>(observation: &'a str, name: &str) -> Option<&'a str> {
    observation
        .split_whitespace()
        .find_map(|part| part.strip_prefix(name)?.strip_prefix('='))
}

/// Whether a source line holds an assertion that reached evidence may name.
pub(super) fn holds_assertion(source: &str) -> bool {
    ["assert", "panic!", "expect", "Err("]
        .iter()
        .any(|word| source.contains(word))
}

/// `path:line hits=N`: the line was executed and still holds an assertion.
fn covered(sources: &Sources, observation: &str) -> Result<(), String> {
    let bad = || format!("malformed coverage observation {observation:?}");
    let (location, _) = observation.split_once(' ').ok_or_else(bad)?;
    let (path, line) = location.rsplit_once(':').ok_or_else(bad)?;
    let line: usize = line.parse().map_err(|_| bad())?;
    let hits: u64 = observed(observation, "hits")
        .and_then(|hits| hits.parse().ok())
        .ok_or_else(bad)?;
    let text = sources.text(path)?;
    let source = line
        .checked_sub(1)
        .and_then(|at| text.lines().nth(at))
        .ok_or_else(bad)?;
    if !holds_assertion(source) {
        return Err(format!("removed assertion: {location} holds no assertion"));
    }
    if hits == 0 {
        return Err("assertion not reached: an early return passes without it".to_owned());
    }
    Ok(())
}

fn both_engines(observation: &str) -> Result<(), String> {
    let count = |name| observed(observation, name).and_then(|value| value.parse::<u64>().ok());
    let (Some(_), Some(welcome), Some(gpu), Some(cpu)) = (
        observed(observation, "request"),
        observed(observation, "welcome"),
        count("gpu"),
        count("cpu"),
    ) else {
        return Err("engine evidence names request, welcome, gpu and cpu".to_owned());
    };
    if welcome != "gpu" || gpu == 0 || cpu == 0 {
        return Err(format!(
            "not a hybrid request: welcome={welcome} gpu={gpu} cpu={cpu}"
        ));
    }
    Ok(())
}

/// Stage four, from `leaf key package target features kind observation` rows.
fn reached(
    scenario: &Reviewed,
    rows: &str,
    sources: &Sources,
    kinds: &[RunKind],
    outcome: &mut Outcome,
) -> Result<(), String> {
    let mut demand_met = scenario.demanded == "-";
    for row in rows.lines() {
        let fields: Vec<_> = row.splitn(7, '\t').collect();
        let [leaf, key, package, target, features, kind, observation] = fields[..] else {
            return Err(format!("expected seven columns in reached row {row:?}"));
        };
        let wanted = [
            &scenario.leaf,
            &scenario.key,
            &scenario.package,
            &scenario.target,
            &scenario.features,
        ];
        if [leaf, key, package, target, features] != wanted.map(String::as_str) {
            continue;
        }
        match kind {
            "coverage" => covered(sources, observation)?,
            "fault" => {
                if !observation.contains(&scenario.test) || !observation.contains("FAILED") {
                    return Err("the fault run does not show this test failing".to_owned());
                }
                demand_met = true;
            }
            other => {
                let Some(own) = kinds.iter().find(|known| known.name == other) else {
                    return Err(format!("unknown reached evidence {other}"));
                };
                (own.check)(observation)?;
                demand_met |= own.name == scenario.demanded;
                // Such evidence alone does not show that the assertion ran.
                continue;
            }
        }
        outcome.reached = Some(observation.to_owned());
    }
    if outcome.reached.is_none() {
        return Err("no reached-assertion evidence".to_owned());
    }
    if !demand_met {
        return Err(format!(
            "no {} evidence from the request",
            scenario.demanded
        ));
    }
    Ok(())
}

/// Joins every reviewed scenario with its run records and reports all failures together.
///
/// `kinds` are the kinds of run evidence the ledger knows beyond `coverage` and `fault`.
///
/// # Errors
///
/// Every scenario whose stages the run records do not show.
pub fn join(
    reviewed: &[Reviewed],
    files: &[(&str, &str)],
    reached_rows: &str,
    sources: &Sources,
    kinds: &[RunKind],
) -> Result<Vec<Outcome>, Vec<String>> {
    let runs = parse(files)?;
    let mut outcomes = Vec::new();
    let mut problems = Vec::new();
    for scenario in reviewed {
        let config = (
            scenario.package.clone(),
            scenario.target.clone(),
            scenario.features.clone(),
        );
        let mut outcome = Outcome::default();
        let checked = runs
            .get(&config)
            .ok_or_else(|| format!("no run record for {config:?}"))
            .and_then(|run| executed(scenario, run, &mut outcome))
            .and_then(|()| reached(scenario, reached_rows, sources, kinds, &mut outcome));
        if let Err(why) = checked {
            problems.push(format!("{}: {why}", scenario.id));
        }
        outcomes.push(outcome);
    }
    if problems.is_empty() {
        Ok(outcomes)
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "# package=p\n# target=lib\n# features=default\n";
    const SKIPPED: &str = "skipped: the test reported a skip";

    fn result_file(output: &str) -> String {
        format!("{HEADER}# kind=run\n# flags=--show-output\n{output}")
    }

    fn result_run(output: &str) -> Run {
        let listing = format!("{HEADER}# kind=list\na::b: test\na::c: test\nd::b: test\n");
        parse(&[("list", &listing), ("run", &result_file(output))])
            .expect("valid run records")
            .into_values()
            .next()
            .expect("one run")
    }

    fn ran(run: &Run, test: &str) -> Result<(), String> {
        let review = Reviewed {
            id: test.to_owned(),
            leaf: String::new(),
            key: String::new(),
            package: "p".to_owned(),
            target: "lib".to_owned(),
            features: "default".to_owned(),
            test: test.to_owned(),
            libtest: true,
            demanded: "-".to_owned(),
        };
        let mut outcome = Outcome::default();
        executed(&review, run, &mut outcome)?;
        assert_eq!(outcome.executed.as_deref(), Some("ok"));
        Ok(())
    }

    #[test]
    fn a_reported_skip_is_no_run() {
        for output in [
            "test a::b ... ok\nskipped: b: no adapter\ntest a::c ... ok",
            "test a::b ... skipped: b: no adapter\nok\ntest a::c ... ok",
            "skipped: a::b: no adapter\ntest a::b ... ok\ntest a::c ... ok",
            "test a::b ... ok\ntest a::c ... ok\nskipped: a::b",
            "test a::b - should panic ... skipped: b\nsome other output\nok\ntest a::c ... ok",
        ] {
            let run = result_run(output);
            assert_eq!(ran(&run, "a::b"), Err(SKIPPED.to_owned()), "{output}");
            assert_eq!(ran(&run, "a::c"), Ok(()), "{output}");
        }
        let other = "a::b printed a normal message mentioning skipped: b: no adapter";
        let run = result_run(&format!("{other}\ntest a::b ... ok\ntest a::c ... ok"));
        assert_eq!(ran(&run, "a::b"), Ok(()));
    }

    #[test]
    fn a_bare_report_names_every_matching_test_but_a_path_names_one() {
        for (report, other) in [("b", Err(SKIPPED.to_owned())), ("a::b", Ok(()))] {
            let run = result_run(&format!(
                "skipped: {report}: no adapter\ntest a::b ... ok\ntest a::c ... ok\ntest d::b ... ok"
            ));
            assert_eq!(ran(&run, "a::b"), Err(SKIPPED.to_owned()));
            assert_eq!(ran(&run, "a::c"), Ok(()));
            assert_eq!(ran(&run, "d::b"), other);
        }
    }

    #[test]
    fn the_result_after_a_skip_belongs_to_the_interrupted_test() {
        for status in ["ok", "FAILED", "ignored"] {
            let run = result_run(&format!(
                "test a::b - should panic ... skipped: a::b: no adapter\n\
                 test a::c ... ok\n{status}"
            ));
            assert_eq!(run.results.get("a::b").map(String::as_str), Some(status));
            assert_eq!(ran(&run, "a::b"), Err(SKIPPED.to_owned()));
            assert_eq!(ran(&run, "a::c"), Ok(()));
        }
    }

    #[test]
    fn a_report_for_no_test_names_the_file_and_line() {
        let bad = result_file("skipped: nobody: no adapter\ntest a::b ... ok\ntest a::c ... ok");
        let other = result_file("test nobody ... ok");
        assert_eq!(
            parse(&[("other.run", &other), ("bad.run", &bad)]).err(),
            Some(vec![
                "bad.run: a reported skip that names no test: skipped: nobody: no adapter"
                    .to_owned()
            ])
        );

        let unfinished = result_file("test a::b ... skipped: a::b");
        assert_eq!(
            parse(&[("unfinished.run", &unfinished)]).err(),
            Some(vec![
                "unfinished.run: a test has no result after its reported skip: a::b".to_owned()
            ])
        );
    }

    #[test]
    fn captured_legacy_skip_lines_still_refuse_the_test() {
        for report in ["SKIPPED: no adapter", "SKIP no adapter", "skipping it", "Skipping it"] {
            let run = result_run(&format!(
                "test a::b ... ok\ntest a::c ... ok\nsuccesses:\n---- a::b stdout ----\n{report}"
            ));
            assert_eq!(ran(&run, "a::b"), Err(SKIPPED.to_owned()), "{report}");
            assert_eq!(ran(&run, "a::c"), Ok(()));
        }
    }
}
