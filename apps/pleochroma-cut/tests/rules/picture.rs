//! Rules about the picture views and the passes that draw them.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{SlintTree, SourceText, flat};

use super::hits;

/// How often the code of a Slint file spells out "a traced picture is on screen".
fn traced_copies(source: &SourceText) -> usize {
    let code = flat(&source.code());
    [
        "path_selected || ray_selected",
        "path_selected || SolidPreviewModel.ray_selected",
        "ray_selected || SolidPreviewModel.path_selected",
    ]
    .iter()
    .map(|copy| code.matches(copy).count())
    .sum()
}

/// "A traced picture is on screen" stands in `SolidPreviewModel.traced` only.
#[test]
fn the_rule_of_a_traced_picture_is_written_once() {
    const COPY: &str = "SolidPreviewModel.path_selected || SolidPreviewModel.ray_selected;";
    let copies = |text: &str| {
        let sample = SourceText::new("ui/sample.slint", text)
            .unwrap_or_else(|| panic!("the sample is Slint"));
        traced_copies(&sample)
    };
    assert_eq!(copies(&format!("x: {COPY}")), 1);
    assert_eq!(copies("x: SolidPreviewModel.traced;"), 0);
    assert_eq!(copies(&format!("// {COPY}\n")), 0);

    let found: Vec<(String, usize)> = sources("ui", "slint")
        .iter()
        .map(|file| (file.path().to_owned(), traced_copies(file)))
        .filter(|(_, copies)| *copies > 0)
        .collect();
    assert_eq!(found, [("ui/models/solid_preview.slint".to_owned(), 1)]);
}

/// The Ray-Traced caveat has one home, the status line's tooltip says it in full, and no text
/// about Ray-Traced breaks its lines by hand.
#[test]
fn the_ray_traced_caveat_is_written_once() {
    const HOME: &str = "ui/models/ray_traced_note.slint";
    const FULL: &str = "Ray-Traced is an approximation: one index per color chain, averaged color \
                        and approximate frost. It leaves out polarization, doubling, haze and \
                        edge rounding, and light past the bounce limit.";
    let files = sources("ui", "slint");
    let mut caveats: Vec<(String, String)> = Vec::new();
    let mut broken: Vec<String> = Vec::new();
    for file in &files {
        for literal in file.literals() {
            let raw = &file.text()[literal.span.clone()];
            if literal.text.contains("index per color chain") {
                caveats.push((file.path().to_owned(), literal.text.clone()));
            }
            if literal.text.contains("Ray-Traced") && (raw.contains("\\n") || raw.contains('\n')) {
                broken.push(format!("{}:{}", file.path(), literal.line));
            }
        }
    }
    assert_eq!(caveats, [(HOME.to_owned(), FULL.to_owned())]);
    assert!(broken.is_empty(), "{broken:?}");
    for name in ["toolbar.slint", "overlays.slint", "compare_view.slint", "renderer_picker.slint"] {
        let used = files
            .iter()
            .filter(|file| file.path().ends_with(&format!("/{name}")))
            .any(|file| !hits("ray-traced-note", file, &["RayTracedNote."]).is_empty());
        assert!(used, "{name} does not take the caveat from RayTracedNote");
    }
    let toolbar = source("ui/components/solid_viewport/toolbar.slint");
    assert!(flat(&toolbar.code_and_strings()).contains(&flat(
        "root.status_text == RayTracedNote.short ? RayTracedNote.full : root.status_text"
    )));
}

/// The toolbar's menus are the kit's: no private row, no entry of their own and no open flag.
#[test]
fn the_toolbars_menus_have_no_hand_made_parts() {
    const GONE: [&str; 3] = ["ShowItem", "MenuRow", "show_open"];
    let found: Vec<String> = sources("ui/components", "slint")
        .iter()
        .flat_map(|file| hits("toolbar menus", file, &GONE))
        .map(|hit| format!("{}:{}", hit.path, hit.line))
        .collect();
    assert!(found.is_empty(), "{found:?}");

    let sample = SourceText::new("ui/sample.slint", "a := MenuRow { } TierMenuRow { }")
        .unwrap_or_else(|| panic!("the sample is Slint"));
    assert_eq!(hits("toolbar menus", &sample, &GONE).len(), 1);
}

/// The slider under the picture has one name, the one that stands on it.
#[test]
fn the_slider_under_the_picture_has_one_name() {
    const OLD: &str = concat!("Cut ", "Step");
    let found: Vec<String> = [("ui", "slint"), ("src", "rs"), ("tests", "rs")]
        .into_iter()
        .flat_map(|(dir, extension)| sources(dir, extension))
        .filter(|file| file.text().contains(OLD))
        .map(|file| file.path().to_owned())
        .collect();
    assert!(found.is_empty(), "{OLD} still stands in {found:?}");
}

