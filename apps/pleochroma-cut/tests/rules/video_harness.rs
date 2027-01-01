//! Rules of the video harness: the order of the director's calls that the vertical pass needs,
//! the one place for the second window, the room made before a press and the table of dialogs
//! that debug mode photographs.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::{
    app_source::{read, source, sources},
    markdown::section_lines,
};
use pleochroma_rules::{SlintTree, SourceText, flat, module_doc};

use crate::{
    hits,
    settle::{body, spoken_body},
};

mod run;

/// What `series_caption` does, in this order: the whole window at rest, the step, the whole
/// window at rest again, and only then the shot of the tier column.
const CAPTION_CALLS: [&str; 6] = [
    "series_track::whole(",
    "hold(OUTRO_HOLD)",
    "series_track::step(",
    "hold(INTRO_HOLD)",
    "series_track::region(",
    "hold(CAPTION_HOLD)",
];

#[test]
fn the_director_holds_the_whole_window_on_both_sides_of_a_cut() {
    let file = source("tests/tutorial_videos/director/episode.rs");
    let code = file.code();
    let from = code
        .find("fn series_caption(")
        .unwrap_or_else(|| panic!("there is no fn series_caption"));
    let to = code
        .find("fn tier_column(")
        .unwrap_or_else(|| panic!("there is no fn tier_column"));
    let body = &code[from..to];
    let places: Vec<usize> = CAPTION_CALLS
        .iter()
        .map(|call| {
            body.find(call)
                .unwrap_or_else(|| panic!("series_caption has no {call}"))
        })
        .collect();
    assert!(places.is_sorted(), "{CAPTION_CALLS:?} stand at {places:?}");
}

const VIDEOS: &str = "tests/tutorial_videos/";

/// The files of the video harness whose code holds `form`, without the folder.
fn files_with(form: &str) -> BTreeSet<String> {
    sources("tests/tutorial_videos", "rs")
        .iter()
        .filter(|file| !hits("video-harness", file, &[form]).is_empty())
        .map(|file| file.path().trim_start_matches(VIDEOS).to_owned())
        .collect()
}

fn names(of: &[&str]) -> BTreeSet<String> {
    of.iter().map(|name| (*name).to_owned()).collect()
}

/// The code of the function `item` of a harness file, without white space.
fn compact_body(file: &str, item: &str) -> String {
    let text = body(&source(&format!("{VIDEOS}{file}")), item)
        .unwrap_or_else(|| panic!("{file} has no {item}"));
    compact(&text)
}

fn compact(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}

#[test]
fn a_second_window_is_attached_and_clicked_in_one_module() {
    let sample = SourceText::new(
        "a.rs",
        "film.rec\n    .detach_window();\n// rec.detach_window();",
    )
    .unwrap_or_else(|| panic!("read sample"));
    assert_eq!(hits("video-harness", &sample, &["rec.detach_window("]).len(), 1);
    for form in ["rec.attach_window(", "rec.detach_window("] {
        assert_eq!(files_with(form), names(&["attached.rs", "debug_rec.rs"]), "{form}");
    }
    for form in [
        "click_secondary",
        "click_secondary_spot",
        "click_compare",
        "attached_window",
        "attached_origin",
        "attach_help_window",
    ] {
        assert_eq!(files_with(form), names(&[]), "{form}");
    }
    for (item, forms) in [
        (
            "fn click_in_window(",
            &["debug_log::target(", "self.cursor="][..],
        ),
        ("fn attach_window(", &["may_attach("][..]),
        ("fn detach_window(", &["self.attached=None"][..]),
    ] {
        let code = compact_body("attached.rs", item);
        for form in forms {
            assert!(code.contains(form), "{item} has no {form}");
        }
    }
}

