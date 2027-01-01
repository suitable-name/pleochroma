//! Self-check of the path-attribute rule, in memory.

use std::fs;

use crate::{Breach, PATH_ATTRIBUTE, Rules, Scan, check_source};

const ON: Rules<'static> = Rules {
    length_extensions: &[],
    thread_spawn: false,
    path_attribute: true,
};

fn found(text: &str) -> Vec<Breach> {
    check_source("src/lib.rs", text.as_bytes(), &ON)
}

fn lines(text: &str) -> Vec<usize> {
    found(text)
        .into_iter()
        .filter(|breach| breach.rule == PATH_ATTRIBUTE)
        .map(|breach| breach.line)
        .collect()
}

/// A module with a path attribute is reported with its line and the attribute text.
#[test]
fn a_module_with_a_path_attribute_is_reported() {
    let text = "mod a;\n#[path = \"gen/x_impl.rs\"]\nmod x;\n";
    let breaches = found(text);
    assert_eq!(breaches.len(), 1);
    assert_eq!(breaches[0].rule, PATH_ATTRIBUTE);
    assert_eq!(breaches[0].line, 2);
    assert_eq!(breaches[0].text, "#[path = \"gen/x_impl.rs\"]");
    assert_eq!(lines("#[cfg(test)]\n#[path=\"t.rs\"]\nmod tests;\n"), [2]);
}

/// The `cfg_attr` form is reported, also over several lines.
#[test]
fn a_cfg_attr_path_is_reported() {
    assert_eq!(
        lines("#[cfg_attr(unix, path = \"unix.rs\")]\nmod sys;\n"),
        [1]
    );
    assert_eq!(
        lines("\n#[cfg_attr(\n    windows,\n    path = \"win.rs\"\n)]\nmod sys;\n"),
        [2]
    );
}

/// The same text in a string, a raw string or a comment is not code.
#[test]
fn path_text_outside_code_is_not_reported() {
    assert_eq!(lines("const S: &str = \"#[path = \\\"x.rs\\\"]\";\n"), []);
    assert_eq!(lines("const S: &str = r#\"#[path = \"x.rs\"]\"#;\n"), []);
    assert_eq!(lines("// #[path = \"x.rs\"]\nfn f() {}\n"), []);
    assert_eq!(lines("/* #[path = \"x.rs\"] */\nfn f() {}\n"), []);
    assert_eq!(
        lines("/// `#[path = \"x.rs\"]` names a file\nfn f() {}\n"),
        []
    );
}

/// A plain module, other attributes and a `path` name that sets nothing are clean.
#[test]
fn plain_modules_and_other_attributes_are_not_reported() {
    assert_eq!(
        lines("mod x;\n#[cfg(test)]\nmod tests;\npub mod y {}\n"),
        []
    );
    assert_eq!(lines("#[cfg_attr(unix, derive(Debug))]\nstruct S;\n"), []);
    assert_eq!(
        lines("#[doc = \"x\"]\nfn f(path: &std::path::Path) {}\n"),
        []
    );
}

/// The standard crate scan has the rule on, a plain `Scan::new` has
/// it off until the caller asks, so a crate's rules test cannot leave it out by scanning the
/// standard roots.
#[test]
fn the_standard_scan_forbids_the_path_attribute() {
    let base = std::env::temp_dir().join(format!("pleochroma-rules-path-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(base.join("src")).expect("create src");
    fs::write(
        base.join("src/lib.rs"),
        "#[path = \"gen/x_impl.rs\"]\nmod x;\n",
    )
    .expect("write lib.rs");
    let rule = |scan: Scan| -> Vec<usize> {
        scan.check()
            .expect("check")
            .into_iter()
            .filter(|breach| breach.rule == PATH_ATTRIBUTE)
            .map(|breach| breach.line)
            .collect()
    };
    assert_eq!(rule(Scan::standard(&base)), [1]);
    assert_eq!(rule(Scan::new(&base).dir("src")), []);
    assert_eq!(
        rule(Scan::new(&base).dir("src").forbid_path_attribute()),
        [1]
    );
    let _ = fs::remove_dir_all(&base);
}

/// A `path` word in a predicate, in an argument of another attribute or in
/// masked text sets no module path. Fails when every word after `cfg_attr` is read as an
/// emitted attribute.
#[test]
fn a_path_word_that_sets_no_module_path_is_not_reported() {
    for text in [
        "#[cfg_attr(path = \"dev\", allow(dead_code))]\nmod ordinary;\n",
        "#[cfg_attr(all(unix, not(path = \"p\")), derive(Debug))]\nstruct S;\n",
        "#[cfg_attr(unix, tool::table(path = \"x\"))]\nmod ordinary;\n",
        "#[cfg_attr(unix, cfg_attr(path = \"a\", inline))]\nfn f() {}\n",
        "#[cfg_attr(unix, doc = \"path = x.rs, ) ] ,\")]\nmod ordinary;\n",
        "#[cfg_attr(unix, /* path = */ inline)]\nfn f() {}\n",
        "#[tool(path = \"x\")]\nmod ordinary;\n",
        "#[cfg(path = \"x\")]\nmod ordinary;\n",
    ] {
        assert_eq!(lines(text), [], "{text}");
    }
}

/// A path that a `cfg_attr` really emits is reported with its file and line,
/// also behind other emitted attributes, nested, and between commented delimiters. Fails when
/// only the first emitted attribute is read.
#[test]
fn an_emitted_path_is_reported_wherever_it_stands_in_the_list() {
    for (text, line) in [
        ("#[path = \"d.rs\"]\nmod d;\n", 1),
        ("#[cfg_attr(unix, inline, path = \"u.rs\")]\nmod sys;\n", 1),
        (
            "mod a;\n#[cfg_attr(unix, allow(dead_code), cfg_attr(windows, path = \"w.rs\"))]\nmod sys;\n",
            2,
        ),
        (
            "\n\n#[cfg_attr(\n    all(unix, not(path = \"p\")), // a ) , comment\n    /* ) , */ derive(Debug),\n    path /* , ) */ = \"x.rs\",\n)]\nmod sys;\n",
            3,
        ),
    ] {
        let breaches: Vec<Breach> = found(text)
            .into_iter()
            .filter(|breach| breach.rule == PATH_ATTRIBUTE)
            .collect();
        assert_eq!(breaches.len(), 1, "{text}");
        assert_eq!(breaches[0].path, "src/lib.rs");
        assert_eq!(breaches[0].line, line, "{text}");
    }
}

/// The rule is off unless the caller turns it on.
#[test]
fn the_rule_is_off_by_default() {
    let text = "#[path = \"x.rs\"]\nmod x;\n";
    let off = check_source("src/lib.rs", text.as_bytes(), &Rules::DEFAULT);
    assert!(off.iter().all(|breach| breach.rule != PATH_ATTRIBUTE));
}
