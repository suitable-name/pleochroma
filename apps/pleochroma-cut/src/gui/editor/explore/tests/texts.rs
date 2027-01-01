//! The texts of the Paths view: the fixed ones reach both windows, the placeholders follow
//! the size, and a change of light that is none pushes nothing.

use super::{path, result};
use crate::{
    MainWindow, PathsCard, PathsModel, PathsWindow,
    gui::editor::explore::{
        staged::PathsBench,
        state::{PanelState, with_panel},
        view,
    },
};
use pleochroma_cut_core::explore::{FamilyTried, GateFailureKind, MoveFamily};
use pleochroma_cut_test_support::{
    app_source::{source, sources},
    markdown::Page,
};
use pleochroma_cut_ui_units::{Calls, keys, on_ui_thread};
use pleochroma_editor::explore_view::{
    RockLayer,
    form::TILT_RATING_HINT,
    size_details, size_hints,
    text::{
        INSPECTOR_RUNNING_TEXT, LOOK_NOTE_TEXT, PICTURES_FOOTER_TEXT, SHOW_LAYER_TEXT,
        rated_tilt_caption, result_notice, showing_layer_text, tried_line,
    },
};
use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString, VecModel};

#[test]
fn the_manual_names_the_link_and_the_view_it_opens() {
    let text = Page::topic("31-design-paths#what-the-app-sees");
    let bar = showing_layer_text(RockLayer::ViewerReflection);
    let (head, _) = bar.split_once(": ").expect("a head and a layer");
    assert_eq!(SHOW_LAYER_TEXT, "Show in Path-Traced");
    assert_eq!(head, "Showing");
    for claim in [
        format!("**{SHOW_LAYER_TEXT}**"),
        "It shows the **Path-Traced** view of the picture".to_owned(),
        format!("\"{head}: \u{2039}layer\u{203a}\""),
    ] {
        assert!(text.contains(&claim), "{claim}: {text}");
    }
    for gone in [concat!("Live ", "Render"), "going back to Edit"] {
        assert!(!text.contains(gone), "{gone}: {text}");
    }
}

/// One call of `result_notice` and what it has to say.
struct Notice {
    paths: usize,
    stopped_early: bool,
    tried_any: bool,
    quotes: &'static [&'static str],
}

/// The short and empty results of a run, each with the sentences of its notice.
const NOTICES: [Notice; 6] = [
    Notice {
        paths: 2,
        stopped_early: false,
        tried_any: true,
        quotes: &[
            "Two paths found.",
            "The other 9 of the 11 move types tried yielded no paths.",
        ],
    },
    Notice {
        paths: 1,
        stopped_early: true,
        tried_any: true,
        quotes: &[
            "One path found.",
            "The run was stopped before every move type was finished.",
        ],
    },
    Notice {
        paths: 0,
        stopped_early: false,
        tried_any: true,
        quotes: &["No path found."],
    },
    Notice {
        paths: 0,
        stopped_early: true,
        tried_any: true,
        quotes: &["No path found before the run was stopped."],
    },
    Notice {
        paths: 0,
        stopped_early: false,
        tried_any: false,
        quotes: &[
            "No path found. No move type could make a design from this one with these options.",
        ],
    },
    Notice {
        paths: 0,
        stopped_early: true,
        tried_any: false,
        quotes: &["No path found. The run was stopped before any design was tried."],
    },
];

/// Eleven move types with 214 designs, of which every kind of loss has some.
fn tried_families() -> Vec<FamilyTried> {
    let mut families: Vec<FamilyTried> = MoveFamily::ALL
        .iter()
        .take(11)
        .map(|&family| FamilyTried::tried(family))
        .collect();
    for family in &mut families {
        family.seeds = 1;
    }
    families[0].seeds = 204;
    families[0]
        .gate_failures
        .insert(GateFailureKind::MoreFloatingTiers, 31);
    families[0].too_sensitive = 9;
    families[0].same_as_earlier = 4;
    families
}

