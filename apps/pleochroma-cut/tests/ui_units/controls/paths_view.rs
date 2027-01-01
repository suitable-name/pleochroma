//! The Paths view on its own: the size tiles and fold heads, the run card's placeholders, the
//! buttons that start a Paths job, and the lines of the compact result list.

use crate::commands::answer_commands;
use pleochroma_cut_test_support::app_source::source;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, GuideModel, OptimizeModel, PathsBadge, PathsCard,
    PathsChip, PathsModel, PathsPictures, PathsViewUnit, PreferencesModel, click, exists, find,
    holds_focus, keys, on_ui_thread, pump,
};
use pleochroma_rules::SlintTree;
use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString, VecModel};

const EXPLORE_HINT: &str = "Look for ways forward on this design, with the options above.";
const LOOK_HINT: &str =
    "Read the pattern of the stone, table up and gently rocked, and say what the app sees.";
const AGAIN_HINT: &str = "Run again on the same design with the options above.";
const CHANGES_HINT: &str = "The kinds of change a path may make. Click to fold or unfold.";
const RUN_HINT: &str = "How many paths to show, how many starting designs and steps to try, and the seed. Rarely changed.";

fn unit() -> PathsViewUnit {
    let ui = PathsViewUnit::new().expect("the unit is built");
    answer_commands(&ui, &[]);
    pump(0);
    ui
}

fn texts(list: &[&str]) -> ModelRc<SharedString> {
    let rows: Vec<SharedString> = list.iter().map(|text| (*text).into()).collect();
    ModelRc::new(VecModel::from(rows))
}

fn description(element: &ElementHandle) -> String {
    element
        .accessible_description()
        .map_or_default(String::from)
}

fn tile(ui: &PathsViewUnit, name: &str) -> ElementHandle {
    find(ui, AccessibleRole::RadioButton, name)
}

fn button(ui: &PathsViewUnit, name: &str) -> ElementHandle {
    find(ui, AccessibleRole::Button, name)
}

#[test]
fn the_box_shows_for_a_problem_only() {
    const PROBLEM: &str = "The design does not solve yet, so it cannot be rated.";
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<PathsModel>();
        assert!(!exists(&ui, PROBLEM));
        model.set_status(PROBLEM.into());
        pump(0);
        assert!(exists(&ui, PROBLEM));
        // A gallery in the window carries the run line, so the inspector keeps to one line.
        model.set_running(true);
        model.set_gallery_open(true);
        pump(0);
        assert!(!exists(&ui, PROBLEM));
    });
}

#[test]
fn a_size_tile_reads_its_count_from_the_model() {
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<PathsModel>();
        let picked = Calls::<()>::default();
        let sink = picked.sink();
        model.on_size_picked(move || sink(()));
        let shown = description(&tile(&ui, "Standard"));
        assert!(!shown.starts_with("About "), "a typed count: {shown}");
        model.set_size_details(texts(&["A", "B", "C"]));
        pump(0);
        for (name, detail) in [("Quick", "A"), ("Standard", "B"), ("Thorough", "C")] {
            assert!(description(&tile(&ui, name)).contains(detail), "{name}");
        }
        click(&tile(&ui, "Thorough"));
        assert_eq!(model.get_size(), 2);
        assert_eq!(picked.take(), [()]);
        model.set_running(true);
        pump(0);
        let folded = description(&button(&ui, "HOW FAR TO LOOK"));
        assert!(folded.contains(" \u{b7} C. "), "{folded}");
        assert!(!exists(&ui, "Quick"));
    });
}

#[test]
fn an_empty_field_shows_the_pushed_number_as_its_placeholder() {
    on_ui_thread(|| {
        let ui = unit();
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let model = ui.global::<PathsModel>();
        model.set_own_seeds("8".into());
        model.set_own_refine("0".into());
        model.set_own_steps("1".into());
        model.set_run_card_open(true);
        pump(0);
        let max_paths = find(&ui, AccessibleRole::Spinbox, "Paths to Show");
        assert!(description(&max_paths).contains("upper limit"));
        for (label, wanted, hint) in [
            ("Seeds per Move", "8", "each move type"),
            ("Refine Steps", "0", "refining its angles"),
            ("Steps", "1", "moves a path may chain"),
            ("Paths Seed", "0", "same design gives the same result"),
        ] {
            let field = find(&ui, AccessibleRole::TextInput, label);
            assert!(description(&field).contains(hint), "{label}");
            assert_eq!(
                field.accessible_placeholder_text().as_deref(),
                Some(wanted),
                "{label}"
            );
        }
    });
    the_view_types_no_number_but_the_seeds();
}

