//! Capture workspace regressions independent of the UI or video recorder.
//!
//! This is the root of the `tutorial_capture_workspace` test target (Cargo.toml). The capture
//! files, the debug model, the held pointer, the vertical pass and their own tests live in
//! `pleochroma-cut-test-support`, the one crate the video harness and this target share.
//!
//! Screenshot verification behavior uses the same module as the screenshot runner.

mod ui_screens {
    pub mod verification;
}

mod tutorial_capture_workspace {
    mod screenshot_verification;
}

use pleochroma_cut_test_support::{
    app_source::sources,
    capture_files::{CaptureFiles, Category},
    debug_model::{self, Event, Header, Record},
    held_pointer,
    test_root::TestRoot,
};
use pleochroma_net::atomic_write::refuse_hard_links_in;
use pleochroma_rules::SourceText;
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::Barrier,
};

#[test]
fn a_record_cut_short_carries_the_error_of_the_run() {
    let first = {
        let mut record = Record::new(Some(1), "step", "First".to_owned(), 0);
        record.finished = true;
        record
    };
    let click = Event::Pointer {
        label: "C1".into(),
        kind: "click",
        window: "main".into(),
        at: (10.0, 20.0),
        detail: String::new(),
        target: None,
        under: String::new(),
    };
    let boom = || Some("panic: boom".to_owned());
    let heading_ends = |record: &Record, ending: &str| {
        let text = debug_model::markdown(&Header::default(), std::slice::from_ref(record), None);
        let heading = text
            .lines()
            .find(|line| line.starts_with("## "))
            .unwrap_or_else(|| panic!("no heading in {text}"));
        assert!(heading.ends_with(ending), "{heading}");
    };

    let mut step = Record::new(Some(2), "step", "Second".to_owned(), 500);
    step.events = vec![Event::Route("palette".into()), click];
    step.close(boom(), 900);
    let done = [first, step];
    let text = debug_model::markdown(&Header::default(), &done, None);
    for wanted in [
        "## Step 2: Second (FAILED)",
        "C1 click in main at (10, 20)",
        "- result: FAILED: panic: boom",
        "0.5 s to 0.9 s",
    ] {
        assert!(text.contains(wanted), "{wanted}: {text}");
    }
    let line = debug_model::journal_line(&done[1]);
    assert!(line.contains("\"error\":\"panic: boom\""), "{line}");
    assert!(line.contains("\"result\":\"failed\""), "{line}");

    let mut setup = Record::new(None, "setup", "Setup".to_owned(), 0);
    setup.close(boom(), 900);
    heading_ends(&setup, "(FAILED)");

    let mut tail = Record::new(None, "tail", "Tail".to_owned(), 0);
    tail.events = vec![Event::Route("palette".into())];
    tail.close(boom(), 900);
    heading_ends(&tail, "(not finished)");
    assert_eq!(tail.error, None);

    for kind in ["step", "tail"] {
        let mut fine = Record::new(None, kind, "Fine".to_owned(), 0);
        fine.close(None, 900);
        heading_ends(&fine, "(ok)");
    }
}

#[test]
fn same_label_captures_preserve_other_runs_and_legacy_directories() {
    let output = TestRoot::new();
    let debug = output.path().join("debug");
    let previous = debug.join("same-label");
    fs::create_dir_all(&previous).unwrap();
    let sentinel = previous.join("steps.json");
    fs::write(&sentinel, b"previous capture").unwrap();

    let simultaneous = Barrier::new(2);
    let (interrupted, completed) = std::thread::scope(|scope| {
        let interrupted = scope.spawn(|| {
            simultaneous.wait();
            let mut capture =
                CaptureFiles::reserve(output.path(), Category::Debug, "same-label").unwrap();
            capture
                .create("01-before-main.png")
                .unwrap()
                .write_all(b"partial image")
                .unwrap();
            // The run stops before writing any step log.
            debug.join(capture.run_name())
        });
        let completed = scope.spawn(|| {
            simultaneous.wait();
            let mut capture =
                CaptureFiles::reserve(output.path(), Category::Debug, "same-label").unwrap();
            capture.append_log("steps.journal.jsonl", b"one\n").unwrap();
            capture.append_log("steps.journal.jsonl", b"two\n").unwrap();
            capture.publish_log("steps.json", b"finished").unwrap();
            debug.join(capture.run_name())
        });
        (interrupted.join().unwrap(), completed.join().unwrap())
    });

    assert_ne!(interrupted, completed);
    assert_eq!(fs::read(&sentinel).unwrap(), b"previous capture");
    assert_eq!(
        fs::read(interrupted.join("01-before-main.png")).unwrap(),
        b"partial image"
    );
    assert_eq!(fs::read(completed.join("steps.json")).unwrap(), b"finished");
    assert_eq!(
        fs::read(completed.join("steps.journal.jsonl")).unwrap(),
        b"one\ntwo\n"
    );
    assert!(!completed.join("steps.json.tmp").exists());
    assert!(!interrupted.join("steps.json").exists());
    assert_eq!(
        fs::read_to_string(completed.join("owned-files.txt"))
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["owned-files.txt", "steps.journal.jsonl", "steps.json"]
    );
}