#[test]
fn the_manual_quotes_the_result_texts_of_a_run() {
    let families = tried_families();
    let shown_path = path(1, pleochroma_editor::EditorSession::fresh().design);
    let mut run = result();
    run.tried.families.clone_from(&families);
    run.paths = vec![shown_path.clone(); 8];

    let line = tried_line(&run);
    assert_eq!(
        line,
        "11 move types, 214 designs tried: 31 could not be cut to meet points, 9 too \
         sensitive to cutting error, 4 same as an earlier design, 162 other designs without a \
         path, 8 shown."
    );
    let section = Page::topic("31-design-paths#what-was-tried");
    let quoted = |words: &str| section.contains(&format!("\"{words}\""));
    let (_, parts) = line.split_once(" tried: ").expect("the parts follow the designs");
    for part in parts.trim_end_matches('.').split(", ") {
        assert!(quoted(part), "{part}: {section}");
    }

    for case in NOTICES {
        let mut run = result();
        if case.tried_any {
            run.tried.families.clone_from(&families);
        }
        run.stopped_early = case.stopped_early;
        run.paths = vec![shown_path.clone(); case.paths];
        if let Some(second) = run.paths.get_mut(1) {
            second.family = MoveFamily::Split;
        }
        let notice = result_notice(&run).expect("a short result says so");
        assert_eq!(notice, case.quotes.join(" "));
        for words in case.quotes {
            assert!(quoted(words), "{words}: {section}");
        }
    }
    for gone in ["worse than your design", "made the design worse"] {
        assert!(!section.contains(gone), "{gone}: {section}");
    }
}

fn rows(model: &ModelRc<SharedString>) -> Vec<String> {
    model.iter().map(String::from).collect()
}

#[test]
fn each_instance_of_the_paths_model_gets_the_fixed_texts() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window");
        let window = PathsWindow::new().expect("the Paths window");
        let models = [ui.global::<PathsModel>(), window.global::<PathsModel>()];
        for model in &models {
            assert_eq!(model.get_size_details().row_count(), 0);
            assert_eq!(model.get_size_hints().row_count(), 0);
        }
        for model in &models {
            super::super::view::push_fixed_texts(model);
        }
        for model in &models {
            assert_eq!(rows(&model.get_size_details()), size_details());
            assert_eq!(rows(&model.get_size_hints()), size_hints());
        }
    });
    let code = source("src/gui/editor/explore/mod.rs").code();
    for function in ["fn setup_explore(", "fn ensure_window("] {
        let body = code
            .split(function)
            .nth(1)
            .and_then(|rest| rest.split("\n}").next())
            .expect("the function is in the file");
        assert_eq!(body.matches("push_fixed_texts(").count(), 1, "{function}");
    }
}

/// The fixed sentences come from the shared crate: nothing is set before the push, and both
/// kinds of window hold the crate's words after it.
#[test]
fn the_paths_model_shows_the_crates_sentences() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window");
        let window = PathsWindow::new().expect("the Paths window");
        let models = [ui.global::<PathsModel>(), window.global::<PathsModel>()];
        for model in &models {
            let before = [
                model.get_tilt_rating_hint(),
                model.get_inspector_running_text(),
                model.get_look_note(),
                model.get_footer_text(),
                model.get_no_weakness_text(),
                model.get_held_back_link(),
                model.get_hover_label(),
                model.get_map_base_label(),
            ]
            .map(String::from);
            assert_eq!(before, [""; 8]);
        }
        for model in &models {
            super::super::view::push_fixed_texts(model);
            let after = [
                model.get_tilt_rating_hint(),
                model.get_inspector_running_text(),
                model.get_look_note(),
                model.get_footer_text(),
            ]
            .map(String::from);
            assert_eq!(
                after,
                [
                    TILT_RATING_HINT,
                    INSPECTOR_RUNNING_TEXT,
                    LOOK_NOTE_TEXT,
                    PICTURES_FOOTER_TEXT,
                ]
            );
        }
    });
}

