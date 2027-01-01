//! Cutting Mode draws a picture of its own and leaves the editor's viewport and camera alone.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{SlintTree, SourceText, doc_block, flat, module_doc};
use std::path::Path;

/// The one file that writes the size of the editor's viewport.
const SIZE_WRITER: &str = "ui/components/solid_viewport.slint";

/// What moves the editor's camera or reaches the render context.
const CAMERA_WRITES: &[&str] = &[
    "invoke_set_view(",
    "set_camera_pose(",
    "restore_camera_distance(",
    "RenderContext::lock(",
    "RenderContext",
    "ViewportModel",
    "SettingsPersister",
];

/// Whether `text` assigns to `name`; a comparison is no assignment.
fn assigns(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| {
        let rest = text[at + name.len()..].trim_start();
        rest.starts_with('=') && !rest.starts_with("==")
    })
}

/// Each path of `files` once that writes the size of the editor's viewport.
fn size_writers(files: &[SourceText]) -> Vec<String> {
    files
        .iter()
        .filter(|file| {
            if Path::new(file.path()).extension().is_some_and(|ext| ext == "slint") {
                let text = flat(&file.folded());
                assigns(&text, "SolidPreviewModel.viewport-width")
                    || assigns(&text, "SolidPreviewModel.viewport-height")
            } else {
                let text = flat(&file.code());
                text.contains("set_viewport_width(") || text.contains("set_viewport_height(")
            }
        })
        .map(|file| file.path().to_owned())
        .collect()
}

/// Each path of `files` that writes the slot the keyboard rests on in Cutting Mode.
fn ring_writers(files: &[SourceText]) -> Vec<String> {
    files
        .iter()
        .filter(|file| {
            if Path::new(file.path()).extension().is_some_and(|ext| ext == "slint") {
                let text = flat(&file.folded());
                assigns(&text, "CuttingModeModel.focus-index")
                    || (file.path().ends_with("models/cutting_mode.slint")
                        && assigns(&text, "focus-index"))
            } else {
                let text = flat(&file.code());
                text.contains("set_focus_index(") || text.contains("invoke_keep_footer_focus(")
            }
        })
        .map(|file| file.path().to_owned())
        .collect()
}

/// Whether `text` names `member` as a whole word (names written with `-`).
fn names_member(text: &str, member: &str) -> bool {
    text.match_indices(member).any(|(at, _)| {
        !text[at + member.len()..]
            .starts_with(|next: char| next.is_alphanumeric() || next == '-')
    })
}

/// The `in property`s of `CuttingModeModel` in `model` that neither one of `components` nor the
/// model itself reads, with `-` for `_`.
fn unread(model: &SourceText, components: &[SourceText]) -> Vec<String> {
    let tree = SlintTree::new(model);
    let id = tree
        .blocks()
        .iter()
        .position(|block| block.component.as_deref() == Some("CuttingModeModel"))
        .expect("the model of Cutting Mode");
    let global = SourceText::new(model.path(), tree.text(id)).expect("a Slint source");
    let global = flat(&global.code()).replace('_', "-");
    let own = flat(&model.code()).replace('_', "-");
    let components: Vec<String> = components
        .iter()
        .map(|file| flat(&file.folded()))
        .collect();
    global
        .match_indices("in property <")
        .filter_map(|(at, start)| {
            let typed = &global[at + start.len()..];
            let name: String = typed
                .split_once('>')?
                .1
                .trim_start()
                .chars()
                .take_while(|next| next.is_alphanumeric() || *next == '-')
                .collect();
            Some(name)
        })
        .filter(|name| {
            let outside = format!("CuttingModeModel.{name}");
            !names_member(&own, &format!("root.{name}"))
                && !components.iter().any(|text| names_member(text, &outside))
        })
        .collect()
}

#[test]
fn the_cutting_model_has_no_value_nobody_reads() {
    let mut components = sources("ui/components", "slint");
    components.push(source("ui/app.slint"));
    let model = source("ui/models/cutting_mode.slint");
    assert_eq!(unread(&model, &components), Vec::<String>::new());

    let sample = SourceText::new(
        "model.slint",
        "export global CuttingModeModel { in property <int> used: 0; \
         in property <int> unused: 0; }",
    )
    .expect("a Slint source");
    let reader = SourceText::new("reader.slint", "X { x: CuttingModeModel.used; }")
        .expect("a Slint source");
    assert_eq!(unread(&sample, &[reader]), ["unused"]);
}

#[test]
fn a_mark_builds_no_page_text() {
    let push = source("src/gui/editor/cutting_mode/push.rs");
    let marks = crate::settle::body(&push, "fn push_marks(").expect("the short way");
    for word in ["StepPage::new", "IndexWheel::new"] {
        assert!(!marks.contains(word), "{word}: {marks}");
    }
    assert_eq!(push.code().matches("StepPage::new").count(), 1);
}