/// The bindings of the view: three placeholders read the model, the seed's alone is typed.
fn the_view_types_no_number_but_the_seeds() {
    let tree = SlintTree::new(&source("ui/components/editor_inspector/paths_view.slint"));
    let mut found = Vec::new();
    for (id, block) in tree.blocks().iter().enumerate() {
        if block.kind != "LineEdit" {
            continue;
        }
        let bindings = tree.bindings(id);
        let value = |name: &str| {
            bindings
                .iter()
                .find(|binding| binding.name == name)
                .map(|binding| binding.value.clone())
        };
        found.push((value("accessible-label"), value("placeholder-text")));
    }
    let wanted = [
        ("\"Seeds per Move\"", "PathsModel.own_seeds"),
        ("\"Refine Steps\"", "PathsModel.own_refine"),
        ("\"Steps\"", "PathsModel.own_steps"),
        ("\"Paths Seed\"", "\"0\""),
    ]
    .map(|(label, value)| (Some(label.to_owned()), Some(value.to_owned())));
    assert_eq!(found, wanted);
}

#[test]
fn the_paths_buttons_follow_the_command_table() {
    on_ui_thread(|| {
        let ui = PathsViewUnit::new().expect("the unit is built");
        let model = ui.global::<PathsModel>();
        let looked = Calls::<()>::default();
        let explored = Calls::<()>::default();
        let again = Calls::<()>::default();
        let sink = looked.sink();
        model.on_look_at_design(move || sink(()));
        let sink = explored.sink();
        model.on_explore(move || sink(()));
        let sink = again.sink();
        model.on_explore_again(move || sink(()));
        model.set_has_result(true);
        let labels = ["Look at This Design", "Explore Paths", "Explore Again"];

        answer_commands(&ui, &[("solve.explore_paths", "Wait for Solve to finish.")]);
        pump(0);
        for label in labels {
            assert_eq!(
                button(&ui, label).accessible_enabled(),
                Some(false),
                "{label}"
            );
            assert_eq!(
                description(&button(&ui, label)),
                "Wait for Solve to finish.",
                "{label}"
            );
            click(&button(&ui, label));
            pump(600);
            button(&ui, label).invoke_accessible_default_action();
        }
        assert!(looked.take().is_empty() && explored.take().is_empty() && again.take().is_empty());

        answer_commands(&ui, &[]);
        pump(0);
        for (label, hint) in labels
            .into_iter()
            .zip([LOOK_HINT, EXPLORE_HINT, AGAIN_HINT])
        {
            assert_eq!(
                button(&ui, label).accessible_enabled(),
                Some(true),
                "{label}"
            );
            assert_eq!(description(&button(&ui, label)), hint, "{label}");
            click(&button(&ui, label));
            pump(600);
        }
        assert_eq!(looked.take().len(), 1);
        assert_eq!(explored.take().len(), 1);
        assert_eq!(again.take().len(), 1);

        model.set_running(true);
        pump(0);
        for label in ["Explore Paths", "Look at This Design"] {
            assert_eq!(
                button(&ui, label).accessible_enabled(),
                Some(false),
                "{label}"
            );
        }
        assert_eq!(description(&button(&ui, "Explore Paths")), EXPLORE_HINT);
        assert!(!exists(&ui, "Explore Again"));

        model.set_running(false);
        model.set_looking(true);
        pump(0);
        for label in ["Explore Paths", "Looking..."] {
            assert_eq!(
                button(&ui, label).accessible_enabled(),
                Some(false),
                "{label}"
            );
        }
    });
}

