//! What the comments of the Slint models promise, and the code that keeps the promise.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{SourceText, flat};

/// The comment above the line of `source` that holds `declaration`, and the one behind that
/// line, as one flat text.
///
/// # Panics
///
/// Panics when no line or more than one line holds `declaration` as a whole word.
pub fn comment_above(source: &SourceText, declaration: &str) -> String {
    let code = source.code();
    let lines: Vec<&str> = code.lines().collect();
    let holds = |line: &str| {
        line.split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|word| word == declaration)
    };
    let found: Vec<usize> = (0..lines.len()).filter(|&at| holds(lines[at])).collect();
    let [at] = found[..] else {
        panic!(
            "{}: {} lines hold {declaration}",
            source.path(),
            found.len()
        );
    };
    let comments = source.comments();
    // Comment lines count from 1.
    let on = |index: usize| comments.iter().find(|comment| comment.line == index + 1);
    let mut above: Vec<&str> = (0..at)
        .rev()
        .map_while(|index| {
            on(index)
                .filter(|_| lines[index].trim().is_empty())
                .map(|comment| comment.text.as_str())
        })
        .collect();
    above.reverse();
    above.extend(on(at).map(|comment| comment.text.as_str()));
    flat(&above.join(" "))
}

/// The markers of a plan that `comment` carries.
///
/// A marker is the name of a plan, a numbered specification, or a heading that holds a
/// capital letter, a digit and a capital letter.
fn plan_markers(comment: &str) -> Vec<String> {
    let lower = comment.to_lowercase();
    let mut found: Vec<String> = lower.matches("blueprint").map(str::to_owned).collect();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    found.extend(
        words
            .windows(2)
            .filter(|pair| pair[0] == "spec" && pair[1].starts_with(|c: char| c.is_ascii_digit()))
            .map(|pair| pair.join(" ")),
    );
    if comment.contains("---") {
        found.extend(
            comment
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|word| {
                    matches!(
                        word.as_bytes(),
                        [first, digit, last]
                            if first.is_ascii_uppercase()
                                && digit.is_ascii_digit()
                                && last.is_ascii_uppercase()
                    )
                })
                .map(str::to_owned),
        );
    }
    found
}

/// Whether `comment` names a plan's document or one of its numbered rules.
fn points_to_a_plan(comment: &str) -> bool {
    let lower = comment.to_lowercase();
    lower.contains("blueprint")
        || lower.match_indices("rule ").any(|(at, word)| {
            lower[at + word.len()..].starts_with(|c: char| c.is_ascii_digit())
        })
}

#[test]
fn no_comment_points_to_a_plan() {
    assert!(points_to_a_plan("// Rule 4: columns"));
    assert!(points_to_a_plan(concat!("(blue", "print 6.1)")));
    assert!(!points_to_a_plan("// the rule of the export"));

    let mut hits = Vec::new();
    for path in [
        "ui/components/paths_gallery.slint",
        "ui/components/pattern_map_pair.slint",
        "ui/components/performance_graph/tilt_curve_chart.slint",
        "ui/components/performance_graph/tilt_overlay_controls.slint",
        "ui/components/performance_graph/tilt_video_export_section.slint",
        "ui/components/performance_graph/tilt_video_frame_options.slint",
        "ui/components/performance_graph/tilt_video_quality.slint",
        "ui/components/performance_graph_dialog.slint",
        "ui/components/pill_button.slint",
        "ui/components/preferences_dialog.slint",
        "ui/components/preview_batch_dialog.slint",
        "ui/components/proportion_verdicts.slint",
    ] {
        hits.extend(
            source(path)
                .comments()
                .into_iter()
                .filter(|comment| points_to_a_plan(&comment.text))
                .map(|comment| format!("{path}:{}: {}", comment.line, comment.text)),
        );
    }
    assert_eq!(hits, [] as [String; 0]);
}

#[test]
fn the_models_name_no_plan() {
    for sample in [
        concat!("the blue", "print's 4.6"),
        concat!("Blue", "print 6.1"),
        concat!("(spec", " 7)"),
        concat!("--- R3", "A ---"),
        concat!("--- R2", "R ---"),
    ] {
        assert_eq!(plan_markers(sample).len(), 1, "{sample}");
    }
    for sample in [
        "the specification of the stone",
        "--- Quality preset ---",
        "--- Interface ---",
        "RI 1.76",
    ] {
        assert_eq!(plan_markers(sample), [] as [String; 0], "{sample}");
    }

    let mut hits = Vec::new();
    for file in sources("ui/models", "slint") {
        for comment in file.comments() {
            for marker in plan_markers(&comment.text) {
                hits.push(format!("{}:{}: {marker}", file.path(), comment.line));
            }
        }
    }
    assert_eq!(hits, [] as [String; 0]);
}

