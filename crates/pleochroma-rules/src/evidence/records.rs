//! The mapping records and their audit against the manifest and the sources.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    inventory::{self, Class, Manifest},
    lex,
    source::{Sources, Target, Test},
};

/// The thirteen columns of one record.
#[derive(Debug)]
pub struct Record<'a> {
    /// Source leaf id.
    pub leaf: &'a str,
    /// Scenario key.
    pub key: &'a str,
    /// Cargo package of the test.
    pub package: &'a str,
    /// Cargo target of the test.
    pub target: &'a str,
    /// Feature set of the run.
    pub features: &'a str,
    /// Full test path.
    pub test: &'a str,
    /// Production symbol.
    pub production: &'a str,
    /// The assertions that catch the regression.
    pub assertion: &'a str,
    /// The concrete input.
    pub input: &'a str,
    /// The expected value and why it is independent.
    pub expected: &'a str,
    /// The passing control.
    pub control: &'a str,
    /// The change that makes the test fail.
    pub regression: &'a str,
    /// `reviewed`, `external`, `superseded` or `gap`.
    pub status: &'a str,
}

/// What the reviewed manifest asks of one scenario beyond its record.
#[derive(Debug)]
pub struct Demand {
    /// The run evidence a run record must show (a [`super::runs::RunKind`]), else `-`.
    pub run: String,
    /// Snippets the assertion column must hold, separated by ` ;; `.
    pub assertions: String,
}

/// The demands keyed like the manifest.
pub type Demands = BTreeMap<(String, String), Demand>;

/// Parses `leaf key run-evidence snippets` rows.
///
/// # Errors
///
/// A malformed row or a demand for an unknown scenario.
pub fn demands(manifest: &Manifest, text: &str) -> Result<Demands, Vec<String>> {
    let mut demands = Demands::new();
    for line in text.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        let [leaf, key, run, assertions] = fields[..] else {
            return Err(vec![format!("expected four columns in demand {line:?}")]);
        };
        let id = (leaf.to_owned(), key.to_owned());
        if !manifest.contains_key(&id) {
            return Err(vec![format!("demand for unknown scenario {leaf}/{key}")]);
        }
        let demand = Demand {
            run: run.to_owned(),
            assertions: assertions.to_owned(),
        };
        demands.insert(id, demand);
    }
    Ok(demands)
}

/// A scenario whose record passed the source audit and claims a test.
#[derive(Debug)]
pub struct Reviewed {
    /// `leaf/key (label)`, the name every message carries.
    pub id: String,
    /// Source leaf id.
    pub leaf: String,
    /// Scenario key.
    pub key: String,
    /// Cargo package.
    pub package: String,
    /// Cargo target.
    pub target: String,
    /// Feature set.
    pub features: String,
    /// Test path or check name.
    pub test: String,
    /// False for a target with its own `main`.
    pub libtest: bool,
    /// The run evidence the manifest demands, `-` for none.
    pub demanded: String,
}

/// The outcome of a clean audit. Only `reviewed` scenarios count towards a pass.
#[derive(Debug, Default)]
pub struct Ledger {
    /// The scenarios a test stands for.
    pub reviewed: Vec<Reviewed>,
    /// Scenarios that need another platform or the owner.
    pub external: BTreeSet<String>,
    /// Scenarios a later decision replaced.
    pub superseded: BTreeSet<String>,
    /// Scenarios without sufficient evidence.
    pub gaps: BTreeSet<String>,
}

pub(super) fn parse(line: &str) -> Result<Record<'_>, String> {
    let fields: Vec<_> = line.split('\t').collect();
    let [
        leaf,
        key,
        package,
        target,
        features,
        test,
        production,
        assertion,
        input,
        expected,
        control,
        regression,
        status,
    ] = fields[..]
    else {
        return Err(format!(
            "expected thirteen columns, found {} in {line:?}",
            fields.len()
        ));
    };
    Ok(Record {
        leaf,
        key,
        package,
        target,
        features,
        test,
        production,
        assertion,
        input,
        expected,
        control,
        regression,
        status,
    })
}