/// The same for the Paths view: a run's end moves the keyboard from Cancel to Explore Paths
/// and from nowhere else.
#[test]
fn the_end_of_a_paths_run_moves_the_keyboard_only_from_cancel_to_explore() {
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<PathsModel>();
        let explored = Calls::<()>::default();
        let sink = explored.sink();
        model.on_explore(move || sink(()));
        let again = Calls::<()>::default();
        let sink = again.sink();
        model.on_explore_again(move || sink(()));
        let stopped = Calls::<()>::default();
        let sink = stopped.sink();
        model.on_stop(move || sink(()));
        let start = || {
            model.set_running(true);
            model.set_can_stop(true);
            pump(0);
        };
        let end = || {
            model.set_running(false);
            model.set_can_stop(false);
            pump(50);
        };
        // Space on "Next" asks for nothing, and the stop before it is Explore Paths.
        let on_next = || {
            keys(&ui, "Space");
            assert!(explored.take().is_empty(), "the keyboard left \"Next\"");
            keys(&ui, "Backtab");
            keys(&ui, "Space");
            assert_eq!(explored.take().len(), 1);
            keys(&ui, "Tab");
        };
        let to_cancel = || {
            keys(&ui, "Backtab");
            keys(&ui, "Space");
            assert_eq!(stopped.take().len(), 1, "the keyboard is on Cancel");
        };

        // With nothing focused, Backtab takes the last stop, "Next".
        keys(&ui, "Backtab");
        start();
        end();
        on_next();

        start();
        to_cancel();
        end();
        keys(&ui, "Space");
        assert_eq!(
            explored.take().len(),
            1,
            "Cancel hands over to Explore Paths"
        );

        keys(&ui, "Tab");
        start();
        to_cancel();
        answer_commands(&ui, &[("solve.explore_paths", "Wait for Solve to finish.")]);
        end();
        keys(&ui, "Space");
        assert!(
            explored.take().is_empty(),
            "a button that is off takes nothing"
        );

        answer_commands(&ui, &[]);
        pump(0);
        keys(&ui, "Backtab");
        start();
        end();
        on_next();

        show_cards(&ui, two_cards());
        show_cards(&ui, Vec::new());
        // A result is held now, so "Explore Again" stands between Explore Paths and "Next".
        keys(&ui, "Space");
        assert!(explored.take().is_empty(), "the keyboard left \"Next\"");
        assert!(again.take().is_empty(), "the keyboard left \"Next\"");
        keys(&ui, "Backtab");
        keys(&ui, "Space");
        assert_eq!(again.take().len(), 1);
        keys(&ui, "Backtab");
        keys(&ui, "Space");
        assert_eq!(explored.take().len(), 1);
    });
}

fn badge(text: &str, tone: i32, tooltip: &str) -> PathsBadge {
    PathsBadge {
        text: text.into(),
        tone,
        tooltip: tooltip.into(),
    }
}

fn card(title: &str, badges: Vec<PathsBadge>, chips: Vec<PathsChip>) -> PathsCard {
    PathsCard {
        title: title.into(),
        badges: ModelRc::new(VecModel::from(badges)),
        chips: ModelRc::new(VecModel::from(chips)),
        ..PathsCard::default()
    }
}

fn show_cards(ui: &PathsViewUnit, cards: Vec<PathsCard>) {
    let model = ui.global::<PathsModel>();
    let pictures = vec![PathsPictures::default(); cards.len()];
    model.set_card_pictures(ModelRc::new(VecModel::from(pictures)));
    model.set_cards(ModelRc::new(VecModel::from(cards)));
    model.set_has_result(true);
    pump(0);
}

#[test]
fn the_path_list_keeps_the_keyboard_while_it_moves() {
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<PathsModel>();
        let selected = Calls::<i32>::default();
        let sink = selected.sink();
        let weak = ui.as_weak();
        model.on_select(move |card| {
            if let Some(ui) = weak.upgrade() {
                ui.global::<PathsModel>().set_selected(card);
            }
            sink(card);
        });
        let cards = (0..4)
            .map(|index| card(&format!("Path {index}"), Vec::new(), Vec::new()))
            .collect();
        show_cards(&ui, cards);
        model.set_selected(0);
        for _ in 0..40 {
            if holds_focus(&ui, "PathsView::path-focus") {
                break;
            }
            keys(&ui, "Tab");
        }
        assert!(
            holds_focus(&ui, "PathsView::path-focus"),
            "Tab reaches the list"
        );
        for step in 1..=3 {
            keys(&ui, "Down");
            pump(0);
            let changed = card(&format!("Changed {step}"), Vec::new(), Vec::new());
            model.get_cards().set_row_data(0, changed);
            pump(0);
        }
        assert_eq!(selected.take(), [1, 2, 3]);
        assert!(holds_focus(&ui, "PathsView::path-focus"));
    });
}