#[test]
fn the_ring_is_not_corrected_from_rust() {
    let mut files = sources("ui", "slint");
    files.extend(sources("src", "rs"));
    assert_eq!(ring_writers(&files), Vec::<String>::new());
    for (path, text, found) in [
        (
            "a.slint",
            "x => { CuttingModeModel.focus_index = -1; }",
            true,
        ),
        (
            "ui/models/cutting_mode.slint",
            "function f() { root.focus_index = 1; }",
            true,
        ),
        (
            "b.slint",
            "x => { if CuttingModeModel.focus_index == 1 { } }",
            false,
        ),
        ("c.rs", "fn f() { model.set_focus_index(1); }", true),
        ("d.rs", "fn f() { model.invoke_keep_footer_focus(1); }", true),
    ] {
        let sample = SourceText::new(path, text).expect("a source");
        assert_eq!(!ring_writers(&[sample]).is_empty(), found, "{text}");
    }
}

#[test]
fn only_the_editors_viewport_writes_its_size() {
    let mut files = sources("ui", "slint");
    files.extend(production_sources());
    assert_eq!(size_writers(&files), [SIZE_WRITER]);
    for (path, text, found) in [
        (
            "a.slint",
            "x => { SolidPreviewModel.viewport_width = root.width; }",
            true,
        ),
        (
            "b.slint",
            "x => { SolidPreviewModel.viewport_height = root.height; }",
            true,
        ),
        (
            "c.slint",
            "// SolidPreviewModel.viewport_width = root.width;",
            false,
        ),
        (
            "d.slint",
            "x => { if SolidPreviewModel.viewport_width == 1px { } }",
            false,
        ),
        ("e.rs", "fn f() { solid.set_viewport_height(1.0); }", true),
    ] {
        let sample = SourceText::new(path, text).expect("a source");
        assert_eq!(!size_writers(&[sample]).is_empty(), found, "{text}");
    }
}

#[test]
fn nobody_sets_a_floor_under_fit() {
    for file in production_sources() {
        let code = file.code();
        for word in ["RADIUS_FLOOR", "set_radius_floor("] {
            assert!(!code.contains(word), "{}: {word}", file.path());
        }
    }
    let fit_view = include_str!("../../src/gui/render/fit_view.rs");
    assert!(!fit_view.to_ascii_lowercase().contains("cutting mode"));
}

/// The words of [`CAMERA_WRITES`] in `code`.
fn camera_writes(code: &str) -> Vec<&'static str> {
    CAMERA_WRITES
        .iter()
        .copied()
        .filter(|word| code.contains(word))
        .collect()
}

/// What writes the editor's view mode, Cut slider or selection.
const VIEW_STATE_WRITES: &[&str] = &[
    "set_view_mode(",
    "set_tier_cutoff(",
    "set_selected_tier_index(",
    "invoke_pick_tier(",
    "invoke_tier_cutoff_changed(",
];

/// The shipped files of Cutting Mode.
fn shipped_files() -> Vec<SourceText> {
    sources("src/gui/editor/cutting_mode", "rs")
        .into_iter()
        .filter(|file| {
            !file.path().ends_with("/tests.rs") && !file.path().ends_with("/test_page.rs")
        })
        .collect()
}

/// The start calls of `code` whose refusal `.ok()` drops.
fn drops_a_refusal(code: &str) -> bool {
    let code = flat(code);
    code.match_indices("start(").any(|(at, _)| {
        let rest = &code[at..];
        rest.find(';')
            .map_or(rest, |end| &rest[..end])
            .contains(").ok()")
    })
}

#[test]
fn cutting_mode_names_no_state_of_the_editors_view() {
    let files = shipped_files();
    assert!(
        !files.iter().any(|file| file.path().ends_with("/viewport.rs")),
        "the borrowed viewport is back"
    );
    for file in &files {
        let code = flat(&file.code());
        for word in VIEW_STATE_WRITES {
            assert!(!code.contains(word), "{}: {word}", file.path());
        }
        assert_eq!(
            code.matches("SolidPreviewModel>()").count(),
            code.matches("SolidPreviewModel>().get_tint_preform_planes(")
                .count(),
            "{}",
            file.path()
        );
    }
}

#[test]
fn no_part_of_cutting_mode_starts_its_own_thread() {
    for file in shipped_files() {
        let code = file.code();
        assert!(!code.contains("thread::Builder"), "{}", file.path());
        assert!(!drops_a_refusal(&code), "{}", file.path());
        assert!(
            !file
                .code_and_strings()
                .contains("the library is not available"),
            "{}",
            file.path()
        );
    }
    assert!(drops_a_refusal("let w = Worker::start(db).ok();"));
    assert!(!drops_a_refusal("Worker::start(db)?; other().ok();"));
}

