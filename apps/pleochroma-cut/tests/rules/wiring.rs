//! Which part of the app a job belongs to, read from the shipped source.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{SourceText, doc_block, flat};

use super::hits;

/// `form_reset_pulse` blanks the tier form and says nothing else: whatever has to follow
/// another design reads `design_opened_pulse`, which `design_moved` alone raises.
#[test]
fn the_reset_counter_has_no_reader_but_the_tier_form() {
    let ui = sources("ui", "slint");
    let holding: Vec<&str> = ui
        .iter()
        .filter(|source| source.code().contains("form_reset_pulse"))
        .map(SourceText::path)
        .collect();
    assert_eq!(
        holding,
        [
            "ui/components/editor_inspector.slint",
            "ui/components/editor_view.slint",
            "ui/models/editor.slint",
            "ui/models/tier_commit.slint",
        ]
    );

    let model: String = ui
        .iter()
        .filter(|source| source.path() == "ui/models/editor.slint")
        .map(SourceText::code)
        .collect();
    assert!(!model.contains("changed form_reset_pulse"));
    assert_eq!(model.matches("changed design_opened_pulse").count(), 1);

    let in_a_test = "fn f() {}\n#[cfg(test)]\nmod tests {\n    fn f() { m.set_design_opened_pulse(9); }\n}";
    let samples = [
        ("src/a.rs", "fn f() { m.set_design_opened_pulse(1); }"),
        ("src/b.rs", in_a_test),
    ]
    .map(|(path, text)| {
        SourceText::new(path, text)
            .expect("a supported source extension")
            .without_test_items(&["ui-harness"])
    });
    assert_eq!(raisers(&samples), ["src/a.rs"]);

    // The tests of a module raise the counter to stand for an opened design.
    assert_eq!(
        raisers(&production_sources()),
        ["src/gui/editor/design_moved.rs"]
    );
}

/// The paths of the `sources` that raise the counter of opened designs.
fn raisers(sources: &[SourceText]) -> Vec<&str> {
    sources
        .iter()
        .filter(|source| source.code().contains("set_design_opened_pulse("))
        .map(SourceText::path)
        .collect()
}

/// The Color Zoning card follows the design through `design_moved` and nothing beside it.
#[test]
fn every_listener_of_a_moved_design_is_named_once() {
    let moved = source("src/gui/editor/design_moved.rs").without_test_items(&[]);
    let code = moved.code();
    assert_eq!(code.matches("stone_pattern::design_moved(").count(), 1);
    assert_eq!(code.matches("invoke_refresh_stone_pattern(").count(), 0);
}

/// The card is presented by the handler of `refresh_stone_pattern` alone, which `setup` ends
/// with.
#[test]
fn the_card_is_presented_in_two_places() {
    let presents = |path: &str| {
        source(path)
            .without_test_items(&[])
            .code()
            .matches(".present(")
            .count()
    };
    assert_eq!(presents("src/gui/editor/stone_pattern.rs"), 1);
    assert_eq!(presents("src/gui/editor/stone_pattern/typical.rs"), 0);
}

/// The design is copied for a solve in one place, `LiveDesign::of`, and the landing copies no
/// plane list and no tool list.
#[test]
fn an_edit_arms_the_debounce_without_a_copy() {
    let copies = ["design.clone()", "(**design).clone()", "Arc::new(design"];
    let folder = "src/gui/editor/auto_solve/";
    let mut places = Vec::new();
    for source in production_sources() {
        if source.path().starts_with(folder) {
            places.extend(hits("copy_of_the_design", &source, &copies));
        }
    }
    let at: Vec<&str> = places.iter().map(|hit| hit.path.as_str()).collect();
    assert_eq!(at, ["src/gui/editor/auto_solve/scheduling.rs"]);
    let scheduling = source(&format!("{folder}scheduling.rs")).code();
    let of = scheduling
        .split_once("fn of(")
        .and_then(|(_, rest)| rest.split_once("\n    }\n"))
        .map(|(body, _)| body)
        .expect("the constructor of the live design");
    assert!(of.contains("Arc::new(state.design.clone())"));

    let apply = source(&format!("{folder}apply.rs"))
        .without_test_items(&[])
        .code();
    for form in [
        ".tools.clone()",
        ".placements.clone()",
        "planes.as_ref().clone()",
    ] {
        assert!(!apply.contains(form), "apply.rs holds {form}");
    }
}

/// The redraw after a landed solve brings a new stone, so it is no echo, and a standing
/// preview keeps the picture.
#[test]
fn a_landed_solve_draws_a_new_stone_unless_a_preview_stands() {
    let apply = source("src/gui/editor/auto_solve/apply.rs").code();
    let body = |name: &str| {
        apply
            .split_once(name)
            .and_then(|(_, rest)| rest.split_once("\n}\n"))
            .map(|(body, _)| body)
            .expect("the function")
            .to_owned()
    };
    assert!(body("fn landed_redraw(").contains("echo: false"));
    let push = body("fn push_viewport_after_background_solve(");
    assert!(push.contains("keeps_the_stone("));
    assert!(push.contains("landed_redraw("));
}