#[test]
fn a_path_line_shows_the_tone_of_its_meet_badge() {
    on_ui_thread(|| {
        let ui = unit();
        let selected = Calls::<i32>::default();
        ui.global::<PathsModel>().on_select(selected.sink());
        let neutral = "1 tier without a meet point";
        let warning = "2 tiers without a meet point";
        show_cards(
            &ui,
            vec![
                card("One", vec![badge("Meet-point", 1, "")], Vec::new()),
                card("Two", vec![badge(neutral, 0, "")], Vec::new()),
                card(
                    "Three",
                    vec![badge(warning, 2, "Lower Girdle, Star")],
                    Vec::new(),
                ),
                card("Four", Vec::new(), Vec::new()),
            ],
        );
        for (text, said) in [
            ("Meet-point", ""),
            (neutral, ""),
            (warning, "Lower Girdle, Star"),
        ] {
            assert_eq!(
                description(&find(&ui, AccessibleRole::Image, text)),
                said,
                "{text}"
            );
        }
        let list = find(&ui, AccessibleRole::List, "Paths");
        let marks = list
            .query_descendants()
            .match_accessible_role(AccessibleRole::Image)
            .find_all()
            .into_iter()
            .filter(|mark| {
                mark.accessible_label()
                    .is_some_and(|label| label.contains("eet"))
            })
            .count();
        assert_eq!(marks, 3, "the fourth line has no mark");
        click(&find(&ui, AccessibleRole::Image, neutral));
        assert_eq!(selected.take(), [1]);
    });
}

#[test]
fn the_picked_path_is_announced_as_selected() {
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<PathsModel>();
        let weak = ui.as_weak();
        model.on_select(move |row| {
            if let Some(ui) = weak.upgrade() {
                ui.global::<PathsModel>().set_selected(row);
            }
        });
        let chip = PathsChip {
            text: "Center reflection 6 % \u{2212}21".into(),
            tooltip: "Before 27 %, now 6 %.".into(),
            ..PathsChip::default()
        };
        show_cards(
            &ui,
            vec![
                card("One", vec![badge("Meet-point", 1, "")], vec![chip]),
                card("Two", vec![badge("Meet-point", 1, "")], Vec::new()),
                card("Three", Vec::new(), Vec::new()),
            ],
        );
        model.set_selected(0);
        pump(0);
        let line = |name: &str| find(&ui, AccessibleRole::ListItem, name);
        let picked = || ["One", "Two", "Three"].map(|name| line(name).accessible_item_selected());
        assert_eq!(picked(), [Some(true), Some(false), Some(false)]);
        assert_eq!(model.get_cards().row_count(), 3);
        click(&line("Two"));
        pump(0);
        assert_eq!(picked(), [Some(false), Some(true), Some(false)]);
        assert_eq!(
            ["One", "Two", "Three"].map(|name| description(&line(name))),
            [
                "Center reflection 6 % \u{2212}21. Meet-point",
                "Meet-point",
                ""
            ]
        );
        assert!(!exists(&ui, ", about the same"), "an empty chip is drawn");
    });
}

/// Presses the head `label` by click, Space and the accessible action; each press folds or
/// unfolds it.
fn press_head(ui: &PathsViewUnit, label: &str) {
    let expanded = || button(ui, label).accessible_expanded();
    let mut last = expanded();
    for press in 0..3 {
        match press {
            0 => click(&button(ui, label)),
            1 => keys(ui, "Space"),
            _ => button(ui, label).invoke_accessible_default_action(),
        }
        pump(600);
        assert_ne!(expanded(), last, "{label}, press {press}");
        last = expanded();
    }
}

