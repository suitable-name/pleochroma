use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
};

use super::{CommentRules, RealNames, assert_comment_rules, comment_breaches, named_by_a_board};
use crate::{Allow, Breach, FORBIDDEN_NAME, HISTORY, WORK_ITEM_ID};

/// A folder below the temporary folder that is removed when dropped.
struct Tree(PathBuf);

impl Tree {
    fn new(name: &str) -> Self {
        let base = std::env::temp_dir().join(format!(
            "pleochroma-comment-scan-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("create the folder");
        Self(base)
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().expect("a file has a folder")).expect("create");
        fs::write(file, text).expect("write the file");
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const IEEE: &[RealNames] = &[RealNames {
    under: "",
    words: &["IEEE-754"],
    reason: "a standard",
}];

const UNUSED: &[RealNames] = &[RealNames {
    under: "",
    words: &["IEEE-754", "LED-B3"],
    reason: "a standard and a lamp",
}];

const NO_REASON: &[RealNames] = &[RealNames {
    under: "",
    words: &["IEEE-754"],
    reason: " ",
}];

const IDS: &str = "Cargo.toml\t1\nsrc/lib.rs\t1\nsrc/seen_w1_tests.rs\t1\ntools/run.sh\t1\n";
const OLD: &str = "ui/a.slint\t1\n";

const STAYS: &[Allow] = &[Allow {
    path: "README.md",
    rule: HISTORY,
    text: concat!("Rows an older ", "build stored are read."),
    reason: "says which stored data is read",
}];

const fn rules(
    dirs: &'static [&'static str],
    names: &'static [RealNames],
    stays: &'static [Allow],
    ids: (&'static str, usize),
    history: (&'static str, usize),
) -> CommentRules {
    CommentRules {
        dirs,
        names,
        stays,
        ids,
        history,
        forbidden: ("", 0),
    }
}

fn failure(base: &Path, rules: &CommentRules) -> String {
    catch_unwind(AssertUnwindSafe(|| assert_comment_rules(base, rules)))
        .expect_err("the check fails")
        .downcast_ref::<String>()
        .expect("a formatted message")
        .clone()
}

fn places(breaches: &[Breach]) -> Vec<(&str, usize, &str)> {
    breaches
        .iter()
        .map(|hit| (hit.path.as_str(), hit.line, hit.rule))
        .collect()
}

#[test]
fn a_crate_is_read_with_its_names_and_folders() {
    let tree = Tree::new("crate");
    let lane = concat!("se", "en_w1_tests");
    tree.write(
        "src/lib.rs",
        concat!("/// VA-", "14: a tag.\n/// Uses IEEE-754.\n"),
    );
    tree.write(&format!("src/{lane}.rs"), "//! Tests.\n");
    tree.write("ui/a.slint", concat!("// The old ", "code drew twice.\n"));
    tree.write("tools/run.sh", concat!("# the refusals (CC", "-14)\n"));
    tree.write(
        "README.md",
        concat!("Rows an older ", "build stored are read.\n"),
    );
    tree.write(
        "Cargo.toml",
        concat!("# (BLD", "-2)\nname = \"GC", "-12\"\n"),
    );
    let name_of_file = format!("src/{lane}.rs");
    let all = [
        ("Cargo.toml", 1, WORK_ITEM_ID),
        ("README.md", 1, HISTORY),
        ("src/lib.rs", 1, WORK_ITEM_ID),
        (name_of_file.as_str(), 1, WORK_ITEM_ID),
        ("tools/run.sh", 1, WORK_ITEM_ID),
        ("ui/a.slint", 1, HISTORY),
    ];

    let case = rules(&["tools", "ui"], IEEE, &[], ("", 0), ("", 0));
    let (breaches, problems) = comment_breaches(&tree.0, &case).expect("read");
    assert_eq!(places(&breaches), all);
    assert_eq!(problems, [] as [String; 0]);
    assert!(
        breaches
            .iter()
            .any(|hit| hit.text == format!("the name of the file: {lane}"))
    );

    let case = rules(&[], IEEE, &[], ("", 0), ("", 0));
    let (breaches, _) = comment_breaches(&tree.0, &case).expect("read");
    assert_eq!(places(&breaches), all[..4]);

    let case = rules(&["tools", "ui"], UNUSED, &[], ("", 0), ("", 0));
    let (_, problems) = comment_breaches(&tree.0, &case).expect("read");
    assert_eq!(problems, ["no use for the name LED-B3 below "]);

    let case = rules(&["tools", "ui"], NO_REASON, &[], ("", 0), ("", 0));
    let (_, problems) = comment_breaches(&tree.0, &case).expect("read");
    assert_eq!(problems, ["no reason for the names below : IEEE-754"]);

    let case = rules(&["tools", "ui"], IEEE, STAYS, (IDS, 4), (OLD, 1));
    assert_comment_rules(&tree.0, &case);

    let case = rules(&["tools", "ui"], IEEE, STAYS, ("", 0), (OLD, 1));
    let message = failure(&tree.0, &case);
    assert!(
        message.contains(concat!("src/lib.rs:1: WORK_ITEM_ID: /// VA-", "14: a tag.")),
        "{message}"
    );
    for file in ["Cargo.toml", name_of_file.as_str(), "tools/run.sh"] {
        assert!(message.contains(file), "{message}");
    }

    let case = rules(&["tools", "ui"], IEEE, STAYS, (IDS, 3), (OLD, 1));
    let message = failure(&tree.0, &case);
    assert!(message.contains("it only shrinks"), "{message}");

    let gone = tree.0.join("gone");
    let case = rules(&["tools", "ui"], IEEE, &[], ("", 0), ("", 0));
    assert!(failure(&gone, &case).contains("gone"));
    let empty = Tree::new("empty");
    let case = rules(&[], &[], &[], ("", 0), ("", 0));
    assert!(failure(&empty.0, &case).contains("no source file found below"));
}

#[test]
fn file_names_of_boards_are_found_and_technical_names_are_not() {
    let lane = concat!("se", "en");
    let by_lane = format!("src/db/sqlite/{lane}_ra_31_tests.rs");
    let folder = format!("tests/rules/{lane}.rs");
    let rows: [(&str, Option<String>); 15] = [
        ("tests/l2_vc.rs", Some("l2_vc".to_owned())),
        ("tests/doc_facts/t1.rs", Some("t1".to_owned())),
        (&folder, Some(lane.to_owned())),
        (&by_lane, Some(format!("{lane}_ra_31_tests"))),
        ("src/material/pattern/ce12_tests.rs", Some("ce12_tests".to_owned())),
        ("tests/gui_screens/gui_pages_pga2/clock.rs", Some("gui_pages_pga2".to_owned())),
        ("tests/gui_screens/evidence_t7d_prep.rs", Some("evidence_t7d_prep".to_owned())),
        ("src/native/tests/f32_bits.rs", None),
        ("src/optics/raytracer/environment/spectral/d65_table.rs", None),
        ("src/coordinator/tests/e2e.rs", None),
        ("tests/win32_and_workflows.rs", None),
        ("src/renderer/shaders/transport_bounce/07b_bounce_phases_types.wgsl", None),
        ("src/unseen.rs", None),
        ("src/table1234.rs", None),
        ("", None),
    ];
    for (path, expected) in &rows {
        assert_eq!(named_by_a_board(path), expected.as_deref(), "{path}");
    }
}

#[test]
fn the_scan_of_a_crate_finds_a_name_that_is_given_up() {
    let tree = Tree::new("names");
    let name = concat!("girdle ", "diameter");
    let hyphen = concat!("girdle-", "diameter");
    tree.write(
        "src/lib.rs",
        &format!(
            "/// The design's {name}.\n/// The design's girdle\n/// diameter, in mm.\n\
             let girdle_diameter_mm = 1;\n/// `girdle_diameter_mm` and `{name}`\n\
             x.expect(\"a {name} gives millimeters\");\n/// the girdle width\n"
        ),
    );
    tree.write(
        "ui/a.slint",
        &format!("// the same {hyphen} rule\ntext <=> root.{hyphen}-mm;\n"),
    );
    tree.write("README.md", concat!("The girdle ", "diameter is typed.\n"));
    tree.write(
        "tests/a.rs",
        &format!("const A: &str = \"Model.{hyphen}-mm\";\n"),
    );
    let (breaches, _) = comment_breaches(&tree.0, &rules(&["ui"], &[], &[], ("", 0), ("", 0)))
        .expect("read");
    assert_eq!(
        places(&breaches),
        [
            ("README.md", 1, FORBIDDEN_NAME),
            ("src/lib.rs", 1, FORBIDDEN_NAME),
            ("src/lib.rs", 2, FORBIDDEN_NAME),
            ("src/lib.rs", 6, FORBIDDEN_NAME),
            ("tests/a.rs", 1, FORBIDDEN_NAME),
            ("ui/a.slint", 1, FORBIDDEN_NAME),
        ]
    );
    assert!(breaches.iter().all(|hit| hit.text.ends_with("(say: girdle width)")));

    let text: &'static str = String::leak(format!(
        "const A: &str = \"Model.{hyphen}-mm\"; (say: girdle width)"
    ));
    let stays: &'static [Allow] = Box::leak(Box::new([Allow {
        path: "tests/a.rs",
        rule: FORBIDDEN_NAME,
        text,
        reason: "the name of a property",
    }]));
    let rows = "README.md\t1\nsrc/lib.rs\t3\nui/a.slint\t1\n";
    let mut case = rules(&["ui"], &[], stays, ("", 0), ("", 0));
    case.forbidden = (rows, 5);
    assert_comment_rules(&tree.0, &case);
    case.forbidden = (rows, 4);
    assert!(failure(&tree.0, &case).contains("it only shrinks"));
}
