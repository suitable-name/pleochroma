//! Audit the editor's closure ledger against the independent inventory and test sources.
//! A reviewed entry records a source inspection. Only a separate run can establish a pass.

mod cases;
mod closure;
mod source;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use source::Sources;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn records() -> String {
    let dir = Path::new(ROOT).join("tests/closure_evidence/records");
    let mut files: Vec<_> = fs::read_dir(dir)
        .expect("evidence directory")
        .map(|entry| entry.expect("ledger file").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "tsv"))
        .collect();
    files.sort();
    let mut records = String::new();
    for path in files {
        let text =
            fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert!(!text.is_empty(), "{} is empty", path.display());
        records.push_str(&text);
        if !text.ends_with('\n') {
            records.push('\n');
        }
    }
    records
}

fn inventory(text: &str) -> Result<BTreeSet<&str>, String> {
    let mut ids = BTreeSet::new();
    for id in text.lines() {
        if id.len() != 16 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(format!("invalid inventory key {id:?}"));
        }
        if !ids.insert(id) {
            return Err(format!("duplicate inventory key {id}"));
        }
    }
    if ids.is_empty() {
        return Err("empty inventory".to_owned());
    }
    Ok(ids)
}

#[derive(Debug, Default)]
struct Review<'a> {
    reviewed: BTreeMap<&'a str, Vec<(&'a str, &'a str)>>,
    fixtures: BTreeSet<&'a str>,
    external: BTreeSet<&'a str>,
    gaps: BTreeSet<&'a str>,
    history: BTreeSet<&'a str>,
}

fn production(location: &str) -> Result<(), String> {
    let Some((path, symbol)) = location.split_once("::") else {
        return Err(format!("missing production symbol in {location}"));
    };
    if symbol.trim().is_empty()
        || symbol == "-"
        || !source::path_in_editor(path)
        || !Path::new(ROOT).join(path).is_file()
    {
        return Err(format!("invalid editor source {location}"));
    }
    Ok(())
}

fn audit<'a>(ids: &str, records: &'a str, sources: &mut Sources) -> Result<Review<'a>, String> {
    let inventory = inventory(ids)?;
    let mut missing = inventory.clone();
    let mut review = Review::default();
    for (index, line) in records.lines().enumerate() {
        let fields: Vec<_> = line.split('\t').collect();
        let [
            id,
            report,
            location,
            test,
            input,
            expected,
            regression,
            status,
        ] = fields[..]
        else {
            return Err(format!("expected eight columns in row {}", index + 1));
        };
        if !inventory.contains(id) {
            return Err(format!("unknown finding {id}"));
        }
        if [report, input, expected, regression]
            .iter()
            .any(|value| matches!(value.trim(), "" | "-"))
        {
            return Err(format!("incomplete record for {id}: {line}"));
        }
        let pending = matches!(status, "external" | "gap" | "history");
        if !pending || location != "-" {
            production(location).map_err(|why| format!("{id}: {why}"))?;
        }
        if !pending || test != "-" {
            sources
                .test(test, status == "reviewed")
                .map_err(|why| format!("{id} {test}: {why}"))?;
        }
        match status {
            "reviewed" => review.reviewed.entry(test).or_default().push((id, report)),
            "fixture" => {
                review.fixtures.insert(id);
            }
            "external" => {
                review.external.insert(id);
            }
            "gap" => {
                review.gaps.insert(id);
            }
            "history" => {
                review.history.insert(id);
            }
            _ => return Err(format!("unknown evidence status for {id}: {status}")),
        }
        missing.remove(id);
    }
    if !missing.is_empty() {
        return Err(format!("missing records for {missing:?}"));
    }
    cases::inspect(sources, &review)?;
    Ok(review)
}

fn inventory_text() -> String {
    fs::read_to_string(Path::new(ROOT).join("tests/closure_evidence/inventory.txt"))
        .expect("original inventory")
}

#[test]
fn every_finding_has_an_editor_record_and_each_cited_test_is_registered() {
    let rows = records();
    let review = audit(&inventory_text(), &rows, &mut Sources::default()).expect("source audit");
    eprintln!(
        "{} distinct tests reviewed by source. Fixture-dependent findings: {:?}. \
         External findings: {:?}. Gaps: {:?}. Waiting for an earlier listing: {:?}.",
        review.reviewed.len(),
        review.fixtures,
        review.external,
        review.gaps,
        review.history,
    );
}

#[test]
fn a_record_that_names_a_replaced_test_is_rejected() {
    let ids = inventory_text();
    let rows = records();
    let mut sources = Sources::default();
    audit(&ids, &rows, &mut sources).expect("current ledger");
    let file = "src/guide/tutorials/viewing_tests/render_effects.rs";
    let current = format!("{file}::the_curves_lesson_waits_for_a_saved_curve");
    let replaced = format!("{file}::the_curves_lesson_waits_for_a_saved_material");
    assert_eq!(rows.matches(&current).count(), 1);
    let changed = rows.replace(&current, &replaced);
    let reason = audit(&ids, &changed, &mut sources).unwrap_err();
    assert!(
        reason.contains("missing or disabled test") && reason.contains(&replaced),
        "{reason}"
    );
}

#[test]
fn missing_and_unknown_findings_are_rejected_even_when_other_records_are_valid() {
    let ids = inventory_text();
    let rows = records();
    let mut sources = Sources::default();
    audit(&ids, &rows, &mut sources).expect("complete ledger");
    let first = rows.lines().next().expect("a finding");
    let id = first.split_once('\t').expect("a key").0;
    let fewer_rows: Vec<_> = rows.lines().filter(|row| !row.starts_with(id)).collect();
    let reason = audit(&ids, &fewer_rows.join("\n"), &mut sources).unwrap_err();
    assert!(
        reason.contains("missing records") && reason.contains(id),
        "{reason}"
    );
    let fewer_ids: Vec<_> = ids.lines().filter(|&key| key != id).collect();
    let reason = audit(&fewer_ids.join("\n"), &rows, &mut sources).unwrap_err();
    assert!(
        reason.contains("unknown finding") && reason.contains(id),
        "{reason}"
    );
}