#[test]
fn the_verdict_comment_names_both_words() {
    let model = source("ui/models/retarget.slint");
    let comment = comment_above(&model, "verdict");
    for part in ["\"Not valid\"", "cannot be applied"] {
        assert!(comment.contains(part), "{comment}");
    }
    let comments: Vec<String> = model
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    let comments = flat(&comments.join(" "));
    assert!(
        !comments.contains("for every option the list offers"),
        "{comments}"
    );
}

#[test]
fn the_comment_of_the_chip_names_the_four_reasons() {
    let comment = comment_above(&source("ui/models/render_jobs.slint"), "chip_visible");
    for part in ["waits, runs or is paused", "while the queue is started"] {
        assert!(comment.contains(part), "{comment}");
    }
}

#[test]
fn the_planner_model_says_what_is_stored() {
    let comments: Vec<String> = source("ui/models/rough_plan.slint")
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    let comments = flat(&comments.join(" "));
    for stale in ["NOT persisted", "FIXED contract"] {
        assert!(!comments.contains(stale), "{stale}");
    }
    assert_eq!(
        comments
            .matches("One input is stored: `time_limit_secs`")
            .count(),
        1,
        "{comments}"
    );
}

#[test]
fn the_path_cache_line_and_its_kind_are_one_contract() {
    let writers: Vec<(String, usize, usize)> = production_sources()
        .iter()
        .map(|file| {
            let texts = file.code().matches("set_path_cache_status(").count();
            let kinds = file
                .code()
                .matches("set_path_cache_status_is_error(")
                .count();
            (file.path().to_owned(), texts, kinds)
        })
        .filter(|&(_, texts, kinds)| texts + kinds > 0)
        .collect();
    assert_eq!(
        writers,
        [("src/gui/preferences/path_cache.rs".to_owned(), 1, 1)]
    );

    let model = source("ui/models/preferences.slint");
    let code = model.code();
    let lines: Vec<&str> = code
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let place = |declaration: &str| {
        lines
            .iter()
            .position(|line| line.contains(declaration))
            .expect(declaration)
    };
    assert_eq!(
        place("<bool> path_cache_status_is_error:"),
        place("<string> path_cache_status:") + 1
    );

    assert_eq!(
        comment_above(&model, "path_cache_status"),
        "What the path cache buttons and the limit last did or could not do. \
         Empty before the first."
    );
}

#[test]
fn the_job_editor_comments_quote_what_rust_sends() {
    let note = "The stone was framed for the old aspect. Load Job View to frame it again.";
    let sender = source("src/gui/render_jobs/edit/seed.rs");
    assert!(
        sender.literals().iter().any(|literal| literal.text == note),
        "{note}"
    );

    let comments: Vec<String> = source("ui/models/job_edit.slint")
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    let comments = flat(&comments.join(" "));
    for quoted in ["\"Job 7\"", "\"181 frames in all\"", note] {
        assert!(comments.contains(quoted), "{quoted}");
    }
    for stale in [
        "Edit Job 7",
        "frames per axis",
        "Different from the live view shape",
        "in place of the form",
        "while you edited it",
    ] {
        assert!(!comments.contains(stale), "{stale}");
    }
}

#[test]
fn the_comment_of_the_count_names_its_function() {
    let comment = comment_above(&source("ui/models/tilt.slint"), "rendered_frame_count");
    assert!(
        comment.contains(
            "`params::rendered_pose_count`, which counts without listing the frames"
        ),
        "{comment}"
    );

    let code = source("src/gui/tilt/video_export/mod.rs").code();
    for listing in ["frame_poses(", "earlier_same_frame("] {
        assert!(!code.contains(listing), "{listing}");
    }
}

/// The module file of the path `parts` behind `gui`, and how many of them its name takes.
fn module_of<'a>(parts: &[&str], files: &'a [SourceText]) -> Option<(&'a SourceText, usize)> {
    let at = |wanted: &str| files.iter().find(|file| file.path() == wanted);
    if parts.first() != Some(&"mod") {
        for taken in (1..=parts.len()).rev() {
            let stem = format!("src/gui/{}", parts[..taken].join("/"));
            let found = at(&format!("{stem}.rs")).or_else(|| at(&format!("{stem}/mod.rs")));
            if let Some(file) = found {
                return Some((file, taken));
            }
        }
    }
    at("src/gui/mod.rs").map(|file| (file, 0))
}

/// Whether `word` stands in `code` as a whole word.
fn names_word(code: &str, word: &str) -> bool {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|found| found == word)
}

/// The first part of the path `gui::..` that leads nowhere in `files`.
///
/// A last part in braces stands for each name in it. `mod` is never a module or an item.
fn missing_target(path: &str, files: &[SourceText]) -> Option<String> {
    if let Some((prefix, names)) = path.split_once("::{") {
        return names
            .trim_end_matches('}')
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .find_map(|name| missing_target(&format!("{prefix}::{name}"), files));
    }
    let parts: Vec<&str> = path.split("::").skip(1).collect();
    let Some((module, taken)) = module_of(&parts, files) else {
        return parts.first().map(|part| (*part).to_owned());
    };
    let code = module.code();
    parts[taken..]
        .iter()
        .find(|part| **part == "mod" || !names_word(&code, part))
        .map(|part| (*part).to_owned())
}

