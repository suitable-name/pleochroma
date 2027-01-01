//! Facts about the browser editor's sources that no unit test can call: the app is built for
//! the web.

mod common;

use pleochroma_editor::unapplied;
use pleochroma_rules::{SlintTree, SourceText, flat, squeezed};
use std::path::{Path, PathBuf};

/// The code of one file of the web app, without comments; `None` when the app is not beside
/// this crate.
fn code(relative: &str) -> Option<String> {
    Some(code_in(&common::web_app()?, relative))
}

/// The desktop app's folder, or `None` when this crate was built without the workspace around
/// it.
fn desktop_app() -> Option<PathBuf> {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/pleochroma-cut");
    app.join("ui").is_dir().then_some(app)
}

/// [`code`] for a file of the desktop app.
fn desktop_code(relative: &str) -> Option<String> {
    Some(code_in(&desktop_app()?, relative))
}

/// The code of one file under `app`, without comments.
fn code_in(app: &Path, relative: &str) -> String {
    let folder = relative.split('/').next().unwrap_or(relative);
    let extension = relative.rsplit('.').next().unwrap_or_default();
    let (_, text) = common::sources(app, folder, extension)
        .into_iter()
        .find(|(path, _)| path == relative)
        .unwrap_or_else(|| panic!("the app has no {relative}"));
    let source = SourceText::new(relative, &text).expect("a Rust or Slint file");
    flat(&source.code_and_strings())
}

/// The code of every file with `extension` under `folder` of the web app.
fn all_code(folder: &str, extension: &str) -> Option<Vec<(String, String)>> {
    let app = common::web_app()?;
    let (top, _) = folder.split_once('/').unwrap_or((folder, ""));
    Some(
        common::sources(&app, top, extension)
            .into_iter()
            .filter(|(path, _)| path.starts_with(folder))
            .map(|(path, text)| {
                let source = SourceText::new(&path, &text).expect("a Rust or Slint file");
                let code = flat(&source.code_and_strings());
                (path, code)
            })
            .collect(),
    )
}

/// The text from `head` to the brace that closes its body.
///
/// Panics when `head` is not there.
fn item<'a>(code: &'a str, head: &str) -> &'a str {
    let start = code
        .find(head)
        .unwrap_or_else(|| panic!("there is no {head}"));
    let rest = &code[start..];
    let mut depth = 0_usize;
    for (at, character) in rest.char_indices() {
        match character {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return &rest[..=at];
                }
            }
            _ => {}
        }
    }
    panic!("the body of {head} is not closed");
}

/// The calls of `setter` that are not the body of a closure.
fn bare_setters(code: &str, setter: &str) -> usize {
    code.match_indices(&format!(".{setter}("))
        .filter(|&(at, _)| {
            let before = &code[..at];
            let closure = before.rfind('|');
            let statement = before.rfind(';');
            closure.is_none_or(|bar| statement.is_some_and(|end| end > bar))
        })
        .count()
}

#[test]
fn the_paths_view_does_not_ask_what_optimize_can_do() {
    let Some(files) = all_code("src/editor/paths/", "rs") else {
        return;
    };
    for (path, source) in files {
        for gone in ["OptimizeModel", "Open a design that solves first."] {
            assert!(!source.contains(gone), "{path}: {gone}");
        }
    }
    let Some(push) = code("src/editor/paths/push.rs") else {
        return;
    };
    assert_eq!(
        item(&push, "fn explore_hint(")
            .matches("explore_refusal(")
            .count(),
        1
    );
    let Some(view) = code("ui/editor/paths_view.slint") else {
        return;
    };
    assert_eq!(
        view.matches("PathsModel.explore-hint != \"\" ? PathsModel.explore-hint :")
            .count(),
        3
    );
}

/// The call `call` and what follows it up to the end of its statement.
fn statement<'a>(code: &'a str, call: &str) -> &'a str {
    let start = code
        .find(call)
        .unwrap_or_else(|| panic!("there is no {call}"));
    code[start..].split(';').next().unwrap_or_default()
}