#[test]
fn each_size_and_fold_head_says_what_it_does() {
    on_ui_thread(|| {
        let ui = unit();
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let model = ui.global::<PathsModel>();
        model.set_size_details(texts(&["A", "B", "C"]));
        model.set_run_card_summary("8 paths".into());
        pump(0);
        let tiles = ["Quick", "Standard", "Thorough"];
        assert_eq!(
            tiles.map(|name| description(&tile(&ui, name))),
            ["A", "B", "C"]
        );
        model.set_size_hints(texts(&["Q", "S", "T"]));
        pump(0);
        assert_eq!(
            tiles.map(|name| description(&tile(&ui, name))),
            ["A. Q", "B. S", "C. T"]
        );
        assert_eq!(
            description(&button(&ui, "WHAT MAY CHANGE")),
            format!("all changes allowed. {CHANGES_HINT}")
        );
        assert_eq!(
            description(&button(&ui, "Run")),
            format!("8 paths. {RUN_HINT}")
        );
        press_head(&ui, "WHAT MAY CHANGE");
        press_head(&ui, "Run");
        model.set_run_card_summary("".into());
        pump(0);
        assert_eq!(description(&button(&ui, "Run")), RUN_HINT);
        model.set_running(true);
        pump(0);
        for (label, reason) in [
            (
                "WHAT MAY CHANGE",
                "The options cannot be changed while a run is going.",
            ),
            (
                "HOW FAR TO LOOK",
                "The size cannot be changed while a run is going.",
            ),
        ] {
            let head = button(&ui, label);
            assert_eq!(head.accessible_enabled(), Some(false), "{label}");
            assert!(description(&head).ends_with(reason), "{label}");
            let before = head.accessible_expanded();
            click(&head);
            pump(600);
            button(&ui, label).invoke_accessible_default_action();
            pump(0);
            assert_eq!(button(&ui, label).accessible_expanded(), before, "{label}");
        }
    });
}

/// Opens (`locked`) or closes the worked-example guide; with no steps it allows nothing.
fn lock(ui: &PathsViewUnit, locked: bool) {
    ui.global::<GuideModel>().set_open(locked);
    pump(0);
}

/// Records the name of every callback of the view that changes something.
fn record_calls(ui: &PathsViewUnit) -> Calls<String> {
    let model = ui.global::<PathsModel>();
    let calls = Calls::<String>::default();
    let sink = calls.sink();
    ui.global::<OptimizeModel>()
        .on_show_view(move |view| sink(format!("show_view {view}")));
    let sink = calls.sink();
    model.on_open_gallery(move || sink("open_gallery".to_owned()));
    let sink = calls.sink();
    model.on_show_dismissed(move || sink("show_dismissed".to_owned()));
    let sink = calls.sink();
    model.on_breadcrumb_start(move || sink("breadcrumb_start".to_owned()));
    let sink = calls.sink();
    model.on_select(move |_| sink("select".to_owned()));
    let sink = calls.sink();
    model.on_size_picked(move || sink("size_picked".to_owned()));
    let sink = calls.sink();
    model.on_stop(move || sink("stop".to_owned()));
    calls
}

/// The controls of the view with a finished run and two paths.
const RUN_CONTROLS: [(AccessibleRole, &str); 7] = [
    (AccessibleRole::Button, "Gallery"),
    (AccessibleRole::Button, "Back to Start"),
    (AccessibleRole::Button, "WHAT MAY CHANGE"),
    (AccessibleRole::Button, "Run"),
    (AccessibleRole::ListItem, "One"),
    (AccessibleRole::ListItem, "Two"),
    (AccessibleRole::RadioButton, "Quick"),
];

/// What a press could change.
fn view_state(ui: &PathsViewUnit) -> (bool, bool, bool, bool, i32) {
    let model = ui.global::<PathsModel>();
    (
        model.get_active(),
        model.get_gallery_open(),
        model.get_changes_open(),
        model.get_run_card_open(),
        model.get_size(),
    )
}

/// Every control of `controls` is greyed out, and neither a click nor its action does anything.
/// The buttons other than the tiles end their description with the guide's sentence.
fn assert_locked(ui: &PathsViewUnit, controls: &[(AccessibleRole, &str)]) {
    let hint = ui.global::<GuideModel>().get_locked_hint().to_string();
    let before = view_state(ui);
    for &(role, name) in controls {
        let element = find(ui, role, name);
        assert_eq!(element.accessible_enabled(), Some(false), "{name}");
        if role == AccessibleRole::Button {
            assert!(description(&element).ends_with(&hint), "{name}");
        }
        click(&element);
        pump(600);
        find(ui, role, name).invoke_accessible_default_action();
        pump(0);
    }
    assert_eq!(view_state(ui), before);
}