/// A finished log is put in place without a hard link, and every refusal leaves the files and
/// the manifest as they were.
#[test]
fn a_log_is_published_on_every_drive_and_replaces_nothing() {
    let output = TestRoot::new();
    let mut capture = CaptureFiles::reserve(output.path(), Category::Debug, "log").unwrap();
    let directory = output.path().join("debug").join(capture.run_name());
    let links = refuse_hard_links_in(&directory);

    capture.publish_log("steps.md", b"done").unwrap();
    assert_eq!(fs::read(directory.join("steps.md")).unwrap(), b"done");
    capture
        .append_log("steps.journal.jsonl", b"one\n")
        .unwrap();

    for (name, kind) in [
        ("steps.md", ErrorKind::AlreadyExists),
        ("steps.journal.jsonl", ErrorKind::AlreadyExists),
        ("../out.md", ErrorKind::InvalidInput),
    ] {
        let refused = capture.publish_log(name, b"x").map_err(|error| error.kind());
        assert_eq!(refused, Err(kind), "{name}");
    }
    assert_eq!(fs::read(directory.join("steps.md")).unwrap(), b"done");
    assert_eq!(
        fs::read(directory.join("steps.journal.jsonl")).unwrap(),
        b"one\n"
    );
    assert_eq!(
        fs::read_to_string(directory.join("owned-files.txt")).unwrap(),
        "owned-files.txt\nsteps.md\nsteps.journal.jsonl\n"
    );
    assert_eq!(
        entries(&directory),
        ["owned-files.txt", "steps.journal.jsonl", "steps.md"]
    );
    assert!(!output.path().join("debug").join("out.md").exists());
    assert!(links.refused() > 0);
}

#[test]
fn capture_writes_refuse_unmanaged_files_and_traversal() {
    let output = TestRoot::new();
    assert!(matches!(
        CaptureFiles::reserve(output.path(), Category::Failures, "../sentinel"),
        Err(error) if error.kind() == ErrorKind::InvalidInput
    ));
    let mut capture =
        CaptureFiles::reserve(output.path(), Category::Failures, "same-label").unwrap();
    let directory = output.path().join("failures").join(capture.run_name());
    let sentinel = directory.join("main.png");
    fs::write(&sentinel, b"unmanaged").unwrap();

    assert!(
        matches!(capture.create("main.png"), Err(error) if error.kind() == ErrorKind::AlreadyExists)
    );
    assert!(matches!(
        capture.publish_log("main.png", b"would overwrite"),
        Err(error) if error.kind() == ErrorKind::AlreadyExists
    ));
    assert!(matches!(
        capture.create("../outside.png"),
        Err(error) if error.kind() == ErrorKind::InvalidInput
    ));
    assert_eq!(fs::read(&sentinel).unwrap(), b"unmanaged");
    assert_eq!(
        fs::read_to_string(directory.join("owned-files.txt")).unwrap(),
        "owned-files.txt\n"
    );
    assert!(!output.path().join("failures").join("outside.png").exists());
}

