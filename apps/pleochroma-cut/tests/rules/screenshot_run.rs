//! Rules of the screenshot run: it takes a picture only of a state it reached, it waits for the
//! picture by asking the app, and only its harness can empty a copy of the library.

use pleochroma_cut_test_support::app_source::{
    app_root, folded_tree, production_sources, read, source, sources,
};
use pleochroma_rules::{Fact, Rel, SourceText, check_facts, flat};

use super::settle::{body, spoken_body};

mod refresh_script;
mod shot_look;
mod shot_results;
mod shot_sources;
mod shot_states;
mod verification;

/// The sources of the screenshot run.
fn screens() -> Vec<SourceText> {
    sources("tests/ui_screens", "rs")
}

/// A Rust sample for a control case.
fn sample(path: &str, text: &str) -> SourceText {
    SourceText::new(path, text).expect("a Rust sample")
}

/// The file of `files` with this name.
fn named<'a>(files: &'a [SourceText], name: &str) -> Option<&'a SourceText> {
    files
        .iter()
        .find(|file| file.path().ends_with(&format!("/{name}")))
}

/// The code of the item `item` of the file `name`, or nothing.
fn item_of(files: &[SourceText], name: &str, item: &str) -> String {
    named(files, name)
        .and_then(|file| body(file, item))
        .unwrap_or_default()
}

/// How often `part` is in the code of all `files`.
fn occurrences(files: &[SourceText], part: &str) -> usize {
    files
        .iter()
        .map(|file| file.code().matches(part).count())
        .sum()
}

#[test]
fn no_application_can_empty_a_library() {
    let manifest = read("Cargo.toml");
    let feature = "pleochroma-vault/library-copy";
    assert_eq!(manifest.matches(feature).count(), 1);
    let harness = manifest
        .split_once("\nui-harness = [")
        .and_then(|(_, after)| after.split_once(']'))
        .map(|(list, _)| list)
        .expect("the ui-harness feature");
    assert!(harness.contains(feature), "{harness}");
    let call = "clear_personal_rows(";
    assert_eq!(occurrences(&production_sources(), call), 0);
    let copy = source("src/harness_kit/library_source.rs");
    assert_eq!(copy.code().matches(call).count(), 1);
}

/// Where a string of `files` says that a picture is taken although its state was not reached.
fn taken_anyway(files: &[SourceText]) -> Vec<String> {
    files
        .iter()
        .flat_map(|file| {
            file.literals()
                .into_iter()
                .filter(|literal| literal.text.contains("photographed anyway"))
                .map(move |literal| format!("{}:{}", file.path(), literal.line))
        })
        .collect()
}

#[test]
fn no_shot_is_taken_anyway() {
    let control = sample(
        "tests/ui_screens/sample.rs",
        r#"fn a() { note("x; photographed anyway"); }"#,
    );
    assert_eq!(taken_anyway(&[control]).len(), 1);
    let files = screens();
    assert_eq!(taken_anyway(&files), [] as [String; 0]);
    let kit = named(&files, "kit.rs").expect("kit.rs").code();
    let head = kit
        .split_once("fn wait_live(")
        .and_then(|(_, after)| after.split_once('{'))
        .map(|(head, _)| head)
        .expect("the wait for the live render");
    assert!(head.contains("-> Result<(), String>"), "{head}");
}

/// What lets a capture of the main window happen before its picture is settled.
fn unsettled_captures(files: &[SourceText]) -> Vec<String> {
    let mut problems = Vec::new();
    let capture = "screenshot::capture(";
    let allowed: usize = [
        ("kit.rs", "fn capture("),
        ("kit.rs", "fn snap_window"),
        ("ri_shots.rs", "fn stone_ri_hint_at("),
    ]
    .iter()
    .map(|(name, item)| item_of(files, name, item).matches(capture).count())
    .sum();
    if occurrences(files, capture) != allowed {
        problems.push("a capture outside the capturing functions".to_owned());
    }
    if !item_of(files, "kit.rs", "fn snap_main(").contains("settle_picture()?") {
        problems.push("snap_main does not settle the picture".to_owned());
    }
    for file in files {
        let path = file.path();
        if !path.ends_with("/kit.rs")
            && !path.ends_with("/nav.rs")
            && file.code().contains(".settle_solid(")
        {
            problems.push(format!("{path} settles the Solid picture by itself"));
        }
    }
    if item_of(files, "kit.rs", "struct Sc<").contains("stale") {
        problems.push("a shot can be marked stale instead of refused".to_owned());
    }
    problems
}

