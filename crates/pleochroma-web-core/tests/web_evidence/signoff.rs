//! Sign-off of the reviewed scenarios: registration alone shows nothing. The run files have
//! to be of the revision under sign-off, say where they ran, and show every scenario.
//!
//! The run records of the tests here are made up. They check the verifier and are no result of
//! any run.

use pleochroma_rules::evidence::{Sources, records::Reviewed, runs};

use super::{RENDER_JOB_LESSONS, audit, part, rows, rows_of, workspace};

/// The value of the line `# name=value` of a run file.
fn header<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (found, value) = line.strip_prefix("# ")?.split_once('=')?;
        (found == name).then_some(value.trim())
    })
}

/// The number of scenarios the run files show, when every one of `files` is of `revision` and
/// names its browser environment, and every scenario of `reviewed` is shown.
///
/// # Errors
///
/// Every run file and scenario that does not hold.
pub fn signed_off(
    reviewed: &[Reviewed],
    files: &[(&str, &str)],
    reached: &str,
    sources: &Sources,
    revision: &str,
) -> Result<usize, String> {
    let mut problems = Vec::new();
    if revision.is_empty() {
        problems.push("no revision is under sign-off".to_owned());
    }
    for &(name, text) in files {
        if header(text, "revision") != Some(revision) {
            problems.push(format!("{name}: not a run of revision {revision}"));
        }
        if header(text, "environment").is_none_or(str::is_empty) {
            problems.push(format!("{name}: no browser environment is named"));
        }
    }
    match runs::join(reviewed, files, reached, sources, &[]) {
        Ok(outcomes) if problems.is_empty() => Ok(outcomes.len()),
        Ok(_) => Err(problems.join("\n")),
        Err(more) => {
            problems.extend(more);
            Err(problems.join("\n"))
        }
    }
}

const PANEL_LEAF: &str = "f3e5b8a0d3e398d7";
const PANEL_KEY: &str = "diagnostics-panel";
const PANEL: &str = "optical::a_refusal_clears_both_layers_and_the_readouts";
const LESSON: &str = "still_queue_lessons::the_render_jobs_lesson_is_completed_through_the_real_controls";
const QUEUE: &str =
    "still_queue_lessons::the_queue_lesson_is_completed_only_by_accepted_transitions";
const PAGE_TEST: &str = "apps/pleochroma-web/tests/page/optical.rs";
const MAP_ASSERTION: &str = "\"{when}: the map\"";

/// The diagnostics page case and the two lessons of the render queue, audited.
fn paired() -> Vec<Reviewed> {
    let chosen = part(|leaf, key| {
        (leaf == PANEL_LEAF && key == PANEL_KEY)
            || RENDER_JOB_LESSONS
                .iter()
                .any(|&(of, id)| of == leaf && id == key)
    });
    let records = rows_of(&chosen, &rows("records"));
    let ledger = audit(&chosen, &records, &mut workspace()).unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(ledger.reviewed.len(), 3);
    ledger.reviewed
}

fn head(kind: &str) -> String {
    format!(
        "# package=pleochroma-web\n# target=test:page\n# features=ui-harness\n\
         # revision=abc123\n# environment=native page harness\n# kind={kind}\n"
    )
}

fn listing() -> String {
    format!("{}{PANEL}: test\n{LESSON}: test\n{QUEUE}: test\n", head("list"))
}

fn results() -> String {
    format!(
        "{}# flags=--show-output\nrunning 3 tests\ntest {PANEL} ... ok\ntest {LESSON} ... ok\n\
         test {QUEUE} ... ok\n\
         test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;\n",
        head("run")
    )
}

/// Coverage of the map assertion of the page case and a fault run of each lesson.
fn reached(sources: &Sources) -> String {
    let text = sources.text(PAGE_TEST).expect("the page test");
    let line = 1 + text
        .lines()
        .position(|line| line.contains(MAP_ASSERTION))
        .expect("the map assertion");
    let config = "pleochroma-web\ttest:page\tui-harness";
    let [(lesson_leaf, lesson_key), (queue_leaf, queue_key)] = RENDER_JOB_LESSONS;
    format!(
        "{PANEL_LEAF}\t{PANEL_KEY}\t{config}\tcoverage\t{PAGE_TEST}:{line} hits=1\n\
         {lesson_leaf}\t{lesson_key}\t{config}\tfault\ttest {LESSON} ... FAILED\n\
         {queue_leaf}\t{queue_key}\t{config}\tfault\ttest {QUEUE} ... FAILED\n"
    )
}

fn joined(files: &[String; 2], reached_rows: &str, sources: &Sources) -> Result<usize, String> {
    let files: Vec<_> = files.iter().map(|text| ("run", text.as_str())).collect();
    signed_off(&paired(), &files, reached_rows, sources, "abc123")
}

/// The control of the defects below.
#[test]
fn current_runs_of_the_page_case_and_both_lessons_qualify() {
    let sources = workspace();
    let rows = reached(&sources);
    assert_eq!(joined(&[listing(), results()], &rows, &sources), Ok(3));
}

/// Fails when a run without the page feature, of a similarly named test, of another build or
/// without a started page counts, or a lesson that did not run does.
#[test]
fn a_run_that_shows_nothing_is_refused() {
    let sources = workspace();
    let rows = reached(&sources);
    let other_build = |text: String| text.replace("revision=abc123", "revision=old456");
    let unit = |text: String| text.replace(PANEL, &format!("{PANEL}_unit"));
    let without_feature =
        |text: String| text.replace("features=ui-harness", "features=default");
    let not_started = results().replace(
        &format!("test {PANEL} ... ok\n"),
        &format!(
            "---- {PANEL} stdout ----\nSKIPPED: the browser did not start\n\
             test {PANEL} ... ok\n"
        ),
    );
    let nothing_ran = format!(
        "{}# flags=--show-output\nrunning 0 tests\n\
         test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;\n",
        head("run")
    );
    let lesson_missing = results().replace(&format!("test {QUEUE} ... ok\n"), "");
    for (files, why) in [
        (
            [without_feature(listing()), without_feature(results())],
            "no run record",
        ),
        ([unit(listing()), unit(results())], "not discovered"),
        (
            [other_build(listing()), other_build(results())],
            "not a run of revision abc123",
        ),
        ([listing(), not_started], "skipped"),
        ([listing(), nothing_ran], "zero-match"),
        ([listing(), lesson_missing], "not selected"),
        (
            [
                listing().replace("# environment=native page harness\n", ""),
                results(),
            ],
            "no browser environment",
        ),
    ] {
        let message = joined(&files, &rows, &sources).expect_err(why);
        assert!(message.contains(why), "{why} is not in: {message}");
    }
}

/// Fails when a pass counts although the diagnostic assertion is gone or was never reached.
#[test]
fn a_pass_without_the_diagnostic_assertion_is_refused() {
    let mut sources = workspace();
    let rows = reached(&sources);
    let never = rows.replace("hits=1", "hits=0");
    let message = joined(&[listing(), results()], &never, &sources).expect_err("not reached");
    assert!(message.contains("assertion not reached"), "{message}");

    let text = sources.text(PAGE_TEST).expect("the page test");
    sources.replace(PAGE_TEST, &text.replace("assert!(!model.get_ready(), ", "drop("));
    let message = joined(&[listing(), results()], &rows, &sources).expect_err("removed");
    assert!(message.contains("removed assertion"), "{message}");
}