#[test]
fn the_browser_pushes_the_orientation_apart_from_the_note() {
    let Some(push) = code("src/editor/cutting_mode/push.rs") else {
        return;
    };
    let step = squeezed(item(&push, "fn push_step("));
    let orientation = statement(&step, "set_orientation_text(");
    assert!(orientation.contains("orientation_note()"), "{orientation}");
    let note = statement(&step, "set_notes_text(");
    assert!(note.contains("page.notes"), "{note}");
    assert!(!note.contains("orientation"), "{note}");
    let cleared = squeezed(item(&push, "fn clear_page("));
    for setter in ["set_orientation_text(", "set_notes_text("] {
        assert!(cleared.contains(setter), "{setter}");
    }
    let Some(view) = code("ui/editor/cutting_mode.slint") else {
        return;
    };
    assert!(squeezed(&view).contains(
        "CmFact{label:\"Orientation\";value:CuttingModeModel.orientation-text;}\
         ifCuttingModeModel.axis-shown:CmAxisPicture"
    ));
}

#[test]
fn the_browser_pushes_the_two_parts_of_the_progress() {
    let Some(push) = code("src/editor/cutting_mode/push.rs") else {
        return;
    };
    let page = squeezed(item(&push, "fn push_page("));
    for call in [
        "set_progress_text(mode.done_line()",
        "set_changed_text(mode.changed_line()",
    ] {
        assert!(page.contains(call), "{call}");
    }
    assert!(squeezed(item(&push, "fn clear_page(")).contains("set_changed_text("));
    let Some(files) = all_code("src/editor/", "rs") else {
        return;
    };
    for (path, source) in files {
        assert!(!source.contains("progress_line("), "{path}");
    }
    let Some(view) = code("ui/editor/cutting_mode.slint") else {
        return;
    };
    let strip = item(&view, "component CmStrip inherits");
    let line = squeezed(item(strip, "changed-line := Text"));
    assert!(line.contains("CuttingModeModel.changed-text"), "{line}");
    assert!(line.contains("wrap:word-wrap"), "{line}");
    assert!(!line.contains("overflow"), "{line}");
}

/// Whether the body of the function `body` starts with `text`, its brace included.
fn begins_with(body: &str, text: &str) -> bool {
    body.find('{')
        .is_some_and(|at| body[at..].starts_with(text))
}

#[test]
fn every_tune_action_settles_the_typed_angle_first() {
    const FIRST: &str = "{ if !settle_angle(ctx)";
    let Some(actions) = code("src/editor/tune/actions.rs") else {
        return;
    };
    for head in [
        "fn nudge(",
        "fn jump_to_best(",
        "fn chart_clicked(",
        "fn revert_tier(",
        "fn next_tier(",
    ] {
        assert!(begins_with(item(&actions, head), FIRST), "{head}");
    }
    // Accept records the whole design, so it applies every typed text, but only once it
    // knows that the trial can be recorded.
    let accept = item(&actions, "fn accept(");
    assert!(
        begins_with(accept, "{ if !crate::editor::trials::can_record()"),
        "{accept}"
    );
    let settled = accept.find("crate::editor::settle_typed(ctx)");
    assert!(
        settled.is_some() && settled < accept.find("record_trial("),
        "{accept}"
    );
    let pair = item(&actions, "fn pair_chosen(");
    let partners = pair.find("partners");
    let settled = pair.find("settle_angle(");
    let shown = pair.find("displayed_tier(");
    assert!(partners.is_some() && partners < settled, "{pair}");
    assert!(settled.is_some() && settled < shown, "{pair}");
    let select = item(&actions, "fn select_tier(");
    let settled = select.find("settle_angle(");
    assert!(
        settled.is_some() && settled < select.find("selection::select("),
        "{select}"
    );
    let Some(hub) = code("src/editor/tune/mod.rs") else {
        return;
    };
    assert!(begins_with(
        item(&hub, "fn selection_changed("),
        "{ let _ = settle_angle(ctx);"
    ));
    let Some(optimize) = code("src/editor/optimize/mod.rs") else {
        return;
    };
    let wire = item(&optimize, "fn wire(");
    let settled = wire.find("settle_angle(");
    assert!(
        settled.is_some() && settled < wire.find("view_picked(&ui"),
        "{wire}"
    );
    let Some(files) = all_code("src/", "rs") else {
        return;
    };
    for (path, source) in files {
        for gone in ["get_angle_text(", "draft_is_other", "typed_angle_differs"] {
            assert!(!source.contains(gone), "{path}: {gone}");
        }
    }
    assert!(begins_with(
        "fn a() { if !settle_angle(ctx) { return; } x(); }",
        FIRST
    ));
    assert!(!begins_with("fn a() { x(); settle_angle(ctx); }", FIRST));
}