#[cfg(unix)]
#[test]
fn aliased_debug_folder_is_refused_before_writing() {
    let output = TestRoot::new();
    let elsewhere = TestRoot::new();
    let sentinel = elsewhere.path().join("sentinel");
    fs::write(&sentinel, b"unmanaged").unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), output.path().join("debug")).unwrap();

    assert!(matches!(
        CaptureFiles::reserve(output.path(), Category::Debug, "same-label"),
        Err(error) if error.kind() == ErrorKind::InvalidInput
    ));
    assert_eq!(fs::read(&sentinel).unwrap(), b"unmanaged");
    assert_eq!(entries(elsewhere.path()).len(), 1);
}

/// The files of the video harness and of what it shares with the app.
fn harness_files() -> Vec<SourceText> {
    ["tests/tutorial_videos", "test-support/src", "src/harness_kit"]
        .into_iter()
        .flat_map(|dir| sources(dir, "rs"))
        .collect()
}

/// No video-harness file builds a diagnostic from the blocked word or the screen text.
#[test]
fn no_harness_file_prints_the_blocked_word_or_text() {
    fn check(source: &SourceText, found: &mut Vec<String>) {
        if source.text().contains("private_hit")
            || source
                .text()
                .contains(&["({word:", "?}): {text:", "?}"].concat())
        {
            found.push(source.path().to_owned());
        }
    }
    let mut found = Vec::new();
    // The screenshot harness has the same rule; it also never formats `{text:?}` or `{word:?}`.
    let screens = sources("tests/ui_screens", "rs");
    for source in harness_files().iter().chain(&screens) {
        check(source, &mut found);
    }
    for source in &screens {
        let direct = source
            .path()
            .strip_prefix("tests/ui_screens/")
            .is_some_and(|name| !name.contains('/'));
        if direct && (source.text().contains("{text:?}") || source.text().contains("{word:?}")) {
            found.push(source.path().to_owned());
        }
    }
    assert!(found.is_empty(), "private text echoed in: {found:?}");
}

/// A pointer gesture releases after a failed move, so the next action never meets a held
/// button; the move's error is still returned.
#[test]
fn a_failed_move_between_press_and_release_still_releases_the_pointer() {
    let mut log: Vec<&str> = Vec::new();
    let failed: Result<(), String> = held_pointer::held(
        &mut log,
        |log| log.push("press"),
        |log| {
            log.push("move");
            Err("glide failed".to_owned())
        },
        |log| log.push("release"),
    );
    assert_eq!(failed, Err("glide failed".to_owned()));
    assert_eq!(log, ["press", "move", "release"]);

    let mut log: Vec<&str> = Vec::new();
    let value = held_pointer::held(
        &mut log,
        |log| log.push("press"),
        |log| {
            log.push("move");
            Ok(7)
        },
        |log| log.push("release"),
    );
    assert_eq!(value, Ok(7));
    assert_eq!(log, ["press", "move", "release"]);
}

/// The release is drop-based, so a panic in the gesture body releases the pointer too.
#[test]
fn a_panic_between_press_and_release_still_releases_the_pointer() {
    let mut log: Vec<&str> = Vec::new();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = held_pointer::held(
            &mut log,
            |log| log.push("press"),
            |log| -> Result<(), String> {
                log.push("move");
                panic!("the gesture body panics");
            },
            |log| log.push("release"),
        );
    }));
    assert!(outcome.is_err());
    assert_eq!(log, ["press", "move", "release"]);
}

