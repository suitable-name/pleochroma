//! The tier table's menus: their keys and choices, what each entry needs and the words they and
//! the table use.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, EditorTierItem, ElementHandle, GuideAllow, GuideModel,
    GuideStepData, PathBuilderModel, PreferencesModel, SurfaceModel, click, exists, find,
    focus_path, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::{keyboard_step::answer_steps, tier_bench::TierBench};

const DUPLICATE: &str = "Duplicate this tier, inserted right after it (Ctrl+D).";
const MOVE_UP: &str = "Move Up in Cutting Order";
const MOVE_DOWN: &str = "Move Down in Cutting Order";
const DELETE: &str = "Delete Tier";
const PRESET: &str = "Girdle Facet Preset (90\u{b0}, Scale = 1)";
const EMPTY: &str = "No tiers yet. Press + Add Tier to add the first one.";
const TAKEN: &str = "The design has a tier of this name already.";

/// What only an open tier menu shows.
const OPEN_MENUS: [&str; 4] = [
    "Tier Actions",
    "Back to Tier Actions",
    "Add Tier Menu",
    "Tier Table Actions",
];

/// A change of one row of the table.
type Change = fn(&mut EditorTierItem);

/// Every call a menu made, each with whether a menu was still open when it came.
type Log = Calls<(String, bool)>;

/// The table with the inspector folded away, so that every name stands once.
fn bench_of(bench: TierBench) -> TierBench {
    answer_steps(&bench.ui);
    bench
        .ui
        .global::<EditorModel>()
        .set_inspector_collapsed(true);
    pump(0);
    bench
}

fn bench() -> TierBench {
    bench_of(TierBench::new())
}

fn closed(call: &str) -> (String, bool) {
    (call.to_owned(), false)
}

/// Writes a call into `log`.
fn writer(bench: &TierBench, log: &Log) -> impl Fn(String) + use<> {
    let (weak, sink) = (bench.ui.as_weak(), log.sink());
    move |call| {
        let ui = weak.upgrade().expect("the unit is there");
        sink((call, OPEN_MENUS.iter().any(|name| exists(&ui, name))));
    }
}

/// Answers what the menus ask for.
fn record(bench: &TierBench) -> Log {
    let log = Log::default();
    let model = bench.ui.global::<EditorModel>();
    let builder = bench.ui.global::<PathBuilderModel>();
    let say = writer(bench, &log);
    model.on_duplicate_tier(move |row| say(format!("duplicate {row}")));
    let say = writer(bench, &log);
    model.on_move_tier(move |row, by| say(format!("move {row} {by}")));
    let say = writer(bench, &log);
    model.on_remove_tier(move |row| say(format!("remove {row}")));
    let say = writer(bench, &log);
    model.on_pin_to_mast(move |row| say(format!("pin {row}")));
    let say = writer(bench, &log);
    builder.on_builder_open(move |kind, row| say(format!("builder {kind} {row}")));
    let say = writer(bench, &log);
    model.on_adopt_all(move || say("adopt all".to_owned()));
    let say = writer(bench, &log);
    model.on_save_tier(move |row, angle, _, _, _, _| say(format!("save {row} {angle}")));
    let say = writer(bench, &log);
    let weak = bench.ui.as_weak();
    model.on_show_tier_form(move || {
        let ui = weak.upgrade().expect("the unit is there");
        let model = ui.global::<EditorModel>();
        say(format!(
            "new {} {}",
            model.get_new_tier_concave(),
            model.get_new_tier_preset()
        ));
    });
    let surface = bench.ui.global::<SurfaceModel>();
    let say = writer(bench, &log);
    surface.on_grade_chosen(move |row, grade| say(format!("grade {row} {grade}")));
    let say = writer(bench, &log);
    surface.on_no_sweep_set(move |row, off| say(format!("sweep {row} {off}")));
    log
}

fn press_key(bench: &TierBench, chord: &str) {
    keys(&bench.ui, chord);
    pump(0);
    pump(50);
}

fn button(bench: &TierBench, label: &str) -> ElementHandle {
    find(&bench.ui, AccessibleRole::Button, label)
}

fn press(bench: &TierBench, label: &str) {
    bench.press(AccessibleRole::Button, label);
}