#[test]
fn the_store_doc_says_who_shares_marks() {
    let store = source("src/gui/editor/cutting_mode/store.rs");
    let doc = module_doc(store.text()).expect("the store has a module doc");
    assert!(
        doc.contains("a copy made with Save As is the same design"),
        "{doc}"
    );
    assert!(!doc.contains("so a copy of the file"), "{doc}");
}

/// The owners that `doc` does not name.
fn unnamed(owners: &[String], doc: &str) -> Vec<String> {
    owners
        .iter()
        .filter(|owner| !doc.contains(owner.as_str()))
        .cloned()
        .collect()
}

#[test]
fn every_owner_of_an_intent_queue_is_named_in_its_doc() {
    let sample = ["a.rs".to_owned(), "b.rs".to_owned()];
    assert_eq!(unnamed(&sample, "the queue of `a.rs`"), ["b.rs"]);

    let mut owners: Vec<String> = production_sources()
        .iter()
        .filter(|file| file.code().contains("EditIntentQueue::new("))
        .filter_map(|file| file.path().strip_prefix("src/gui/editor/"))
        .map(str::to_owned)
        .collect();
    owners.sort();
    assert_eq!(
        owners,
        [
            "callbacks/retarget_actions/proposal.rs",
            "manipulate/mod.rs",
            "setup.rs",
        ]
    );
    let queue = source("src/gui/editor/edit_intent.rs");
    let doc = module_doc(queue.text()).expect("the queue has a module doc");
    assert_eq!(unnamed(&owners, &doc), Vec::<String>::new());

    for comment in source("src/gui/editor/mod.rs").comments() {
        assert!(
            !comment.text.contains("setup_nudge_angle_callback"),
            "{}",
            comment.text
        );
    }
}

#[test]
fn every_way_into_cutting_mode_goes_through_one_function() {
    let model = source("ui/models/cutting_mode.slint");
    assert_eq!(model.code().matches("root.open = true").count(), 1);
    let entry = crate::settle::body(&model, "function open_cutting_mode(").expect("the entry");
    assert!(entry.contains("root.open = true"), "{entry}");

    for file in sources("ui", "slint") {
        assert!(
            !flat(&file.code()).contains("CuttingModeModel.open = true"),
            "{}",
            file.path()
        );
    }
    for file in production_sources() {
        let code = flat(&file.code());
        assert!(
            !code.split(';').any(|statement| {
                statement.contains("CuttingModeModel") && statement.contains("set_open(true)")
            }),
            "{}",
            file.path()
        );
    }

    let named: Vec<String> = sources("src", "rs")
        .into_iter()
        .chain(sources("ui", "slint"))
        .filter(|file| file.code().contains("open_cutting_mode"))
        .map(|file| file.path().to_owned())
        .collect();
    for way in [
        "ui/components/cutting_table.slint",
        "src/gui/commands/table.rs",
        "src/gui/editor/landing.rs",
    ] {
        assert!(named.iter().any(|path| path == way), "{way}: {named:?}");
    }
    // Start Cut Mode of the Cutting Instructions place takes the way of a landed design.
    let place = source("src/gui/editor/callbacks/tier_actions/lifecycle/selection.rs").code();
    assert!(place.contains("landing::run_action("));
}

/// `commands` and `fill` of every `Path` of the axis picture component in `file`.
fn axis_paths(file: &SourceText) -> Vec<(String, String)> {
    let tree = SlintTree::new(file);
    (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "Path")
        .filter(|&id| {
            tree.ancestors(id).into_iter().any(|outer| {
                matches!(
                    tree.blocks()[outer].component.as_deref(),
                    Some("CmAxisPicture" | "AxisPicture")
                )
            })
        })
        .map(|id| {
            let bound = |name: &str| {
                tree.bindings(id)
                    .into_iter()
                    .find(|binding| binding.name == name)
                    .map_or_else(String::new, |binding| binding.value)
            };
            (bound("commands"), bound("fill"))
        })
        .collect()
}

/// The paths that are filled.
fn filled(paths: &[(String, String)]) -> Vec<&str> {
    paths
        .iter()
        .filter(|(_, fill)| !fill.is_empty() && fill != "transparent")
        .map(|(commands, _)| commands.as_str())
        .collect()
}