/// The link after the held-back sentence follows every result, also an empty one.
#[test]
fn the_held_back_link_is_pushed_with_every_result() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        bench.show(2, false);
        let model = bench.ui.global::<PathsModel>();
        assert_eq!(model.get_held_back_link().as_str(), "");
        model.set_held_back_link("x".into());
        bench.quietly(view::push_all);
        assert_eq!(model.get_held_back_link().as_str(), "");
    });
}

#[test]
fn the_placeholders_follow_the_size_also_while_a_field_is_unreadable() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window");
        let model = ui.global::<PathsModel>();
        let shown = || {
            [
                model.get_own_seeds(),
                model.get_own_refine(),
                model.get_own_steps(),
            ]
            .map(String::from)
        };
        model.set_size(0);
        super::super::view::push_all(&ui);
        assert_eq!(shown(), ["8", "0", "1"]);
        model.set_seed_text("x".into());
        model.set_size(2);
        super::super::view::push_all(&ui);
        assert_eq!(shown(), ["40", "150", "5"]);
        assert_eq!(model.get_estimate_text().as_str(), "");
    });
}

/// Both windows say the tilt range of a result's figures, and nothing without a result.
#[test]
fn a_result_brings_its_tilt_range_to_both_windows() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        bench.show(2, false);
        bench.quietly(|ui| ui.global::<PathsModel>().invoke_pop_out());
        let range = with_panel(|panel| {
            panel
                .level()
                .expect("a level")
                .run
                .result
                .tilt_rating_range_deg
        });
        let window = view::window().expect("the window");
        let shown = || {
            [
                bench.ui.global::<PathsModel>().get_rated_tilt(),
                window.global::<PathsModel>().get_rated_tilt(),
            ]
            .map(String::from)
        };
        let caption = rated_tilt_caption(range);
        assert_eq!(shown(), [caption.clone(), caption]);

        with_panel(PanelState::drop_result);
        bench.quietly(view::push_all);
        assert_eq!(shown(), [String::new(), String::new()]);
    });
}

#[test]
fn escape_leaves_design_paths_in_two_steps() {
    on_ui_thread(|| {
        let window = PathsWindow::new().expect("the Paths window");
        let model = window.global::<PathsModel>();
        let closed = Calls::<()>::default();
        let sink = closed.sink();
        let weak = window.as_weak();
        // The glue closes the page: it alone writes `detail_open`.
        model.on_close_detail(move || {
            sink(());
            if let Some(window) = weak.upgrade() {
                window.global::<PathsModel>().set_detail_open(false);
            }
        });
        let docked = Calls::<()>::default();
        let sink = docked.sink();
        model.on_dock(move || sink(()));
        model.set_cards(ModelRc::new(VecModel::from(vec![PathsCard::default()])));
        model.set_window_advanced(true);
        model.set_detail_open(true);

        keys(&window, "Escape");
        assert_eq!((closed.take().len(), docked.take().len()), (1, 0));
        assert!(!model.get_detail_open());
        keys(&window, "Escape");
        assert_eq!((closed.take().len(), docked.take().len()), (0, 1));
        // A page left over from Advanced is not on screen in Simple.
        model.set_detail_open(true);
        model.set_window_advanced(false);
        keys(&window, "Escape");
        assert_eq!((closed.take().len(), docked.take().len()), (0, 1));
        keys(&window, "A");
        assert_eq!((closed.take().len(), docked.take().len()), (0, 0));
    });
}

#[test]
fn a_tick_without_a_changed_light_pushes_nothing() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window");
        let model = ui.global::<PathsModel>();
        model.set_status("kept".into());
        super::super::light_changed(&ui);
        assert_eq!(model.get_status().as_str(), "kept");
    });
    let mut files = sources("src", "rs");
    files.push(source("ui/models/paths.slint"));
    for file in files {
        let code = file.code();
        for word in ["can_explore", "can-explore", "explore_hint", "explore-hint"] {
            assert!(!code.contains(word), "{}: {word}", file.path());
        }
    }
}