/// Whether the button is on and what it says.
fn state(bench: &TierBench, label: &str) -> (Option<bool>, String) {
    let element = button(bench, label);
    let said = element
        .accessible_description()
        .map_or_default(|text| text.to_string());
    (element.accessible_enabled(), said)
}

fn set_tier(bench: &TierBench, row: usize, change: impl FnOnce(&mut EditorTierItem)) {
    let tiers = bench.ui.global::<EditorModel>().get_tiers();
    let mut item = tiers.row_data(row).expect("the row");
    change(&mut item);
    tiers.set_row_data(row, item);
    pump(0);
}

fn selected(bench: &TierBench) -> i32 {
    bench.ui.global::<EditorModel>().get_selected_tier_index()
}

/// Opens a guide whose step leaves open what `allow` says.
fn lock(bench: &TierBench, allow: GuideAllow) {
    let step = GuideStepData {
        allow,
        ..GuideStepData::default()
    };
    let guide = bench.ui.global::<GuideModel>();
    guide.set_steps(ModelRc::new(VecModel::from(vec![step])));
    guide.set_open(true);
    pump(0);
}

/// A fresh table, changed by `set`, with the menu of `row` open.
fn row_menu(row: usize, set: impl FnOnce(&TierBench)) -> TierBench {
    let bench = bench();
    set(&bench);
    pump(0);
    press(&bench, &format!("Actions for Tier {}", row + 1));
    bench
}

/// How far the first move stands below the top of the row menu.
fn above_the_moves(bench: &TierBench) -> f32 {
    let menu = find(&bench.ui, AccessibleRole::List, "Tier Actions");
    button(bench, MOVE_UP).absolute_position().y - menu.absolute_position().y
}

fn tab_to_row_button(bench: &TierBench) {
    let reached = (0..60).any(|_| {
        press_key(bench, "Tab");
        on_row_button(bench)
    });
    assert!(reached, "{:?}", focus_path(&bench.ui));
}

fn on_row_button(bench: &TierBench) -> bool {
    focus_path(&bench.ui)
        .iter()
        .any(|name| name.ends_with("more-focus"))
}

fn the_keys_of_the_row_menu() {
    let bench = bench();
    let log = record(&bench);
    bench.pick(0);
    tab_to_row_button(&bench);
    // The keys after Space, and the entry that Return then chooses.
    for (walk, call) in [
        (&[] as &[&str], "pin 0"),
        (&["End"], "remove 0"),
        (&["End", "Home"], "pin 0"),
        (&["End", "Down"], "pin 0"),
    ] {
        press_key(&bench, "Space");
        assert!(exists(&bench.ui, "Tier Actions"), "{walk:?}");
        for key in walk {
            press_key(&bench, key);
        }
        press_key(&bench, "Return");
        assert_eq!(log.take(), [closed(call)], "{walk:?}");
        assert!(!exists(&bench.ui, "Tier Actions"), "{walk:?}");
        assert!(on_row_button(&bench), "{walk:?}");
    }
    press_key(&bench, "Space");
    press_key(&bench, "Escape");
    assert!(!exists(&bench.ui, "Tier Actions"));
    assert!(on_row_button(&bench), "{:?}", focus_path(&bench.ui));
    assert_eq!(log.take(), [] as [(String, bool); 0]);
}

fn the_choices_of_the_row_menu() {
    for (label, call) in [
        (DUPLICATE, "duplicate 0"),
        (MOVE_UP, "move 0 -1"),
        (MOVE_DOWN, "move 0 1"),
        ("Split Tier", "builder 3 0"),
        ("Merge with", "builder 4 0"),
        (DELETE, "remove 0"),
    ] {
        let bench = bench();
        let log = record(&bench);
        press(&bench, "Actions for Tier 1");
        press(&bench, label);
        assert_eq!(log.take(), [closed(call)], "{label}");
        assert!(!exists(&bench.ui, "Tier Actions"), "{label}");
    }
}