#[test]
fn the_two_layer_cards_say_the_same_about_the_keys() {
    const SENTENCES: [&str; 3] = [
        "Drag to move this layer up or down the list. Alt+Up and Alt+Down on the card do the same.",
        "Move this layer up the list. Upper layers cover lower ones. Alt+Up on the card does the same.",
        "Move this layer down the list, towards the base. Alt+Down on the card does the same.",
    ];
    let (Some(layers), Some(menus)) = (
        code("ui/editor/color_pattern/layers.slint"),
        code("ui/editor/color_pattern/menus.slint"),
    ) else {
        return;
    };
    let browser = [layers, menus].join(" ");
    let Some(desktop) = desktop_code("ui/components/color_pattern/zone_list.slint") else {
        return;
    };
    for sentence in SENTENCES {
        assert!(browser.contains(sentence), "the browser: {sentence}");
        assert!(desktop.contains(sentence), "the desktop: {sentence}");
    }
    let Some(dialog) = code("ui/editor/color_pattern.slint") else {
        return;
    };
    for delta in [-1, 1] {
        let call = format!(
            "ColorPatternModel.move_layer(ColorPatternModel.zone_rows[ColorPatternModel.selected_row].id, {delta})"
        );
        assert_eq!(dialog.matches(&call).count(), 1, "{call}");
    }
}

#[test]
fn the_text_dialog_names_a_command_of_the_browsers_file_menu() {
    let Some(app) = code("ui/app.slint") else {
        return;
    };
    let item = app
        .split("MenuItem {")
        .find(|block| block.contains("AppModel.save-asc()"))
        .expect("the menu item that saves an .asc");
    let title = item
        .split_once("title: \"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .map(|(title, _)| title)
        .expect("the item has a title");
    let name = title.split(" (").next().unwrap_or(title);
    assert_eq!(name, "Save .asc");
    let Some(dialog) = code("ui/editor/raw_text_dialog.slint") else {
        return;
    };
    let sentence = format!("the same text {name} writes. ");
    assert!(dialog.contains(&sentence), "{sentence}");
    let Some(files) = all_code("ui/", "slint") else {
        return;
    };
    for (path, source) in files {
        assert!(!source.contains("Export Edited"), "{path}");
    }
}

/// The lines of the `font-family` bindings of a Slint file that hold a font name.
fn named_fonts(source: &SourceText) -> Vec<usize> {
    let tree = SlintTree::new(source);
    (0..tree.blocks().len())
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| binding.name == "font-family" && binding.value.contains('"'))
        .map(|binding| binding.line)
        .collect()
}

#[test]
fn no_file_of_the_browser_names_a_font_for_a_text() {
    let sample = |text: &str| {
        named_fonts(&SourceText::new("sample.slint", text).expect("a Slint file"))
    };
    assert_eq!(sample("Text { font-family: \"Consolas\"; }"), [1]);
    for fine in [
        "Text { font-family: WebFonts.mono; }",
        "Window { default-font-family: \"Segoe UI\"; }",
        "Text { } // font-family: \"Consolas\";",
    ] {
        assert_eq!(sample(fine), [] as [usize; 0], "{fine}");
    }
    let Some(app) = common::web_app() else {
        return;
    };
    for (path, text) in common::sources(&app, "ui", "slint") {
        let source = SourceText::new(&path, &text).expect("a Slint file");
        assert_eq!(named_fonts(&source), [] as [usize; 0], "{path}");
    }
    for (file, count) in [
        ("ui/editor/raw_text_dialog.slint", 4),
        ("ui/editor/variant_pages.slint", 3),
    ] {
        let Some(source) = code(file) else {
            return;
        };
        assert_eq!(
            source.matches("font-family: WebFonts.mono;").count(),
            count,
            "{file}"
        );
    }
    let Some(fonts) = code("ui/components/fonts.slint") else {
        return;
    };
    assert!(fonts.contains("import \"../fonts/DejaVuSansMono.ttf\";"), "{fonts}");
}

/// The files that replace the open design and do not tell Edit as Text. The restore of a
/// session runs before any dialog can be open.
fn unheard(files: &[(String, String)]) -> Vec<&str> {
    files
        .iter()
        .filter(|(path, source)| {
            path != "src/app/persist.rs"
                && source.contains(".replace_design(")
                && !source.contains("raw_text::design_moved(")
        })
        .map(|(path, _)| path.as_str())
        .collect()
}

