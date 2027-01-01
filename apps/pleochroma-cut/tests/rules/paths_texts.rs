//! What the Paths panel of the desktop and of the browser may hand on, say and draw.

use crate::model_comments::comment_above;
use crate::settle::body;
use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_editor::explore_view::{
    BaseKind, RunForm,
    form::TILT_RATING_HINT,
    text::{
        BUSY_TEXT, EXPLORE_WITHOUT_MEET_POINTS_TEXT, GONE_TEXT, INSPECTOR_RUNNING_TEXT,
        KEPT_AS_TRIAL_TEXT, LOOK_NOTE_TEXT, NO_WEAKNESS_TEXT, OPEN_A_DESIGN_TEXT,
        PICTURES_FOOTER_TEXT, PREVIEW_FAILED_TEXT, STALE_TEXT,
    },
};
use pleochroma_rules::SourceText;

const DESKTOP_APPLY: &str = "src/gui/editor/explore/apply.rs";
const DESKTOP_ACTIONS: &str = "src/gui/editor/explore/actions.rs";
const BROWSER_ACTIONS: &str = "../pleochroma-web/src/editor/paths/actions.rs";
const DESKTOP_PANEL: &str = "src/gui/editor/explore/";

/// Calls that would put a stone on the picture past `stone_preview`.
const PICTURE_CALLS: &[&str] = &[
    "submit_preview_replan(",
    "submit_preview_replan_for(",
    "submit_preview_replan_chained(",
    "submit_selection_replan(",
    "request_redraw(",
    "request_replan(",
];

/// The body of `item` in `source`, without white space.
fn packed_body(source: &SourceText, item: &str) -> String {
    let body = body(source, item).unwrap_or_else(|| panic!("no {item} in {}", source.path()));
    packed(&body)
}

fn packed(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}

fn sample(text: &str) -> SourceText {
    SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"))
}

/// The files of the desktop's panel that are not test modules of their own.
fn shipped_panel_files() -> Vec<SourceText> {
    sources(DESKTOP_PANEL, "rs")
        .into_iter()
        .filter(|file| {
            let path = file.path();
            !path.ends_with("tests.rs") && !path.contains("/tests/")
        })
        .collect()
}

/// Whether a trial is handed the base of the shown run.
fn takes_the_shown_runs_base(body: &str) -> bool {
    body.contains("result.base.figures") || body.contains("base_figures")
}

/// Whether a side of the comparison is read from the base of a stored run.
fn reads_the_base_of_a_run(body: &str) -> bool {
    body.contains("run.design")
}

/// What would make the panel look for changes by itself.
const TIMER_CALLS: &[&str] = &[
    "TimerMode",
    "Timer::default",
    "Timer::single_shot",
    "explore_hint_is_old",
];

/// The writes of the light, through a context called `ctx`.
const LIGHT_WRITES: &[&str] = &[
    "light_yaw=",
    "light_pitch=",
    "exposure=",
    "surface_glare=",
    "head_shadow_deg=",
    "tray_reflection=",
    "backdrop=",
    "lighting_preset=",
    "stone_shadow=",
];

/// Where the body of the function that starts `rest` opens; `None` for a declaration.
fn body_start(rest: &str) -> Option<usize> {
    let mut nested = 0_usize;
    for (at, ch) in rest.char_indices() {
        match ch {
            '(' | '[' => nested += 1,
            ')' | ']' => nested = nested.saturating_sub(1),
            '{' if nested == 0 => return Some(at),
            ';' if nested == 0 => return None,
            _ => {}
        }
    }
    None
}

/// The bodies of the functions in `code`, each from its opening to its closing brace.
fn function_bodies(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (at, _) in code.match_indices("fn ") {
        let rest = &code[at..];
        let Some(open) = body_start(rest) else {
            continue;
        };
        let mut depth = 0_usize;
        for (end, ch) in rest[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                found.push(rest[open..=open + end].to_owned());
                break;
            }
        }
    }
    found
}

/// Whether a body writes the light through `ctx` and takes `ctx` by a plain lock, whose edit
/// nobody is told of.
fn writes_the_light_unreported(body: &str) -> bool {
    let packed = packed(body);
    let writes = LIGHT_WRITES.iter().any(|field| {
        packed.match_indices(field).any(|(at, _)| {
            let before = &packed[..at];
            let through_ctx = before.ends_with("ctx.") || before.ends_with("ctx.switches.");
            through_ctx && !packed[at + field.len()..].starts_with('=')
        })
    });
    // `render_ctx.lock()` counts too: it is the same plain lock.
    writes && packed.contains("ctx.lock()")
}

