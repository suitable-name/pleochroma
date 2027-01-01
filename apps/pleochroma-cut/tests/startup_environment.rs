//! The process environment is written by two calls, both at the start of `main` before any
//! thread exists: the graphics driver workaround and the saved UI scale.
//!
//! Slint offers no scale-factor entry (the backend reads `SLINT_SCALE_FACTOR` when it creates
//! the first window), so the write stays; what the test pins is the order that makes it sound.

use pleochroma_cut_test_support::app_source::{
    block, flat_code, production_sources, source, sources,
};
use pleochroma_rules::{SourceText, code_identifiers, squeezed};

/// The two conditions of a build that can use the RADV workaround stand together once, in
/// `USABLE`, which every other place reads.
#[test]
fn one_constant_answers_for_this_build() {
    let code = source("src/gui/radv_workaround.rs")
        .without_test_items(&[])
        .code_and_strings();
    for (text, count) in [
        ("cfg!(feature = \"gpu\")", 1),
        // `USABLE` and `process_is_running`.
        ("cfg!(target_os = \"linux\")", 2),
        ("set_available(USABLE)", 1),
        // The declaration, `apply_at_startup`, the model and twice in the adapter watch.
        ("USABLE", 5),
    ] {
        assert_eq!(code.matches(text).count(), count, "{text}");
    }
}

/// A restart is handed the open design's file right when the window is allowed to close, and
/// opening a plain file records it.
#[test]
fn the_close_hands_the_open_file_to_the_restart() {
    let close = source("src/gui/window_close.rs").code();
    let call = "note_open_design(native_io::open_design_file())";
    let stopped = "self.stopped.set(true);";
    assert_eq!(close.matches(call).count(), 1);
    let after = close.find(stopped).expect("the close stops the window") + stopped.len();
    let at = close.find(call).expect("the close hands the file over");
    assert_eq!(close[after..at].trim(), "super::radv_workaround::");
    let open = source("src/gui/editor/native_io/open_commit.rs").code();
    assert_eq!(open.matches("set_opened_from(").count(), 1);
}

/// The pipeline cache folder follows the one rule of the renderer: `main.rs` has no copy of
/// it and reads no folder variable itself.
#[test]
fn the_program_asks_the_shared_cache_folder() {
    let code = source("src/main.rs").code();
    assert!(code.contains("platform_cache_dir"));
    assert!(
        !code.contains("fn platform_cache_dir"),
        "main.rs has its own cache folder rule"
    );
    assert!(
        !code.contains("env::var_os("),
        "main.rs reads an environment variable itself"
    );
}

/// The lines of `source` that name `set_var` or `remove_var` in code.
fn environment_writes(source: &SourceText) -> Vec<usize> {
    code_identifiers(source.path(), source.text())
        .into_iter()
        .filter(|(_, word)| word == "set_var" || word == "remove_var")
        .map(|(line, _)| line)
        .collect()
}

#[test]
fn only_the_two_start_up_steps_write_the_environment() {
    let samples: [(&str, &[usize]); 5] = [
        (
            "use std::env::set_var;\nfn f() { unsafe { set_var(\"A\", \"b\") } }",
            &[1, 2],
        ),
        ("unsafe { std::env::remove_var(\"A\") };", &[1]),
        ("// set_var(\"A\")", &[]),
        ("let s = \"set_var\";", &[]),
        ("model.set_variant_index(1);", &[]),
    ];
    for (text, lines) in samples {
        let sample = SourceText::new("a.rs", text).expect("a Rust sample");
        assert_eq!(environment_writes(&sample), lines, "{text}");
    }

    let shipped = production_sources();
    let writers: Vec<&str> = shipped
        .iter()
        .flat_map(|file| environment_writes(file).into_iter().map(move |_| file.path()))
        .collect();
    assert_eq!(writers, ["src/gui/preferences.rs"]);

    let scale = block(
        "src/gui/preferences.rs",
        "pub unsafe fn apply_saved_ui_scale()",
    );
    assert!(
        scale.contains("std::env::set_var(\"SLINT_SCALE_FACTOR\", factor)"),
        "the write is outside apply_saved_ui_scale: {scale}"
    );

    let entry = "gpu_driver::apply(";
    let calls: usize = shipped
        .iter()
        .map(|file| file.code().matches(entry).count())
        .sum();
    assert_eq!(calls, 1);
    let driver = block(
        "src/gui/radv_workaround.rs",
        "pub unsafe fn apply_at_startup(",
    );
    assert_eq!(driver.matches(entry).count(), 1, "{driver}");
}