/// The journal takes one line per finished record, and the lines read
/// back as the `steps` of the final `steps.json` (journal recovery equals the final output);
/// the final logs are published atomically, once.
#[test]
fn the_journal_lines_read_back_as_the_final_steps() {
    let header = Header::default();
    let mut first = Record::new(Some(1), "step", "First".to_owned(), 0);
    first.finished = true;
    first.events = vec![
        Event::Route("palette".to_owned()),
        Event::Keys("ctrl+z".to_owned()),
    ];
    let mut second = Record::new(Some(2), "step", "Second".to_owned(), 5);
    second.error = Some("failed".to_owned());
    let done = [first, second];

    let output = TestRoot::new();
    let mut capture = CaptureFiles::reserve(output.path(), Category::Debug, "journal").unwrap();
    let directory = output.path().join("debug").join(capture.run_name());
    let mut sizes = Vec::new();
    for record in &done {
        capture
            .append_log(
                "steps.journal.jsonl",
                debug_model::journal_line(record).as_bytes(),
            )
            .unwrap();
        sizes.push(
            fs::metadata(directory.join("steps.journal.jsonl"))
                .unwrap()
                .len(),
        );
    }
    // An entry costs its own line, whatever the journal holds already.
    assert_eq!(sizes[0], debug_model::journal_line(&done[0]).len() as u64);
    assert_eq!(
        sizes[1] - sizes[0],
        debug_model::journal_line(&done[1]).len() as u64
    );
    // A run that stops here has no steps.json yet, but its journal is complete.
    assert!(!directory.join("steps.json").exists());

    let journal = fs::read_to_string(directory.join("steps.journal.jsonl")).unwrap();
    let recovered: Vec<serde_json::Value> = journal
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let json = debug_model::json_text(&header, &done, None);
    capture.publish_log("steps.json", json.as_bytes()).unwrap();
    let final_log: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(directory.join("steps.json")).unwrap()).unwrap();
    assert_eq!(final_log["steps"].as_array().unwrap(), &recovered);
    assert!(!directory.join("steps.json.tmp").exists());
    assert!(capture.publish_log("steps.json", b"again").is_err());
}

/// The step log renders the finished records and the open one from
/// borrows (no per-step copy of the whole log): the open record is appended after the finished
/// ones, in `steps.md` and in `steps.json`, and every event kind is written.
#[test]
fn the_step_log_appends_the_open_record_to_the_finished_ones() {
    let header = Header::default();
    let mut first = Record::new(Some(1), "step", "First".to_owned(), 0);
    first.finished = true;
    first.before = Some(debug_model::GuideState::default());
    first.events = vec![
        Event::Keys("ctrl+z".to_owned()),
        Event::Text("typed text".to_owned()),
        Event::Route("palette".to_owned()),
        Event::Pointer {
            label: "Solve".to_owned(),
            kind: "click",
            window: "main".to_owned(),
            at: (10.0, 20.0),
            detail: String::new(),
            target: Some("Solve button".to_owned()),
            under: String::new(),
        },
        Event::Lookup {
            kind: "label",
            wanted: "Solve".to_owned(),
            found: None,
            repeats: 2,
        },
        Event::Check {
            label: "badge".to_owned(),
            expected: "ok".to_owned(),
            observed: "ok".to_owned(),
            ok: true,
        },
    ];
    let open = Record::new(Some(2), "step", "Second".to_owned(), 5);
    assert!(open.is_empty() && !first.is_empty());
    let done = [first];

    let without = debug_model::markdown(&header, &done, None);
    let with = debug_model::markdown(&header, &done, Some(&open));
    assert!(with.starts_with(&without) && with.len() > without.len());
    assert!(with[without.len()..].contains("Step 2: Second"), "{with}");
    for line in [
        "open=false",
        "keys ctrl+z",
        "route: palette",
        "NOT FOUND",
        "-> ok",
    ] {
        assert!(without.contains(line), "{line}");
    }
    let steps = |text: &str| {
        let value: serde_json::Value = serde_json::from_str(text).unwrap();
        value["steps"].as_array().unwrap().len()
    };
    assert_eq!(steps(&debug_model::json_text(&header, &done, None)), 1);
    assert_eq!(
        steps(&debug_model::json_text(&header, &done, Some(&open))),
        2
    );
    assert_eq!(debug_model::utc_text(0), "1970-01-01 00:00:00 UTC");
}