fn the_choices_of_the_finish_menu() {
    for (label, call, selects) in [
        ("Ground (Coarse)", "grade 0 6", 2),
        ("Custom...", "grade 0 7", 0),
        ("No Sweep", "sweep 0 true", 2),
        ("Follow the Sweep", "sweep 0 false", 2),
    ] {
        let bench = bench();
        let log = record(&bench);
        bench.pick(2);
        press(&bench, "Actions for Tier 1");
        press(&bench, "Surface Finish");
        assert!(!exists(&bench.ui, "Tier Actions"), "{label}");
        assert!(exists(&bench.ui, "Surface Finish"), "{label}");
        press(&bench, label);
        assert_eq!(log.take(), [closed(call)], "{label}");
        assert_eq!(selected(&bench), selects, "{label}");
    }

    let bench = bench();
    press(&bench, "Actions for Tier 1");
    press(&bench, "Surface Finish");
    press(&bench, "Back to Tier Actions");
    assert!(exists(&bench.ui, "Tier Actions"));
    assert!(!exists(&bench.ui, "Back to Tier Actions"));
    press(&bench, "Surface Finish");
    press_key(&bench, "Escape");
    assert!(!exists(&bench.ui, "Back to Tier Actions"));
    assert!(!exists(&bench.ui, "Tier Actions"));
}

fn the_choices_of_the_toolbar_menus() {
    for (label, call) in [
        ("Add Tier", "new false false"),
        ("Concave Tier", "new true false"),
        ("Table", "save -1 0"),
        ("Girdle", "save -1 90"),
        ("Culet", "save -1 -0"),
        (PRESET, "new false true"),
        ("Add Culet Facets", "builder 1 -1"),
        ("Add Break Facets", "builder 2 -1"),
    ] {
        let bench = bench();
        let log = record(&bench);
        press(&bench, "More Ways to Add a Tier");
        press(&bench, label);
        assert_eq!(log.take(), [closed(call)], "{label}");
        assert!(!exists(&bench.ui, "Add Tier Menu"), "{label}");
    }

    let bench = bench();
    let log = record(&bench);
    press(&bench, "Tier Table Menu");
    press(&bench, "Adopt All");
    assert_eq!(log.take(), [closed("adopt all")]);
    press(&bench, "Tier Table Menu");
    press(&bench, "Select");
    assert!(!exists(&bench.ui, "Tier Table Actions"));
    drop(find(
        &bench.ui,
        AccessibleRole::Checkbox,
        "Add Tier 1 to the selection",
    ));
    assert_eq!(log.take(), [] as [(String, bool); 0]);
}

#[test]
fn the_tier_menus_work_from_the_keyboard() {
    on_ui_thread(|| {
        the_keys_of_the_row_menu();
        the_choices_of_the_row_menu();
        the_choices_of_the_finish_menu();
        the_choices_of_the_toolbar_menus();
    });
}

fn what_the_tier_decides() {
    const ACTIONS: [&str; 5] = ["Adopt", "Pin", "Add Anchor", "Complete Orbit", "Detach"];
    let bench = row_menu(0, |bench| {
        bench.ui.global::<PreferencesModel>().set_simple_mode(true);
        set_tier(bench, 0, |item| {
            item.imported_meet_text = "meets C1".into();
            item.orbit_status = "6/8 orbit".into();
            item.orbit_incomplete = true;
        });
    });
    for label in ACTIONS {
        assert!(!exists(&bench.ui, label), "{label}");
    }
    assert!((above_the_moves(&bench) - 6.0).abs() < 0.5, "no rule line");

    let cases: [(Change, &[&str], &[&str]); 7] = [
        (
            |item| item.imported_meet_text = "meets C1".into(),
            &["Adopt", "Pin"],
            &[],
        ),
        (|item| item.constraint_kind = 2, &[], &["Pin"]),
        (|item| item.strategy_is_uncertain = true, &[], &["Pin"]),
        (|item| item.needs_anchor = true, &["Add Anchor"], &[]),
        (
            |item| item.orbit_incomplete = true,
            &["Complete Orbit"],
            &["Detach"],
        ),
        (
            |item| item.orbit_status = "8/8 orbit".into(),
            &["Detach"],
            &["Reattach", "Complete Orbit"],
        ),
        (
            |item| {
                item.orbit_status = "detached".into();
                item.orbit_incomplete = true;
                item.is_detached = true;
            },
            &["Reattach"],
            &["Detach", "Complete Orbit"],
        ),
    ];
    for (number, (change, shown, hidden)) in cases.into_iter().enumerate() {
        let bench = row_menu(0, |bench| set_tier(bench, 0, change));
        for label in shown {
            assert!(exists(&bench.ui, label), "case {number}: {label}");
        }
        for label in hidden {
            assert!(!exists(&bench.ui, label), "case {number}: {label}");
        }
        if !shown.is_empty() {
            assert!(above_the_moves(&bench) > 30.0, "case {number}: a rule line");
        }
    }

    let bench = bench_of(TierBench::of(&[("P1", "41", 0), ("F1", "35", 1)]));
    press(&bench, "Actions for Tier 2");
    for label in [
        "Add to Selection",
        "Surface Finish",
        "Split Tier",
        "Merge with",
    ] {
        assert!(!exists(&bench.ui, label), "concave: {label}");
    }
}