/// No copy of the live loop's test driver or of a UI stub comes back.
#[test]
fn the_live_loop_has_one_test_driver() {
    const SUPPORT: &str = "src/bridge/render_thread/worker/test_support.rs";
    let mut files = sources("src/bridge/render_thread/worker", "rs");
    files.push(source("src/bridge/render_thread/worker.rs"));
    let holding = |needle: &str| -> Vec<(String, usize)> {
        files
            .iter()
            .map(|file| {
                let count = flat(&file.code()).matches(needle).count();
                (file.path().to_owned(), count)
            })
            .filter(|(_, count)| *count > 0)
            .collect()
    };

    let stubs: Vec<String> = holding("ViewportUi for")
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    assert_eq!(stubs, [SUPPORT, "src/bridge/render_thread/worker/ui.rs"]);
    assert_eq!(holding("self.steps.send("), [(SUPPORT.to_owned(), 1)]);
    assert_eq!(holding("fault_tests::"), []);
}

/// Every pass looks at the loss before it calls the renderer, which would acquire a device in
/// the pass, and the preparation asks for the recovery before it compiles.
#[test]
fn no_pass_of_the_view_reaches_a_lost_device() {
    const CARD: &str = "src/bridge/render_thread/gpu_backend.rs";
    const LIVE: &str = "src/bridge/render_thread/gpu_backend/live.rs";
    const WARMUP: &str = "src/bridge/render_thread/gpu_backend/warmup.rs";
    let body = |path: &str, item: &str| {
        crate::settle::body(&source(path), item).unwrap_or_else(|| panic!("{path} has no {item}"))
    };
    let in_order = |text: &str, parts: &[&str]| {
        let mut rest = text;
        for part in parts {
            let at = rest
                .find(part)
                .unwrap_or_else(|| panic!("{part} is missing or out of order in {text}"));
            rest = &rest[at + part.len()..];
        }
    };
    in_order(
        &body(CARD, "fn try_accumulate_cancellable("),
        &["self.gpu.is_lost()", "DECLINE_LOST", "self.gpu_turn("],
    );
    in_order(
        &body(LIVE, "fn live_ready("),
        &["self.poll_preparation(", "self.gpu.is_lost()", "DECLINE_LOST"],
    );
    for entry in [
        "fn try_accumulate_live_cancellable(",
        "fn try_accumulate_cached_live_cancellable(",
    ] {
        in_order(
            &body(LIVE, entry),
            &["this.live_ready(", "this.gpu.try_accumulate_"],
        );
    }
    in_order(
        &body(WARMUP, "fn prepare("),
        &["gpu.try_recover()", "prepare_geom_surface_cancellable("],
    );
}

/// The re-light writes into the buffer it is given: it makes no frame of its own.
#[test]
fn a_re_light_uses_the_buffer_it_is_given() {
    let forms = [".to_vec(", ".clone_from_slice(", ".copy_from_slice(", "vec!["];
    let view = source("src/bridge/render_thread/reshade_view.rs").without_test_items(&[]);
    let found = hits("frame copy", &view, &forms);
    assert!(
        found.is_empty(),
        "{:?}",
        found.iter().map(|hit| &hit.text).collect::<Vec<_>>()
    );
    let sample = SourceText::new("a.rs", "fn f(a: &[u8]) { let b = a.to_vec(); }")
        .unwrap_or_else(|| panic!("read sample"));
    assert_eq!(hits("frame copy", &sample, &forms).len(), 1);
}

/// `SurfaceFinishWatcher` alone tells Rust about the surface finish marks, on mount too; every
/// other place writes `SurfaceModel.show_overlay` and nothing else.
#[test]
fn only_the_watcher_refreshes_the_surface_marks() {
    const WATCHER: &str = "ui/components/solid_viewport/surface_finish_overlay.slint";
    let files = sources("ui", "slint");
    let found = |form: &str| -> Vec<(String, String)> {
        files
            .iter()
            .flat_map(|file| hits("surface marks", file, &[form]))
            .map(|hit| (hit.path, hit.text))
            .collect()
    };

    let calls = found("SurfaceModel.overlay_changed(");
    assert_eq!(calls.len(), 4, "{calls:?}");
    assert!(calls.iter().all(|(path, _)| path == WATCHER), "{calls:?}");
    let on_mount = calls.iter().filter(|(_, text)| text.starts_with("init")).count();
    assert_eq!(on_mount, 1, "{calls:?}");

    let paths = |form: &str| -> Vec<String> {
        let mut paths: Vec<String> = found(form).into_iter().map(|(path, _)| path).collect();
        paths.sort();
        paths
    };
    assert_eq!(
        paths("SurfaceModel.show_overlay ="),
        [
            "ui/components/editor_tier_table/tier_row_actions.slint",
            "ui/components/solid_viewport/show_menu.slint",
        ]
    );
    assert_eq!(
        paths("<=> SurfaceModel.show_overlay"),
        ["ui/components/editor_inspector/surface_finish_section.slint"]
    );
}