/// What breaks the order of the start-up in the body of `main`.
fn order_problems(body: &str) -> Vec<String> {
    const WRITES: [&str; 2] = ["apply_at_startup(", "apply_saved_ui_scale("];
    const LATER: [&str; 3] = [
        "install_tracing_subscriber(",
        "enable_gpu_pipeline_cache(",
        "run_gui_with_args(",
    ];
    let code = SourceText::new("main.rs", body)
        .expect("a Rust body")
        .code();
    let mut problems: Vec<String> = LATER
        .iter()
        .filter(|later| !code.contains(*later))
        .map(|later| format!("main does not call `{later}`"))
        .collect();
    let mut last_write = 0;
    for write in WRITES {
        let found: Vec<usize> = code.match_indices(write).map(|(at, _)| at).collect();
        if found.len() != 1 {
            problems.push(format!("`{write}` is called {} times", found.len()));
        }
        let Some(&at) = found.last() else {
            continue;
        };
        last_write = last_write.max(at);
        for later in LATER {
            if code.find(later).is_some_and(|before| before < at) {
                problems.push(format!("`{write}` runs after `{later}`"));
            }
        }
    }
    for word in ["thread::", "spawn", "start_thread"] {
        if code[..last_write].contains(word) {
            problems.push(format!("`{word}` stands before the last write"));
        }
    }
    problems
}

#[test]
fn the_environment_is_written_before_any_thread_starts() {
    let main = block("src/main.rs", "fn main()");
    assert_eq!(order_problems(&main), [] as [String; 0]);

    let radv = "let r = unsafe { a::apply_at_startup(&args) };";
    let scale = "unsafe { p::apply_saved_ui_scale() };";
    let tracing = "install_tracing_subscriber(x);";
    let cache = "enable_gpu_pipeline_cache();";
    let run = "run_gui_with_args(&args)";
    let body = [radv, scale, tracing, cache, run].join(" ");
    let cases: [(String, &[&str]); 10] = [
        (body.clone(), &[]),
        (
            [scale, tracing, radv, cache, run].join(" "),
            &["`apply_at_startup(` runs after `install_tracing_subscriber(`"],
        ),
        (
            [radv, scale, scale, tracing, cache, run].join(" "),
            &["`apply_saved_ui_scale(` is called 2 times"],
        ),
        (
            [radv, tracing, cache, run].join(" "),
            &["`apply_saved_ui_scale(` is called 0 times"],
        ),
        (
            format!("std::thread::sleep(d); {body}"),
            &["`thread::` stands before the last write"],
        ),
        (
            [radv, "s.spawn(f);", scale, tracing, cache, run].join(" "),
            &["`spawn` stands before the last write"],
        ),
        ([radv, scale, "s.spawn(f);", tracing, cache, run].join(" "), &[]),
        (format!("// spawn\n{body}"), &[]),
        (
            [radv, scale, tracing, cache].join(" "),
            &["main does not call `run_gui_with_args(`"],
        ),
        (body, &[]),
    ];
    for (text, problems) in cases {
        assert_eq!(order_problems(&text), problems, "{text}");
    }
}

#[test]
fn the_scale_test_answers_like_the_standard_runner() {
    let main = block("tests/startup_scale.rs", "fn main() -> ExitCode");
    for part in [
        "TestArgs::parse(",
        ".runs(NAME)",
        "skip::report(NAME,",
        "catch_unwind(check)",
        "result_text(NAME, Outcome::FilteredOut)",
        "Outcome::Failed",
        "ExitCode::FAILURE",
    ] {
        assert!(main.contains(part), "{part}: {main}");
    }
    let code = source("tests/startup_scale.rs").code_and_strings();
    assert!(!code.contains("starts_with('-')"), "main reads the options itself");
}

/// The panic hook starts no thread and touches no environment variable when it is set, so it
/// stands before every step that reads a file.
#[test]
fn the_panic_log_is_ready_before_any_file_is_read() {
    let main = block("src/main.rs", "fn main()");
    assert_eq!(main.matches("install_panic_logger();").count(), 1);
    let hook = main
        .find("install_panic_logger();")
        .expect("main installs the panic hook");
    for later in [
        "answer_if_requested(",
        "apply_at_startup(",
        "apply_saved_ui_scale(",
        "install_tracing_subscriber(",
    ] {
        let at = main
            .find(later)
            .unwrap_or_else(|| panic!("main calls {later}"));
        assert!(hook < at, "the panic hook must be installed before {later}");
    }
}