/// Every column is filled; `-` stands only where the status has nothing to name.
fn filled(record: &Record<'_>) -> Result<(), String> {
    let named = [
        ("package", record.package),
        ("target", record.target),
        ("features", record.features),
        ("test", record.test),
        ("production", record.production),
        ("assertion", record.assertion),
        ("input", record.input),
        ("expected", record.expected),
        ("control", record.control),
        ("regression", record.regression),
    ];
    for (column, value) in named {
        let needed = match record.status {
            "reviewed" => true,
            "superseded" => column == "regression",
            _ => matches!(column, "input" | "expected" | "regression"),
        };
        if value.trim().is_empty() || (needed && value == "-") {
            return Err(format!("empty field {column}"));
        }
    }
    Ok(())
}

fn asserts(snippet: &str) -> bool {
    lex::words(snippet).iter().any(|token| {
        token.starts_with("assert")
            || matches!(
                token.as_str(),
                "panic" | "expect" | "unwrap_err" | "expect_err" | "unreachable" | "Err"
            )
    })
}

/// The position in the test body where `snippet` runs: its own, or the call of its helper.
fn reached_at(
    sources: &mut Sources,
    target: &Target,
    test: &Test,
    snippet: &str,
) -> Result<usize, String> {
    let lost = || format!("assertion not in the test: {snippet}");
    let Some((helper, inside)) = snippet.split_once("=>") else {
        return lex::position(&test.body, snippet).ok_or_else(lost);
    };
    let (file, name) = helper
        .trim()
        .split_once("::")
        .unwrap_or_else(|| (test.file.as_str(), helper.trim()));
    let body = sources.function(file, name, &target.build)?;
    lex::position(&body, inside.trim()).ok_or_else(lost)?;
    lex::position(&test.body, name)
        .ok_or_else(|| format!("assertion not in the test: it never calls {name}"))
}

/// The assertions are present, can fail, and no early success stands before the first.
fn assertions(
    sources: &mut Sources,
    target: &Target,
    test: &Test,
    listed: &str,
) -> Result<(), String> {
    let mut first = usize::MAX;
    for snippet in listed.split(" ;; ") {
        if !asserts(snippet) {
            return Err(format!("irrelevant assertion, it cannot fail: {snippet}"));
        }
        first = first.min(reached_at(sources, target, test, snippet)?);
    }
    let body = lex::normalized(&test.body);
    if body.windows(2).any(|pair| pair == ["if", "false"]) {
        return Err("an `if false` branch holds evidence".to_owned());
    }
    let early = body.iter().enumerate().take(first).any(|(at, token)| {
        *token == "return"
            && body.get(at + 1).is_none_or(|next| *next != "Err")
            && !sources.ruled_out(&body[..at])
    });
    if early {
        return Err("early return before the assertion".to_owned());
    }
    Ok(())
}

/// Checks the references of one record. `Some` holds whether the target uses libtest.
///
/// # Errors
///
/// The first column that does not hold against the sources.
pub fn check(sources: &mut Sources, record: &Record<'_>) -> Result<Option<bool>, String> {
    filled(record)?;
    if record.status == "superseded" {
        return Ok(None);
    }
    let reviewed = record.status == "reviewed";
    if record.production != "-" {
        sources.production(record.production)?;
    }
    if record.test == "-" {
        return Ok(None);
    }
    // A platform or GPU test is compiled by its own run, so only the reviewed ones are resolved.
    if !reviewed {
        return Ok(None);
    }
    let target = sources.target(record.package, record.target, record.features)?;
    let test = sources.test(&target, record.test)?;
    assertions(sources, &target, &test, record.assertion)?;
    if let Some(control) = record.control.strip_prefix("test:") {
        sources
            .test(&target, control)
            .map_err(|why| format!("positive control {control}: {why}"))?;
    } else if !record.control.starts_with("same:") {
        return Err("the control starts with test: or same:".to_owned());
    }
    Ok(Some(target.libtest))
}

fn status_fits(class: Class, status: &str) -> bool {
    match class {
        Class::Superseded => status == "superseded",
        Class::Owner => matches!(status, "external" | "gap"),
        Class::Required | Class::Unconfirmed => {
            matches!(status, "reviewed" | "external" | "gap")
        }
    }
}

fn demanded(demand: Option<&Demand>, record: &Record<'_>) -> Result<(), String> {
    let Some(demand) = demand.filter(|_| record.status == "reviewed") else {
        return Ok(());
    };
    let listed = lex::words(record.assertion);
    for snippet in demand.assertions.split(" ;; ") {
        if lex::position(&listed, snippet).is_none() {
            return Err(format!("the assertion column lacks the demanded {snippet}"));
        }
    }
    Ok(())
}