/// Every function of `source` with its body.
fn functions(source: &SourceText) -> Vec<(String, String)> {
    let code = source.code();
    let in_name = |ch: char| ch.is_alphanumeric() || ch == '_';
    code.match_indices("fn ")
        .filter(|&(at, _)| !code[..at].chars().next_back().is_some_and(in_name))
        .filter_map(|(at, word)| {
            let rest = &code[at..];
            let name: String = rest[word.len()..]
                .chars()
                .take_while(|&ch| in_name(ch))
                .collect();
            let tail = SourceText::new("tail.rs", rest)?;
            Some((name, body(&tail, "fn ")?))
        })
        .collect()
}

/// What presses or turns the wheel.
const PRESSES: [&str; 4] = [
    "rec.click_at(",
    "rec.scroll_at(",
    "WindowEvent::PointerPressed",
    "WindowEvent::PointerScrolled",
];

/// The files whose presses do not go to a main window that something could lie over.
const OTHER_WINDOW: [(&str, &str); 5] = [
    ("attached.rs", "clicks in the attached window"),
    ("compare_capture.rs", "the Compare window"),
    ("debug_rec.rs", "the recorder itself"),
    ("debug_driver.rs", "the recorder itself"),
    ("startup.rs", "before the recording"),
];

fn presses(body: &str) -> bool {
    let code = compact(body);
    PRESSES.iter().any(|form| code.contains(form))
}

/// The functions of `source` that press without looking for a window above the point.
fn blind_presses(source: &SourceText) -> Vec<String> {
    functions(source)
        .into_iter()
        .filter(|(_, body)| presses(body) && !compact(body).contains("uncover("))
        .map(|(name, _)| name)
        .collect()
}

#[test]
fn every_press_on_the_main_window_uncovers_its_target() {
    let read_sample =
        |text: &str| SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
    let blind = read_sample("fn a() { self.rec\n.click_at(w, p, o)?; }");
    assert_eq!(blind_presses(&blind), ["a"]);
    let seeing = read_sample("fn a() { self.uncover(p)?; self.rec\n.click_at(w, p, o)?; }");
    assert_eq!(blind_presses(&seeing), [] as [String; 0]);

    let mut reported = Vec::new();
    let mut other = BTreeSet::new();
    for file in sources("tests/tutorial_videos", "rs") {
        let name = file.path().trim_start_matches(VIDEOS).to_owned();
        if OTHER_WINDOW.iter().any(|(path, _)| *path == name) {
            if functions(&file).iter().any(|(_, body)| presses(body)) {
                other.insert(name);
            }
            continue;
        }
        reported.extend(
            blind_presses(&file)
                .into_iter()
                .map(|function| format!("{name}: {function}")),
        );
    }
    assert_eq!(reported, [] as [String; 0]);
    for (path, reason) in OTHER_WINDOW {
        assert!(other.contains(path), "{path} ({reason}) presses nothing any more");
    }

    for (file, item) in [
        ("scripts/actions.rs", "fn pointer("),
        ("operator.rs", "fn pointer_move("),
    ] {
        assert!(compact_body(file, item).contains("uncover("), "{file}: {item}");
    }
    let step = compact_body("director.rs", "fn step_inner(");
    assert_eq!(step.matches("keep_guide_clear(").count(), 2);
    assert_eq!(files_with("place_window("), names(&[]));
}

/// The dialogs debug mode does not photograph, with the reason.
const NOT_PHOTOGRAPHED: [(&str, &str); 6] = [
    (
        "TutorialsModel.browser_open",
        "every video opens it in its setup",
    ),
    (
        "root.welcome_open",
        "a question of a first start, which the harness profile never shows",
    ),
    (
        "root.update_consent_open",
        "a question of a first start, which the harness profile never shows",
    ),
    (
        "root.radv_prompt_open",
        "a question of a first start, which the harness profile never shows",
    ),
    ("PhysicscolorModel.ui_enabled", "a special build"),
    ("PhysicscolorModel.color_conflict_name", "a special build"),
];