#[test]
fn the_browsers_dialog_hears_of_every_new_design() {
    let sample = [(
        "src/x.rs".to_owned(),
        "app.replace_design(design);".to_owned(),
    )];
    assert_eq!(unheard(&sample), ["src/x.rs"]);
    let Some(files) = all_code("src/", "rs") else {
        return;
    };
    let replacing = files
        .iter()
        .filter(|(path, source)| {
            path != "src/app/persist.rs" && source.contains(".replace_design(")
        })
        .count();
    assert_eq!(replacing, 5);
    assert_eq!(unheard(&files), [] as [&str; 0]);
    let Some(edit) = code("src/editor/edit.rs") else {
        return;
    };
    let end = item(&edit, "fn finish_edit_after_solve(");
    for told in [
        "raw_text::design_moved(",
        "tune::design_changed(",
        "paths::design_changed(",
        "sweep::design_changed(",
        "guide::check_progress(",
    ] {
        assert!(end.contains(told), "an edit does not end with {told}");
    }
    let Some(callbacks) = code("src/app/callbacks.rs") else {
        return;
    };
    assert!(
        item(&callbacks, "fn undo_redo(").contains("finish_edit_after_solve(ctx, Dirty::All)"),
        "Undo and Redo do not end like an edit"
    );
    let Some(dialog) = code("src/editor/raw_text.rs") else {
        return;
    };
    for gone in ["design_epoch", "current_generation", "compare_current"] {
        assert!(!dialog.contains(gone), "{gone}");
    }
    for head in ["fn compare_with_design(", "fn finish_compare("] {
        assert!(
            item(&dialog, head).contains("OTHER_DESIGN_TEXT"),
            "{head}"
        );
    }
    assert!(item(&dialog, "fn answer_for(").contains("None if wanted => CompareAnswer::Show"));
}

#[test]
fn the_lists_of_the_pattern_dialog_are_changed_in_place() {
    let Some(push) = code("src/editor/color_pattern/push.rs") else {
        return;
    };
    let constants = item(&push, "fn present_constants(");
    assert_eq!(push.matches("ModelRc::new(").count(), 1);
    assert_eq!(constants.matches("ModelRc::new(").count(), 1);
    for setter in [
        "set_param_rows",
        "set_color_tiles",
        "set_axis_options",
        "set_variant_labels",
        "set_typical_tiles",
        "set_template_tiles",
        "set_preset_tiles",
    ] {
        assert_eq!(bare_setters(&push, setter), 0, "{setter}");
    }
    let Some(parts) = code("ui/editor/color_pattern/parts.slint") else {
        return;
    };
    let slider = item(&parts, "component PatternSlider inherits");
    assert!(slider.contains("in property <float> value;"), "{slider}");
    assert!(!slider.contains("value <=> root.value"), "{slider}");
    let Some(callbacks) = code("src/editor/color_pattern/callbacks.rs") else {
        return;
    };
    assert_eq!(callbacks.matches("present_constants(").count(), 1);

    assert_eq!(
        item("fn a() { 1 } fn b() { if x { 2 } }", "fn b("),
        "fn b() { if x { 2 } }"
    );
    assert_eq!(
        bare_setters("push_rows(&a, b, |rows| model.set_x(rows));", "set_x"),
        0
    );
    assert_eq!(
        bare_setters("let r = f(|v| v); model.set_x(r);", "set_x"),
        1
    );
}

#[test]
fn the_browser_keeps_its_pattern_pictures_in_the_bounded_caches() {
    let Some(dialog) = code("src/editor/color_pattern/mod.rs") else {
        return;
    };
    assert_eq!(dialog.matches("thumbs: TileThumbs<").count(), 1);
    assert_eq!(dialog.matches("planes: PlaneCache<").count(), 1);
    assert!(!dialog.contains("HashMap<"), "{dialog}");
    let Some(picker) = code("src/editor/color_pattern/picker.rs") else {
        return;
    };
    let values = squeezed(item(&picker, "fn push_values("));
    assert_eq!(values.matches("planes.get(").count(), 1, "{values}");
    assert_eq!(values.matches("planes.put(").count(), 1, "{values}");
    let Some(push) = code("src/editor/color_pattern/push.rs") else {
        return;
    };
    let gallery = squeezed(item(&push, "fn present_gallery("));
    assert_eq!(gallery.matches("drop_unlisted(").count(), 1, "{gallery}");
    let Some(desktop) = desktop_app() else {
        return;
    };
    for (path, text) in common::sources(&desktop, "src", "rs") {
        assert!(!text.contains("struct PlaneCache"), "{path}");
    }
}