#[test]
fn every_capture_of_the_main_window_settles_first() {
    let control = sample(
        "tests/ui_screens/kit.rs",
        "fn snap_main() { let _ = self.settle_solid(); }",
    );
    assert_eq!(
        unsettled_captures(&[control]),
        ["snap_main does not settle the picture"]
    );
    assert_eq!(unsettled_captures(&screens()), [] as [String; 0]);
}

/// Where a shot reads a state out of a status line.
fn status_line_reads(files: &[SourceText]) -> Vec<String> {
    files
        .iter()
        .flat_map(|file| {
            let code = file.code();
            ["BUSY_WORDS", "busy_status(", "settle_compare("]
                .into_iter()
                .filter(move |word| code.contains(word))
                .map(move |word| format!("{}: {word}", file.path()))
        })
        .collect()
}

#[test]
fn no_shot_reads_a_state_out_of_a_status_line() {
    let control = sample(
        "tests/ui_screens/sample.rs",
        "fn a() { if !busy_status(x) {} }",
    );
    assert_eq!(status_line_reads(&[control]).len(), 1);
    let files = screens();
    assert_eq!(status_line_reads(&files), [] as [String; 0]);
    let settle = item_of(&files, "window_shots.rs", "fn settle_comparison(");
    for asked in [
        "comparison_unsettled()",
        "get_tilt_running()",
        "get_pattern_state()",
        "measured(",
    ] {
        assert!(settle.contains(asked), "{asked}");
    }
}

/// The text from the first `{` of `code` to the brace that closes it.
fn block(code: &str) -> &str {
    let Some(open) = code.find('{') else {
        return "";
    };
    let mut depth = 0_usize;
    for (at, character) in code[open..].char_indices() {
        match character {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &code[open..=open + at];
                }
            }
            _ => {}
        }
    }
    &code[open..]
}