fn what_the_block_and_the_probe_decide() {
    let bench = row_menu(2, |_| {});
    assert_eq!(
        state(&bench, "Split Tier"),
        (Some(false), "Only a pavilion tier can be split.".to_owned())
    );

    let bench = row_menu(0, |bench| {
        let builder = bench.ui.global::<PathBuilderModel>();
        builder.set_builder_probe_tier(0);
        builder.set_builder_probe_partners(0);
        builder.set_builder_merge_reach("2.5\u{b0}".into());
    });
    assert_eq!(
        state(&bench, "Merge with"),
        (
            Some(false),
            "No neighboring tier of this block is within 2.5\u{b0} on interleaving indices."
                .to_owned()
        )
    );

    let bench = row_menu(1, |_| {});
    assert_eq!(
        state(&bench, "Merge with"),
        (
            Some(false),
            "Only a crown or a pavilion tier can be merged.".to_owned()
        )
    );
}

fn what_a_lesson_decides() {
    let bench = row_menu(0, |bench| {
        set_tier(bench, 0, |item| {
            item.imported_meet_text = "meets C1".into();
            item.needs_anchor = true;
            item.orbit_incomplete = true;
            item.orbit_status = "6/8 orbit".into();
        });
        lock(bench, GuideAllow::default());
    });
    let locked = bench
        .ui
        .global::<GuideModel>()
        .get_locked_hint()
        .to_string();
    for label in [
        "Adopt",
        "Pin",
        "Add Anchor",
        "Complete Orbit",
        "Detach",
        MOVE_UP,
        MOVE_DOWN,
        DUPLICATE,
        "Surface Finish",
        "Split Tier",
        "Merge with",
        DELETE,
    ] {
        assert_eq!(
            state(&bench, label),
            (Some(false), locked.clone()),
            "{label}"
        );
    }
    assert_eq!(state(&bench, "Add to Selection").0, Some(true));

    let bench = row_menu(0, |bench| {
        let allow = GuideAllow {
            tier_form: true,
            ..GuideAllow::default()
        };
        lock(bench, allow);
    });
    assert_eq!(state(&bench, "Split Tier").0, Some(true));
    assert_eq!(state(&bench, "Merge with").0, Some(true));
    assert_eq!(state(&bench, MOVE_UP).0, Some(false));
}

fn what_add_anchor_does() {
    for form_open in [true, false] {
        let bench = bench();
        set_tier(&bench, 0, |item| item.needs_anchor = true);
        if !form_open {
            let allow = GuideAllow {
                tier_table: true,
                ..GuideAllow::default()
            };
            lock(&bench, allow);
        }
        let shown = Calls::<(i32, i32)>::default();
        let (weak, sink) = (bench.ui.as_weak(), shown.sink());
        bench.ui.global::<EditorModel>().on_show_tier_form(move || {
            let ui = weak.upgrade().expect("the unit is there");
            let model = ui.global::<EditorModel>();
            sink((
                model.get_suggested_constraint_kind(),
                model.get_selected_tier_index(),
            ));
        });
        press(&bench, "Actions for Tier 1");
        press(&bench, "Add Anchor");
        assert_eq!(selected(&bench), 0, "{form_open}");
        let expected: &[(i32, i32)] = if form_open { &[(2, 0)] } else { &[] };
        assert_eq!(shown.take(), expected, "{form_open}");
    }
}

fn what_a_taken_name_does() {
    let bench = bench();
    bench
        .ui
        .global::<EditorModel>()
        .on_tier_name_taken(|_, name| name == "Table");
    press(&bench, "More Ways to Add a Tier");
    assert_eq!(state(&bench, "Table"), (Some(false), TAKEN.to_owned()));
    assert_eq!(state(&bench, "Girdle").0, Some(true));
}