#[test]
fn both_programs_name_a_waiting_form_in_the_same_words() {
    let (Some(desktop), Some(page)) = (
        desktop_code("src/gui/editor/callbacks/tier_actions/settle.rs"),
        code("src/editor/unsaved.rs"),
    ) else {
        return;
    };
    for sentence in [unapplied::PREFORM, unapplied::NEW_TIER] {
        assert!(!desktop.contains(sentence), "the desktop: {sentence}");
        assert!(!page.contains(sentence), "the browser: {sentence}");
    }
    for wanted in ["unapplied::PREFORM", "unapplied::NEW_TIER"] {
        assert!(desktop.contains(wanted), "{wanted}");
    }
    let guard = item(&page, "pub fn confirm_discard(");
    let settled = guard.find("settle_typed(");
    assert!(
        settled.is_some() && settled < guard.find("unsaved_message("),
        "{guard}"
    );
    let Some(unload) = code("src/app/unload.rs") else {
        return;
    };
    let leave = item(&unload, "fn has_unsaved_changes(");
    let held = leave.find("try_borrow_mut(");
    let settled = leave.find("settle_typed(");
    assert!(held.is_some() && held < settled, "{leave}");
    assert!(settled < leave.find("form_waits("), "{leave}");
}

/// The places of `code` (folded white space) that read a floating-point number themselves.
fn own_readers(code: &str) -> usize {
    let turbofish: usize = ["parse::<f64>(", "parse::<f32>("]
        .iter()
        .map(|call| code.matches(call).count())
        .sum();
    let annotated = [": f64 = ", ": f32 = "]
        .iter()
        .flat_map(|annotation| code.split(annotation).skip(1))
        .filter(|rest| {
            rest.split(';')
                .next()
                .is_some_and(|value| value.contains(".parse()"))
        })
        .count();
    turbofish + annotated
}

#[test]
fn the_browser_editor_reads_numbers_with_the_shared_reader() {
    let sample = |text: &str| {
        own_readers(&flat(
            &SourceText::new("a.rs", text).expect("Rust").code(),
        ))
    };
    assert_eq!(sample("let a = t.parse::<f64>();"), 1);
    assert_eq!(sample("let mm: f64 = t\n    .parse().map_err(f)?;"), 1);
    assert_eq!(sample("let id: i64 = t.parse()?;"), 0);
    assert_eq!(sample("let mm: f64 = width; let id: i64 = t.parse()?;"), 0);
    assert_eq!(sample("// t.parse::<f64>()"), 0);

    let Some(app) = common::web_app() else {
        return;
    };
    let own = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = common::sources(&app, "src/editor", "rs");
    files.extend(
        common::sources(own, "src", "rs")
            .into_iter()
            .filter(|(path, _)| path == "src/typed_forms.rs"),
    );
    assert!(files.len() > 40, "{}", files.len());
    for (path, text) in &files {
        let source = SourceText::new(path, text).expect("a Rust file");
        assert_eq!(own_readers(&flat(&source.code())), 0, "{path}");
    }
    let editor = own.join("../pleochroma-editor");
    for folder in [app.as_path(), own, editor.as_path()] {
        for (path, text) in common::sources(folder, "src", "rs") {
            assert!(!text.contains("index_offset_from_plain_text"), "{path}");
        }
    }
}

#[test]
#[should_panic(expected = "there is no fn missing(")]
fn a_function_that_is_not_there_is_named() {
    let _ = item("fn a() {}", "fn missing(");
}

/// The first of the calls that start work in a function body.
fn first_call(body: &str) -> Option<&str> {
    [
        "rename::settle(",
        "with_open(",
        "super::act(",
        "push::present(",
    ]
    .into_iter()
    .filter_map(|call| body.find(call).map(|at| (at, call)))
    .min()
    .map(|(_, call)| call)
}