/// `text` without any white space and without the comma after a last argument: rustfmt breaks
/// the call chains over several lines.
fn unwrapped(text: &str) -> String {
    squeezed(text).replace(",)", ")")
}

/// The window has one entry, and no comment names another.
#[test]
fn the_program_has_one_entry_into_the_window() {
    let gui = source("src/gui/mod.rs").code();
    assert_eq!(gui.matches("pub fn run_gui_with_args(").count(), 1);
    assert!(!gui.contains("pub fn main("));
    assert!(!gui.contains("pub fn run_gui("));
    let main = source("src/main.rs").code();
    assert_eq!(main.matches("run_gui_with_args(").count(), 1);

    for file in sources("src", "rs") {
        let comments = comment_text(&file);
        for (at, name) in comments.match_indices("run_gui") {
            assert!(
                comments[at + name.len()..].starts_with("_with_args"),
                "{} names `run_gui`",
                file.path()
            );
        }
    }
}

/// The comments of `file` as one text.
fn comment_text(file: &SourceText) -> String {
    file.comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Comments of the window wiring do not describe code that is not there.
#[test]
fn the_wiring_comments_name_what_is_there() {
    for path in [
        "src/gui/mod.rs",
        "src/gui/main_window.rs",
        "src/gui/main_window/state.rs",
        "src/gui/main_window/callbacks.rs",
        "src/gui/material_reference/designs.rs",
    ] {
        let comments = comment_text(&source(path));
        let comments = comments.split_whitespace().collect::<Vec<_>>().join(" ");
        for gone in [
            "MainWindow::run",
            "binary entry point",
            "window-close callbacks",
            "checks the persisted material choice",
            "restored view modes",
            "[`designs_for`]",
        ] {
            assert!(!comments.contains(gone), "{path} says {gone:?}");
        }
    }
    let first = source("src/gui/mod.rs")
        .comments()
        .into_iter()
        .next()
        .expect("mod.rs has a comment");
    assert!(!first.text.contains("refresh_diagram_list"), "{}", first.text);
}

/// Every stage of the window that can fail has its sentence, and `main` shows it and ends with a
/// failure code.
#[test]
fn every_error_of_the_window_reaches_the_message() {
    let run = unwrapped(&block("src/gui/mod.rs", "pub fn run_gui_with_args("));
    let ended = "Pleochroma Cut had to close. The window system ended with an error.";
    for stage in [
        "build_main_window().context(\"Pleochroma Cut could not start. The main window could \
         not be prepared.\")",
        ".show().context(\"Pleochroma Cut could not start. The main window could not be \
         shown.\")",
        "run_event_loop().context(ENDED)",
        ".hide().context(ENDED)",
        &format!("const ENDED: &str = \"{ended}\";"),
    ] {
        assert!(run.contains(&unwrapped(stage)), "{stage}");
    }
    assert!(flat_code("src/main.rs").contains("fn main() -> ExitCode {"));
    let main = unwrapped(&block("src/main.rs", "fn main()"));
    assert_eq!(main.matches("startup_failure::tell(").count(), 1);
    assert_eq!(main.matches("ExitCode::FAILURE").count(), 2);
}

/// A restart has one caller, which returns its error to `main` after the window's state and the
/// connections are released.
#[test]
fn a_refused_restart_is_no_log_line() {
    let gui = source("src/gui/mod.rs").code();
    assert_eq!(gui.matches("restart_process(").count(), 1);
    for file in sources("src", "rs") {
        assert!(
            !file.code().contains("report_restart_failure"),
            "{}",
            file.path()
        );
    }
    let run = block("src/gui/mod.rs", "pub fn run_gui_with_args(");
    let at = |call: &str| run.find(call).unwrap_or_else(|| panic!("{call} is there"));
    assert!(at("release_window_state()") < at("close_idle_connections()"));
    assert!(at("close_idle_connections()") < at("restart_if_asked("));
    let last = &run[at("restart_if_asked(")..];
    assert!(
        unwrapped(last).ends_with("restart_process(args,&restart)})"),
        "the restart is the last expression: {last}"
    );
}
