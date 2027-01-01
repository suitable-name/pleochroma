//! Tests of the mirror check itself: on small sources written here and on the real planner
//! header.

use super::{
    Except, desktop_app, live_literals, mirror_problems, parser::tokens, shown_texts,
    text_literals, words,
};
use crate::{
    common::{sources, web_app},
    planner_columns::{FRAME_DESKTOP, FRAME_EXCEPT, FRAME_WEB},
};
use std::fs;

const DESKTOP: &str = r#"
component Bar inherits Rectangle {
    Button { text: "Keep"; hint: "Keeps it."; }
    Button { text: "Drop"; accessible-label: "Drop it"; }
}
"#;

/// The problems of the browser source `browser` against [`DESKTOP`].
fn problems(browser: &str) -> Vec<String> {
    mirror_problems(&[("bar.slint", DESKTOP)], &[browser], &[])
}

const KEEP_HINT_PROBLEM: &str = r#"bar.slint: Button ["Keep"]: hint "Keeps it.""#;

/// A check that collects every quoted text of the file accepts a
/// hint on the wrong button, in a comment or in a branch that never shows.
#[test]
fn a_hint_counts_only_on_its_own_live_control() {
    let other_button = r#"
        component Bar inherits Rectangle {
            Button { text: "Keep"; }
            Button { text: "Drop"; hint: "Keeps it."; accessible-label: "Drop it"; }
        }
    "#;
    assert_eq!(problems(other_button), [KEEP_HINT_PROBLEM]);
    for decoy in [
        r#"// hint: "Keeps it.";"#,
        r#"/* Button { text: "Keep"; hint: "Keeps it."; } */"#,
        r#"if false: Button { text: "Keep"; hint: "Keeps it."; }"#,
        r#"Button { visible: false; text: "Keep"; hint: "Keeps it."; }"#,
    ] {
        let browser = format!(
            r#"component Bar inherits Rectangle {{
                Button {{ text: "Keep"; }}
                Button {{ text: "Drop"; accessible-label: "Drop it"; }}
                {decoy}
            }}"#
        );
        assert_eq!(problems(&browser), [KEEP_HINT_PROBLEM], "{decoy}");
    }
}