/// The paths that start with `gui::` between two back quotes in the comments of `source`.
fn gui_paths(source: &SourceText) -> Vec<String> {
    let mut paragraphs: Vec<String> = Vec::new();
    for comment in source.comments() {
        match paragraphs.last_mut() {
            Some(paragraph) if !comment.starts_paragraph => {
                paragraph.push(' ');
                paragraph.push_str(&comment.text);
            }
            _ => paragraphs.push(comment.text),
        }
    }
    paragraphs
        .iter()
        .flat_map(|paragraph| {
            let joined = paragraph.replace(":: ", "::");
            joined
                .split('`')
                .skip(1)
                .step_by(2)
                .filter(|quoted| quoted.starts_with("gui::"))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn a_model_comment_names_code_that_exists() {
    let samples: Vec<SourceText> = [
        (
            "src/gui/startup_settings.rs",
            "pub fn local_preview_scale_from_index() {}",
        ),
        ("src/gui/main_window/callbacks.rs", "pub fn wire() {}"),
        (
            "src/gui/editor/shortcuts.rs",
            "pub enum Context {} fn heading() {}",
        ),
    ]
    .map(|(path, text)| SourceText::new(path, text).expect("a Rust sample"))
    .into();
    for path in [
        "gui::startup_settings::local_preview_scale_from_index",
        "gui::main_window::callbacks",
        "gui::editor::shortcuts::Context::heading",
    ] {
        assert_eq!(missing_target(path, &samples), None, "{path}");
    }
    for (path, missing) in [
        ("gui::mod::apply_loaded_settings", "mod"),
        ("gui::startup_settings::nobody", "nobody"),
        ("gui::nowhere", "nowhere"),
        (
            "gui::startup_settings::{local_preview_scale_from_index, nobody}",
            "nobody",
        ),
    ] {
        assert_eq!(
            missing_target(path, &samples).as_deref(),
            Some(missing),
            "{path}"
        );
    }
    let text = "// See `gui::a::\n// b` and `gui::{c,\n// d}`, not `e::f`.\n";
    let joined = SourceText::new("a.slint", text).expect("a Slint sample");
    assert_eq!(gui_paths(&joined), ["gui::a::b", "gui::{c, d}"]);

    let code = sources("src/gui", "rs");
    let mut hits = Vec::new();
    for file in sources("ui/models", "slint") {
        for path in gui_paths(&file) {
            if let Some(missing) = missing_target(&path, &code) {
                hits.push(format!("{}: {path}: {missing}", file.path()));
            }
        }
    }
    assert_eq!(hits, [] as [String; 0]);
}

#[test]
fn the_models_tell_no_history() {
    let gone = [
        concat!("later ", "waves"),
        concat!("fantasy_", "pick"),
        concat!("reset_", "defaults"),
        concat!("open_performance_", "graph"),
        concat!("saved_", "open"),
        concat!("planes_generations_", "match"),
    ];
    let mut hits = Vec::new();
    for file in sources("ui/models", "slint") {
        let comments: Vec<String> = file
            .comments()
            .into_iter()
            .map(|comment| comment.text)
            .collect();
        let comments = flat(&comments.join(" "));
        for word in gone {
            if comments.contains(word) {
                hits.push(format!("{}: {word}", file.path()));
            }
        }
    }
    assert_eq!(hits, [] as [String; 0]);

    let cache = comment_above(
        &source("ui/models/preferences.slint"),
        "path_cache_available",
    );
    assert!(!cache.contains("greyed out"), "{cache}");
    assert!(cache.contains("hides the rows"), "{cache}");
    let offset = comment_above(&source("ui/models/tier_table.slint"), "offset_selected");
    assert!(
        offset.contains("fewer than two tiers are ticked"),
        "{offset}"
    );
}

#[test]
fn one_function_writes_the_status_line() {
    for (text, expected) in [
        (
            "// one\n// two\nin property <int> n: 0; // three",
            "one two three",
        ),
        (
            "// one\n\n// two\nin property <int> n: 0; // three",
            "two three",
        ),
        ("in property <int> n: 0;", ""),
    ] {
        let sample = SourceText::new("a.slint", text).expect("a Slint sample");
        assert_eq!(comment_above(&sample, "n"), expected, "{text}");
    }

    let writers: Vec<(String, usize)> = production_sources()
        .iter()
        .filter(|file| file.path().starts_with("src/gui/editor/sweep/"))
        .map(|file| {
            let calls = file.code().matches("set_status_text(").count();
            (file.path().to_owned(), calls)
        })
        .filter(|&(_, calls)| calls > 0)
        .collect();
    assert_eq!(
        writers,
        [("src/gui/editor/sweep/present.rs".to_owned(), 1)]
    );

    let line = comment_above(&source("ui/models/sweep.slint"), "status_text");
    assert!(line.contains("The sweep of the mode on screen"), "{line}");
}