/// A chip's Cancel runs with no table borrowed, so the Retarget search cancels at once.
#[test]
fn the_retarget_chip_cancels_without_a_timer() {
    let run = source("src/gui/editor/callbacks/retarget_actions/optimize_run.rs").code();
    let body = run
        .split_once("fn enter_job(")
        .and_then(|(_, rest)| rest.split_once("\n}\n"))
        .map(|(body, _)| body)
        .expect("the function that builds the chip");
    assert!(body.contains("cancel_optimize_run("));
    assert!(!body.contains("Timer::single_shot("));

    let activity = source("src/gui/editor/activity.rs");
    assert!(!activity.code().contains("fn invoke("));
}

/// The text of the comments of `file`, on one line.
fn comments_of(file: &SourceText) -> String {
    let text: Vec<String> = file
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    flat(&text.join(" "))
}

/// The comments of the solve, the activity list and the Baseline name what exists.
#[test]
fn the_comments_of_the_solve_name_what_exists() {
    let mut files = sources("src/gui/editor/auto_solve", "rs");
    files.extend(
        [
            "src/gui/editor/activity.rs",
            "src/gui/editor/baseline/worker.rs",
            "src/gui/editor/baseline/state.rs",
            "ui/models/activity.slint",
        ]
        .map(source),
    );
    let stale = [
        "idle replan timer",
        "finish the activity at once",
        "shows on the next refresh",
        "Snapshot compare",
        "Baseline compare",
        "with the hub still borrowed",
        "A sentence for the log",
        "dispatch::apply_background_solve_result",
    ];
    for file in &files {
        let text = comments_of(file);
        for phrase in stale {
            assert!(!text.contains(phrase), "{}: {phrase}", file.path());
        }
    }

    let run = source("src/gui/editor/auto_solve/run.rs");
    let lines: Vec<&str> = run.text().lines().collect();
    let at = lines
        .iter()
        .position(|line| line.contains("fn end("))
        .expect("the function is declared");
    let doc: Vec<&str> = lines[..at]
        .iter()
        .rev()
        .map(|line| line.trim())
        .take_while(|line| line.starts_with("///"))
        .collect();
    assert!(doc.iter().any(|line| line.contains("in the same turn")));

    let activity = source("src/gui/editor/activity.rs");
    let module_doc: String = activity
        .text()
        .lines()
        .filter(|line| line.starts_with("//!"))
        .collect();
    assert!(module_doc.contains("long_jobs::JobTicket"));
    assert!(module_doc.contains("start_external"));
}

/// The comments of the tier actions say that a completed orbit and a group delete are one
/// undo step.
#[test]
fn the_comments_of_the_tier_actions_promise_one_step() {
    let file = source("src/gui/editor/callbacks/tier_actions/tier_crud.rs");
    let comments = comments_of(&file);
    for phrase in [
        "undo step per",
        "its own undo step",
        "one `Edit::RemoveTier` each",
    ] {
        assert!(!comments.contains(phrase), "{}: {phrase}", file.path());
    }
    for item in [
        "pub(super) fn setup_complete_orbit_callback(",
        "pub(super) fn setup_remove_multi_selected_callback(",
    ] {
        let doc = doc_block(file.text(), item).expect("the function has a doc");
        assert!(doc.contains("in one undo step"), "{item}: {doc}");
    }
}

/// The names of the other `setup_` functions that the body of a `setup_..._callback` in `code`
/// calls, one entry per call, each with the function that makes it.
fn foreign_setups(code: &str) -> Vec<(String, String)> {
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut found = Vec::new();
    for (at, _) in code.match_indices("fn setup_") {
        let rest = &code[at + "fn ".len()..];
        let own: String = rest.chars().take_while(|&c| is_name(c)).collect();
        if !own.ends_with("_callback") {
            continue;
        }
        let body = braced_body(rest);
        for (call, _) in body.match_indices("setup_") {
            if body[..call].ends_with(is_name) {
                continue;
            }
            let name: String = body[call..].chars().take_while(|&c| is_name(c)).collect();
            if name != own && body[call + name.len()..].starts_with('(') {
                found.push((own.clone(), name));
            }
        }
    }
    found
}

/// The text from the first opening brace of `code` to the brace that closes it.
fn braced_body(code: &str) -> &str {
    let start = code.find('{').expect("the function has a body");
    let mut depth = 0_usize;
    for (at, c) in code[start..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &code[start..=start + at];
                }
            }
            _ => {}
        }
    }
    &code[start..]
}

/// A `setup_..._callback` of the tier edits registers what its name says and nothing else.
#[test]
fn a_function_named_for_one_callback_registers_no_other() {
    let hub = "fn setup_a_callback(ui: &Window) {\n    ui.on_a(|| {});\n    \
               setup_move_tier_callback(ui);\n}\n";
    let single = "fn setup_b_callback(ui: &Window) {\n    ui.on_b(|| {});\n}\n";
    assert_eq!(
        foreign_setups(hub),
        [(
            "setup_a_callback".to_owned(),
            "setup_move_tier_callback".to_owned()
        )]
    );
    assert_eq!(foreign_setups(single), [] as [(String, String); 0]);

    let code = source("src/gui/editor/callbacks/tier_actions/tier_crud.rs").code();
    let calls = foreign_setups(&code);
    assert!(calls.is_empty(), "{calls:?}");
    let at = code
        .find("fn setup_toggle_detach_callback(")
        .expect("the function is declared");
    let body = braced_body(&code[at..]);
    assert_eq!(body.matches(".on_").count(), 1);
    assert!(body.contains(".on_toggle_detach("));
}

