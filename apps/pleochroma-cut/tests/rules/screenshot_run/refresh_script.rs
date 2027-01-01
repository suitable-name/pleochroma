//! The script that refreshes the screenshots says what the screenshot run does.

use pleochroma_cut_test_support::app_source::{app_root, source};
use pleochroma_rules::{Fact, Rel, check_facts, flat};

/// The script that refreshes the screenshots, or `None` outside the workspace.
fn refresh_script() -> Option<String> {
    std::fs::read_to_string(app_root().join("../../scripts/refresh-screens.ps1"))
        .inspect_err(|error| {
            // The runner names the thread after the test.
            pleochroma_cut_test_support::skip::report(
                std::thread::current()
                    .name()
                    .unwrap_or("a refresh script test"),
                &format!("no workspace ({error})"),
            );
        })
        .ok()
}

/// The shot names in the parentheses after "remote choices themselves" in `text`, sorted.
fn kept_local(text: &str) -> Vec<String> {
    let mut names = text
        .split_once("remote choices themselves (")
        .and_then(|(_, after)| after.split_once(')'))
        .map_or_default(|(list, _)| {
            list.split(',')
                .map(|name| name.trim().trim_matches('`').to_owned())
                .collect::<Vec<_>>()
        });
    names.sort();
    names
}

#[test]
fn the_refresh_script_lists_the_local_shots() {
    let Some(script) = refresh_script() else {
        return;
    };
    let comments: Vec<String> = source("tests/ui_screens/main.rs")
        .comments()
        .into_iter()
        .map(|line| line.text)
        .collect();
    let config = source("tests/ui_screens/config.rs").code_and_strings();
    let mut local: Vec<String> = config
        .split_once("const LOCAL_ONLY_SHOTS")
        .and_then(|(_, after)| after.split_once("= ["))
        .and_then(|(_, after)| after.split_once("];"))
        .map_or_default(|(list, _)| {
            list.split('"')
                .skip(1)
                .step_by(2)
                .map(str::to_owned)
                .collect()
        });
    local.sort();
    assert_eq!(local.len(), 5, "{local:?}");
    assert!(local.iter().any(|name| name == "design_render"), "{local:?}");
    check_facts(&[
        Fact {
            row: "local shots of the script",
            file: "scripts/refresh-screens.ps1",
            stated: kept_local(&flat(&script)),
            rel: Rel::Equal,
            code: local.clone(),
        },
        Fact {
            row: "local shots of the header",
            file: "tests/ui_screens/main.rs",
            stated: kept_local(&flat(&comments.join(" "))),
            rel: Rel::Equal,
            code: local,
        },
    ]);
}

#[test]
fn the_refresh_script_has_no_switch_without_effect() {
    let Some(script) = refresh_script() else {
        return;
    };
    for part in [
        "$Gpu",
        "-Gpu",
        ".PARAMETER Gpu",
        "'--features'",
        "remote worker",
    ] {
        assert!(!script.contains(part), "{part}");
    }
    let text = flat(&script);
    for part in [
        "Both runs are built with the `gpu` feature.",
        "an unfinished render included",
    ] {
        assert!(text.contains(part), "{part}");
    }
    match std::fs::read_to_string(app_root().join("../../.cargo/config.toml")) {
        Ok(config) => {
            for head in ["ui-screens = ", "tutorial-videos = "] {
                let alias = config
                    .lines()
                    .find(|line| line.starts_with(head))
                    .unwrap_or_default();
                assert!(alias.contains("gpu"), "{head}{alias:?}");
            }
        }
        Err(error) => eprintln!("no cargo configuration of the workspace, aliases not read: {error}"),
    }
}