/// The start and the end of a camera drag of the design viewport stand once in the code.
#[test]
fn every_camera_drag_starts_and_ends_in_one_place() {
    let code = source("ui/components/solid_viewport.slint").code();
    assert_eq!(code.matches("ViewportModel.camera_drag_begin()").count(), 1);
    assert_eq!(code.matches("ViewportModel.camera_drag_end()").count(), 1);
}

/// The design viewport has no `moved` handler: it stops when any other button is released.
#[test]
fn every_motion_comes_from_the_move_event() {
    let code = source("ui/components/solid_viewport.slint").code();
    assert_eq!(code.matches("moved =>").count(), 0);
}

/// Only the model raises the serial of the cutter's picks, and Rust picks through its function.
#[test]
fn only_the_model_marks_a_pick() {
    const RAISES: [&str; 3] = [
        "user_pick_serial +=",
        "user_pick_serial =",
        "set_user_pick_serial(",
    ];
    let shipped: Vec<SourceText> = production_sources()
        .iter()
        .filter(|file| std::path::Path::new(file.path()).extension().is_some_and(|ext| ext == "rs"))
        .map(|file| file.without_test_items(&[]))
        .collect();
    let mut writers: Vec<String> = shipped
        .iter()
        .chain(&sources("ui", "slint"))
        .flat_map(|file| hits("pick serial", file, &RAISES))
        .map(|hit| hit.path)
        .collect();
    writers.sort();
    writers.dedup();
    assert_eq!(writers, ["ui/models/editor.slint"]);

    for path in [
        "src/gui/solid_preview/facet_selection/click.rs",
        "src/gui/editor/tune_panel/selection.rs",
        "src/gui/commands/run.rs",
    ] {
        let code = source(path).without_test_items(&[]).code();
        assert!(code.contains("invoke_pick_tier("), "{path}");
    }
}

/// Both hosts of the split handle give their bar a name and say what it does.
#[test]
fn both_split_bars_have_a_name() {
    for (path, label, hint) in [
        (
            "ui/components/app/tab_3d_content.slint",
            "Side Panel Width",
            "Drag to make the side panel wider or narrower. Left and Right do the same.",
        ),
        (
            "ui/components/editor_view.slint",
            "Inspector Height",
            "Drag to give the inspector or the tier table more room. Up and Down do the same.",
        ),
    ] {
        let tree = SlintTree::new(&source(path));
        let named: Vec<(String, String)> = (0..tree.blocks().len())
            .filter(|&id| tree.blocks()[id].kind == "SplitHandle")
            .map(|id| {
                let value = |name: &str| {
                    tree.bindings(id)
                        .into_iter()
                        .find(|binding| binding.name == name)
                        .map_or_default(|binding| binding.value)
                };
                (value("label"), value("hint"))
            })
            .collect();
        assert_eq!(
            named,
            [(format!("\"{label}\""), format!("\"{hint}\""))],
            "{path}"
        );
    }
}

/// The banners take their room from the column alone, and the comments about them say what is
/// there.
#[test]
fn no_banner_states_its_height_twice() {
    const FOLDER: &str = "ui/components/solid_viewport";
    let heights: Vec<String> = sources("ui", "slint")
        .iter()
        .flat_map(|file| hits("banner height", file, &["banner_height"]))
        .map(|hit| format!("{}:{}", hit.path, hit.line))
        .collect();
    assert!(heights.is_empty(), "{heights:?}");

    for name in ["surface_finish_overlay", "problem_banner", "vanish_notice"] {
        let file = source(&format!("{FOLDER}/{name}.slint"));
        let comments: Vec<String> = file
            .comments()
            .into_iter()
            .map(|comment| comment.text.replace("//", " "))
            .collect();
        let said = flat(&comments.join(" "));
        assert!(!said.contains("in each viewport"), "{name}");
        assert!(!said.contains("in the problem banner's slot"), "{name}");
    }
    let banner = source(&format!("{FOLDER}/problem_banner.slint"));
    assert!(flat(banner.text()).contains(
        "// The tier row the first Problem reason is about, or -1. out property <int> tier:"
    ));
}

/// The banners over the picture run the command table's Undo: it carries the guide's lock.
#[test]
fn no_overlay_of_the_picture_undoes_by_itself() {
    let found: Vec<String> = sources("ui/components/solid_viewport", "slint")
        .iter()
        .flat_map(|file| hits("banner undo", file, &["EditorModel.undo("]))
        .map(|hit| format!("{}:{}", hit.path, hit.line))
        .collect();
    assert!(found.is_empty(), "{found:?}");
}

/// Every fact of the redraw gate's protocol stands under its one lock.
#[test]
fn the_redraw_gate_has_one_lock_and_no_atomic() {
    let code = source("src/bridge/render_thread/redraw_gate.rs")
        .without_test_items(&[])
        .code();
    assert_eq!(code.matches("Atomic").count(), 0, "an atomic beside the lock");
    assert_eq!(code.matches("Mutex::new(").count(), 1, "one lock");
}
