//! What the rule must report and what it must let pass, on sources written here.

use super::{
    BTreeSet, Class, Module, Row, Step, inventory, modules, problems,
    rows::{ENVIRONMENT_FOR, LITERAL, SOURCE, STUDIO, TURN},
    silent,
};

const VIEW: &str = "crates/x/src/view.rs";

const MIXED: &str = r#"
pub fn picture<'a>(s: &'a S, camera: &Camera) -> L<'a> {
    s.preset.studio(1.0, 0.0, 0.0).for_viewer(camera.forward)
}
pub fn second(s: &S, camera: &Camera) -> L {
    s.preset
        .studio(2.0, 0.0, 0.0)
        .for_viewer(camera.forward)
}
pub fn figures(s: &S) -> L {
    s.preset.studio(1.0, 0.0, 0.0)
}
// s.preset.studio(9.0).for_viewer(camera.forward)
/* EnvironmentSource::Studio { preset } */
fn note() -> &'static str {
    ".studio( for_viewer( hdr_at("
}
#[cfg(test)]
fn helper(s: &S) -> L {
    s.preset.studio(3.0, 0.0, 0.0)
}
#[cfg(test)]
mod tests {
    fn f(s: &S) {
        s.preset.studio(4.0, 0.0, 0.0).for_viewer(Vec3::X);
    }
}
#[cfg(test)]
mod rig;
"#;

const PICTURE: Step = Step {
    path: VIEW,
    function: "picture",
    expression: ".for_viewer(camera.forward) }",
};
const SECOND: Step = Step {
    path: VIEW,
    function: "second",
    expression: ".for_viewer(camera.forward) }",
};

const TABLE: &[Row] = &[
    Row {
        path: VIEW,
        function: "picture",
        calls: &[(STUDIO, 1), (TURN, 1)],
        class: Class::Picture(&[PICTURE]),
        reason: "a picture",
    },
    Row {
        path: VIEW,
        function: "second",
        calls: &[(STUDIO, 1), (TURN, 1)],
        class: Class::Picture(&[SECOND]),
        reason: "a second picture",
    },
    Row {
        path: VIEW,
        function: "figures",
        calls: &[(STUDIO, 1)],
        class: Class::Fixed,
        reason: "figures",
    },
];

fn read(files: &[(&str, &str)]) -> Vec<Module> {
    let files: Vec<(String, String)> = files
        .iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect();
    modules(&files)
}

fn reported(code: &str, table: &[Row]) -> Vec<String> {
    problems(&read(&[(VIEW, code)]), table)
}

/// Whether one problem holds every one of `parts`.
fn names(problems: &[String], parts: &[&str]) -> bool {
    problems
        .iter()
        .any(|problem| parts.iter().all(|part| problem.contains(part)))
}

#[test]
fn a_mixed_file_gives_exactly_its_production_calls() {
    let spot = "fn spot(s: &S) { s.preset.studio(1.0, 0.0, 0.0); }";
    let read = read(&[
        (VIEW, MIXED),
        ("crates/x/src/view/rig.rs", spot),
        ("crates/x/src/view_tests.rs", spot),
        ("crates/x/src/view/tests.rs", spot),
        ("crates/x/src/tests/view.rs", spot),
    ]);
    let found: Vec<(String, String, &str, usize)> = inventory(&read)
        .into_iter()
        .map(|((path, function, needle), sites)| (path, function, needle, sites.len()))
        .collect();
    let site =
        |function: &str, needle: &'static str| (VIEW.to_owned(), function.to_owned(), needle, 1);
    let mut expected = vec![
        site("figures", STUDIO),
        site("picture", STUDIO),
        site("picture", TURN),
        site("second", STUDIO),
        site("second", TURN),
    ];
    expected.sort();
    assert_eq!(found, expected);
    assert_eq!(problems(&read, TABLE), [] as [String; 0]);
}

#[test]
fn removing_one_of_two_turns_fails_at_that_function() {
    // The first turn at the end of a body is the one of `picture`.
    let cut = MIXED.replacen(".for_viewer(camera.forward)\n}", "\n}", 1);
    assert_ne!(cut, MIXED);
    let problems = reported(&cut, TABLE);
    assert!(
        names(&problems, &["missing site", "fn `picture`"]),
        "{problems:?}"
    );
    assert!(
        names(
            &problems,
            &["fn `picture`", "turned description is missing"]
        ),
        "{problems:?}"
    );
    assert!(!names(&problems, &["fn `figures`"]), "{problems:?}");
    let other = MIXED.replacen(
        "        .for_viewer(camera.forward)\n",
        "        .for_viewer(Vec3::NEG_Z)\n",
        1,
    );
    assert_ne!(other, MIXED);
    let problems = reported(&other, TABLE);
    assert!(
        names(&problems, &["fn `second`", "turned description is missing"]),
        "{problems:?}"
    );
    assert!(!names(&problems, &["fn `picture`"]), "{problems:?}");
}