fn admit(
    ledger: &mut Ledger,
    record: &Record<'_>,
    id: String,
    libtest: Option<bool>,
    demand: Option<&Demand>,
) {
    match record.status {
        "external" => {
            ledger.external.insert(id);
        }
        "superseded" => {
            ledger.superseded.insert(id);
        }
        "gap" => {
            ledger.gaps.insert(id);
        }
        _ => ledger.reviewed.push(Reviewed {
            id,
            leaf: record.leaf.to_owned(),
            key: record.key.to_owned(),
            package: record.package.to_owned(),
            target: record.target.to_owned(),
            features: record.features.to_owned(),
            test: record.test.to_owned(),
            libtest: libtest.unwrap_or(true),
            demanded: demand.map_or_else(|| "-".to_owned(), |d| d.run.clone()),
        }),
    }
}

/// Audits every record against every scenario and reports all problems together.
///
/// Each problem names the scenario as `leaf/key (label)` and, for a known scenario, the
/// behavior that is left without evidence.
///
/// # Errors
///
/// Every problem of the records.
pub fn audit(
    manifest: &Manifest,
    demands: &Demands,
    records: &str,
    sources: &mut Sources,
) -> Result<Ledger, Vec<String>> {
    let mut ledger = Ledger::default();
    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    for line in records.lines() {
        let record = match parse(line) {
            Ok(record) => record,
            Err(why) => {
                problems.push(why);
                continue;
            }
        };
        let key = (record.leaf.to_owned(), record.key.to_owned());
        let Some(scenario) = manifest.get(&key) else {
            problems.push(format!("unknown scenario {}/{}", record.leaf, record.key));
            continue;
        };
        let id = format!("{}/{} ({})", record.leaf, record.key, scenario.label);
        if !seen.insert(key.clone()) {
            problems.push(format!("duplicate record for {id}"));
            continue;
        }
        if !status_fits(scenario.class, record.status) {
            problems.push(format!(
                "{id}: status {} does not fit the class {:?}",
                record.status, scenario.class
            ));
            continue;
        }
        let demand = demands.get(&key);
        match demanded(demand, &record).and_then(|()| check(sources, &record)) {
            Ok(libtest) => admit(&mut ledger, &record, id, libtest, demand),
            Err(why) => problems.push(format!("{id}: {why} [behavior: {}]", scenario.title)),
        }
    }
    for ((leaf, key), scenario) in manifest {
        if !seen.contains(&(leaf.clone(), key.clone())) {
            problems.push(format!(
                "missing scenario {leaf}/{key} ({}, {}) [behavior: {}]",
                scenario.label, scenario.group, scenario.title
            ));
        }
    }
    if problems.is_empty() {
        Ok(ledger)
    } else {
        Err(problems)
    }
}

/// What a `superseded` record names as its replacement in the control column.
fn replaced_by(manifest: &Manifest, control: &str) -> Result<(), String> {
    if let Some(node) = control.strip_prefix("board:") {
        return if inventory::hex_id(node) {
            Ok(())
        } else {
            Err(format!("{node} is not a board node id"))
        };
    }
    let Some((leaf, key)) = control
        .strip_prefix("record:")
        .and_then(|record| record.split_once('/'))
    else {
        return Err("a superseded record names record:LEAF/KEY or board:ID".to_owned());
    };
    match manifest.get(&(leaf.to_owned(), key.to_owned())) {
        None => Err(format!("the replacing record {leaf}/{key} does not exist")),
        Some(found) if found.class == Class::Superseded => Err(format!(
            "the replacing record {leaf}/{key} is superseded itself"
        )),
        Some(_) => Ok(()),
    }
}

/// The `superseded` records that do not say what replaced their obligation.
///
/// For a ledger that asks more of [`audit`]'s `superseded` status than a sentence: the control
/// column holds `record:LEAF/KEY` (a scenario of the manifest that still stands) or `board:ID`
/// (the board node whose decision removed it).
#[must_use]
pub fn replacements(manifest: &Manifest, records: &str) -> Vec<String> {
    records
        .lines()
        .filter_map(|line| parse(line).ok())
        .filter(|record| record.status == "superseded")
        .filter_map(|record| {
            let why = replaced_by(manifest, record.control).err()?;
            Some(format!("{}/{}: {why}", record.leaf, record.key))
        })
        .collect()
}