/// The sorted names of the entries of `directory`.
fn entries(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// One finished run of `id` with a picture; returns the name of its folder.
fn picture_run(output: &Path, category: Category, id: &str) -> String {
    let mut capture = CaptureFiles::reserve(output, category, id).unwrap();
    capture.create("01-before-main.png").unwrap();
    capture.run_name().to_owned()
}

/// `names`, sorted.
fn sorted(names: &[&str]) -> Vec<String> {
    let mut names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    names.sort();
    names
}

#[test]
fn a_new_run_keeps_the_newest_three_of_its_id() {
    let output = TestRoot::new();
    let debug = output.path().join("debug");
    let legacy = debug.join("same-label");
    fs::create_dir_all(&legacy).unwrap();
    fs::write(legacy.join("steps.json"), b"previous capture").unwrap();
    let other = picture_run(output.path(), Category::Debug, "same-label-two");
    let failure = picture_run(output.path(), Category::Failures, "same-label");

    let mut runs = Vec::new();
    for _ in 0..3 {
        runs.push(picture_run(output.path(), Category::Debug, "same-label"));
    }
    assert_eq!(
        entries(&debug),
        sorted(&["same-label", &other, &runs[0], &runs[1], &runs[2]])
    );
    for _ in 0..2 {
        runs.push(picture_run(output.path(), Category::Debug, "same-label"));
    }

    assert_eq!(
        entries(&debug),
        sorted(&["same-label", &other, &runs[2], &runs[3], &runs[4]])
    );
    for run in [&runs[2], &runs[3], &runs[4], &other] {
        assert_eq!(
            entries(&debug.join(run)),
            ["01-before-main.png", "owned-files.txt"],
            "{run}"
        );
    }
    assert_eq!(entries(&legacy), ["steps.json"]);
    assert_eq!(
        entries(&output.path().join("failures")),
        [failure.as_str()]
    );
}

/// A run that `change` touched, followed by three more runs of its label.
struct Changed {
    _output: TestRoot,
    directory: PathBuf,
    /// What the folder held after the change.
    before: Vec<String>,
}

fn changed_run(change: impl FnOnce(&Path)) -> Changed {
    let output = TestRoot::new();
    let name = picture_run(output.path(), Category::Debug, "foreign");
    let directory = output.path().join("debug").join(name);
    change(&directory);
    let before = entries(&directory);
    for _ in 0..3 {
        picture_run(output.path(), Category::Debug, "foreign");
    }
    Changed {
        _output: output,
        directory,
        before,
    }
}

#[test]
fn a_run_with_a_foreign_entry_is_never_removed() {
    type Act = fn(&Path);
    let kept: [(&str, Act); 4] = [
        ("a file of its own", |run| {
            fs::write(run.join("notes.txt"), b"mine").unwrap();
        }),
        ("a folder", |run| fs::create_dir(run.join("mine")).unwrap()),
        ("no list", |run| {
            fs::remove_file(run.join("owned-files.txt")).unwrap();
        }),
        ("a foreign first line", |run| {
            fs::write(
                run.join("owned-files.txt"),
                "other.txt\n01-before-main.png\n",
            )
            .unwrap();
        }),
    ];
    for (what, change) in kept {
        let run = changed_run(change);
        assert_eq!(entries(&run.directory), run.before, "{what}");
    }

    #[cfg(unix)]
    {
        let outside = TestRoot::new();
        let target = outside.path().join("target.png");
        fs::write(&target, b"outside").unwrap();
        let run = changed_run(|run| {
            std::os::unix::fs::symlink(&target, run.join("01-link.png")).unwrap();
            fs::OpenOptions::new()
                .append(true)
                .open(run.join("owned-files.txt"))
                .unwrap()
                .write_all(b"01-link.png\n")
                .unwrap();
        });
        assert_eq!(entries(&run.directory), run.before, "a link");
        assert_eq!(fs::read(&target).unwrap(), b"outside");
    }

    // A listed file that is gone already does not keep the folder.
    let run = changed_run(|run| fs::remove_file(run.join("01-before-main.png")).unwrap());
    assert!(!run.directory.exists());
}

/// Run folders stamped later than the clock says now do not push the new run out.
#[test]
fn the_new_run_stays_when_the_clock_stepped_back() {
    let output = TestRoot::new();
    let debug = output.path().join("debug");
    let later: Vec<String> = (1..=3)
        .map(|run| format!("clock-99999999999999999999999999999-1-{run}"))
        .collect();
    for name in &later {
        fs::create_dir_all(debug.join(name)).unwrap();
        fs::write(debug.join(name).join("owned-files.txt"), "owned-files.txt\n").unwrap();
    }
    let own = picture_run(output.path(), Category::Debug, "clock");
    assert_eq!(entries(&debug), sorted(&[&own, &later[1], &later[2]]));
}

fn scripts_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts")
}