#[test]
fn each_entry_shows_where_it_belongs() {
    on_ui_thread(|| {
        what_the_tier_decides();
        what_the_block_and_the_probe_decide();
        what_a_lesson_decides();
        what_add_anchor_does();
        what_a_taken_name_does();
    });
}

#[test]
fn the_controls_of_the_tier_table_say_their_names() {
    on_ui_thread(|| {
        let bench = bench();
        set_tier(&bench, 4, |item| item.multi_selected = true);
        bench.ui.global::<EditorModel>().set_multi_selected_count(1);
        click(&find(&bench.ui, AccessibleRole::TextInput, "Filter Tiers"));
        pump(600);
        type_text(&bench.ui, "c1");
        assert!(!exists(&bench.ui, "x"));
        press(&bench, "Clear the filter");
        let filter = bench.ui.global::<EditorModel>().get_tier_filter_text();
        assert_eq!(filter.as_str(), "");
        assert!(!exists(&bench.ui, "Clear the filter"));

        press(&bench, "Actions for Tier 5");
        button(&bench, "Remove from Selection");
        assert!(!exists(&bench.ui, "Add Tier 5 to the selection"));
        press_key(&bench, "Escape");

        press(&bench, "Actions for Tier 1");
        press(&bench, "Surface Finish");
        for (label, hint) in [
            (
                "Back to Tier Actions",
                "Go back to the actions of this tier.",
            ),
            ("Ideal", "A perfect polish: no halo."),
            ("Mirror", "A faint, round halo."),
            ("Fine", "A faint halo, slightly stretched."),
            ("Commercial", "A visible halo, clearly stretched."),
            (
                "Prepolish",
                "A strong bluish halo, the look of an unfinished facet.",
            ),
            ("Ground (Fine)", "A frosted facet with a fine grain."),
            ("Ground (Coarse)", "A frosted facet with a coarse grain."),
            (
                "Custom...",
                "Set the finish yourself in the Tier tab of the inspector.",
            ),
            (
                "No Sweep",
                "The scratches of this tier take one direction instead of the fan of the lap sweep.",
            ),
            (
                "Follow the Sweep",
                "The scratches of this tier fan out with the lap sweep again.",
            ),
            (
                "Show Surface Finish",
                "Color the facets on the picture by their finish.",
            ),
        ] {
            assert_eq!(state(&bench, label).1, hint, "{label}");
        }
    });
}

#[test]
fn an_empty_table_points_at_a_button_that_is_there() {
    on_ui_thread(|| {
        let bench = bench_of(TierBench::of(&[]));
        let text = find(&bench.ui, AccessibleRole::Text, EMPTY);
        let add = button(&bench, "+ Add Tier");
        assert!(add.absolute_position().y + add.size().height <= text.absolute_position().y);
        press(&bench, "+ Add Tier");
        let model = bench.ui.global::<EditorModel>();
        assert_eq!(model.get_new_tier_pulse(), 1);

        let bench = bench_of(TierBench::of(&[("P1", "41", 0)]));
        assert!(!exists(&bench.ui, EMPTY));
    });
}

#[test]
fn the_words_of_the_tier_table_are_the_programs_names() {
    on_ui_thread(|| {
        let bench = bench();
        set_tier(&bench, 0, |item| item.mast_full = "0.6123".into());
        press(&bench, "Tier Table Menu");
        assert!(exists(&bench.ui, "Tier Table Actions"));
        press_key(&bench, "Escape");

        let mut said = Vec::new();
        press(&bench, "More Ways to Add a Tier");
        for label in ["Add Culet Facets", "Add Break Facets"] {
            said.push(state(&bench, label).1);
        }
        press_key(&bench, "Escape");
        press(&bench, "Actions for Tier 1");
        for label in ["Split Tier", "Merge with"] {
            said.push(state(&bench, label).1);
        }
        for text in &said {
            assert!(text.ends_with("shows a preview on the stone."), "{text}");
        }
        let pin = state(&bench, "Pin").1;
        assert_eq!(
            pin,
            "Pin this tier's current solved mast (0.6123) as an exact scale value, so it \
             anchors its block. See the glossary."
        );
        said.push(pin);
        for text in &said {
            for old in ["ghost", "3D view", "scale-reference"] {
                assert!(!text.contains(old), "{old}: {text}");
            }
        }
    });
}
