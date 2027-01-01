//! What single scenarios must do so that a broken app is a finding.
//!
//! A scenario runs only with a window; this rule runs in every round.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::{SourceText, squeezed};

use crate::settle::spoken_body;

mod planner;
mod registration;
mod scenario_text;
mod typed;
mod windows;

/// What the code of one function must hold, in this order, and must never hold. `item` "" is the
/// whole file.
struct Held {
    file: &'static str,
    item: &'static str,
    holds: &'static [&'static str],
    never: &'static [&'static str],
}

const fn held(
    file: &'static str,
    item: &'static str,
    holds: &'static [&'static str],
    never: &'static [&'static str],
) -> Held {
    Held {
        file,
        item,
        holds,
        never,
    }
}

/// The forms of a press whose answer nobody reads.
const LOST_PRESSES: [&str; 2] = ["let _ = click_button(", "let _ = press_last"];

const SETUP_BYPASSES: &[&str] = &[
    "if !click(",
    "let _ =",
    "set_new_dialog_open(true)",
    "invoke_template_chosen(",
    "invoke_unsaved_dialog_discard(",
];

const HELD: &[Held] = &[
    held(
        "editor.rs",
        "fn undo(",
        &["press_and_see(", r#""undo-button""#],
        &[],
    ),
    held(
        "editor.rs",
        "fn redo(",
        &["press_and_see(", r#""redo-button""#],
        &[],
    ),
    held(
        "editor.rs",
        "fn open_history_tab(",
        &["press_and_see(", r#""history-pill""#],
        &[],
    ),
    held(
        "editor.rs",
        "fn unsaved_changes_guard(",
        &[
            r#""guard-start""#,
            r#""guard-cancel-button""#,
            r#""guard-discard-button""#,
        ],
        &[],
    ),
    held(
        "editor.rs",
        "fn solve_and_verdict(",
        &[
            "solved_template(",
            "unsolved_problem(",
            r#""unsolved-before-solve""#,
            "press_and_see(",
            r#""solve-button""#,
            "solved_since(",
            r#""solve-masts""#,
        ],
        &[".note("],
    ),
    held(
        "editor.rs",
        "fn editor_click_everything(",
        &["smoke_main(", "try_template("],
        &["let _", "create_template(", "Ok(())"],
    ),
    held(
        "editor.rs",
        "",
        &[],
        &["if !click(", "invoke_duplicate_tier("],
    ),
    held(
        "editor/notice_and_text.rs",
        "fn edit_as_text_round_trip(",
        &["press_and_see(", r#""raw-text-discard-button""#],
        &[],
    ),
    held("editor/notice_and_text.rs", "", &[], &["if !click("]),
    held("editor/setup.rs", "", &[], SETUP_BYPASSES),
    held("editor/setup/tier_list.rs", "", &[], SETUP_BYPASSES),
    held(
        "editor/setup/tier_list.rs",
        "fn duplicate_first_tier(",
        &[
            r#""Actions for Tier 1""#,
            r#"inside_labelled("Tier Actions")"#,
            "reach(",
        ],
        &["invoke_duplicate_tier("],
    ),
    held(
        "dialogs/popups.rs",
        "fn popup_cycle(",
        &[
            r#""popup-opener""#,
            r#""popup-opens""#,
            r#""popup-close-route""#,
            r#""popup-closes""#,
        ],
        &[],
    ),
    held("dialogs/popups.rs", "", &[], &["println!(", "let _ ="]),
    held(
        "dialogs/overlays.rs",
        "fn open_gear_remap(",
        &["invoke_gear_apply(", "gear_remap_problem("],
        &[],
    ),
    held(
        "dialogs/overlays.rs",
        "fn open_material_editor(",
        &["invoke_open_material_editor("],
        &[],
    ),
    held(
        "dialogs/overlays.rs",
        "fn open_metadata_editor(",
        &[
            "invoke_select_diagram(",
            "invoke_open_metadata_editor(",
            "metadata_problem(",
        ],
        &[],
    ),
    held(
        "dialogs/overlays.rs",
        "fn editor_overlays(",
        &["open_gear_remap", "open_material_editor"],
        &[],
    ),
    held(
        "dialogs/overlays.rs",
        "fn library_overlays(",
        &["open_metadata_editor"],
        &[],
    ),
    held(
        "dialogs/overlays.rs",
        "fn decline_the_preview_offer(",
        &[
            "startup_preview_scan_pending()",
            r#""preview-offer""#,
            "invoke_preview_dismiss_offer()",
        ],
        &["from_secs(3)", "tilt"],
    ),
    held(
        "dialogs/overlays.rs",
        "fn dialogs_library_overlays(",
        &["library_designs()", "if !decline_the_preview_offer(ctx)"],
        &[],
    ),
    held(
        "dialogs/job_overlays.rs",
        "fn menu_state(",
        &[
            "pointer_press(",
            "inside_labelled(menu)",
            r#""job-menu-opens""#,
            "sweep_main_at_sizes(",
            "click_backdrop(",
            r#""job-menu-closes""#,
        ],
        &[],
    ),
    held(
        "dialogs/job_overlays.rs",
        "fn jobs_window_states(",
        &[
            "menu_state(",
            "menu_state(",
            "invoke_pause_job(",
            "paused_row_problem(",
            r#""Render Jobs, paused row""#,
        ],
        &[],
    ),
    held("dialogs/job_overlays.rs", "", &[], &["fn press_labelled("]),
    held(
        "explore_faults.rs",
        "fn refused_run(",
        &[
            "let fault = harness_support::refuse_next_thread(",
            "fault.reached()",
        ],
        &[],
    ),
    held(
        "explore_faults.rs",
        "fn refused_run(",
        &["message_mark()", "explore(&model)", "expect_message(mark,"],
        &[],
    ),
    held(
        "explore_faults.rs",
        "fn refused_threads(",
        &[
            r#"refuse_next_thread("paths-sense")"#,
            ".reached()",
            r#"refuse_next_thread("paths-pictures")"#,
            ".reached()",
            r#"refuse_next_thread("paths-detail")"#,
            ".reached()",
        ],
        &[],
    ),
    held(
        "explore_faults.rs",
        "fn refused_threads(",
        &["detail_measured("],
        &[],
    ),
    held("explore_faults.rs", "", &[], &["get_toast_message("]),
    held("drag_cancel.rs", "", &[], &["get_toast_message("]),
    held(
        "dialogs/sweep_use.rs",
        "",
        &["DESIGN_MOVED_ON"],
        &["get_toast_message(", r#""The design has changed since"#],
    ),
    held(
        "cutting_delivery.rs",
        "fn open_held(",
        &["CUTTING_LOADS.block()"],
        &[],
    ),
    held(
        "cutting_delivery.rs",
        "",
        &[],
        &[
            "block_cutting_load(",
            "release_cutting_load(",
            "hold_cutting_design_busy(true)",
        ],
    ),
    held(
        "explore.rs",
        "fn press_known(",
        &["!FORM_LABELS.contains("],
        &[],
    ),
    held(
        "explore.rs",
        "fn answer_form(",
        &[
            r#""Rate Tilt Over ±90°, all tilts""#,
            "get_tilt_rating() == 1",
            r#""Rate Tilt Over ±30°""#,
            "get_tilt_rating() == 0",
        ],
        &[],
    ),
    held("dialogs/confirm.rs", "", &[], &LOST_PRESSES),
    held("dialogs/overlays.rs", "", &[], &LOST_PRESSES),
    held("dialogs/overlays/walking.rs", "", &[], &LOST_PRESSES),
    held("dialogs/sweep_two_tier.rs", "", &[], &LOST_PRESSES),
    held(
        "dialogs/confirm.rs",
        "fn dialogs_first_run_escape(",
        &["welcome_is_up(ctx)", r#"ctx.press("Escape")"#],
        &[],
    ),
    held(
        "dialogs/confirm.rs",
        "fn dialogs_first_run_buttons(",
        &["welcome_is_up(ctx)", r#""Not Now""#],
        &[],
    ),
    held(
        "explore_window.rs",
        "fn split_window_commits(",
        &["split_adds(", r#""paths-split-note""#],
        &["note.is_empty()"],
    ),
    held("own_material.rs", "", &[], &["fn press("]),
    held("own_material/held_save.rs", "", &[], &["fn press("]),
    held(
        "explore_window.rs",
        "fn dismiss_keeps_selection(",
        &[
            "card_ids(",
            "invoke_dismiss(",
            "dismissed_problem(",
            r#""paths-dismissed""#,
            r#""paths-dismiss-selection""#,
            "invoke_show_dismissed()",
            "restored_problem(",
            r#""paths-dismissed-back""#,
            r#""paths-show-dismissed-selection""#,
        ],
        &[],
    ),
    held(
        "crystal_axis_drag.rs",
        "fn drag_second(",
        &[
            "inward(",
            "get_hovered() == 1",
            "follow_problem(",
            r#""second-direction""#,
        ],
        &[],
    ),
    held(
        "dialogs/confirm.rs",
        "fn unsaved_changes_question(",
        &["editor_design_dump()"],
        &[],
    ),
    held(
        "dialogs/confirm.rs",
        "fn window_close_guard(",
        &["editor_design_dump()"],
        &[],
    ),
];

/// What `row` finds wrong in `source`.
fn held_problems(source: &SourceText, row: &Held) -> Vec<String> {
    let at = format!("{} {}", row.file, row.item);
    let text = if row.item.is_empty() {
        Some(source.code_and_strings())
    } else {
        spoken_body(source, row.item)
    };
    let Some(text) = text else {
        return vec![format!("{at}: the item is gone")];
    };
    let text = squeezed(&text);
    let mut problems = Vec::new();
    let mut rest = text.as_str();
    for entry in row.holds {
        let wanted = squeezed(entry);
        match rest.find(&wanted) {
            Some(found) => rest = &rest[found + wanted.len()..],
            None => problems.push(format!("{at}: does not hold {entry:?} in this order")),
        }
    }
    for entry in row.never {
        if text.contains(&squeezed(entry)) {
            problems.push(format!("{at}: holds {entry:?}"));
        }
    }
    problems
}

/// A label that a scenario presses: as the scenario writes it, and as the Slint file does.
struct Pressed {
    scenario: &'static str,
    label: &'static str,
    drawn: &'static str,
    drawn_in: &'static str,
}

/// A label that the scenario writes as the Slint file does.
const fn same(scenario: &'static str, label: &'static str, drawn_in: &'static str) -> Pressed {
    Pressed {
        scenario,
        label,
        drawn: label,
        drawn_in,
    }
}

const PRESSED: &[Pressed] = &[
    same(
        "editor/setup.rs",
        "File",
        "editor_command_bar/file_menu.slint",
    ),
    same(
        "editor/setup.rs",
        "New Design...",
        "editor_command_bar/file_menu.slint",
    ),
    same("editor/setup.rs", "Create", "new_design_dialog.slint"),
    same("editor/setup.rs", "Discard", "app/window_dialogs.slint"),
    same("editor.rs", "Undo", "editor_command_bar/edit_groups.slint"),
    same("editor.rs", "Redo", "editor_command_bar/edit_groups.slint"),
    same("editor.rs", "History", "editor_inspector/tab_pills.slint"),
    same("editor.rs", "Cancel", "confirm_action_dialog.slint"),
    same("editor.rs", "Discard", "app/window_dialogs.slint"),
    same(
        "editor/notice_and_text.rs",
        "Discard Edits",
        "raw_text_dialog.slint",
    ),
    same("editor.rs", "Solve", "editor_command_bar/edit_groups.slint"),
    Pressed {
        scenario: "editor/setup/tier_list.rs",
        label: "Actions for Tier 1",
        drawn: "Actions for Tier ",
        drawn_in: "editor_tier_table/tier_table_row.slint",
    },
    same(
        "editor/setup/tier_list.rs",
        "Duplicate this tier, inserted right after it (Ctrl+D).",
        "editor_tier_table/tier_row_actions.slint",
    ),
    same("dialogs/popups.rs", "Filters", "header.slint"),
    same("dialogs/popups.rs", "Details", "editor_status_strip.slint"),
    same(
        "dialogs/popups.rs",
        "Close Details",
        "editor_log_popup.slint",
    ),
    same(
        "dialogs/job_overlays.rs",
        "More actions",
        "render_jobs/job_row_menu.slint",
    ),
    same(
        "dialogs/job_overlays.rs",
        "Job Actions",
        "render_jobs/job_row_menu.slint",
    ),
    same(
        "dialogs/job_overlays.rs",
        "Copy to Materials",
        "render_jobs/job_row_menu.slint",
    ),
    same(
        "dialogs/job_overlays.rs",
        "Compute",
        "render_jobs/jobs_panel.slint",
    ),
    same(
        "dialogs/job_overlays.rs",
        "Compute for Jobs",
        "render_jobs/jobs_panel.slint",
    ),
    same(
        "dialogs/job_overlays.rs",
        "Local Only",
        "render_jobs/jobs_panel.slint",
    ),
    same(
        "dialogs/job_overlays.rs",
        "Resume",
        "render_jobs/job_row.slint",
    ),
    same(
        "explore.rs",
        "Look at This Design",
        "editor_inspector/paths_view.slint",
    ),
    same(
        "explore.rs",
        "Explore Paths",
        "editor_inspector/paths_view.slint",
    ),
    same("explore.rs", "Quick", "editor_inspector/paths_view.slint"),
    same(
        "explore.rs",
        "Standard",
        "editor_inspector/paths_view.slint",
    ),
    same(
        "explore.rs",
        "Thorough",
        "editor_inspector/paths_view.slint",
    ),
    same(
        "explore.rs",
        "Rate Tilt Over ±30°",
        "editor_inspector/paths_view.slint",
    ),
    same(
        "explore.rs",
        "Rate Tilt Over ±90°, all tilts",
        "editor_inspector/paths_view.slint",
    ),
    same(
        "explore.rs",
        "Add Facets",
        "editor_inspector/paths_view.slint",
    ),
    same(
        "explore.rs",
        "Keep Meet Points",
        "editor_inspector/paths_view.slint",
    ),
    same("dialogs/confirm.rs", "Not Now", "welcome_dialog.slint"),
];

/// What is wrong with the label of `row`, given the scenario and the Slint file.
fn label_problems(row: &Pressed, scenario: &SourceText, slint: &SourceText) -> Vec<String> {
    let writes = |source: &SourceText, wanted: &str| {
        source
            .literals()
            .iter()
            .any(|literal| literal.text == wanted)
    };
    let mut problems = Vec::new();
    if !writes(scenario, row.label) {
        problems.push(format!("{} does not press {:?}", row.scenario, row.label));
    }
    if !writes(slint, row.drawn) {
        problems.push(format!("{} draws no {:?}", row.drawn_in, row.drawn));
    }
    if !row.label.starts_with(row.drawn) {
        problems.push(format!("{:?} is not {:?}", row.label, row.drawn));
    }
    problems
}

fn sample(path: &str, text: &str) -> SourceText {
    SourceText::new(path, text).expect("a source sample")
}

fn scenario_source(file: &str) -> SourceText {
    source(&format!("tests/ui_harness/scenarios/{file}"))
}

/// One sample for [`held_problems`].
struct HeldCase {
    text: &'static str,
    item: &'static str,
    holds: &'static [&'static str],
    expected: &'static [&'static str],
}

const fn held_case(text: &'static str, expected: &'static [&'static str]) -> HeldCase {
    HeldCase {
        text,
        item: "fn run(",
        holds: &["send(", ".finish()"],
        expected,
    }
}

#[test]
fn every_scenario_keeps_its_judgement() {
    const ORDER: &str = r#"a.rs fn run(: does not hold ".finish()" in this order"#;
    let cases = [
        held_case("fn run() { x.send(a); b.finish(); }", &[]),
        held_case("fn run() { x.send(a); b\n.finish(); }", &[]),
        held_case("fn run() { b.finish(); x.send(a); }", &[ORDER]),
        held_case("fn run() { x.send(a); /* b.finish() */ }", &[ORDER]),
        held_case(
            "fn run() { x.send(a); b.finish(); pump(5); }",
            &[r#"a.rs fn run(: holds "pump(""#],
        ),
        held_case(
            "fn run() { x.send(a); b.finish(); } fn other() { pump(5); }",
            &[],
        ),
        held_case("fn walk() {}", &["a.rs fn run(: the item is gone"]),
        HeldCase {
            text: "fn run() { x.send(a); b.finish(); }",
            item: "",
            holds: &[],
            expected: &[],
        },
        HeldCase {
            text: "fn run() { x.send(a); b.finish(); } fn other() { pump(5); }",
            item: "",
            holds: &[],
            expected: &[r#"a.rs : holds "pump(""#],
        },
    ];
    for case in cases {
        let row = held("a.rs", case.item, case.holds, &["pump("]);
        assert_eq!(
            held_problems(&sample("a.rs", case.text), &row),
            case.expected,
            "{}",
            case.text
        );
    }

    let problems: Vec<String> = HELD
        .iter()
        .chain(planner::HELD)
        .chain(windows::HELD)
        .chain(typed::HELD)
        .flat_map(|row| held_problems(&scenario_source(row.file), row))
        .collect();
    assert_eq!(problems, [] as [String; 0]);
}

/// One sample for [`label_problems`].
struct LabelCase {
    scenario: &'static str,
    slint: &'static str,
    label: &'static str,
    drawn: &'static str,
    expected: &'static [&'static str],
}

const fn undo_case(
    scenario: &'static str,
    slint: &'static str,
    expected: &'static [&'static str],
) -> LabelCase {
    LabelCase {
        scenario,
        slint,
        label: "Undo",
        drawn: "Undo",
        expected,
    }
}

/// The angle presets' button is named by a label binding, rather than a full literal in Slint.
fn presses_typical_values(route: &str, mounted: &str, menu: &str) -> bool {
    let route = squeezed(route);
    let mounted = squeezed(mounted);
    let menu = squeezed(menu);
    [
        r#"let typical = harness_routes::control::Control::named("Typical Values").inside_component("TierAngleRows");"#,
        r#"driving::scroll_to(ctx.app, "EditorInspector", typical)?;"#,
        "driving::press(ctx.app, typical).map(Some)",
    ].into_iter().try_fold(route.as_str(), |rest, call| {
        rest.split_once(&squeezed(call)).map(|(_, tail)| tail)
    }).is_some()
        && mounted.contains(&squeezed(r#"label: "Typical";"#))
        && mounted.contains(&squeezed("presets: SliderModel.angle_presets("))
        && menu.contains(&squeezed(r#"accessible-label: root.label + " Values";"#))
        && menu.contains(&squeezed("accessible-role: AccessibleRole.button;"))
}

#[test]
fn the_labels_the_editor_scenarios_press_are_drawn() {
    const PRESS: &str = r#"fn f() { press("Undo"); }"#;
    const DRAWN: &str = r#"B { text: "Undo"; }"#;
    const NOT_DRAWN: &[&str] = &[r#"a.slint draws no "Undo""#];
    let cases = [
        undo_case(PRESS, DRAWN, &[]),
        undo_case(PRESS, r#"B { text: "Undo Edit"; }"#, NOT_DRAWN),
        undo_case(PRESS, r#"// "Undo""#, NOT_DRAWN),
        undo_case("fn f() { }", DRAWN, &[r#"a.rs does not press "Undo""#]),
        LabelCase {
            scenario: r#"fn f() { press("Actions for Tier 1"); }"#,
            slint: r#"B { text: "Actions for Tier " + 1; }"#,
            label: "Actions for Tier 1",
            drawn: "Actions for Tier ",
            expected: &[],
        },
        LabelCase {
            scenario: r#"fn f() { press("Redo"); }"#,
            slint: DRAWN,
            label: "Redo",
            drawn: "Undo",
            expected: &[r#""Redo" is not "Undo""#],
        },
    ];
    for case in cases {
        let row = Pressed {
            scenario: "a.rs",
            label: case.label,
            drawn: case.drawn,
            drawn_in: "a.slint",
        };
        let problems = label_problems(
            &row,
            &sample("a.rs", case.scenario),
            &sample("a.slint", case.slint),
        );
        assert_eq!(problems, case.expected, "{} {}", case.scenario, case.slint);
    }

    let problems: Vec<String> = PRESSED
        .iter()
        .flat_map(|row| {
            label_problems(
                row,
                &scenario_source(row.scenario),
                &source(&format!("ui/components/{}", row.drawn_in)),
            )
        })
        .collect();
    assert_eq!(problems, [] as [String; 0]);

    let scenario = scenario_source("dialogs/popups.rs");
    let angle = source("ui/components/editor_inspector/tier_form_tab/angle_rows.slint");
    let slider = source("ui/components/value_slider.slint");
    let route = spoken_body(&scenario, "fn perform(").expect("the popup press");
    let mounted = spoken_body(&angle, "PresetMenu {").expect("the angle preset instance");
    let menu = spoken_body(&slider, "component PresetMenu inherits").expect("the preset menu");
    assert!(presses_typical_values(&route, &mounted, &menu));
    assert!(!presses_typical_values(
        &route.replace("press(ctx.app, typical)", "press(ctx.app, other)"),
        &mounted,
        &menu
    ));
    assert!(!presses_typical_values(
        &route,
        &mounted.replace("Typical", "Other"),
        &menu
    ));
    assert!(!presses_typical_values(
        &route,
        &mounted,
        &menu.replace(" Values", " Choices")
    ));
}