#[test]
fn no_axis_picture_fills_its_lines() {
    let shared = |path: &str, text: &str| SourceText::new(path, text).expect("a Slint source");
    let files = [
        (
            source("ui/components/cutting_mode/axis_picture.slint"),
            "Theme.accent-amber",
        ),
        (
            shared(
                "web.slint",
                include_str!("../../../pleochroma-web/ui/editor/cutting_mode_parts.slint"),
            ),
            "Theme.accent-amber",
        ),
        (
            shared(
                "phone.slint",
                include_str!("../../../pleochroma-mobile-android/ui/cut/axis_picture.slint"),
            ),
            "ModeColors.accent",
        ),
    ];
    for (file, accent) in files {
        let paths = axis_paths(&file);
        assert!(
            paths.contains(&("root.axis".to_owned(), "transparent".to_owned())),
            "{}: {paths:?}",
            file.path()
        );
        let dots: Vec<_> = paths
            .iter()
            .filter(|(commands, _)| commands == "root.dots")
            .collect();
        assert_eq!(dots.len(), 1, "{}: {paths:?}", file.path());
        assert_eq!(dots[0].1, accent, "{}", file.path());
        assert_eq!(filled(&paths), ["root.dots"], "{}", file.path());
    }

    let sample = shared(
        "sample.slint",
        "component CmAxisPicture { Path { commands: root.axis; fill: Theme.accent-amber; } }",
    );
    assert_eq!(filled(&axis_paths(&sample)), ["root.axis"]);
}

/// The `running` binding of every `Timer` of `files`.
fn timer_conditions(files: &[SourceText]) -> Vec<String> {
    files
        .iter()
        .flat_map(|file| {
            let tree = SlintTree::new(file);
            (0..tree.blocks().len())
                .filter(|&id| tree.blocks()[id].kind == "Timer")
                .map(|id| {
                    tree.bindings(id)
                        .into_iter()
                        .find(|binding| binding.name == "running")
                        .map_or_else(String::new, |binding| binding.value)
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The conditions that do not end with the report of a change.
fn endless(conditions: &[String]) -> Vec<&String> {
    conditions
        .iter()
        .filter(|running| !running.replace('_', "-").contains("pulse-seen"))
        .collect()
}

#[test]
fn the_screen_has_no_timer_that_runs_all_the_time() {
    let conditions = timer_conditions(&sources("ui/components/cutting_mode", "slint"));
    assert_ne!(conditions, [] as [String; 0]);
    assert_eq!(endless(&conditions), Vec::<&String>::new());

    let sample = SourceText::new(
        "sample.slint",
        "component Sample { Timer { running: root.width > 8px && root.height > 8px; } }",
    )
    .expect("a Slint source");
    assert_eq!(endless(&timer_conditions(&[sample])).len(), 1);
}

/// The tooltip of the two progress lines says both of them.
#[test]
fn the_tooltip_of_the_progress_lines_says_both() {
    let strip = source("ui/components/cutting_mode/step_strip.slint");
    let tree = SlintTree::new(&strip);
    let told = (0..tree.blocks().len())
        .flat_map(|id| tree.bindings(id))
        .find(|binding| binding.name == "told")
        .expect("the strip says what its tooltip holds");
    for text in ["progress_text", "changed_text"] {
        assert!(told.value.contains(text), "{}", told.value);
    }
    assert!(
        flat(&strip.code_and_strings())
            .contains(r#"Tooltip { TooltipText { text: @markdown("\{root.told}"); } }"#)
    );
}

#[test]
fn the_contract_stands_on_the_shipped_function() {
    let preparation = source("src/gui/editor/cutting_mode/preparation.rs");
    let shipped = doc_block(preparation.text(), "pub(super) fn prepare_with_default(")
        .expect("the shipped function has a doc");
    for words in ["Runs on a worker", "custom", "cancel"] {
        assert!(shipped.contains(words), "{words}: {shipped}");
    }
    let helper = doc_block(preparation.text(), "pub(super) fn prepare(")
        .expect("the test helper has a doc");
    assert!(helper.contains("for a test"), "{helper}");
    let module = source("src/gui/editor/cutting_mode/mod.rs");
    let doc = module_doc(module.text()).expect("the module has a doc");
    assert!(
        doc.contains("the one entry for every button, menu item and command"),
        "{doc}"
    );
    assert!(
        !doc.contains("from the command bar, Edit > Cutting"),
        "{doc}"
    );
}

#[test]
fn cutting_mode_writes_neither_the_camera_nor_the_render_context() {
    let files = sources("src/gui/editor/cutting_mode", "rs");
    let shipped: Vec<_> = files
        .iter()
        .filter(|file| {
            !file.path().ends_with("/tests.rs") && !file.path().ends_with("/test_page.rs")
        })
        .collect();
    assert!(!shipped.is_empty());
    for file in shipped {
        assert_eq!(
            camera_writes(&file.code()),
            Vec::<&str>::new(),
            "{}",
            file.path()
        );
    }
    let handles = source("src/gui/render/camera_handles.rs").code();
    assert!(!handles.contains("fn restore_camera_distance"));
    assert!(!handles.contains("fn camera_distance("));
    assert_eq!(
        camera_writes("ui.global::<ViewportModel>()"),
        ["ViewportModel"]
    );
}
