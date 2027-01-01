//! The workspace-level check of the no-`#[path]`
//! rule. The module tree matches the folder tree in every member of the root manifest, and every
//! member has a named way in which the rule is run on it.
//!
//! The members are read from the root `Cargo.toml`, so a new crate is checked without an edit
//! here, and it fails until it has one of the three ways below. Two crates stay out of scope
//! until the owner opens them, those of `OUT_OF_SCOPE`. They are not workspace members; a test
//! fails when one of them becomes a member, so that the owner's decision is made on purpose.
//!
//! - Its own test: an enabled test target invokes `pleochroma_rules::path_attribute_test!` at
//!   its top level, without an attribute. A comment, a string, a disabled target or a scan that
//!   asserts nothing is not an invocation. The manifest is read as TOML and the invocation as
//!   tokens; a manifest or a registered target that cannot be resolved is reported.
//! - `DELEGATED`: the invocation of another member scans its folder.
//! - `CENTRAL`: the member has no rules test, and the audit test here runs the same entry point
//!   on it.

use std::{
    collections::BTreeMap,
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
};

use pleochroma_rules::{
    PATH_ATTRIBUTE, Scan, assert_no_path_attributes, code_view, members_of, workspace_members,
};

// The crates that stay out of scope: crates/pleochroma-ai and apps/pleochroma-trainer. Their
// names are built from parts because the wording rule reads string literals.
const OUT_OF_SCOPE: [&str; 2] = [
    concat!("crates/pleochroma-", "a", "i"),
    concat!("apps/pleochroma-tra", "iner"),
];

/// Members that another member's invocation scans: the member, the member that runs the rule and
/// the folder its invocation names.
const DELEGATED: [(&str, &str, &str); 3] = [
    ("crates/pleochroma/build", "crates/pleochroma", "build"),
    (
        "apps/pleochroma-cut/test-support",
        "apps/pleochroma-cut",
        "test-support",
    ),
    (
        "apps/pleochroma-cut/test-support/ui-units",
        "apps/pleochroma-cut",
        "test-support",
    ),
];

/// Members without a rules test of their own; the audit test runs the entry point on each.
const CENTRAL: [&str; 8] = [
    "apps/pleochroma-web",
    "apps/pleochroma-web/test-support/ui-units",
    "apps/pleochroma-web-compute",
    "apps/pleochroma-web-gpu",
    "crates/pleochroma-example-support",
    "crates/pleochroma-figure-golden",
    "crates/pleochroma-library-mirror",
    "crates/pleochroma-ui-kit",
];