const BROWSER_PANEL: &str = "../pleochroma-web/src/editor/paths";
const SHARED_PANEL: &str = "../../crates/pleochroma-editor/src/explore_view";

/// The shipped sources of both apps' Paths folders.
fn app_panel_files() -> Vec<SourceText> {
    shipped_panel_files()
        .into_iter()
        .chain(sources(BROWSER_PANEL, "rs"))
        .map(|file| file.without_test_items(&[]))
        .collect()
}

/// The sentences of `source` that only the shared crate may word.
fn worded_here(source: &SourceText) -> Vec<String> {
    let whole = [
        STALE_TEXT,
        BUSY_TEXT,
        GONE_TEXT,
        KEPT_AS_TRIAL_TEXT,
        PREVIEW_FAILED_TEXT,
        OPEN_A_DESIGN_TEXT,
    ];
    let beginnings = ["Disabled while", "Applied \"", "The design cannot take"];
    source
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .filter(|text| {
            whole.contains(&text.as_str())
                || beginnings.iter().any(|start| text.starts_with(start))
        })
        .collect()
}

/// The files of both apps whose Slint code holds the Paths model and its cards.
const PATHS_SLINT: [&str; 4] = [
    "ui/models/paths.slint",
    "ui/components/path_card.slint",
    "../pleochroma-web/ui/editor/paths_model.slint",
    "../pleochroma-web/ui/editor/path_card.slint",
];

/// The literals of `source` that repeat a sentence of the shared crate's Paths view.
fn typed_sentences(source: &SourceText) -> Vec<String> {
    let base_hover = BaseKind::Open.hover_label();
    let owned = [
        TILT_RATING_HINT,
        INSPECTOR_RUNNING_TEXT,
        LOOK_NOTE_TEXT,
        PICTURES_FOOTER_TEXT,
        NO_WEAKNESS_TEXT,
        EXPLORE_WITHOUT_MEET_POINTS_TEXT,
        base_hover.as_str(),
        BaseKind::Open.label(),
    ];
    source
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .filter(|text| owned.contains(&text.as_str()))
        .collect()
}