/// The `Global.property` and `root.property` words of a condition.
fn flags_of(condition: &str) -> Vec<String> {
    condition
        .split(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.')))
        .filter_map(|word| {
            let (owner, rest) = word.split_once('.')?;
            let property = rest.split('.').next()?;
            (owner == "root" || owner.starts_with(char::is_uppercase))
                .then(|| format!("{owner}.{property}"))
        })
        .collect()
}

/// The read of `flag` as the table writes it.
fn getter(flag: &str) -> String {
    let (owner, property) = flag.split_once('.').unwrap_or_else(|| panic!("{flag}"));
    let property = property.replace('-', "_");
    if owner == "root" {
        format!("ui.get_{property}()")
    } else {
        format!("global::<{owner}>().get_{property}()")
    }
}

#[test]
fn every_dialog_of_the_main_window_has_a_debug_picture() {
    assert_eq!(
        flags_of("FooModel.open || root.bar_open"),
        ["FooModel.open", "root.bar_open"]
    );
    let mut conditions = 0;
    let mut flags = BTreeSet::new();
    for file in sources("ui/components/app", "slint") {
        if !file.path().ends_with("_dialogs.slint") {
            continue;
        }
        let tree = SlintTree::new(&file);
        for (id, block) in tree.blocks().iter().enumerate() {
            let mounted = !block.kind.is_empty()
                && block
                    .parent
                    .is_some_and(|parent| tree.blocks()[parent].component.is_some());
            if mounted && let Some(condition) = tree.condition(id) {
                conditions += 1;
                flags.extend(flags_of(&condition));
            }
        }
    }
    assert!(conditions >= 20, "only {conditions} dialogs were found");

    let table = compact(&source("tests/tutorial_videos/debug_overlays.rs").code());
    assert!(table.contains("get_popped_out()"), "a popped-out gallery is a window");
    let excepted = |flag: &str| NOT_PHOTOGRAPHED.iter().any(|(name, _)| *name == flag);
    let missing: Vec<&String> = flags
        .iter()
        .filter(|flag| !excepted(flag) && !table.contains(&getter(flag)))
        .collect();
    assert_eq!(missing, [] as [&String; 0]);
    for (name, reason) in NOT_PHOTOGRAPHED {
        assert!(flags.contains(name), "{name} ({reason}) is mounted no more");
        assert!(!table.contains(&getter(name)), "{name} stands in the table");
    }
}

/// The files a filmed step can run: the videos and the shared harness modules.
fn film_sources() -> Vec<SourceText> {
    [
        "tests/tutorial_videos",
        "src/harness_effects",
        "src/harness_kit",
        "src/harness_lessons",
        "src/harness_routes",
    ]
    .into_iter()
    .flat_map(|folder| sources(folder, "rs"))
    .chain([
        source("src/harness_effects.rs"),
        source("src/harness_lessons.rs"),
        source("src/harness_routes.rs"),
    ])
    .collect()
}

/// The film of the context help step is the shared route, which names the page and not the
/// number of its section.
#[test]
fn a_video_step_films_only_the_route_of_its_lesson() {
    assert_eq!(files_with("film_context_help"), names(&[]));
    let numbered: Vec<String> = film_sources()
        .into_iter()
        .filter(|file| !hits("video-harness", file, &["get_scroll_section("]).is_empty())
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(numbered, [] as [String; 0]);

    let route = body(
        &source("src/harness_routes/preferences/help.rs"),
        "fn open_context_help(",
    )
    .unwrap_or_else(|| panic!("there is no fn open_context_help"));
    assert!(route.contains("topics::CUTTING_TABLE"), "{route}");
    assert!(!route.contains("get_chapter_title("), "{route}");

    let table = source(&format!("{VIDEOS}scripts/script_table/viewing_actions.rs"));
    let code = flat(&table.code_and_strings());
    let from = code
        .find("\"app-help-viewer\", 2")
        .unwrap_or_else(|| panic!("there is no row for the step"));
    let row = code[from..]
        .split("Row::new(")
        .next()
        .unwrap_or_default();
    assert!(row.contains("open_context_help(f)?"), "{row}");
    assert!(row.contains("f.hold(Duration::from_secs(3))?"), "{row}");
    assert_eq!(row.matches("f.").count(), 1, "{row}");
    assert_eq!(row.matches("(f").count(), 1, "{row}");
}

#[test]
fn no_step_of_a_video_skips_the_health_check() {
    let finish = compact_body("director.rs", "fn finish_step(");
    let checks: Vec<usize> = finish
        .match_indices("self.health(label)?;")
        .map(|(at, _)| at)
        .collect();
    let settle = finish
        .find("self.wait_for_settlement(before,self.lesson_settlement,true)?")
        .unwrap_or_else(|| panic!("finish_step does not settle the action and camera: {finish}"));
    let marked = finish
        .find("self.settled_at.set(mark)")
        .expect("a successful step advances the marker");
    assert_eq!(checks.len(), 2, "{finish}");
    assert!(checks[0] < settle && settle < checks[1] && checks[1] < marked, "{finish}");

    let step = compact_body("director.rs", "fn step(");
    let authored = step
        .find("self.lesson_settlement=authored_girdle_need(guide,n)?;")
        .expect("read the authored settlement requirement");
    let before = step.find("self.settlement_start()").expect("read before the action");
    let acted = step.find(".step_inner(").expect("carry out the step");
    let finished = step
        .find(".and_then(|()|self.finish_step(&label,before))")
        .expect("check the outcome of every completed step");
    let reset = step.find("self.lesson_settlement=SettleNeed::Observe;")
        .expect("restore the default after finishing");
    let logged = step.find("debug_log::end_step(").expect("log the result");
    assert!(authored < before && before < acted && acted < finished, "{step}");
    assert!(finished < reset && reset < logged, "{step}");
    let inner = compact_body("director.rs", "fn step_inner(");
    assert!(!inner.contains(".health("), "{inner}");

    let health = compact_body("director/health.rs", "fn health(");
    assert!(health.contains("self.heard.replace("), "{health}");
    assert!(health.contains("said::shown_card"), "{health}");
    assert!(!health.contains("get_toast_visible("), "{health}");
    let episode = compact_body("director/episode.rs", "fn film_episode(");
    assert!(episode.contains("heard.set("), "{episode}");
}

/// Each file of the video harness whose code, without white space, holds `form`, and how often.
fn occurrences(form: &str) -> Vec<(String, usize)> {
    sources("tests/tutorial_videos", "rs")
        .iter()
        .filter_map(|file| {
            let count = compact(&file.code()).matches(form).count();
            (count > 0).then(|| (file.path().trim_start_matches(VIDEOS).to_owned(), count))
        })
        .collect()
}

/// The calls of the recorder wrapper that emit frames or mock time.
const GUARDED: [&str; 10] = [
    "fn wait_while_recording(",
    "fn drag(",
    "fn hold(",
    "fn move_to(",
    "fn click(",
    "fn click_at(",
    "fn type_text(",
    "fn scroll_at(",
    "fn scroll_at_in(",
    "fn press_keys(",
];

#[test]
fn every_frame_of_a_video_is_guarded() {
    // The signature of the one function that returns the options is not a literal of them.
    let literals: Vec<(String, usize)> = occurrences("RecorderOptions{")
        .into_iter()
        .filter_map(|(file, count)| {
            let returned = occurrences("->RecorderOptions{")
                .iter()
                .find(|(name, _)| *name == file)
                .map_or(0, |(_, count)| *count);
            (count > returned).then(|| (file, count - returned))
        })
        .collect();
    assert_eq!(literals, [("recording_options.rs".to_owned(), 1)]);
    let options = compact_body("recording_options.rs", "fn recorder_options(");
    assert!(options.contains("forbidden_texts:"), "{options}");
    assert!(options.contains("PRIVATE_ON_SCREEN"), "{options}");

    let mut starts = Vec::new();
    for file in sources("tests/tutorial_videos", "rs") {
        let code = compact(&file.code());
        for (at, _) in code.match_indices("Recorder::start(") {
            assert!(code[..at].ends_with("DebugRec::new("), "{}", file.path());
            starts.push(file.path().trim_start_matches(VIDEOS).to_owned());
        }
    }
    starts.sort();
    assert_eq!(starts, ["director.rs", "director/episode.rs"]);

    assert_eq!(files_with("set_text_source("), names(&["debug_rec.rs"]));
    // The one helper every call goes through asks the guard of a debug run and of a recording.
    let guarded = compact_body("debug_rec.rs", "fn guarded<T>(");
    assert!(guarded.contains("guard.around("), "{guarded}");
    assert!(guarded.contains("guard.explain("), "{guarded}");
    for item in GUARDED {
        let code = compact_body("debug_rec.rs", item);
        assert!(code.contains("guarded("), "{item} is not guarded: {code}");
    }
    for gone in ["private_finding", "scan_compare_text", "visible_texts"] {
        assert_eq!(occurrences(gone), [] as [(String, usize); 0], "{gone}");
    }
}

#[test]
fn a_still_window_is_rendered_once_for_six_frames() {
    let file = source(&format!("{VIDEOS}recording_options.rs"));
    let declared = file
        .code()
        .matches("const STILL_REUSE_FRAMES: u32 = 6;")
        .count();
    assert_eq!(declared, 1);
    let options = compact_body("recording_options.rs", "fn recorder_options(");
    assert!(
        options.contains("still_reuse_frames:STILL_REUSE_FRAMES"),
        "{options}"
    );
    assert!(
        file.comments()
            .iter()
            .any(|comment| comment.doc && comment.text.contains("at most 6 frames"))
    );
}

#[test]
fn the_debug_log_is_finished_once() {
    let register = compact_body("main.rs", "fn register(");
    let finishes: Vec<usize> = register
        .match_indices("debug_log::finish(")
        .map(|(at, _)| at)
        .collect();
    assert_eq!(finishes.len(), 2, "{register}");
    let place = |form: &str| {
        register
            .find(form)
            .unwrap_or_else(|| panic!("register has no {form}: {register}"))
    };
    let marked = place("logged.set(true)");
    assert!(finishes[0] < marked && marked < finishes[1], "{register}");
    assert!(place("!logged.get()") < finishes[1], "{register}");
    let pictures = place("failure_capture::save_failure(");
    assert!(finishes[0] < pictures && pictures < finishes[1], "{register}");

    let finish = compact_body("debug_log.rs", "fn finish(");
    assert!(finish.contains("sink.cur.close("), "{finish}");
    assert!(!finish.contains("sink.cur.finished="), "{finish}");
}

#[test]
fn existing_videos_take_their_numbers_before_the_playlist_is_written() {
    let body = compact_body("main.rs", "fn main(");
    let places = |form: &str| -> Vec<usize> { body.match_indices(form).map(|(at, _)| at).collect() };
    let renamed = places("renumber(");
    let written = places("write_playlist(");
    let run = places(".run()");
    assert_eq!((renamed.len(), written.len(), run.len()), (1, 2, 1), "{body}");
    assert!(renamed[0] < written[0], "{body}");
    assert!(written[0] < run[0] && run[0] < written[1], "{body}");
    let main = source(&format!("{VIDEOS}main.rs")).code();
    assert!(!main.contains("mod numbering;"));
}

#[test]
fn rendering_again_opens_no_window() {
    let main = source("tests/tutorial_videos/main.rs");
    let code = main.code();
    let from = code
        .find("fn main(")
        .unwrap_or_else(|| panic!("there is no fn main"));
    let body = &code[from..];
    let places: Vec<usize> = [
        "config.series_render",
        "series::render_again(",
        "Harness::new()",
    ]
    .iter()
    .map(|form| {
        body.find(form)
            .unwrap_or_else(|| panic!("main has no {form}"))
    })
    .collect();
    assert!(places.is_sorted(), "the run ends before the harness: {places:?}");

    let config = source("tests/tutorial_videos/config.rs");
    assert!(config.code().matches("ARG_SERIES_RENDER").count() >= 3);
    assert_eq!(
        config
            .code_and_strings()
            .matches("\"--series-render\"")
            .count(),
        1
    );
}

#[test]
fn the_debug_document_lists_every_overlay() {
    let table = source("tests/tutorial_videos/debug_overlays.rs");
    let code = table.code_and_strings();
    let lines: Vec<&str> = code.lines().collect();
    let listed: Vec<String> = table
        .literals()
        .into_iter()
        .filter(|literal| lines[literal.line - 1].contains("name: \""))
        .map(|literal| literal.text)
        .collect();
    let page = read("tests/tutorial_videos/DEBUG_MODE.md");
    let written: Vec<&str> = section_lines(&page, "During pictures")
        .into_iter()
        .filter_map(|line| line.strip_prefix("- "))
        .collect();
    assert_eq!(written, listed);
    assert_eq!(listed.len(), 34);
    assert_eq!(listed.first().map(String::as_str), Some("Command Palette"));
    assert_eq!(listed.last().map(String::as_str), Some("Close"));
    assert!(listed.iter().any(|name| name == "Tilt Performance"));
    assert!(!listed.iter().any(|name| name == "Performance Graph"));
}

#[test]
fn the_saved_variant_has_one_name() {
    let homes: Vec<String> = film_sources()
        .into_iter()
        .flat_map(|file| {
            let path = file.path().to_owned();
            file.literals()
                .into_iter()
                .filter(|literal| literal.text == "Sunset Sapphire")
                .map(move |_| path.clone())
        })
        .collect();
    assert_eq!(homes, ["src/harness_routes/materials/variants.rs"]);

    let route = source("src/harness_routes/materials/variants.rs");
    let video = source(&format!("{VIDEOS}event_extras/color_variant_routes.rs"));
    for file in [&route, &video] {
        let code = file.code();
        assert!(code.contains("SAVED_VARIANT"), "{}", file.path());
        assert!(!code.contains("SAVED_NAME"), "{}", file.path());
    }
    let saved = body(&route, "fn variant_saved(")
        .unwrap_or_else(|| panic!("there is no fn variant_saved"));
    assert!(saved.contains("SAVED_VARIANT"), "{saved}");
}

/// The line of the debug document for each secondary window, in the order of
/// `SecondaryWindow::ALL`.
fn window_lines() -> Vec<String> {
    let windows = source("src/harness_support/windows.rs");
    let code = windows.code_and_strings();
    let Some((list, _)) = code
        .split_once("const ALL")
        .and_then(|(_, rest)| rest.split_once("];"))
    else {
        panic!("there is no const ALL");
    };
    let arm = |item: &str, window: &str| -> String {
        let arms = spoken_body(&windows, item).unwrap_or_else(|| panic!("there is no {item}"));
        let Some((text, _)) = arms
            .split_once(&format!("Self::{window} => \""))
            .and_then(|(_, rest)| rest.split_once('"'))
        else {
            panic!("{item} has no arm for {window}");
        };
        text.to_owned()
    };
    list.split("Self::")
        .skip(1)
        .map(|part| {
            let window: String = part
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect();
            let name = arm("fn name(", &window);
            let label = arm("fn label(", &window);
            format!("- `{name}` ({label})")
        })
        .collect()
}

#[test]
fn the_debug_document_lists_every_window() {
    let expected = window_lines();
    assert_eq!(expected.len(), 9);
    assert_eq!(expected.first().map(String::as_str), Some("- `help` (Help)"));
    assert_eq!(expected.last().map(String::as_str), Some("- `paths` (Paths)"));
    let page = read("tests/tutorial_videos/DEBUG_MODE.md");
    let written: Vec<&str> = section_lines(&page, "What is in the folder")
        .into_iter()
        .map(str::trim)
        .filter(|line| {
            line.strip_prefix("- `")
                .and_then(|rest| rest.split_once('`'))
                .is_some_and(|(_, label)| label.starts_with(" (") && label.ends_with(')'))
        })
        .collect();
    assert_eq!(written, expected);
}

/// The documents and the owner's script look for a debug folder under the name it is made with.
#[test]
fn the_documents_name_the_debug_folder_as_it_is_made() {
    for path in ["../../README.md", "tests/tutorial_videos/DEBUG_MODE.md"] {
        let page = read(path);
        assert!(!page.contains("debug/<tutorial-id>/"), "{path}");
        assert!(page.contains("debug/<tutorial-id>-<run-id>/"), "{path}");
    }

    let script = read("../../scripts/run_open_items.sh");
    let from = script
        .find("tutorials_debug() {")
        .unwrap_or_else(|| panic!("there is no tutorials_debug"));
    let function = script[from..]
        .lines()
        .take_while(|line| *line != "}")
        .collect::<Vec<_>>()
        .join("\n");
    for form in [
        "\"$out/debug/$id\"-*",
        "-[0-9]+-[0-9]+-[0-9]+$",
        "no debug folder for $id",
    ] {
        assert!(function.contains(form), "no {form}: {function}");
    }
    assert!(!function.contains("\"$out/debug/$id\" ]"), "{function}");

    let reserve = spoken_body(
        &source("test-support/src/capture_files.rs"),
        "fn reserve_directory(",
    )
    .unwrap_or_else(|| panic!("there is no fn reserve_directory"));
    assert!(reserve.contains("{id}-{time}-{pid}-{run}"), "{reserve}");
}

/// Whether `text` holds a number of the form digits, dot, digits, dot, digits.
fn holds_a_version(text: &str) -> bool {
    text.split(|ch: char| !(ch.is_ascii_digit() || ch == '.'))
        .any(|word| word.split('.').filter(|part| !part.is_empty()).count() >= 3)
}

#[test]
fn the_video_docs_name_what_the_build_does() {
    let build = source("build.rs").code_and_strings();
    for form in ["CARGO_FEATURE_UI_HARNESS", "with_debug_info("] {
        assert!(build.contains(form), "build.rs has no {form}");
    }

    let doc = |file: &str| {
        module_doc(&read(&format!("{VIDEOS}{file}")))
            .unwrap_or_else(|| panic!("{file} has no module doc"))
    };
    let main = doc("main.rs");
    assert!(
        main.contains("`build.rs` adds for the feature `ui-harness`"),
        "{main}"
    );
    for gone in [
        "--features gpu (faster",
        "the alias's environment",
        "the same without the alias",
    ] {
        assert!(!main.contains(gone), "main.rs says {gone}");
    }

    let config = source(&format!("{VIDEOS}config.rs")).comments();
    assert!(
        !config
            .iter()
            .any(|comment| comment.text.contains("`USERNAME`"))
    );
    assert!(
        config
            .iter()
            .any(|comment| comment.text.contains(r"\\?\"))
    );

    let driver = doc("debug_driver.rs");
    assert!(holds_a_version("uiprobe 1.2.3,"));
    assert!(!holds_a_version("33 ms. 1.5 s"));
    assert!(!holds_a_version(&driver), "{driver}");

    assert_eq!(
        files_with("page_shot("),
        names(&["debug_log/extra_shot.rs", "scripts/lesson_routes.rs"])
    );
    let extra = doc("debug_log/extra_shot.rs");
    assert!(extra.contains("Editor Details"), "{extra}");
    assert!(!extra.contains("Rough Color"), "{extra}");

    let page = read("tests/tutorial_videos/DEBUG_MODE.md");
    let folder = section_lines(&page, "What is in the folder").join("\n");
    assert!(folder.contains("NN-details-main.png"), "{folder}");
}