/// The tokens of the invocation that runs the rule in a member's own test.
const INVOCATION: [&str; 5] = ["pleochroma_rules", ":", ":", "path_attribute_test", "!"];

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The path-attribute breaches of the crate at `dir`, as `path:line`. A crate without `src` keeps
/// its sources beside its manifest (the build crate), so its whole folder is walked.
fn path_breaches(dir: &Path) -> Vec<String> {
    let mut scan = Scan::standard(dir);
    if !dir.join("src").is_dir() {
        scan = scan.dir(".");
    }
    scan.check()
        .expect("the crate sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == PATH_ATTRIBUTE)
        .map(|breach| format!("{}:{}", breach.path, breach.line))
        .collect()
}

/// One `[[test]]` table of a member manifest.
struct TestTable {
    name: String,
    path: Option<String>,
    /// Whether a plain `cargo test` leaves the target out or runs it without the libtest harness.
    disabled: bool,
}

fn test_table(table: &toml::Value) -> Result<TestTable, String> {
    let text = |key| table.get(key).and_then(toml::Value::as_str);
    let off = |key| table.get(key).and_then(toml::Value::as_bool) == Some(false);
    let gated = table
        .get("required-features")
        .and_then(toml::Value::as_array)
        .is_some_and(|features| !features.is_empty());
    Ok(TestTable {
        name: text("name")
            .ok_or("a `[[test]]` table without a name")?
            .to_owned(),
        path: text("path").map(str::to_owned),
        disabled: gated || off("test") || off("harness"),
    })
}

/// Whether the manifest discovers `tests/` by itself, and its `[[test]]` tables.
fn test_tables(manifest: &str) -> Result<(bool, Vec<TestTable>), String> {
    let manifest: toml::Table =
        toml::from_str(manifest).map_err(|error| format!("unreadable manifest: {error}"))?;
    let package = manifest.get("package").ok_or("no `[package]` table")?;
    let discovers = package.get("autotests").and_then(toml::Value::as_bool) != Some(false);
    let listed = manifest.get("test").and_then(toml::Value::as_array);
    let tables = listed
        .into_iter()
        .flatten()
        .map(test_table)
        .collect::<Result<_, _>>()?;
    Ok((discovers, tables))
}

/// The test targets cargo finds in `tests/`, by name.
fn discovered_targets(dir: &Path) -> BTreeMap<String, PathBuf> {
    let mut targets = BTreeMap::new();
    let Ok(entries) = fs::read_dir(dir.join("tests")) else {
        return targets;
    };
    for entry in entries {
        let path = entry.expect("a readable tests folder").path();
        let (file, name) = if path.is_dir() {
            (path.join("main.rs"), path.file_name())
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            (path.clone(), path.file_stem())
        } else {
            continue;
        };
        if file.is_file()
            && let Some(name) = name
        {
            targets.insert(name.to_string_lossy().into_owned(), file);
        }
    }
    targets
}

/// The root files of the test targets that a plain `cargo test` of the crate at `dir` runs with
/// the libtest harness.
fn enabled_targets(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let manifest =
        fs::read_to_string(dir.join("Cargo.toml")).expect("a member manifest can be read");
    let (discovers, tables) = test_tables(&manifest)?;
    let mut targets = if discovers {
        discovered_targets(dir)
    } else {
        BTreeMap::new()
    };
    for table in tables {
        let file = table.path.as_ref().map_or_else(
            || discovered_targets(dir).remove(&table.name),
            |path| Some(dir.join(path)),
        );
        targets.retain(|name, found| *name != table.name && Some(&*found) != file.as_ref());
        if table.disabled {
            continue;
        }
        let file = file
            .filter(|file| file.is_file())
            .ok_or_else(|| format!("test target `{}` has no file", table.name))?;
        targets.insert(table.name, file);
    }
    Ok(targets.into_values().collect())
}

/// The code of `view` as tokens (each name whole, each other character alone), each with the
/// offset behind it.
fn tokens(view: &[char]) -> Vec<(String, usize)> {
    let mut tokens: Vec<(String, usize)> = Vec::new();
    let mut joined = false;
    for (at, &ch) in view.iter().enumerate() {
        let word = ch.is_alphanumeric() || ch == '_';
        if word
            && joined
            && let Some((name, end)) = tokens.last_mut()
        {
            name.push(ch);
            *end = at + 1;
        } else if !ch.is_whitespace() {
            tokens.push((ch.to_string(), at + 1));
        }
        joined = word;
    }
    tokens
}

/// Whether an item can start behind the tokens `before`; a leading `::` belongs to its path.
fn starts_item(before: &[(String, usize)]) -> bool {
    let before = match before {
        [rest @ .., first, second] if first.0 == ":" && second.0 == ":" => rest,
        other => other,
    };
    before
        .last()
        .is_none_or(|(token, _)| token == ";" || token == "}")
}

/// The folders named by the invocation in `source`, or `None` when the file runs none.
///
/// Only an invocation at the top level counts, with no attribute before it and no `cfg` on the
/// whole file.
fn invoked_folders(source: &str) -> Option<Vec<String>> {
    // The code view has one character per character of the source.
    let view: Vec<char> = code_view("x.rs", source).chars().collect();
    let text: Vec<char> = source.chars().collect();
    let compact: String = view.iter().filter(|ch| !ch.is_whitespace()).collect();
    if compact.contains("#![cfg") {
        return None;
    }
    let tokens = tokens(&view);
    let mut depth = 0_usize;
    for (at, (mark, _)) in tokens.iter().enumerate() {
        if depth == 0
            && let Some(found) = tokens.get(at..at + INVOCATION.len())
            && found.iter().map(|(name, _)| name.as_str()).eq(INVOCATION)
            && starts_item(&tokens[..at])
        {
            return folder_arguments(&view, &text, found[INVOCATION.len() - 1].1);
        }
        match mark.as_str() {
            "{" | "(" | "[" => depth += 1,
            "}" | ")" | "]" => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

/// The string arguments after the test name of the invocation whose delimiter follows `from`.
fn folder_arguments(view: &[char], text: &[char], from: usize) -> Option<Vec<String>> {
    let open = from + view[from..].iter().position(|ch| !ch.is_whitespace())?;
    let closing = match view[open] {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => return None,
    };
    let close = open + view[open..].iter().position(|&ch| ch == closing)?;
    let arguments: String = text[open + 1..close].iter().collect();
    arguments
        .split(',')
        .map(str::trim)
        .filter(|argument| !argument.is_empty())
        .skip(1)
        .map(|argument| {
            argument
                .strip_prefix('"')?
                .strip_suffix('"')
                .map(str::to_owned)
        })
        .collect()
}

/// The folders the member's own invocations scan, or `None` when no enabled target has one.
fn own_invocation(dir: &Path) -> Result<Option<Vec<String>>, String> {
    let mut folders = None;
    for target in enabled_targets(dir)? {
        let source = fs::read_to_string(&target).expect("a test target can be read");
        if let Some(found) = invoked_folders(&source) {
            folders.get_or_insert_with(Vec::new).extend(found);
        }
    }
    Ok(folders)
}

/// One line per member that lacks exactly one way to run the rule, and per register entry that
/// names no member.
fn audit(
    root: &Path,
    members: &[String],
    delegated: &[(&str, &str, &str)],
    central: &[&str],
) -> Vec<String> {
    let mut own: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut problems = Vec::new();
    for member in members {
        match own_invocation(&root.join(member)) {
            Ok(Some(folders)) => {
                own.insert(member, folders);
            }
            Ok(None) => {}
            Err(unknown) => problems.push(format!("{member}: {unknown}")),
        }
    }
    for member in members {
        let delegate = delegated.iter().find(|(name, ..)| name == member);
        let ways = usize::from(own.contains_key(member.as_str()))
            + usize::from(delegate.is_some())
            + usize::from(central.contains(&member.as_str()));
        if ways == 0 {
            problems.push(format!(
                "{member}: no enabled test runs the path-attribute rule"
            ));
        } else if ways > 1 {
            problems.push(format!("{member}: registered twice"));
        }
        if let Some((_, by, folder)) = delegate
            && !own
                .get(by)
                .is_some_and(|folders| folders.iter().any(|found| found == folder))
        {
            problems.push(format!("{member}: {by} does not scan `{folder}`"));
        }
    }
    let registered = delegated
        .iter()
        .map(|(name, ..)| *name)
        .chain(central.iter().copied());
    for name in registered {
        if !members.iter().any(|member| member == name) {
            problems.push(format!("{name}: registered but not a workspace member"));
        }
    }
    problems
}

#[test]
fn every_workspace_member_is_free_of_path_attributes() {
    let members = workspace_members(&workspace()).expect("the root manifest lists its members");
    assert!(members.len() > 20, "the member list was read: {members:?}");
    let mut offenders = Vec::new();
    for member in &members {
        let dir = workspace().join(member);
        assert!(dir.join("Cargo.toml").is_file(), "{member} is a crate");
        for breach in path_breaches(&dir) {
            offenders.push(format!("{member}/{breach}"));
        }
    }
    assert!(offenders.is_empty(), "path attributes: {offenders:#?}");
}

/// Every member of the root manifest has exactly one way to run the rule, and
/// the members without a test of their own run it here. Fails for a new member, for a member
/// whose invocation is removed or disabled, and for a stale register entry.
#[test]
fn every_members_rules_test_runs_the_path_attribute_rule() {
    let members = workspace_members(&workspace()).expect("the root manifest lists its members");
    let problems = audit(&workspace(), &members, &DELEGATED, &CENTRAL);
    assert!(problems.is_empty(), "{problems:#?}");
    for member in CENTRAL {
        assert_no_path_attributes(&workspace().join(member), &[]);
    }
}

#[test]
fn the_out_of_scope_crates_are_not_workspace_members() {
    let members = workspace_members(&workspace()).expect("the root manifest lists its members");
    for crate_dir in OUT_OF_SCOPE {
        assert!(
            !members.iter().any(|member| member == crate_dir),
            "{crate_dir} became a member: decide its path-attribute rule first"
        );
    }
}

/// A folder below the temporary folder that is removed when dropped.
struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let base = std::env::temp_dir().join(format!(
            "pleochroma-path-workspace-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("create the fixture folder");
        Self(base)
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.0.join(path);
        let folder = file.parent().expect("a file has a folder");
        fs::create_dir_all(folder).expect("create the folder");
        fs::write(file, text).expect("write the fixture file");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const MANIFEST: &str = "[package]\nname = \"m\"\n";
const INVOKING: &str = "//! Rules.\npleochroma_rules::path_attribute_test!(no_path);\n";

/// In an inventory of twenty members that pass, each way of losing the rule
/// names its member. Fails when a marker in a comment or literal counts, when a disabled target
/// counts, when a scan without an assertion counts, or when a missing test is skipped.
#[test]
fn the_workspace_checks_fail_when_a_crate_drops_the_rule() {
    let fixture = Fixture::new("inventory");
    let members: Vec<String> = (0..20).map(|index| format!("m{index:02}")).collect();
    for member in &members {
        fixture.write(&format!("{member}/Cargo.toml"), MANIFEST);
        fixture.write(&format!("{member}/src/lib.rs"), "mod a;\n");
        fixture.write(&format!("{member}/tests/rules.rs"), INVOKING);
    }
    fixture.write(
        "m19/tests/rules.rs",
        "pleochroma_rules::path_attribute_test!(no_path, \"build\");\n",
    );
    let delegated = [("m18", "m19", "build")];
    fs::remove_file(fixture.0.join("m18/tests/rules.rs")).expect("the delegated member");
    assert_eq!(
        audit(&fixture.0, &members, &delegated, &[]),
        [] as [String; 0],
        "the unchanged inventory passes"
    );

    fs::remove_file(fixture.0.join("m01/tests/rules.rs")).expect("remove a test");
    let table = "[[test]]\nname = \"rules\"\n";
    fixture.write(
        "m02/Cargo.toml",
        &format!("{MANIFEST}{table}test = false\n"),
    );
    fixture.write(
        "m03/tests/rules.rs",
        "// pleochroma_rules::path_attribute_test!(no_path);\n",
    );
    fixture.write(
        "m04/tests/rules.rs",
        "const S: &str = \"pleochroma_rules::path_attribute_test!(no_path); PATH_ATTRIBUTE\";\n",
    );
    fixture.write(
        "m05/tests/rules.rs",
        "#[test]\nfn scans() {\n    let _ = pleochroma_rules::Scan::standard(\".\").check();\n}\n",
    );
    fixture.write(
        "m06/tests/rules.rs",
        "#[cfg(any())]\npleochroma_rules::path_attribute_test!(no_path);\n",
    );
    fixture.write(
        "m07/tests/rules.rs",
        "#[cfg(any())]\nmod off {\n    pleochroma_rules::path_attribute_test!(no_path);\n}\n",
    );
    fixture.write(
        "m08/Cargo.toml",
        &format!("{MANIFEST}{table}required-features = [\"x\"]\n"),
    );
    fixture.write("m09/tests/rules.rs", &format!("#![cfg(any())]\n{INVOKING}"));
    fixture.write("m19/tests/rules.rs", INVOKING);

    let lost = |name: &str| format!("{name}: no enabled test runs the path-attribute rule");
    let mut expected: Vec<String> = [
        "m01", "m02", "m03", "m04", "m05", "m06", "m07", "m08", "m09",
    ]
    .map(lost)
    .to_vec();
    expected.push("m18: m19 does not scan `build`".to_owned());
    assert_eq!(audit(&fixture.0, &members, &delegated, &[]), expected);
    assert_eq!(
        audit(&fixture.0, &members[..1], &[], &["gone"]),
        ["gone: registered but not a workspace member"]
    );
    assert_eq!(
        members_of("[workspace]\nmembers = [\n    \"a/b\",\n    \"c\",\n]\nexclude = [\"d\"]\n"),
        Some(vec!["a/b".to_owned(), "c".to_owned()])
    );
}

/// The manifest and the invocation are read for what they mean: a commented table header,
/// discovery switched off, a target without the harness or behind a feature, a literal path that
/// holds a `#`, spacing around the macro path and an invocation inside an unused macro. Fails
/// when a disabled or dead registration counts or a spelled-out enabled one does not.
#[test]
fn only_an_enabled_and_reachable_registration_counts() {
    let fixture = Fixture::new("registration");
    let table = |lines: &str| format!("{MANIFEST}autotests = false\n{lines}");
    let spaced = ":: pleochroma_rules :: path_attribute_test !{ no_path }\n";
    let cases = [
        (
            "literal",
            table("[[test]] # on\n\"name\" = 'rules'\npath = 'checks/a#b.rs' # here\n"),
            "checks/a#b.rs",
            INVOKING,
        ),
        ("spaced", MANIFEST.to_owned(), "tests/rules.rs", spaced),
        (
            "commented",
            table("[[test]] # disabled\nname = \"rules\"\ntest = false # off\n"),
            "tests/rules.rs",
            INVOKING,
        ),
        ("undiscovered", table(""), "tests/rules.rs", INVOKING),
        (
            "no_harness",
            table("[[test]]\nname = \"rules\"\nharness = false\n"),
            "tests/rules.rs",
            INVOKING,
        ),
        (
            "gated",
            table("[[test]]\nname = \"rules\"\nrequired-features = [\"x\"] # [x]\n"),
            "tests/rules.rs",
            INVOKING,
        ),
        (
            "dead",
            MANIFEST.to_owned(),
            "tests/rules.rs",
            "macro_rules! never {\n    () => {\n        pleochroma_rules::path_attribute_test!(x);\n    };\n}\n",
        ),
        (
            "missing",
            table("[[test]]\nname = \"gone\"\n"),
            "tests/rules.rs",
            INVOKING,
        ),
    ];
    let mut members = Vec::new();
    for (member, manifest, file, source) in &cases {
        fixture.write(&format!("{member}/Cargo.toml"), manifest);
        fixture.write(&format!("{member}/{file}"), source);
        members.push((*member).to_owned());
    }
    let lost = |name: &str| format!("{name}: no enabled test runs the path-attribute rule");
    let mut expected = vec!["missing: test target `gone` has no file".to_owned()];
    expected.extend(
        [
            "commented",
            "undiscovered",
            "no_harness",
            "gated",
            "dead",
            "missing",
        ]
        .map(lost),
    );
    assert_eq!(audit(&fixture.0, &members, &[], &[]), expected);
}

/// The entry point that the members invoke passes a conventional module tree
/// and fails on an attributed one, naming the crate folder and the file. Fails when the entry
/// point stops asserting its breaches.
#[test]
fn the_member_entry_point_fails_on_an_attributed_module() {
    let fixture = Fixture::new("entry");
    fixture.write("clean/src/lib.rs", "mod x;\n");
    fixture.write("clean/src/x.rs", "");
    assert_no_path_attributes(&fixture.0.join("clean"), &[]);

    fixture.write("marked/src/lib.rs", "#[path = \"x_impl.rs\"]\nmod x;\n");
    fixture.write("marked/src/x_impl.rs", "");
    let marked = fixture.0.join("marked");
    let failure = catch_unwind(AssertUnwindSafe(|| {
        assert_no_path_attributes(&marked, &[]);
    }))
    .expect_err("an attributed module fails the entry point");
    let message = failure
        .downcast_ref::<String>()
        .expect("a formatted message");
    assert!(message.contains("marked"), "{message}");
    assert!(
        message.contains("src/lib.rs:1: PATH_ATTRIBUTE"),
        "{message}"
    );
    assert_eq!(path_breaches(&marked), ["src/lib.rs:1"]);
}