/// A changed reader name is named with its control.
#[test]
fn a_changed_accessible_name_is_reported_on_its_control() {
    let browser = r#"
        component Bar inherits Rectangle {
            Button { text: "Keep"; hint: "Keeps it."; }
            Button { text: "Drop"; accessible-label: "Drop this"; }
            Text { text: "Drop it"; }
        }
    "#;
    assert_eq!(
        problems(browser),
        [r#"bar.slint: Button ["Drop"]: accessible-label "Drop it""#]
    );
}

/// The passing controls: captions read from a property or a
/// ternary, and hints carried by a wrapper or by a tooltip beside the caption.
#[test]
fn a_dynamic_caption_and_a_tooltip_wrapper_pass() {
    let dynamic = r#"
        component Bar inherits Rectangle {
            property <string> keep_caption: "Keep";
            Button { text: root.keep-caption; hint: "Keeps it."; }
            Button { text: root.busy ? "Stop" : "Drop"; accessible-label: "Drop it"; }
        }
    "#;
    assert_eq!(problems(dynamic), [] as [String; 0]);
    let wrapped = r#"
        component Bar inherits Rectangle {
            TipBox { hint: "Keeps it."; Button { text: "Keep"; } }
            Button { text: "Drop"; accessible-label: "Drop it"; }
        }
    "#;
    assert_eq!(problems(wrapped), [] as [String; 0]);
    let beside = r#"
        component Bar inherits Rectangle {
            Rectangle {
                Tooltip { text: @markdown("Keeps it."); }
                Text { text: "Keep"; }
            }
            Button { text: "Drop"; accessible-label: "Drop it"; }
        }
    "#;
    assert_eq!(problems(beside), [] as [String; 0]);
    let wrapped_text = beside.replace(
        "Tooltip { text: @markdown(\"Keeps it.\"); }",
        "Tooltip { TooltipText { text: @markdown(\"Keeps it.\"); } }",
    );
    assert_ne!(wrapped_text, beside);
    assert_eq!(problems(&wrapped_text), [] as [String; 0]);
}

/// An exception covers its text on its control only, and a model's
/// struct literals are controls of their own.
#[test]
fn an_exception_covers_one_control_and_records_are_controls() {
    let desktop = r#"
        component Bar inherits Rectangle {
            Button { text: "Keep"; hint: "Not here."; }
            Button { text: "Drop"; hint: "Not here."; }
            Segments { model: [{ label: "Steps", hint: "Old first." }, { label: "Trials", hint: "Kept." }]; }
        }
    "#;
    let browser = r#"
        component Bar inherits Rectangle {
            Button { text: "Keep"; }
            Button { text: "Drop"; }
            Segments { model: [{ label: "Steps", hint: "Kept." }, { label: "Trials", hint: "Old first." }]; }
        }
    "#;
    let except = [Except {
        text: "Not here.",
        control: "Keep",
    }];
    assert_eq!(
        mirror_problems(&[("bar.slint", desktop)], &[browser], &except),
        [
            r#"bar.slint: Button ["Drop"]: hint "Not here.""#,
            r#"bar.slint: {} ["Steps"]: hint "Old first.""#,
            r#"bar.slint: {} ["Trials"]: hint "Kept.""#,
        ]
    );
}

/// The problems of the browser source `browser` against the desktop source `desktop`, both
/// the body of one component.
fn in_a_bar(desktop: &str, browser: &str, except: &[Except<'_>]) -> Vec<String> {
    let bar = |body: &str| format!("component Bar inherits Rectangle {{ {body} }}");
    mirror_problems(&[("bar.slint", &bar(desktop))], &[&bar(browser)], except)
}

/// Each branch of a condition has to be in the browser; a reader of first tokens passes over
/// the value and reports nothing.
#[test]
fn a_text_chosen_by_a_condition_is_compared() {
    let desktop = r#"Button { text: "Solve"; hint: x ? "One" : "Two"; }"#;
    let missing = [r#"bar.slint: Button ["Solve"]: hint "Two""#];
    let one = r#"Button { text: "Solve"; hint: "One"; }"#;
    assert_eq!(in_a_bar(desktop, one, &[]), missing);
    let both = r#"Button { text: "Solve"; hint: y ? "One" : "Two"; }"#;
    assert_eq!(in_a_bar(desktop, both, &[]), [] as [String; 0]);
    let except = [Except {
        text: "Two",
        control: "Solve",
    }];
    assert_eq!(in_a_bar(desktop, one, &except), [] as [String; 0]);
    let elsewhere =
        r#"Button { text: "Solve"; hint: "One"; } Button { text: "Stop"; hint: "Two"; }"#;
    assert_eq!(in_a_bar(desktop, elsewhere, &[]), missing);
}

/// A value and the texts it can show.
struct Shown {
    value: &'static str,
    texts: &'static [&'static str],
}

/// The branches and pieces of a value are shown; conditions and arguments are not.
#[test]
fn the_shown_texts_of_a_value_are_its_branches_and_pieces() {
    let all: &[&str] = &["One", "Two", "Three"];
    let both: &[&str] = &["One", "Two"];
    let cases = [
        Shown { value: r#""One""#, texts: &["One"] },
        Shown { value: r#"a ? "One" : "Two""#, texts: both },
        Shown { value: r#"a ? "One" : b ? "Two" : "Three""#, texts: all },
        Shown { value: r#"a ? b ? "One" : "Two" : "Three""#, texts: all },
        Shown { value: r#"mode == "solid" ? "One" : "Two""#, texts: both },
        Shown { value: r#"(mode == "x") ? "One" : "Two""#, texts: both },
        Shown { value: r#"a ? "One" : mode == "x" ? "Two" : "Three""#, texts: all },
        Shown { value: r#"["One", "Two"][i]"#, texts: both },
        Shown { value: r#"root.count + " tiers""#, texts: &[" tiers"] },
        Shown {
            value: r#"(a ? "One" : "Two") + " more""#,
            texts: &["One", "Two", " more"],
        },
        Shown {
            value: r#""Some " + (a ? "One" : "Two")"#,
            texts: &["Some ", "One", "Two"],
        },
        Shown { value: r#"@markdown("One")"#, texts: &["One"] },
        Shown { value: r#"@markdown("\{root.hint}")"#, texts: &[] },
        Shown { value: r#""\{root.n} mm""#, texts: &[r"\{root.n} mm"] },
        Shown { value: r#"Model.text("key")"#, texts: &[] },
        Shown {
            value: r#"Model.text("key", (b ? "x" : "y")) + " mm""#,
            texts: &[" mm"],
        },
        Shown { value: r#"a ? "" : "Two""#, texts: &["Two"] },
        Shown { value: "root.name", texts: &[] },
        Shown { value: "", texts: &[] },
    ];
    for case in cases {
        assert_eq!(shown_texts(&tokens(case.value)), case.texts, "{}", case.value);
    }
}

/// A hint has to be on the control with one of the captions, also a chosen one.
#[test]
fn a_caption_chosen_by_a_condition_still_names_its_control() {
    let desktop = r#"Button { text: busy ? "Stop" : "Start"; hint: "Runs it."; }"#;
    let on_it = r#"Button { text: "Start"; hint: "Runs it."; } Text { text: "Stop"; }"#;
    assert_eq!(in_a_bar(desktop, on_it, &[]), [] as [String; 0]);
    let on_another = r#"Button { text: "Start"; } Text { text: "Stop"; }
        Button { text: "Other"; hint: "Runs it."; }"#;
    assert_eq!(
        in_a_bar(desktop, on_another, &[]),
        [r#"bar.slint: Button ["Stop", "Start"]: hint "Runs it.""#]
    );
}

/// What stands in an interpolation is code; the words around it are compared.
#[test]
fn the_code_in_an_interpolation_is_no_word() {
    for (text, read) in [
        (r"a \{root.x} b", r"a \{} b"),
        (r#"\{root.a + "}"} mm"#, r"\{} mm"),
        (r"\{f({ a: 1 })}.", r"\{}."),
        (r"\u{2014}", r"\u{2014}"),
        ("plain", "plain"),
        ("", ""),
    ] {
        assert_eq!(words(text), read, "{text}");
    }
    let tip = |text: &str| format!(r#"Tooltip {{ TooltipText {{ text: @markdown("{text}"); }} }}"#);
    let desktop = tip(r"\{root.wait_text}. Click it.");
    let same = tip(r"\{root.wait-text}. Click it.");
    assert_eq!(in_a_bar(&desktop, &same, &[]), [] as [String; 0]);
    let other = tip(r"\{root.wait-text}. Press it.");
    assert_eq!(
        in_a_bar(&desktop, &other, &[]),
        [r#"bar.slint: TooltipText []: text "\{root.wait_text}. Click it.""#]
    );
}

/// A declaration before a component does not swallow the component: its elements are read
/// as elements, not as fields of the struct.
#[test]
fn a_component_after_a_struct_is_read() {
    let source = r#"
        struct Inputs { count: int }
        enum Mode { one, two }
        component Bar inherits Window { title: "Name"; Button { text: "Keep"; hint: "Keeps it."; } }
    "#;
    assert_eq!(
        mirror_problems(&[("bar.slint", source)], &[], &[]),
        [
            r#"bar.slint: Window []: title "Name""#,
            r#"bar.slint: Button []: text "Keep""#,
            r#"bar.slint: Button ["Keep"]: hint "Keeps it.""#,
        ]
    );
}

/// The readers take literals, stop at the closing quote and skip comments.
#[test]
fn the_literal_readers_take_direct_literals() {
    let source = "Text {\n    text: \"Steps\";\n    hint: \"Go\\nBack.\";\n    // title: \"No\";\n    \
                  label: root.name;\n}\n";
    assert_eq!(text_literals(source), ["Steps", "Go\\nBack."]);
    assert_eq!(
        live_literals("A { a: \"one\"; b: \"two\\\"s\" + \"\\{root.x}\"; }"),
        ["one", "two\\\"s", "\\{root.x}"]
    );
}

/// On the real planner frame: moving the Help hint to Close,
/// commenting it out or renaming the Undo button is reported on that button; the files as
/// they are pass.
#[test]
fn the_real_planner_header_is_checked_control_by_control() {
    let (Some(web_app), Some(desktop_app)) = (web_app(), desktop_app()) else {
        return;
    };
    let desktop: Vec<(&str, String)> = FRAME_DESKTOP
        .iter()
        .map(|path| {
            let text = fs::read_to_string(desktop_app.join("ui").join(path))
                .unwrap_or_else(|error| panic!("{path}: {error}"));
            (*path, text)
        })
        .collect();
    let desktop: Vec<(&str, &str)> = desktop
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    let slint = sources(&web_app, "ui", "slint");
    // The problems with the planner header changed by `edit`, the other files as they are.
    let check = |edit: &dyn Fn(&str) -> String| {
        let browser: Vec<String> = FRAME_WEB
            .iter()
            .map(|path| {
                let wanted = format!("ui/{path}");
                let (_, text) = slint
                    .iter()
                    .find(|(relative, _)| *relative == wanted)
                    .unwrap_or_else(|| panic!("the web app has no {wanted}"));
                if wanted == "ui/planner/rough_planner_header.slint" {
                    edit(text)
                } else {
                    text.clone()
                }
            })
            .collect();
        let browser: Vec<&str> = browser.iter().map(String::as_str).collect();
        mirror_problems(&desktop, &browser, FRAME_EXCEPT)
    };
    let replaced = |from: &str, to: &str| {
        check(&|text: &str| {
            assert!(text.contains(from), "the header lacks {from:?}");
            text.replace(from, to)
        })
    };
    let help = "hint: \"Open the manual page on planning a rough.\";";
    let help_problem = "rough_planner_window.slint: KitIconButton [\"Help\"]: hint \
                        \"Open the manual page on planning a rough.\"";
    assert_eq!(replaced(help, help), [] as [String; 0]);
    assert_eq!(replaced(help, &format!("/* {help} */")), [help_problem]);
    // The Help hint moves to the Close button.
    let close = "text: \"Close\";";
    let moved = check(&|text: &str| {
        assert!(text.contains(help) && text.contains(close));
        text.replace(help, "")
            .replace(close, &format!("{close} tooltip{}", &help[4..]))
    });
    assert_eq!(moved, [help_problem]);
    // The renamed button loses its name and both hints the desktop chooses between.
    assert_eq!(
        replaced("label: \"Undo\";", "label: \"Take Back\";"),
        [
            "rough_planner_window.slint: KitIconButton []: label \"Undo\"",
            "rough_planner_window.slint: KitIconButton [\"Undo\"]: hint \"Not while a plan is running.\"",
            "rough_planner_window.slint: KitIconButton [\"Undo\"]: hint \"Take back the last change to the shape. Ctrl+Z does the same.\"",
        ]
    );
}