#[test]
fn no_slint_model_types_a_paths_sentence() {
    for path in PATHS_SLINT {
        let found = typed_sentences(&source(path));
        assert_eq!(found, [] as [String; 0], "{path}");
    }
    let breach = sample(r#"fn x() { let x = "Your design"; }"#);
    assert_eq!(typed_sentences(&breach), ["Your design"]);
}

#[test]
fn the_run_card_summary_names_the_steps_after_the_refine_steps() {
    let summary = RunForm::default().run_card_summary();
    assert_eq!(
        summary,
        "8 paths \u{b7} 20 seeds per move \u{b7} 60 refine steps \u{b7} 3 steps \u{b7} seed 0"
    );
    let comment = comment_above(&source("ui/models/paths.slint"), "run_card_summary");
    assert!(comment.contains(&format!("\"{summary}\"")), "{comment}");
}

#[test]
fn both_windows_get_the_fixed_texts() {
    let file = source("src/gui/editor/explore/mod.rs");
    for item in ["fn setup_explore(", "fn ensure_window("] {
        let body = packed_body(&file, item);
        assert_eq!(body.matches("push_fixed_texts(").count(), 1, "{item}");
    }
}

#[test]
fn no_app_words_a_paths_sentence_itself() {
    for file in app_panel_files() {
        let found = worded_here(&file);
        assert!(found.is_empty(), "{}: {found:?}", file.path());
    }
    let breach = sample(r#"fn x() { let x = "Kept as a trial."; }"#);
    assert_eq!(worded_here(&breach), ["Kept as a trial."]);
    let comment = sample("// Kept as a trial.\nfn x() {}");
    assert_eq!(worded_here(&comment), [] as [String; 0]);
}

#[test]
fn the_apps_define_no_paths_rule_of_their_own() {
    let shared: Vec<SourceText> = sources(SHARED_PANEL, "rs")
        .into_iter()
        .filter(|file| !file.path().contains("/tests/"))
        .map(|file| file.without_test_items(&[]))
        .collect();
    let apps = app_panel_files();
    let count = |files: &[SourceText], form: &str| -> usize {
        files
            .iter()
            .map(|file| crate::hits("PATHS_RULE", file, &[form]).len())
            .sum()
    };
    for (form, in_crate) in [
        ("fn title_up_to(", 0),
        ("fn run_card_summary(", 1),
        ("fn base_only_result(", 1),
    ] {
        assert_eq!(count(&apps, form), 0, "{form} in an app");
        assert_eq!(count(&shared, form), in_crate, "{form} in the crate");
    }
}

#[test]
fn the_paths_panel_names_no_tab_and_no_view_by_number() {
    let gone = ["const OPTIMIZE_TAB", "RAY_TRACED_MODE", "open_paths_from_"];
    for file in sources(DESKTOP_PANEL, "rs") {
        let found = crate::hits("PATHS_NUMBER", &file, &gone);
        assert!(found.is_empty(), "{found:?}");
    }
    let body = packed_body(&source("src/gui/commands/run.rs"), "fn explore_paths(");
    assert!(body.contains("open_paths("), "{body}");
    assert!(!body.contains("show_inspector_tab("), "{body}");
}

#[test]
fn the_paths_panel_starts_no_timer() {
    for file in shipped_panel_files() {
        let shipped = file.without_test_items(&[]);
        let found = crate::hits("PATHS_TIMER", &shipped, TIMER_CALLS);
        assert!(found.is_empty(), "{found:?}");
    }
    for file in pleochroma_cut_test_support::app_source::production_sources() {
        let path = file.path();
        if !path.starts_with("src/gui/") && !path.starts_with("src/bridge/") {
            continue;
        }
        let unreported = function_bodies(&file.code())
            .iter()
            .any(|body| writes_the_light_unreported(body));
        assert!(!unreported, "{path}: the light is written under a plain lock");
    }
    let breach = "fn x() { let mut ctx = render_ctx.lock().unwrap_or_else(PoisonError::into_inner); \
                  ctx.exposure = 2.0; }";
    let bodies = function_bodies(breach);
    assert_eq!(bodies.len(), 1);
    assert!(writes_the_light_unreported(&bodies[0]));
}

#[test]
fn both_apps_ask_for_the_open_designs_figures() {
    for path in [DESKTOP_APPLY, BROWSER_ACTIONS] {
        let file = source(path);
        for item in ["fn apply_selected(", "fn keep_as_trial("] {
            let body = packed_body(&file, item);
            assert!(body.contains("figures_against_open("), "{path}: {item}");
            assert!(!takes_the_shown_runs_base(&body), "{path}: {item}");
        }
    }
    assert!(takes_the_shown_runs_base(&packed(
        "{ let base = selected.run.result.base.figures.clone(); }"
    )));
}

#[test]
fn no_paths_comparison_reads_the_base_of_a_run() {
    for path in [DESKTOP_ACTIONS, BROWSER_ACTIONS] {
        let file = source(path);
        let body = packed_body(&file, "fn compare(");
        assert!(!reads_the_base_of_a_run(&body), "{path}");
        assert!(
            file.literals()
                .iter()
                .all(|literal| literal.text != "Your design"),
            "{path}"
        );
    }
    assert!(reads_the_base_of_a_run(&packed(
        "{ let side = (*selected.run.design).clone(); }"
    )));
}

#[test]
fn the_paths_panel_knows_nothing_of_the_look() {
    let gone = [
        "pattern_sensed",
        "invoke_look_at_design(",
        "pending_layer",
        "switch_layer",
    ];
    let mut asks = 0;
    for file in shipped_panel_files() {
        let shipped = file.without_test_items(&[]);
        let found = crate::hits("PATHS_LOOK", &shipped, &gone);
        assert!(found.is_empty(), "{found:?}");
        asks += crate::hits("PATHS_LOOK", &shipped, &["invoke_show_layer("]).len();
    }
    assert_eq!(asks, 1);
}

#[test]
fn the_paths_panel_draws_nothing_on_the_stone_itself() {
    for file in shipped_panel_files() {
        let shipped = file.without_test_items(&[]);
        let found = crate::hits("PATHS_DRAW", &shipped, PICTURE_CALLS);
        assert!(found.is_empty(), "{found:?}");
    }
    let shipped = pleochroma_cut_test_support::app_source::production_sources();
    for call in PICTURE_CALLS {
        let declaration = format!("fn {call}");
        assert!(
            shipped.iter().any(|file| !crate::hits("PATHS_DRAW", file, &[&declaration]).is_empty()),
            "no shipped function is declared as {declaration}"
        );
        let breach = sample(&format!("fn x() {{ preview::{call}ui); }}"));
        assert_eq!(crate::hits("PATHS_DRAW", &breach, PICTURE_CALLS).len(), 1, "{call}");
    }

    let preview = packed_body(&source(DESKTOP_ACTIONS), "fn preview(");
    assert!(preview.contains("stone_preview::show("));
    assert!(preview.contains("reveal:true"));
}