/// The `while` loops of `files` that pump: the pumped time of the harness is not real time.
fn pumping_loops(files: &[SourceText]) -> Vec<String> {
    let word = |character: char| character.is_alphanumeric() || character == '_';
    files
        .iter()
        .flat_map(|file| {
            let code = file.code();
            code.match_indices("while")
                .filter(|&(at, found)| {
                    !code[..at].ends_with(word) && !code[at + found.len()..].starts_with(word)
                })
                .filter(|&(at, _)| block(&code[at..]).contains("pump("))
                .map(|(at, _)| {
                    let line = code[..at].matches('\n').count() + 1;
                    format!("{}:{line}", file.path())
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn a_shot_never_loops_on_mock_time() {
    let looping = sample(
        "tests/ui_screens/a.rs",
        "fn a() { while x() { pump(15); } }",
    );
    let bounded = sample(
        "tests/ui_screens/b.rs",
        "fn b() { for _ in 0..8 { pump(150); } }",
    );
    assert_eq!(
        pumping_loops(&[looping, bounded]),
        [concat!("tests/ui_screens/a.rs:", "1")]
    );
    assert_eq!(pumping_loops(&screens()), [] as [String; 0]);
}

/// What leaves the gestures card on a picture.
fn open_gestures_cards(files: &[SourceText]) -> Vec<String> {
    let mut problems = Vec::new();
    for file in files {
        let (path, code) = (file.path(), file.code());
        if !path.ends_with("/kit.rs") && code.contains("gestures_seen") {
            problems.push(format!("{path} handles the gestures card by itself"));
        }
        if code.contains("hide_gestures") {
            problems.push(format!("{path} hides the gestures card for one shot"));
        }
    }
    let prepare = item_of(files, "kit.rs", "fn prepare(");
    let closes_after_sizing = prepare
        .find("size_window(")
        .is_some_and(|sized| prepare[sized..].contains("close_gestures_card("));
    if !closes_after_sizing {
        problems.push("prepare does not close the gestures card".to_owned());
    }
    let close = item_of(files, "kit.rs", "fn close_gestures_card(");
    for call in ["invoke_gestures_seen_set(true)", "set_gestures_seen(true)"] {
        if !close.contains(call) {
            problems.push(format!("close_gestures_card does not call {call}"));
        }
    }
    problems
}

#[test]
fn every_shot_closes_the_gestures_card() {
    let control = sample(
        "tests/ui_screens/kit.rs",
        "fn prepare() { size_window(); }\n\
         fn close_gestures_card() { v.invoke_gestures_seen_set(true); v.set_gestures_seen(true); }",
    );
    assert_eq!(
        open_gestures_cards(&[control]),
        ["prepare does not close the gestures card"]
    );
    assert_eq!(open_gestures_cards(&screens()), [] as [String; 0]);
}

/// The code with its strings of the item `item` of the file `name`, or nothing.
fn spoken_item(files: &[SourceText], name: &str, item: &str) -> String {
    named(files, name)
        .and_then(|file| spoken_body(file, item))
        .unwrap_or_default()
}

/// Where a file other than `frame.rs` scrolls or crops on its own.
fn own_scrolling(files: &[SourceText]) -> Vec<String> {
    let mut problems = Vec::new();
    for file in files {
        let name = file.path().rsplit('/').next().unwrap_or_default();
        let text: String = file.code_and_strings().split_whitespace().collect();
        let scrolls = text.contains(".scroll(0.0") || text.contains("PointerScrolled");
        if scrolls && name != "frame.rs" {
            problems.push(format!("{name} turns the wheel itself"));
        }
        if text.contains("\"EditorInspector\")?.crop(") {
            problems.push(format!("{name} crops to the whole inspector"));
        }
        if file.code().contains("struct Rect") {
            problems.push(format!("{name} has a rectangle of its own"));
        }
    }
    problems
}

#[test]
fn the_shots_scroll_and_crop_in_one_place() {
    let control = sample(
        "tests/ui_screens/sample.rs",
        "fn a() { area.scroll(0.0, -300.0); }",
    );
    assert_eq!(
        own_scrolling(&[control]),
        ["sample.rs turns the wheel itself"]
    );
    let files = screens();
    assert_eq!(own_scrolling(&files), [] as [String; 0]);

    let objective = item_of(&files, "editor_shots.rs", "fn optimizer_1(");
    assert!(objective.contains("inspector_shot("), "{objective}");
    assert!(!objective.contains(".union("), "{objective}");

    let compare = item_of(&files, "ri_shots.rs", "fn compare_with_tilt(");
    assert!(compare.contains("tilt_rows_into_view("), "{compare}");
    assert!(!compare.contains(".scroll("), "{compare}");
    let rows = item_of(&files, "ri_shots.rs", "fn tilt_rows_into_view(");
    let pane_names = spoken_item(&files, "ri_shots.rs", "fn tilt_rows_into_view(");
    for pane in [
        "OptimizerComparePane::comparison_scroll",
        "CompareMetricsStrip::narrow_scroll",
        "CompareMetricsStrip::wide_scroll",
    ] {
        assert!(pane_names.contains(pane), "{pane_names}");
    }
    let outer = rows
        .find(".discover(")
        .expect("the outer pane reveals the figures");
    let inner = rows
        .find(".discover_nested(")
        .expect("the inner pane reveals the tilt rows");
    let turned = rows
        .find("reveal_nested(")
        .expect("the complete group is brought into view");
    let settled = rows
        .find("settle_comparison(")
        .expect("the comparison is settled");
    let checked = rows
        .rfind(".check(")
        .expect("the caption and rows are checked");
    assert!(
        outer < inner && inner < turned && turned < settled && settled < checked,
        "{rows}"
    );

    let section = spoken_item(&files, "color_shots.rs", "fn variants_section(");
    for part in [
        "heading(\"Color Variants\")",
        "section_crop(",
        "snap_aside()",
    ] {
        assert!(section.contains(part), "{part}");
    }
    for part in ["4000.0", "Sc::wait("] {
        assert!(!section.contains(part), "{part}");
    }
}

/// Where a popup is found by comparing two pictures.
fn pixel_popups(files: &[SourceText]) -> Vec<String> {
    files
        .iter()
        .flat_map(|file| {
            let code = file.code();
            ["popup_in(", ".unwrap_or(after)"]
                .into_iter()
                .filter(move |part| code.contains(part))
                .map(move |part| format!("{}: {part}", file.path()))
        })
        .collect()
}

#[test]
fn no_popup_is_found_by_its_pixels() {
    let control = sample(
        "tests/ui_screens/sample.rs",
        "fn a() { popup_in(&before, &after).unwrap_or(after); }",
    );
    assert_eq!(pixel_popups(&[control]).len(), 2);
    let files = screens();
    assert_eq!(pixel_popups(&files), [] as [String; 0]);
    let popup = spoken_item(&files, "kit.rs", "fn snap_popup(");
    for part in ["open_popup(", "\"no popup is open\""] {
        assert!(popup.contains(part), "{part}");
    }
    let sheet = spoken_item(&files, "ri_shots.rs", "fn design_settings_ri_range_at(");
    for part in ["\"DesignSheet\"", "\"RI range\"", "sheet.rect().crop("] {
        assert!(sheet.contains(part), "{part}");
    }
}

/// The body of every function of `file`, with its strings.
fn function_bodies(file: &SourceText) -> Vec<String> {
    let code = file.code();
    let spoken: Vec<char> = file.code_and_strings().chars().collect();
    code.match_indices("fn ")
        .map(|(at, _)| {
            let rest = &code[at..];
            let head = rest.find('{').unwrap_or(rest.len());
            let end = head + block(&rest[head..]).len();
            let start = code[..at].chars().count();
            let length = rest[..end].chars().count();
            spoken.iter().skip(start).take(length).collect()
        })
        .collect()
}

/// The shots that keep only a dialog's card and render a picture behind it.
fn renders_behind_a_dialog(files: &[SourceText]) -> Vec<String> {
    files
        .iter()
        .flat_map(|file| {
            function_bodies(file)
                .into_iter()
                .filter(|body| {
                    (body.contains("card_rect(") || body.contains("card_shot("))
                        && !body.contains("\"SolidViewportView\"")
                        && (body.contains("wait_live(") || body.contains("set_view_mode(1)"))
                })
                .map(|_| file.path().to_owned())
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn a_dialog_shot_starts_no_render() {
    let control = sample(
        "tests/ui_screens/sample.rs",
        "fn a() { sc.wait_live()?; card_shot(sc, \"ExportDialog\") }\n\
         fn b() { card_shot(sc, \"ExportDialog\") }",
    );
    assert_eq!(
        renders_behind_a_dialog(&[control]),
        ["tests/ui_screens/sample.rs"]
    );
    assert_eq!(renders_behind_a_dialog(&screens()), [] as [String; 0]);
}

#[test]
fn the_job_view_shot_waits_for_the_trace_and_shows_its_panel() {
    let shot = item_of(&screens(), "job_shots.rs", "fn render_job_view_banner_at(");
    for part in [
        "job_view_shown(",
        "show_panel(0)",
        "snap_main()",
        "place_rect(",
        "small_on_picture()",
    ] {
        assert!(shot.contains(part), "{part}: {shot}");
    }
    assert!(!shot.contains("pump(2500)"), "{shot}");
}

#[test]
fn the_export_shot_sets_its_renderer() {
    let shot = item_of(
        &screens(),
        "library_shots.rs",
        "fn emerald_export_settings_4k(",
    );
    for part in ["set_engine_index(0)", "snap_aside()"] {
        assert!(shot.contains(part), "{part}");
    }
}

#[test]
fn a_baseline_shot_opens_the_card() {
    let files = screens();
    let snap = spoken_item(&files, "ri_shots.rs", "fn snap_baseline(");
    let at = |part: &str| snap.find(part).unwrap_or_else(|| panic!("{part}: {snap}"));
    assert!(at("unfold_card(") < at("card_shown("), "{snap}");
    assert!(at("unfold_card(") < at("reveal_baseline_tilt("), "{snap}");
    assert!(at("reveal_baseline_tilt(") < at("card_shown("), "{snap}");
    assert!(at("card_shown(") < at("snap_main("), "{snap}");
    assert!(snap.contains("\"Tilt average\""), "{snap}");

    let opening: Vec<&str> = files
        .iter()
        .filter(|file| file.code().contains("fn unfold_card("))
        .map(SourceText::path)
        .collect();
    assert_eq!(opening, ["tests/ui_screens/kit.rs"]);
    let unfold = item_of(&files, "kit.rs", "fn unfold_card(");
    let head = unfold.split_once('{').map_or("", |(head, _)| head);
    assert!(head.contains("-> Result<"), "{head}");

    let shown = item_of(&files, "ri_shots.rs", "fn baseline_with_tilt(");
    assert!(shown.contains("NARROW_SIZE"), "{shown}");
    assert!(!shown.contains("small_on_picture("), "{shown}");
}

#[test]
fn the_card_opens_by_itself_only_until_it_was_seen() {
    let tree = folded_tree(&source("ui/components/solid_viewport/toolbar.slint"));
    let opens: Vec<String> = tree
        .blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.kind == "GesturesButton")
        .flat_map(|(id, _)| tree.bindings(id))
        .filter(|binding| binding.name == "open-by-default")
        .map(|binding| binding.value)
        .collect();
    assert_eq!(opens, ["!ViewportModel.gestures-seen"]);
}

/// Where a shot builds a key event itself.
fn own_key_events(files: &[SourceText]) -> Vec<String> {
    files
        .iter()
        .filter(|file| file.code().contains("WindowEvent::Key"))
        .map(|file| format!("{} builds key events", file.path()))
        .collect()
}

#[test]
fn the_look_shots_press_keys_with_the_shared_helper() {
    let control = sample(
        "tests/ui_screens/sample.rs",
        "fn a() { window.dispatch_event(WindowEvent::KeyPressed { text }); }",
    );
    assert_eq!(own_key_events(&[control]).len(), 1);
    let files = screens();
    assert_eq!(own_key_events(&files), [] as [String; 0]);
    let focus = item_of(&files, "look_shots.rs", "fn planner_focus(");
    for part in ["stroke_for(", "Key::Tab", "0..3"] {
        assert!(focus.contains(part), "{part}: {focus}");
    }
}

/// How often each file looks for the first name that contains a word, by file name.
fn contains_lookups(files: &[SourceText]) -> Vec<(String, usize)> {
    files
        .iter()
        .filter_map(|file| {
            let code: String = file.code().split_whitespace().collect();
            let count = code.matches(".to_lowercase().contains(").count();
            let name = file.path().rsplit('/').next().unwrap_or_default();
            (count > 0).then(|| (name.to_owned(), count))
        })
        .collect()
}

#[test]
fn the_shots_look_names_up_in_one_way() {
    let control = sample(
        "tests/ui_screens/sample.rs",
        "fn a() { name.to_lowercase()\n.contains(wanted); }",
    );
    assert_eq!(contains_lookups(&[control]), [("sample.rs".to_owned(), 1)]);
    let files = screens();
    // Each asks for any entry of a kind, not for one by name: the palette's export commands, the
    // Material Details button, a failed Optimize and a material other than spinel.
    let allowed = [
        "dialog_shots.rs",
        "editor_shots.rs",
        "nav.rs",
        "ri_shots.rs",
    ]
    .map(|name| (name.to_owned(), 1));
    assert_eq!(contains_lookups(&files), allowed);
    assert_eq!(occurrences(&files, ".contains(TEMPLATE_TITLE)"), 0);
    let look = item_of(&files, "nav.rs", "fn studio_look(");
    assert!(look.contains("choose_lighting("), "{look}");
    assert!(!look.contains("self.note("), "{look}");
}

/// The first string inside the parentheses of each call `call` (which ends in `(`) in `text`.
fn first_strings(text: &str, call: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (at, _) in text.match_indices(call) {
        if text[..at].ends_with(|ch: char| ch.is_alphanumeric() || ch == '_') {
            continue;
        }
        let mut depth = 1_usize;
        let mut rest = text[at + call.len()..].chars();
        while let Some(ch) = rest.next() {
            match ch {
                '(' => depth += 1,
                ')' => depth -= 1,
                '"' => {
                    found.push(rest.by_ref().take_while(|&next| next != '"').collect());
                    break;
                }
                _ => {}
            }
            if depth == 0 {
                break;
            }
        }
    }
    found
}

/// The doc paragraph of `source` that starts with `head`, as one line.
fn paragraph(source: &SourceText, head: &str) -> String {
    let comments = source.comments();
    let mut lines = comments
        .iter()
        .skip_while(|line| !line.text.starts_with(head));
    let Some(first) = lines.next() else {
        return String::new();
    };
    let rest = lines.take_while(|line| !line.starts_paragraph && !line.text.is_empty());
    std::iter::once(first)
        .chain(rest)
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The sizes written as "a x b" in `text`, in order.
fn stated_sizes(text: &str) -> Vec<String> {
    let words: Vec<&str> = text
        .split_whitespace()
        .map(|word| word.trim_matches(|ch: char| !ch.is_alphanumeric()))
        .collect();
    words
        .windows(3)
        .filter(|part| {
            part[1] == "x" && part[0].parse::<u32>().is_ok() && part[2].parse::<u32>().is_ok()
        })
        .map(|part| format!("{} x {}", part[0], part[2]))
        .collect()
}

/// The size the constant `name` of the code `kit` holds, as "a x b".
fn size_constant(kit: &str, name: &str) -> String {
    kit.split_once(&format!("const {name}: (u32, u32) = ("))
        .and_then(|(_, after)| after.split_once(')'))
        .map_or_default(|(pair, _)| {
            pair.split(',')
                .map(str::trim)
                .collect::<Vec<_>>()
                .join(" x ")
        })
}

#[test]
fn the_header_names_the_sizes_the_shots_use() {
    let main = source("tests/ui_screens/main.rs");
    let look = paragraph(&main, "Look:");
    let kit = source("tests/ui_screens/kit.rs").code();
    let scale = look.split_once("scale ").map_or_default(|(_, after)| {
        let number: String = after
            .chars()
            .take_while(|ch| ch.is_ascii_digit() || *ch == '.')
            .collect();
        number.trim_end_matches('.').to_owned()
    });
    let used = kit
        .split_once("const SCALE: f32 = ")
        .and_then(|(_, after)| after.split_once(';'))
        .map_or_default(|(value, _)| value.to_owned());
    check_facts(&[
        Fact {
            row: "window sizes",
            file: "tests/ui_screens/main.rs",
            stated: stated_sizes(&look),
            rel: Rel::Equal,
            code: ["MAIN_SIZE", "SMALL_SIZE", "WIDE_SIZE"]
                .map(|name| size_constant(&kit, name))
                .to_vec(),
        },
        Fact {
            row: "window scale",
            file: "tests/ui_screens/main.rs",
            stated: vec![scale],
            rel: Rel::Equal,
            code: vec![used],
        },
    ]);

    let comments: Vec<String> = main.comments().into_iter().map(|line| line.text).collect();
    let header = flat(&comments.join(" "));
    assert!(
        !header.contains("--features gpu"),
        "the alias has the feature"
    );
    match std::fs::read_to_string(app_root().join("../../.cargo/config.toml")) {
        Ok(config) => {
            let alias = config
                .lines()
                .find(|line| line.starts_with("ui-screens = "))
                .unwrap_or_default();
            assert!(alias.contains("gpu"), "{alias:?}");
        }
        Err(error) => eprintln!("no cargo configuration of the workspace, alias not read: {error}"),
    }
}