/// The comments of the editor point to the list of the tier callbacks, not to the function that
/// registers Detach.
#[test]
fn no_comment_names_the_old_wiring_hub() {
    let holders = [
        "src/gui/editor/callbacks/tier_actions/tier_crud.rs",
        "src/gui/editor/callbacks/tier_actions/tier_list.rs",
    ];
    for file in sources("src/gui/editor", "rs") {
        if !holders.contains(&file.path()) {
            let text = comments_of(&file);
            assert!(
                !text.contains("setup_toggle_detach_callback"),
                "{}",
                file.path()
            );
        }
    }
    for file in sources("src", "rs") {
        assert!(!file.text().contains("stash_render_ctx"), "{}", file.path());
    }
}

/// The major and minor part of a version text.
fn major_minor(version: &str) -> String {
    version.split('.').take(2).collect::<Vec<_>>().join(".")
}

/// The entries of the lock file for the package `name`.
fn locked<'a>(lock: &'a toml::Table, name: &str) -> Vec<&'a toml::Value> {
    lock["package"]
        .as_array()
        .expect("the lock file lists packages")
        .iter()
        .filter(|package| package["name"].as_str() == Some(name))
        .collect()
}

/// The method that receives files on macOS fits the window system.
///
/// Winit's application delegate has no method for them, so the program adds one. Its crates are
/// those of the window system, winit is the version the way was written for, and the method is
/// added before the event loop runs.
#[test]
fn the_macos_crates_are_those_of_the_window_system() {
    let manifest: toml::Table =
        toml::from_str(include_str!("../../Cargo.toml")).expect("the manifest parses");
    let lock: toml::Table =
        toml::from_str(include_str!("../../../../Cargo.lock")).expect("the lock file parses");
    let macos = &manifest["target"]["cfg(target_os = \"macos\")"]["dependencies"];
    let backend = locked(&lock, "i-slint-backend-winit");
    assert_eq!(backend.len(), 1);
    let used: Vec<&str> = backend[0]["dependencies"]
        .as_array()
        .expect("the backend has dependencies")
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    for name in ["objc2", "objc2-app-kit", "objc2-foundation"] {
        let entry = &macos[name];
        let wanted = entry
            .as_str()
            .or_else(|| entry.get("version").and_then(toml::Value::as_str))
            .expect("the entry names a version");
        let theirs = used
            .iter()
            .find_map(|dependency| dependency.strip_prefix(name)?.strip_prefix(' '))
            .expect("the backend names the version it uses");
        assert_eq!(major_minor(wanted), major_minor(theirs), "{name}");
    }

    let winit: Vec<String> = locked(&lock, "winit")
        .iter()
        .map(|package| major_minor(package["version"].as_str().expect("a version")))
        .collect();
    assert_eq!(
        winit,
        ["0.30"],
        "winit has changed: read how it registers its application delegate and adapt \
         src/gui/macos_open.rs"
    );

    let run = super::settle::body(&source("src/gui/mod.rs"), "fn run_gui_with_args(")
        .expect("the function that runs the window");
    let at = |text: &str| run.find(text).expect("the call stands in run_gui_with_args");
    assert!(at("build_main_window()") < at("macos_open::install()"));
    assert!(at("macos_open::install()") < at("run_event_loop()"));

    let open = source("src/gui/macos_open.rs");
    assert!(!open.text().contains("setDelegate"));
    let spoken = open.code_and_strings();
    for needed in [
        "NSTreatUnknownArgumentsAsOpen",
        "application:openURLs:",
        "hand_over(",
    ] {
        assert!(spoken.contains(needed), "{needed}");
    }
    let lines: Vec<&str> = open.text().lines().collect();
    let mut blocks = 0;
    for (index, line) in open.code().lines().enumerate() {
        if !line.contains("unsafe {") {
            continue;
        }
        blocks += 1;
        let explained = lines[..index]
            .iter()
            .rev()
            .copied()
            .map(str::trim)
            .take_while(|above| above.starts_with("//"))
            .any(|above| above.starts_with("// SAFETY:"));
        assert!(explained, "line {} has no SAFETY comment above it", index + 1);
    }
    assert!(blocks > 0);
}

/// The second half of a color tile comes from the editor crate's `across_colors`, never from a
/// copy in the app.
#[test]
fn the_second_tile_half_has_one_owner() {
    let found: Vec<String> = production_sources()
        .iter()
        .flat_map(|source| hits("second_tile_half", source, &["fn across_colors"]))
        .map(|breach| breach.to_string())
        .collect();
    assert!(
        found.is_empty(),
        "use pleochroma_editor::material::across_colors:\n{}",
        found.join("\n")
    );
}
