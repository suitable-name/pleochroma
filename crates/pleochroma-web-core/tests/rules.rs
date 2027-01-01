//! The rules test of `pleochroma-web-core`, in two parts, and of `apps/pleochroma-web`.
//!
//! The whole tree (`src`, this folder, the README and the manifest) must have every `.rs` file
//! reached by a module declaration and be well encoded. The files listed here
//! are held to every rule. Both trees, and `apps/pleochroma-web-gpu`, are held to
//! the file-length limit and to having no lint attribute (`tree_limits`).
//!
//! `apps/pleochroma-web` compiles natively only for its page tests (feature `ui-harness`),
//! so its tree (`src`, `ui`, `build.rs`, the README and the manifest) and its listed
//! files are checked here too. Its `index.html` is not a source file of
//! the rules.

mod tree_limits;

use std::{
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

use pleochroma_rules::{
    AllowFile, Breach, ENCODING, FORBIDDEN_WORDS, LINT_ATTRIBUTE, Rules, Scan, UNWIRED_FILE,
    WORDING, check_source, code_identifiers, code_view,
};

const BETA: &str = concat!("be", "ta");
const FLUOR: &str = concat!("fluor", "esc");
const UV_LAMP: &str = concat!("uv", " lamp");

const GREEK: &str = "The Greek-letter name of the middle ray of a biaxial crystal, or a test label for it; not a release status.";
const PHYSICS_DOC: &str = "A doc comment or test label about the physics-color inputs of a scene (the glow of a material, the lamp presets). The web app offers no lamp preset (src/settings.rs, `lighting_options`, pinned at 13 entries) and no text of these files is shown to a user.";

const fn entry(path: &'static str, term: &'static str, reason: &'static str) -> AllowFile {
    AllowFile {
        path,
        rule: WORDING,
        term,
        reason,
    }
}

/// The files of the whole crate that name a term of the wording rule on purpose.
const WORDING_FILES: &[AllowFile] = &[
    entry("src/settings.rs", UV_LAMP, PHYSICS_DOC),
    entry("src/settings/tests.rs", UV_LAMP, PHYSICS_DOC),
    entry("src/gpu_admission.rs", FLUOR, PHYSICS_DOC),
    entry("src/gpu_admission.rs", UV_LAMP, PHYSICS_DOC),
    entry("src/gpu_admission/tests.rs", UV_LAMP, PHYSICS_DOC),
    entry("src/gpu_admission/tests.rs", FLUOR, PHYSICS_DOC),
    entry("src/pattern_wire.rs", BETA, GREEK),
    entry("src/protocol/tests/solve_and_material_wire.rs", BETA, GREEK),
    entry("src/render/mod.rs", FLUOR, PHYSICS_DOC),
    entry("src/scene/engine.rs", FLUOR, PHYSICS_DOC),
    entry("src/scene/geometry.rs", FLUOR, PHYSICS_DOC),
    entry("src/scene/custom_spec.rs", BETA, GREEK),
    entry("src/scene/custom_spec.rs", FLUOR, PHYSICS_DOC),
    entry("src/scene/mod.rs", FLUOR, PHYSICS_DOC),
    entry("src/scene/owned_access.rs", FLUOR, PHYSICS_DOC),
    entry("src/scene/physics_flag_tests.rs", FLUOR, PHYSICS_DOC),
];

/// The files of `apps/pleochroma-web` that name a term of the wording rule on purpose.
const APP_WORDING_FILES: &[AllowFile] = &[entry("src/editor/stone/lch.rs", BETA, GREEK)];

/// Every string literal and doc comment of `apps/pleochroma-web` is held to the wording
/// rule (its Slint text is covered by the `ui` test below).
#[test]
fn the_web_app_sources_follow_the_wording_rule() {
    let breaches: Vec<Breach> = Scan::standard(app_base())
        .check()
        .expect("the app sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == WORDING)
        .collect();
    pleochroma_rules::assert_breaches_allowed_in_files(&breaches, &[], APP_WORDING_FILES);
}

/// Every string literal and doc comment of the crate is held to the wording rule.
#[test]
fn the_crate_sources_follow_the_wording_rule() {
    let breaches: Vec<Breach> = Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR")))
        .check()
        .expect("the crate sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == WORDING)
        .collect();
    pleochroma_rules::assert_breaches_allowed_in_files(&breaches, &[], WORDING_FILES);
}

/// The files of this crate that are held to every rule.
const HELD_TO_EVERY_RULE: &[&str] = &["src/solid_refresh.rs"];

/// The files of `apps/pleochroma-web` that are held to every rule.
const WEB_APP_HELD_TO_EVERY_RULE: &[&str] = &[
    "src/views/refresh.rs",
    "src/views/state.rs",
    "src/views/present.rs",
    "src/views/input.rs",
    "src/app/state.rs",
];

/// The files under `apps/pleochroma-web/src` that may still hold a test attribute, each with the
/// reason. A page test belongs in `apps/pleochroma-web/tests/page`, and logic with a test of its
/// own belongs in this crate.
const APP_TEST_ALLOWED: &[(&str, &str)] = &[];

fn app_base() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/pleochroma-web")
}

fn wired_and_encoded(scan: &Scan) {
    let breaches: Vec<Breach> = scan
        .check()
        .expect("the sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == UNWIRED_FILE || breach.rule == ENCODING)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

fn held_files(base: impl Into<PathBuf>, files: &[&str]) {
    let mut scan = Scan::new(base);
    for file in files {
        scan = scan.file(file);
    }
    let breaches = scan.check().expect("the sources can be read");
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

#[test]
fn every_source_file_is_wired_and_well_encoded() {
    wired_and_encoded(&Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR"))));
}

/// No source, Slint text, page test or README of the browser app or of this crate doubts the
/// export.
#[test]
fn no_text_of_the_browser_calls_the_gcs_export_unfinished() {
    pleochroma_rules::assert_gcs_export_is_finished(&Scan::standard(app_base()).dir("ui"));
    pleochroma_rules::assert_gcs_export_is_finished(&Scan::standard(Path::new(env!(
        "CARGO_MANIFEST_DIR"
    ))));
}

// No module of the crate names its file with a path attribute.
pleochroma_rules::path_attribute_test!(no_module_names_its_file_with_a_path_attribute);

/// What the rules for ids, history and names read in this crate.
const COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &[],
    names: &[
        pleochroma_rules::RealNames {
            under: "",
            words: &["IEEE-754"],
            reason: "a standard",
        },
        pleochroma_rules::RealNames {
            under: "src/solve/figures.rs",
            words: &["S7"],
            reason: "the code of a weakness",
        },
    ],
    stays: &[pleochroma_rules::Allow {
        path: "tests/user_guide/mod.rs",
        rule: pleochroma_rules::FORBIDDEN_NAME,
        text: concat!(
            "\"InspectorModel.girdle-",
            "diameter-mm\", (say: girdle width)"
        ),
        reason: "the name of a Slint property",
    }],
    ids: ("", 0),
    history: ("", 0),
    forbidden: ("", 0),
};

/// What the rules for ids, history and names read in `apps/pleochroma-web`.
const WEB_APP_COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &["ui", "test-support"],
    names: &[
        pleochroma_rules::RealNames {
            under: "tests/page/parked.rs",
            words: &["C2", "G1"],
            reason: "the codes of tiers",
        },
        pleochroma_rules::RealNames {
            under: "tests/page/material_rules.rs",
            words: &["BK7"],
            reason: "a glass",
        },
    ],
    stays: &[
        web_readme_line(concat!(
            "attachments, restored when the tab has no copy of its own. An entry an ",
            "earlier ",
            "build left"
        )),
        web_readme_line(concat!(
            "once, when a build with settings version 1 first reads settings stored by an ",
            "earlier ",
            "build,"
        )),
    ],
    ids: ("", 0),
    history: ("", 0),
    forbidden: ("", 0),
};

/// A line of the web README that says which stored data the app still reads.
const fn web_readme_line(text: &'static str) -> pleochroma_rules::Allow {
    pleochroma_rules::Allow {
        path: "README.md",
        rule: pleochroma_rules::HISTORY,
        text,
        reason: "says which stored data this program still reads",
    }
}

/// No comment, test name or file name carries the id of a board, no comment tells history and
/// none holds a name that is given up.
#[test]
fn comments_and_names_carry_no_ids_and_no_history() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    pleochroma_rules::assert_comment_rules(base, &COMMENT_RULES);
}

/// The same for the browser app, which has no rules test of its own.
#[test]
fn the_web_app_comments_and_names_carry_no_ids_and_no_history() {
    pleochroma_rules::assert_comment_rules(&app_base(), &WEB_APP_COMMENT_RULES);
}

/// The card of these dialogs holds a `TouchArea` of its own that fills the scope, so no press
/// reaches the scope, and the backdrop's area beside the card is outside it.
const CARD_SCOPE: &str = "card-sized scope whose card has a TouchArea child that takes every press";

/// A `FocusScope` over a `TouchArea` takes the first click for the keyboard focus, so that the
/// control needs two: a heat map, a link, a dialog's backdrop. The browser app.
#[test]
fn no_focus_scope_of_the_web_app_takes_the_first_click_from_a_touch_area() {
    pleochroma_rules::assert_no_press_thief(
        &app_base(),
        &["ui"],
        80,
        &[
            pleochroma_rules::PressException {
                file: "ui/components/glossary_dialog.slint",
                name: "card-keys",
                reason: CARD_SCOPE,
            },
            pleochroma_rules::PressException {
                file: "ui/components/tutorial_browser.slint",
                name: "card-keys",
                reason: CARD_SCOPE,
            },
        ],
    );
}

#[test]
fn the_listed_files_follow_every_rule() {
    held_files(Path::new(env!("CARGO_MANIFEST_DIR")), HELD_TO_EVERY_RULE);
}

#[test]
fn every_wasm_app_source_file_is_wired_and_well_encoded() {
    wired_and_encoded(&Scan::standard(app_base()).dir("ui"));
}

/// Every Slint string of the web app's `ui` is held to the wording rule (all terms).
/// Fails when a forbidden word is put into a Slint string of the page.
#[test]
fn the_wasm_app_ui_strings_follow_the_wording_rule() {
    let scan = Scan::new(app_base()).dir("ui");
    let files = scan.walk().expect("the ui folder can be walked");
    assert!(files.len() > 20, "the scan found {} files", files.len());
    let breaches: Vec<Breach> = scan
        .check()
        .expect("the ui sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == WORDING)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

/// The wording scan of the web `ui` is not vacuous: a forbidden word in a Slint string is a
/// breach, in a comment it is not.
#[test]
fn a_forbidden_slint_string_is_a_wording_breach() {
    for word in FORBIDDEN_WORDS {
        let string = format!("Text {{ text: \"{word}\"; }}\n");
        let found = check_source("ui/a.slint", string.as_bytes(), &Rules::DEFAULT);
        assert!(found.iter().any(|b| b.rule == WORDING), "{string:?}");
        let comment = format!("// {word}\n");
        let found = check_source("ui/a.slint", comment.as_bytes(), &Rules::DEFAULT);
        assert!(found.iter().all(|b| b.rule != WORDING), "{comment:?}");
    }
}

#[test]
fn the_listed_web_app_files_follow_every_rule() {
    held_files(app_base(), WEB_APP_HELD_TO_EVERY_RULE);
}

/// Every `.rs` file under `dir`, as a path relative to `root` with `/` separators.
fn rust_files(root: &Path, dir: &Path, found: &mut Vec<String>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .expect("the web source folder can be read")
        .map(|entry| entry.expect("a directory entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_files(root, &path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let relative = path.strip_prefix(root).expect("under the root");
            found.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// The web raster-size file holds no lint attribute.
#[test]
fn the_refresh_file_holds_no_lint_attribute() {
    let breaches: Vec<Breach> = Scan::new(app_base())
        .file("src/views/refresh.rs")
        .check()
        .expect("the sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == LINT_ATTRIBUTE)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

/// The Solid view's narrowest aspect has one definition, in `pleochroma_solid`. No
/// source of this crate or of the web app defines `SOLID_MIN_ASPECT`, and the web app's
/// `refresh.rs` imports it from the solid crate.
#[test]
fn the_solid_min_aspect_is_defined_once_in_the_solid_crate() {
    let mut seen = 0;
    for root in [
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        app_base().join("src"),
    ] {
        let mut files = Vec::new();
        rust_files(&root, &root, &mut files);
        for name in files {
            seen += 1;
            let text = std::fs::read_to_string(root.join(&name)).expect("a source file");
            assert!(
                !text.contains("const SOLID_MIN_ASPECT"),
                "{name} defines its own SOLID_MIN_ASPECT"
            );
        }
    }
    assert!(seen > 50, "the walk found only {seen} files");
    for file in ["views/refresh.rs", "render/viewport.rs"] {
        let text = std::fs::read_to_string(app_base().join("src").join(file)).expect("a source");
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            flat.contains("SOLID_MIN_ASPECT") && flat.contains("pleochroma_solid::preview"),
            "{file} does not use the solid crate's SOLID_MIN_ASPECT"
        );
    }
}

/// No test attribute remains under `apps/pleochroma-web/src` outside the allowed list.
/// Page tests belong in `apps/pleochroma-web/tests/page`, which drives the app through its
/// harness; a test inside `src` never runs in the standard round.
#[test]
fn no_test_hides_in_the_wasm_only_app() {
    let root = app_base().join("src");
    let mut files = Vec::new();
    rust_files(&root, &root, &mut files);
    assert!(
        files.len() > 50,
        "the walk found only {} files",
        files.len()
    );
    let has_test = |name: &str| {
        let text = std::fs::read_to_string(root.join(name)).expect("a source file");
        text.lines().any(|line| {
            let line = line.trim_start();
            line.starts_with("#[test]")
                || line.starts_with("#[wasm_bindgen_test")
                || line.starts_with("#[cfg(test)]")
        })
    };
    let stray: Vec<&String> = files
        .iter()
        .filter(|name| {
            !APP_TEST_ALLOWED
                .iter()
                .any(|(allowed, _)| allowed == &name.as_str())
                && has_test(name)
        })
        .collect();
    assert!(
        stray.is_empty(),
        "tests under apps/pleochroma-web/src never run; move them to tests/page, or the logic \
         into pleochroma-web-core with the test: {stray:?}"
    );
    // The list stays honest: an entry names a file that exists and still holds a test.
    for (name, reason) in APP_TEST_ALLOWED {
        assert_ne!(*reason, "");
        assert!(files.iter().any(|file| file == name), "{name} is gone");
        assert!(
            has_test(name),
            "{name} no longer holds a test: drop it from the list"
        );
    }
}

/// The crates that only the two browser halves may name.
const BROWSER_NAMES: [&str; 5] = [
    "web_sys",
    "js_sys",
    "wasm_bindgen",
    "wasm_bindgen_futures",
    "rfd",
];

/// The lines of the `#[wasm_bindgen(start)]` function of `text`, from its attribute to its
/// closing brace.
fn start_function_lines(text: &str) -> Option<RangeInclusive<usize>> {
    let code = code_view("start.rs", text);
    let lines: Vec<&str> = code.lines().collect();
    let first = lines
        .iter()
        .position(|line| line.starts_with("#[") && line.contains("wasm_bindgen(start)"))?;
    let length = lines[first..]
        .iter()
        .position(|line| line.trim_end() == "}")?;
    Some(first + 1..=first + length + 1)
}

/// `(line, name)` of every browser crate that the code of the file `path` names, the start
/// function of the app excepted.
fn browser_names(path: &str, text: &str) -> Vec<(usize, String)> {
    let start = (path == "src/app/mod.rs")
        .then(|| start_function_lines(text))
        .flatten();
    code_identifiers(path, text)
        .into_iter()
        .filter(|(_, word)| BROWSER_NAMES.contains(&word.as_str()))
        .filter(|(line, _)| !start.as_ref().is_some_and(|lines| lines.contains(line)))
        .collect()
}

/// The browser is named only behind `apps/pleochroma-web/src/platform/browser` and
/// `src/host/port/browser` of this crate, plus the app's start function, so that both build
/// natively for the page tests. Fails when any other file names one of the browser crates.
#[test]
fn the_browser_is_named_only_behind_the_platform_and_the_port() {
    let trees = [
        (app_base(), "src/platform/browser/"),
        (
            PathBuf::from(env!("CARGO_MANIFEST_DIR")),
            "src/host/port/browser/",
        ),
    ];
    let mut stray = Vec::new();
    for (base, allowed) in trees {
        let mut files = Vec::new();
        rust_files(&base, &base.join("src"), &mut files);
        assert!(
            files.iter().any(|name| name.starts_with(allowed)),
            "no file under {allowed}"
        );
        assert!(
            files.len() > 50,
            "the walk found only {} files",
            files.len()
        );
        for name in files.iter().filter(|name| !name.starts_with(allowed)) {
            let text = std::fs::read_to_string(base.join(name)).expect("a source file");
            for (line, word) in browser_names(name, &text) {
                stray.push(format!("{name}:{line}: {word}"));
            }
        }
    }
    assert_eq!(stray, [] as [String; 0]);
}

/// The control of the rule above: a name in code is found, one in a comment or a string is
/// not, and only the app's start function is excepted.
#[test]
fn a_browser_name_outside_the_platform_is_found() {
    let text = "// web_sys\nconst A: &str = \"js_sys\";\nfn f() { web_sys::window(); }\n";
    assert_eq!(
        browser_names("src/app/push.rs", text),
        [(3, "web_sys".to_owned())]
    );
    let start = "#[wasm_bindgen::prelude::wasm_bindgen(start)]\npub fn main() {\n    \
                 wasm_bindgen::run();\n}\nfn f() { js_sys::run(); }\n";
    assert_eq!(
        browser_names("src/app/mod.rs", start),
        [(5, "js_sys".to_owned())]
    );
    assert_eq!(browser_names("src/app/push.rs", start).len(), 4);
}

/// `solve/analysis.rs` keeps its handlers in `analysis/handlers.rs`
/// and its tests in `analysis/tests.rs`, and none of the three files is over 800 lines.
#[test]
fn the_analysis_module_is_split_and_every_part_is_within_the_line_limit() {
    let parts = [
        ("analysis.rs", include_str!("../src/solve/analysis.rs")),
        (
            "analysis/handlers.rs",
            include_str!("../src/solve/analysis/handlers.rs"),
        ),
        (
            "analysis/tests.rs",
            include_str!("../src/solve/analysis/tests.rs"),
        ),
    ];
    for (name, text) in parts {
        let lines = text.lines().count();
        assert!(lines <= 800, "src/solve/{name} has {lines} lines");
    }
    let analysis = parts[0].1;
    assert!(
        analysis.contains("mod handlers;"),
        "the handlers are inline again"
    );
    assert!(
        analysis.contains("pub use handlers::{run_optimize, run_retarget};"),
        "the handlers are not re-exported"
    );
}

/// The web README says a color-zoned stone under Ray-Traced goes to the CPU,
/// which renders the zones.
#[test]
fn the_web_readme_sends_a_zoned_ray_traced_stone_to_the_cpu() {
    let readme = std::fs::read_to_string(app_base().join("README.md")).expect("web README");
    let flat = readme.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains("a color-zoned stone, and tool or map limits, send it to the CPU"));
    assert!(flat.contains("(a color-zoned stone on the CPU Workers)"));
}

/// The web lesson runner names its lock groups as a bit set, without a lint attribute.
#[test]
fn the_guide_runner_holds_no_lint_attribute() {
    let breaches: Vec<Breach> = Scan::new(Path::new(env!("CARGO_MANIFEST_DIR")))
        .file("src/guide_runner.rs")
        .check()
        .expect("the guide runner source can be read")
        .into_iter()
        .filter(|breach| breach.rule == LINT_ATTRIBUTE)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

/// The render lease hands every picture of the pool to its holder, so the export's picture
/// handler keeps the PNG filter the live view applied while an export rendered: any other
/// picture result is ignored.
#[test]
fn the_export_handler_answers_only_png_pictures() {
    let source = std::fs::read_to_string(app_base().join("src/render/still_run.rs"))
        .expect("the still run's source");
    let flat = source.split_whitespace().collect::<Vec<_>>().join(" ");
    let handler = flat
        .split("fn on_picture(ctx: &Ctx, borrower: Borrower, serial: u64, result: PictureResult) {")
        .nth(1)
        .expect("still_run::on_picture exists");
    let handler = &handler[..handler
        .find("let scene_id = result.scene_id;")
        .expect("the run lookup")];
    assert!(
        handler.contains("!matches!(result.kind, PictureKind::Png { .. })"),
        "still_run::on_picture must ignore pictures that are not PNG results"
    );
}

/// The live denoise toggle asks the pool for a picture only while the pool is the live
/// view's: while a borrower holds the render lease the pool traces the holder's scene.
#[test]
fn the_live_denoise_toggle_leaves_a_leased_pool_alone() {
    let source =
        std::fs::read_to_string(app_base().join("src/render/live.rs")).expect("live source");
    let flat = source.split_whitespace().collect::<Vec<_>>().join(" ");
    let toggle = flat
        .split("pub(super) fn denoise_setting_changed(ctx: &Ctx) {")
        .nth(1)
        .expect("live::denoise_setting_changed exists");
    let toggle = &toggle[..toggle
        .find("maybe_denoise(ctx, &pool)")
        .expect("the denoise request")];
    assert!(
        toggle.contains("if lease::holder().is_some() { return; }"),
        "the denoise toggle must return while a borrower holds the render lease"
    );
}

/// The page's background jobs reach their Workers only through the lanes
/// (`WorkerPool::submit_job` and `WorkerPool::cancel_job`): no page file names a lane's
/// Worker client directly, and the HUD and the tilt sweep are not coordinated by hand.
#[test]
fn the_page_reaches_the_job_workers_only_through_the_lanes() {
    let root = app_base().join("src");
    let mut files = Vec::new();
    rust_files(&root, &root, &mut files);
    assert!(
        files.len() > 50,
        "the walk found only {} files",
        files.len()
    );
    let forbidden = [
        ".analysis()",
        "WorkerPool::analysis(",
        ".figures()",
        "WorkerPool::figures(",
        ".planner()",
        "WorkerPool::planner(",
        "tilt::is_running",
        "hud::resume",
    ];
    for name in files {
        let text = std::fs::read_to_string(root.join(&name)).expect("a source file");
        for needle in forbidden {
            assert!(
                !text.contains(needle),
                "{name} reaches a job Worker or coordinates the HUD by hand through `{needle}`"
            );
        }
    }
}

/// The Solve Worker runs only the open design's own jobs: the auto-solve, the solve its views
/// draw from while auto-solve is off, Optimize, Retarget and Deep Solve. Every other job goes
/// through its lane.
#[test]
fn the_solve_worker_runs_only_the_open_designs_jobs() {
    let root = app_base().join("src");
    let mut files = Vec::new();
    rust_files(&root, &root, &mut files);
    assert!(
        files.len() > 50,
        "the walk found only {} files",
        files.len()
    );
    let areas = [
        "app/solve.rs",
        "app/view_solve.rs",
        "editor/optimize/",
        "editor/retarget/",
        "editor/deep_solve/",
    ];
    let mut seen = Vec::new();
    for name in files {
        let text = std::fs::read_to_string(root.join(&name)).expect("a source file");
        if !text.contains(".solve()") {
            continue;
        }
        let area = areas
            .iter()
            .copied()
            .find(|area| name == *area || name.starts_with(*area));
        assert!(
            area.is_some(),
            "{name} names the pool's solve client (`.solve()`) outside the open design's own jobs"
        );
        if let Some(area) = area
            && !seen.contains(&area)
        {
            seen.push(area);
        }
    }
    assert_eq!(
        seen.len(),
        areas.len(),
        "the scan did not find the solve client named in each of its areas: {seen:?}"
    );
}

/// The browser's custom-material library is created by an `IndexedDB` upgrade, stored under the
/// lower-cased material name with a timestamp stamped by the page, and loaded at start-up into
/// the catalogue; a design file's snapshot of a name the library holds yields to the library.
#[test]
fn the_web_app_reads_its_custom_material_library_from_indexeddb() {
    let read = |relative: &str| {
        std::fs::read_to_string(app_base().join(relative))
            .expect("an app source file")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let idb = read("src/storage/idb.rs");
    assert!(idb.contains("pub const STORE_CUSTOM_MATERIALS: &str = \"custom_materials\";"));
    assert!(idb.contains("custom_material_store::DB_VERSION"));
    assert!(
        idb.contains("pub use pleochroma_web_core::custom_material_store::stores_for_upgrade;")
    );
    let schema = read("src/platform/browser/db.rs");
    assert!(schema.contains("stores_for_upgrade(old_version)"));
    let storage = read("src/storage/custom_materials.rs");
    assert!(storage.contains("STORE_CUSTOM_MATERIALS"));
    assert!(storage.contains("platform::epoch_ms()"));
    assert!(storage.contains("store_key("));
    let main = read("src/app/mod.rs");
    assert!(main.contains("custom_library::load(&ctx)"));
    let library = read("src/app/custom_library.rs");
    for needle in [
        "custom_materials::load_all()",
        "custom_materials::rename(",
        "renamed_materials_sentence(&renames)",
        "push_settings(",
        "inspector::refresh(&ctx)",
    ] {
        assert!(
            library.contains(needle),
            "custom_library.rs lacks `{needle}`"
        );
    }
}