#[test]
fn a_raw_studio_literal_without_a_row_fails() {
    let code =
        format!("{MIXED}fn rig(preset: P) -> L {{ EnvironmentSource::Studio {{ preset }} }}\n");
    let problems = reported(&code, TABLE);
    assert!(
        names(
            &problems,
            &["extra site without a row", "fn `rig`", LITERAL, VIEW]
        ),
        "{problems:?}"
    );
    assert_eq!(problems.len(), 1, "{problems:?}");
}

#[test]
fn a_helper_routed_to_the_wrong_consumer_fails() {
    const HOST: &str = "fn lit<'a>(scene: &S, camera: &Camera) -> L<'a> {\n\
                        environment_source(scene).for_viewer(camera.forward) }\n\
                        fn frame(scene: &S, camera: &Camera) {\n\
                        trace(environment_for(\n scene,\n camera,\n )); }\n";
    const LIT: Step = Step {
        path: VIEW,
        function: "lit",
        expression: "environment_source(scene).for_viewer(camera.forward) }",
    };
    let table = [
        Row {
            path: VIEW,
            function: "lit",
            calls: &[(SOURCE, 1), (TURN, 1)],
            class: Class::Picture(&[LIT]),
            reason: "the turned light",
        },
        Row {
            path: VIEW,
            function: "frame",
            calls: &[(ENVIRONMENT_FOR, 1)],
            class: Class::Picture(&[
                Step {
                    path: VIEW,
                    function: "frame",
                    expression: "environment_for(scene, camera)",
                },
                LIT,
            ]),
            reason: "a frame",
        },
    ];
    assert_eq!(reported(HOST, &table), [] as [String; 0]);
    let fixed = HOST.replace(
        "environment_for(\n scene,\n camera,\n )",
        "environment_source(scene)",
    );
    let problems = reported(&fixed, &table);
    assert!(
        names(&problems, &["missing site", "fn `frame`", ENVIRONMENT_FOR]),
        "{problems:?}"
    );
    assert!(
        names(
            &problems,
            &["extra site without a row", "fn `frame`", SOURCE]
        ),
        "{problems:?}"
    );
    let other = HOST.replace("scene,\n camera,", "scene,\n &table_up,");
    let problems = reported(&other, &table);
    assert!(
        names(&problems, &["fn `frame`", "turned description is missing"]),
        "{problems:?}"
    );
    assert_eq!(problems.len(), 1, "{problems:?}");
}

#[test]
fn a_stray_turn_in_a_fixed_function_fails() {
    let code = MIXED.replace(
        "pub fn figures(s: &S) -> L {\n    s.preset.studio(1.0, 0.0, 0.0)\n",
        "pub fn figures(s: &S) -> L {\n    s.preset.studio(1.0, 0.0, 0.0).for_viewer(forward)\n",
    );
    assert_ne!(code, MIXED);
    let problems = reported(&code, TABLE);
    assert!(
        names(&problems, &["fn `figures`", "Fixed, yet turns"]),
        "{problems:?}"
    );
    assert!(
        names(
            &problems,
            &["extra site without a row", "fn `figures`", TURN]
        ),
        "{problems:?}"
    );
}

#[test]
fn a_row_without_its_call_fails() {
    let code = MIXED.replace("pub fn figures(", "pub fn renamed(");
    let problems = reported(&code, TABLE);
    assert!(
        names(&problems, &["missing site", "fn `figures`", STUDIO, VIEW]),
        "{problems:?}"
    );
    assert!(
        names(&problems, &["extra site without a row", "fn `renamed`"]),
        "{problems:?}"
    );
    // A scan that reads nothing misses every row.
    let empty = super::problems(&[], TABLE);
    assert!(
        names(&empty, &["missing site", "fn `picture`"]),
        "{empty:?}"
    );
}

#[test]
fn a_member_without_a_call_is_told_from_one_with_a_call() {
    let inner = "apps/a/inner/src/lib.rs";
    let code = "fn f(s: &S) { s.preset.studio(1.0, 0.0, 0.0); }";
    let found = inventory(&read(&[(inner, code)]));
    let members = ["apps/a", "apps/a/inner", "apps/b"];
    assert_eq!(
        silent(&members, &found),
        BTreeSet::from(["apps/a", "apps/b"])
    );
}