#[test]
fn every_action_of_the_browsers_pattern_dialog_settles_the_rename_first() {
    for (file, head) in [
        ("mod.rs", "fn act("),
        ("callbacks.rs", "fn cancel("),
        ("callbacks.rs", "fn save_preset("),
        ("picker.rs", "fn open("),
        ("stage/pointer.rs", "fn pointer("),
    ] {
        let Some(source) = code(&format!("src/editor/color_pattern/{file}")) else {
            return;
        };
        let body = item(&source, head);
        assert_eq!(first_call(body), Some("rename::settle("), "{file} {head}");
        if head == "fn pointer(" {
            let inside = body.find('{').map_or("", |at| &body[at..]);
            assert!(
                inside.starts_with("{ if kind == 0 { super::super::rename::settle(ctx); }"),
                "{inside}"
            );
        }
    }
    for (folder, extension) in [("src/editor/color_pattern/", "rs"), ("ui/editor/", "slint")] {
        let Some(files) = all_code(folder, extension) else {
            return;
        };
        for (path, source) in files {
            assert!(!source.contains("rename_row"), "{path}");
        }
    }
    assert_eq!(
        first_call("{ push::present(ctx); rename::settle(ctx); }"),
        Some("push::present(")
    );
    assert_eq!(
        first_call("{ rename::settle(ctx); with_open(|open| open) }"),
        Some("rename::settle(")
    );
}

#[test]
fn the_pattern_dialog_watches_its_keyboard() {
    let Some(dialog) = code("ui/editor/color_pattern.slint") else {
        return;
    };
    assert_eq!(dialog.matches("window_keys := KeyboardSurface {").count(), 1);
    assert_eq!(
        dialog
            .matches("KeyboardWatch { at_rest: window_keys.has-focus; }")
            .count(),
        1
    );
    assert!(!dialog.contains("rename_shown"));
    let Some(home) = code("src/app/keyboard_home.rs") else {
        return;
    };
    for name in ["Control", "Line", "Text", "Popup", "Nothing"] {
        let arm = format!("Holder::{name} => KeyboardHolder::{name}");
        assert!(home.contains(&arm), "{arm}");
    }
    let Some(shell) = code("src/app/mod.rs") else {
        return;
    };
    let watch = shell.find("keyboard_home::watch(");
    let wire = shell.find("editor::wire(");
    assert!(watch.is_some() && watch < wire, "{watch:?} {wire:?}");
    let Some(app) = code("ui/app.slint") else {
        return;
    };
    for name in ["KeyboardModel", "KeyboardHolder"] {
        let exported = app
            .split("export {")
            .skip(1)
            .filter_map(|block| block.split('}').next())
            .any(|block| block.contains(name));
        assert!(exported, "{name}");
    }
}

/// The callbacks that took a place in the list which `model` still declares.
fn row_callbacks(model: &str) -> Vec<&'static str> {
    [
        "callback select_row(",
        "callback duplicate_row(",
        "callback delete_row(",
        "callback move_row(",
        "callback reorder_row(",
        "callback toggle_hidden(",
    ]
    .into_iter()
    .filter(|head| model.contains(head))
    .collect()
}

#[test]
fn no_callback_of_the_browsers_pattern_model_takes_a_row() {
    let Some(model) = code("ui/editor/color_pattern/model.slint") else {
        return;
    };
    assert_eq!(row_callbacks(&model), [] as [&str; 0]);
    let Some(state) = code("ui/editor/color_pattern/state.slint") else {
        return;
    };
    assert!(!state.contains("menu_row"), "{state}");
    let Some(push) = code("src/editor/color_pattern/push.rs") else {
        return;
    };
    let layers = squeezed(item(&push, "fn present_layers("));
    for held in [
        "kept_id(model.get_rename_id(),",
        "kept_id(model.get_drag_id(),",
        "kept_id(model.get_menu_id(),",
        "row_of(",
    ] {
        assert_eq!(layers.matches(held).count(), 1, "{held}");
    }
    let Some(menus) = code("ui/editor/color_pattern/menus.slint") else {
        return;
    };
    for (call, offered) in [
        ("start_rename(", true),
        ("duplicate_layer(", true),
        ("delete_layer(", true),
        ("move_layer(", true),
        ("toggle_layer(", false),
    ] {
        let mut calls = 0;
        for (at, _) in menus.match_indices(call) {
            let argument = &menus[at + call.len()..];
            assert!(
                argument.starts_with("ColorPatternModel.menu_id"),
                "{call}{argument}"
            );
            calls += 1;
        }
        assert!(!offered || calls > 0, "{call}");
    }
    assert_eq!(
        row_callbacks("callback delete_row(int);"),
        ["callback delete_row("]
    );
}