/// The Python half of the screenshot workspace (`--reserve-screens`,
/// `--clean-screens`, the owner manifest) is covered by its own unittest module; `cargo test`
/// runs it. No working interpreter is a reported skip, or a failure when `PLEOCHROMA_REQUIRE_PYTHON` is set
/// (`PLEOCHROMA_REQUIRE_PWSH` does the same for the PowerShell half, `png_info_tests`).
#[test]
fn the_screenshot_workspace_script_passes_its_own_unit_tests() {
    let directory = scripts_dir().join("ui_fixtures");
    for python in ["python", "python3"] {
        // A launcher stub (the Windows Store alias) starts but exits non-zero: not an interpreter.
        let usable = Command::new(python)
            .arg("--version")
            .output()
            .is_ok_and(|probe| probe.status.success());
        if !usable {
            continue;
        }
        let output = Command::new(python)
            .args(["-I", "-m", "unittest", "discover", "-s"])
            .arg(&directory)
            .args(["-p", "test_rough_planner.py"])
            .output()
            .expect("the probed interpreter starts");
        assert!(
            output.status.success(),
            "{python}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report = String::from_utf8_lossy(&output.stderr);
        assert!(
            report.contains("OK") && !report.contains("Ran 0 tests"),
            "no test ran: {report}"
        );
        return;
    }
    assert!(
        std::env::var_os("PLEOCHROMA_REQUIRE_PYTHON").is_none(),
        "PLEOCHROMA_REQUIRE_PYTHON is set but no working python was found"
    );
    pleochroma_cut_test_support::skip::report(
        "the_screenshot_workspace_script_passes_its_own_unit_tests",
        "no working python on PATH",
    );
}

/// `ui-screens.ps1` records a screenshot only after it decoded it with
/// `Read-PngInfo` (dot-sourced from `png_info.ps1`, whose behaviour `png_info_tests` runs). The
/// order in the driver is a structure fact; the owner's `cargo ui-screens` run is the end check.
#[test]
fn the_screenshot_driver_decodes_a_png_before_recording_it() {
    let driver = fs::read_to_string(scripts_dir().join("ui-screens.ps1")).unwrap();
    assert!(
        !driver.contains("Get-PngSize"),
        "the length-only size check is back"
    );
    assert!(
        driver.contains("png_info.ps1"),
        "the decoder is not dot-sourced"
    );
    assert!(
        !driver.contains("function Read-PngInfo"),
        "the decoder is copied into the driver"
    );
    let decoder = fs::read_to_string(scripts_dir().join("png_info.ps1")).unwrap();
    for part in [
        "function Read-PngInfo",
        "ZLibStream",
        "'IEND'",
        "no PNG signature",
    ] {
        assert!(decoder.contains(part), "{part}");
    }
    let render = &driver[driver.find("function Invoke-Render").unwrap()..];
    let read_at = render.find("Read-PngInfo $png").unwrap();
    let added_at = render.find("$pngs.Add").unwrap();
    assert!(
        read_at < added_at,
        "the PNG is recorded before it is decoded"
    );
}

/// The capture scripts never delete a path they do not own: the
/// PowerShell driver has no `Remove-Item` and the fixture script has no `rmtree`; cleaning goes
/// through the manifest (`--clean-screens`).
#[test]
fn the_screenshot_scripts_delete_only_through_the_owner_manifest() {
    let driver = fs::read_to_string(scripts_dir().join("ui-screens.ps1")).unwrap();
    assert!(
        !driver.contains("Remove-Item"),
        "ui-screens.ps1 deletes paths itself"
    );
    assert!(driver.contains("--reserve-screens") && driver.contains("--clean-screens"));
    let fixtures =
        fs::read_to_string(scripts_dir().join("ui_fixtures").join("rough_planner.py")).unwrap();
    assert!(
        !fixtures.contains("rmtree"),
        "rough_planner.py removes whole trees"
    );
}