fn two_cards() -> Vec<PathsCard> {
    vec![
        card("One", Vec::new(), Vec::new()),
        card("Two", Vec::new(), Vec::new()),
    ]
}

#[test]
fn a_lesson_lock_reaches_every_control_of_the_paths_view() {
    on_ui_thread(|| {
        let ui = unit();
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let model = ui.global::<PathsModel>();
        let calls = record_calls(&ui);
        model.set_active(true);
        model.set_breadcrumb("Culet facets".into());
        model.set_gallery_open(false);
        model.set_run_card_open(true);
        show_cards(&ui, two_cards());

        lock(&ui, true);
        assert_locked(&ui, &RUN_CONTROLS);

        show_cards(&ui, Vec::new());
        model.set_dismissed_count(2);
        pump(0);
        assert_locked(&ui, &[(AccessibleRole::Button, "Show dismissed (2)")]);

        ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(0);
        assert_locked(&ui, &[(AccessibleRole::Button, "Back to Optimize")]);
        assert_eq!(calls.take(), Vec::<String>::new());

        model.set_running(true);
        model.set_can_stop(true);
        pump(0);
        assert_eq!(button(&ui, "Cancel").accessible_enabled(), Some(true));
        click(&button(&ui, "Cancel"));
        pump(600);
        assert_eq!(calls.take(), ["stop"]);

        model.set_running(false);
        model.set_can_stop(false);
        model.set_dismissed_count(0);
        ui.global::<PreferencesModel>().set_simple_mode(false);
        show_cards(&ui, two_cards());
        lock(&ui, false);
        for (role, name) in RUN_CONTROLS {
            assert_eq!(
                find(&ui, role, name).accessible_enabled(),
                Some(true),
                "{name}"
            );
        }
        for name in ["Gallery", "Back to Start"] {
            click(&button(&ui, name));
            pump(600);
        }
        click(&find(&ui, AccessibleRole::ListItem, "Two"));
        pump(600);
        assert_eq!(calls.take(), ["open_gallery", "breadcrumb_start", "select"]);
    });
}

#[test]
fn a_list_locked_under_the_keyboard_ignores_the_arrows() {
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<PathsModel>();
        let picks = Calls::<i32>::default();
        let sink = picks.sink();
        let weak = ui.as_weak();
        model.on_select(move |row| {
            sink(row);
            if let Some(ui) = weak.upgrade() {
                ui.global::<PathsModel>().set_selected(row);
            }
        });
        show_cards(&ui, two_cards());
        model.set_selected(0);
        pump(0);
        click(&find(&ui, AccessibleRole::ListItem, "One"));
        pump(0);
        picks.clear();
        let press = |key: &str| {
            keys(&ui, key);
            pump(0);
            picks.take()
        };

        assert_eq!(press("Down"), [1]);
        lock(&ui, true);
        assert_eq!(press("Down"), Vec::<i32>::new());
        assert_eq!(press("Up"), Vec::<i32>::new());
        lock(&ui, false);
        assert_eq!(press("Up"), [0]);
        assert_eq!(press("Up"), Vec::<i32>::new());
        assert_eq!(press("Down"), [1]);
        assert_eq!(press("Down"), Vec::<i32>::new());
        assert_eq!(press("A"), Vec::<i32>::new());
    });
}

#[test]
fn the_run_size_is_a_group_of_three_choices() {
    on_ui_thread(|| {
        let ui = unit();
        ui.global::<PathsModel>()
            .set_size_details(texts(&["A", "B", "C"]));
        pump(0);
        for (label, role) in [
            ("Paths Run Size", AccessibleRole::Groupbox),
            ("Quick", AccessibleRole::RadioButton),
        ] {
            let found: Vec<ElementHandle> =
                ElementHandle::find_by_accessible_label(&ui, label).collect();
            assert_eq!(found.len(), 1, "{label}");
            assert_eq!(found[0].accessible_role(), Some(role), "{label}");
        }
        assert!(!exists(&ui, "A"), "the drawn detail is silent");
    });
}
