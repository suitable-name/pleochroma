use std::{cell::Cell, rc::Rc};

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ChordUnit, DetailPageUnit, GuideModel, GuidePanelUnit, GuideStepData, ScrollKeysUnit,
    click, find, find_id, CommandModel, CommandPaletteModel, EditorModel, KeyboardHolder,
    KeyboardModel, KeyboardWatchUnit, LibrarySessionModel, MessageModel, PreferencesModel,
    ShortcutScopeUnit, ShortcutsModel, SurfacesUnit, ViewportModel, focus_path, holds_focus, keyboard_is_held, keys, on_ui_thread, pump,
};
use slint::{
    ComponentHandle, ModelRc, SharedString, VecModel,
    platform::{Key, WindowEvent},
};

mod plan_block;

#[test]
fn the_scrolling_keys_have_one_rule() {
    on_ui_thread(|| {
        let ui = ScrollKeysUnit::new().expect("the unit is built");
        ui.set_content(1000.0);
        ui.set_shown(200.0);
        ui.set_y_now(-400.0);
        let near = |place: f32, wanted: f32| (place - wanted).abs() < 0.01;
        for (key, beside, place) in [
            ("Down", true, -440.0),
            ("Up", true, -360.0),
            ("PageDown", true, -580.0),
            ("PageUp", true, -220.0),
            ("Space", false, -580.0),
            ("Home", false, 0.0),
            ("End", false, -800.0),
        ] {
            keys(&ui, key);
            assert!(ui.get_moved(), "{key}");
            assert_eq!(ui.get_beside(), beside, "{key}");
            assert!(near(ui.get_place(), place), "{key}: {}", ui.get_place());
        }
        for key in ["a", "Ctrl+Down", "Alt+Down", "Meta+Down", "Ctrl+Home"] {
            keys(&ui, key);
            assert!(!ui.get_moved() && !ui.get_beside(), "{key}");
        }

        for (y, key, place) in [
            (-790.0, "Down", -800.0),
            (-790.0, "PageDown", -800.0),
            (-800.0, "End", -800.0),
            (-20.0, "Up", 0.0),
            (0.0, "PageUp", 0.0),
        ] {
            ui.set_y_now(y);
            keys(&ui, key);
            assert!(near(ui.get_place(), place), "{key} at {y}: {}", ui.get_place());
        }

        ui.set_content(100.0);
        ui.set_y_now(0.0);
        for key in ["Down", "Up", "PageDown", "PageUp", "Space", "Home", "End"] {
            keys(&ui, key);
            assert!(near(ui.get_place(), 0.0), "{key}: {}", ui.get_place());
        }
    });
}

/// The details page hands the scrolling keys to its cards and passes on every other key.
#[test]
fn the_details_page_scrolls_by_keyboard() {
    on_ui_thread(|| {
        let ui = DetailPageUnit::new().expect("the unit is built");
        pump(50);
        let page = 0.9 * ui.get_view_height();
        let near = |place: f32, wanted: f32| (place - wanted).abs() < 0.5;
        for (key, place) in [
            ("Down", 40.0),
            ("Down", 80.0),
            ("Up", 40.0),
            ("Up", 0.0),
            ("Up", 0.0),
            ("PageDown", page),
            ("PageUp", 0.0),
        ] {
            keys(&ui, key);
            assert!(near(ui.get_scrolled(), place), "{key}: {}", ui.get_scrolled());
        }
        keys(&ui, "End");
        let end = ui.get_scrolled();
        assert!(end > 0.0, "{end}");
        for (key, place) in [("Down", end), ("Home", 0.0), ("Space", page), ("Home", 0.0)] {
            keys(&ui, key);
            assert!(near(ui.get_scrolled(), place), "{key}: {}", ui.get_scrolled());
        }
        assert_eq!(ui.get_passed_on(), 0);

        for key in ["X", "Escape", "Ctrl+Down"] {
            let before = ui.get_passed_on();
            keys(&ui, key);
            assert!(ui.get_passed_on() > before, "{key}");
            assert!(near(ui.get_scrolled(), 0.0), "{key}: {}", ui.get_scrolled());
        }
    });
}

/// Cards that fit the page stay where they are.
#[test]
fn a_short_page_does_not_scroll() {
    on_ui_thread(|| {
        let ui = DetailPageUnit::new().expect("the unit is built");
        pleochroma_cut_ui_units::resize!(ui, 1200.0, 4000.0);
        pump(0);
        assert!(ui.get_view_height() > 3000.0, "{}", ui.get_view_height());
        for key in ["End", "PageDown"] {
            keys(&ui, key);
            assert!(ui.get_scrolled().abs() < 0.5, "{key}: {}", ui.get_scrolled());
        }
    });
}

#[test]
fn the_guide_folds_and_unfolds_under_one_key() {
    const BUTTON: &str = "GuidePanel::collapse-button";
    const PILL: &str = "GuidePanel::pill-focus";
    fn guide() -> GuidePanelUnit {
        let ui = GuidePanelUnit::new().expect("the unit is built");
        let steps = vec![GuideStepData::default(); 3];
        ui.global::<GuideModel>()
            .set_steps(ModelRc::new(VecModel::from(steps)));
        pump(0);
        ui
    }
    on_ui_thread(|| {
        let ui = guide();
        let collapsed = || ui.global::<GuideModel>().get_collapsed();
        for _ in 0..10 {
            if holds_focus(&ui, BUTTON) {
                break;
            }
            keys(&ui, "Tab");
        }
        assert!(holds_focus(&ui, BUTTON), "{:?}", focus_path(&ui));
        for key in ["Space", "Return"] {
            keys(&ui, key);
            pump(0);
            assert!(collapsed(), "{key}");
            assert!(holds_focus(&ui, PILL), "{key}: {:?}", focus_path(&ui));
            keys(&ui, key);
            pump(0);
            assert!(!collapsed(), "{key}");
            assert!(holds_focus(&ui, BUTTON), "{key}: {:?}", focus_path(&ui));
        }

        // Unfolded by something else: nobody pressed the pill.
        keys(&ui, "Space");
        pump(0);
        ui.global::<GuideModel>().set_collapsed(false);
        pump(0);
        assert!(!holds_focus(&ui, BUTTON));

        // A mouse click leaves the keyboard where it is.
        let ui = guide();
        click(&find_id(&ui, BUTTON));
        pump(600);
        assert!(ui.global::<GuideModel>().get_collapsed());
        assert!(!keyboard_is_held(&ui));
        click(&find(
            &ui,
            AccessibleRole::Button,
            "Guide, step 1 of 3. Expand the guide.",
        ));
        pump(0);
        assert!(!ui.global::<GuideModel>().get_collapsed());
        assert!(!keyboard_is_held(&ui));
    });
}

#[test]
fn a_chord_reads_the_letter_without_its_case() {
    on_ui_thread(|| {
        let ui = ChordUnit::new().expect("the unit is built");
        let answers = Calls::default();
        ui.on_answer(answers.sink());
        let cases: &[(&[Key], &str, bool, bool)] = &[
            (&[Key::Control], "s", false, true),
            (&[Key::Control], "S", false, true),
            (&[Key::Meta], "s", false, true),
            (&[Key::Control, Key::Shift], "S", true, true),
            (&[Key::Control, Key::Shift], "s", true, true),
            (&[], "s", false, false),
            (&[Key::Control, Key::Alt], "s", false, false),
            (&[Key::Control, Key::Shift], "S", false, false),
            (&[Key::Control], "s", true, false),
            (&[Key::Control], "d", false, false),
            (&[Key::Control], "", false, false),
        ];
        for &(modifiers, letter, with_shift, expected) in cases {
            ui.set_with_shift(with_shift);
            for &modifier in modifiers {
                ui.window().dispatch_event(WindowEvent::KeyPressed { text: modifier.into() });
            }
            answers.clear();
            ui.window().dispatch_event(WindowEvent::KeyPressed { text: letter.into() });
            assert_eq!(answers.take(), [expected], "{modifiers:?}, {letter:?}, {with_shift}");
            ui.window().dispatch_event(WindowEvent::KeyReleased { text: letter.into() });
            for &modifier in modifiers.iter().rev() {
                ui.window().dispatch_event(WindowEvent::KeyReleased { text: modifier.into() });
            }
        }
    });
}

const FIELD: &str = "ShortcutScopeUnit::field";
const COUNT: &str = "ShortcutScopeUnit::count";

/// The window's shortcuts around one text field, with everything they can do observed.
struct ScopeFixture {
    ui: ShortcutScopeUnit,
    calls: Calls<String>,
}

impl ScopeFixture {
    fn new() -> Self {
        let ui = ShortcutScopeUnit::new().expect("the unit is built");
        let calls = Calls::default();
        let commands = ui.global::<CommandModel>();
        commands.on_reason(|_| SharedString::default());
        let ran = calls.sink();
        commands.on_run(move |id| ran(id.to_string()));
        commands.set_ready(true);
        let search = calls.sink();
        ui.on_focus_search(move || search("search".to_owned()));
        let weak = ui.as_weak();
        ui.global::<KeyboardModel>().on_holder(move || {
            if weak
                .upgrade()
                .is_some_and(|ui| holds_focus(&ui, FIELD) || holds_focus(&ui, COUNT))
            {
                KeyboardHolder::Line
            } else {
                KeyboardHolder::Control
            }
        });
        pump(0);
        Self { ui, calls }
    }

    fn down(&self, key: impl Into<SharedString>) {
        self.ui
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
    }

    fn up(&self, key: impl Into<SharedString>) {
        self.ui
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    }

    fn press(&self, held: &[Key], text: impl Into<SharedString>) {
        let text = text.into();
        for &key in held {
            self.down(key);
        }
        self.down(text.clone());
        self.up(text);
        for &key in held.iter().rev() {
            self.up(key);
        }
        pump(0);
    }

    /// The command ids run and the window actions taken since the last look.
    fn effects(&self) -> Vec<String> {
        let mut found = self.calls.take();
        let palette = self.ui.global::<CommandPaletteModel>();
        if palette.get_open() {
            palette.set_open(false);
            found.push("palette".to_owned());
        }
        pump(0);
        found
    }
}

/// Without a library the search box is hidden, so Ctrl+F does nothing; every key that is a
/// command still asks the command table, which says why it cannot run.
#[test]
fn a_blocked_start_has_no_search_and_every_other_key_asks_the_table() {
    on_ui_thread(|| {
        let plain: &[Key] = &[Key::Control];
        let fixture = ScopeFixture::new();
        let library = fixture.ui.global::<LibrarySessionModel>();
        library.set_blocked(true);
        fixture.press(plain, "f");
        fixture.press(&[], "1");
        fixture.press(&[], "5");
        fixture.press(plain, "1");
        fixture.press(plain, "3");
        fixture.press(&[], Key::F1);
        fixture.press(plain, ",");
        assert_eq!(
            fixture.effects(),
            [
                "view.solid",
                "view.ray_traced",
                "view.tab_3d",
                "view.tab_files",
                "help.context",
                "edit.preferences",
            ]
        );
        assert_eq!(fixture.ui.get_active_tab(), 0);

        library.set_blocked(false);
        fixture.press(plain, "f");
        fixture.press(plain, "2");
        assert_eq!(fixture.effects(), ["search", "view.tab_cutting"]);
    });
}

/// Pins one command id per key, Caps Lock for every letter, the silence of `Undo`, `Redo`, `?`
/// and Preferences while a text is typed, the plain digits on the Design place only, and that a
/// covered or switched-off scope runs nothing.
#[test]
fn every_shortcut_runs_its_command() {
    on_ui_thread(|| {
        let plain: &[Key] = &[Key::Control];
        let shifted: &[Key] = &[Key::Control, Key::Shift];
        let fixture = ScopeFixture::new();
        for (letter, shift, effect) in [
            ("s", false, "file.save"),
            ("s", true, "file.save_as"),
            ("z", false, "edit.undo"),
            ("y", false, "edit.redo"),
            ("z", true, "edit.redo"),
            ("f", false, "search"),
            ("f", true, "tiers.filter"),
            ("n", false, "file.new"),
            ("o", false, "file.open"),
            ("e", false, "view.fold_panel"),
            ("k", false, "palette"),
            ("p", true, "palette"),
            ("k", true, "history.keep_trial"),
        ] {
            let held = if shift { shifted } else { plain };
            // As it is, then with Caps Lock.
            for upper in [shift, !shift] {
                let text = if upper {
                    letter.to_uppercase()
                } else {
                    letter.to_owned()
                };
                fixture.press(held, text.as_str());
                assert_eq!(fixture.effects(), [effect], "{letter}, {shift}, {upper}");
            }
        }

        fixture.press(shifted, "Y");
        assert_eq!(fixture.effects(), [] as [String; 0]);
        fixture.press(&[Key::Control, Key::Alt], "s");
        assert_eq!(fixture.effects(), [] as [String; 0]);
        the_other_keys_run_their_commands(&fixture);
        typed_text_keeps_its_keys(&fixture);
        escape_dismisses_and_runs_nothing(&fixture);
        a_covered_scope_only_calls_home(&ScopeFixture::new());

        let off = ScopeFixture::new();
        off.ui.set_enabled(false);
        pump(0);
        off.press(plain, "s");
        off.press(&[], "?");
        assert_eq!(off.effects(), [] as [String; 0]);
    });
}

fn the_other_keys_run_their_commands(fixture: &ScopeFixture) {
    let plain: &[Key] = &[Key::Control];
    let alt: &[Key] = &[Key::Control, Key::Alt];
    let rows: [(&[Key], SharedString, &str); 17] = [
        (alt, "1".into(), "tools.stone_properties"),
        (alt, "2".into(), "tools.lighting_environment"),
        (alt, "3".into(), "tools.render_output"),
        (plain, "1".into(), "view.tab_3d"),
        (plain, "2".into(), "view.tab_cutting"),
        (plain, "3".into(), "view.tab_files"),
        (plain, ",".into(), "edit.preferences"),
        (&[], Key::F5.into(), "solve.run"),
        (&[], Key::F1.into(), "help.context"),
        (&[], "1".into(), "view.solid"),
        (&[], "2".into(), "view.path_traced"),
        (&[], "3".into(), "view.both"),
        (&[], "4".into(), "view.diagram"),
        (&[], "5".into(), "view.ray_traced"),
        (&[], "?".into(), "help.shortcuts"),
        (plain, "s".into(), "file.save"),
        (plain, "z".into(), "edit.undo"),
    ];
    for (held, text, id) in rows {
        fixture.press(held, text.clone());
        assert_eq!(fixture.effects(), [id], "{text:?}");
    }
    fixture.ui.set_active_tab(1);
    pump(0);
    for digit in ["1", "2", "3", "4", "5"] {
        fixture.press(&[], digit);
        assert!(fixture.effects().is_empty(), "{digit} on another tab");
    }
    fixture.ui.set_active_tab(0);
    pump(0);
    // A refused command is still run: Rust says why.
    let commands = fixture.ui.global::<CommandModel>();
    commands.on_reason(|_| "No.".into());
    fixture.press(plain, "s");
    assert_eq!(fixture.effects(), ["file.save"]);
}

fn escape_dismisses_and_runs_nothing(fixture: &ScopeFixture) {
    let dismissed = Calls::<()>::default();
    let sink = dismissed.sink();
    fixture
        .ui
        .global::<MessageModel>()
        .on_dismiss_newest(move || sink(()));
    fixture.press(&[], Key::Escape);
    assert_eq!(dismissed.take(), [()]);
    assert_eq!(fixture.effects(), [] as [String; 0]);
}

fn typed_text_keeps_its_keys(fixture: &ScopeFixture) {
    let plain: &[Key] = &[Key::Control];
    keys(&fixture.ui, "Tab");
    assert!(holds_focus(&fixture.ui, FIELD), "{:?}", focus_path(&fixture.ui));
    fixture.press(plain, "z");
    fixture.press(plain, "y");
    fixture.press(&[Key::Control, Key::Shift], "Z");
    fixture.press(&[], "?");
    fixture.press(plain, ",");
    assert_eq!(fixture.effects(), [] as [String; 0]);
    fixture.press(plain, "s");
    assert_eq!(fixture.effects(), ["file.save"]);
}

#[test]
fn a_spin_box_keeps_the_shortcuts_of_the_window_quiet() {
    on_ui_thread(|| {
        let plain: &[Key] = &[Key::Control];
        let fixture = ScopeFixture::new();
        fixture.ui.global::<EditorModel>().set_enabled(true);
        keys(&fixture.ui, "Tab");
        keys(&fixture.ui, "Tab");
        assert!(holds_focus(&fixture.ui, COUNT), "{:?}", focus_path(&fixture.ui));
        fixture.press(plain, "z");
        fixture.press(plain, "y");
        fixture.press(&[Key::Control, Key::Shift], "Z");
        fixture.press(&[], "?");
        fixture.press(plain, ",");
        assert_eq!(fixture.effects(), [] as [String; 0]);
        assert!(!fixture.ui.global::<ShortcutsModel>().get_open());
        assert!(!fixture.ui.global::<PreferencesModel>().get_dialog_open());
        fixture.press(plain, "s");
        assert_eq!(fixture.effects(), ["file.save"]);
    });
}

fn a_covered_scope_only_calls_home(covered: &ScopeFixture) {
    let plain: &[Key] = &[Key::Control];
    covered.ui.set_blocked(true);
    pump(0);
    let model = covered.ui.global::<KeyboardModel>();
    let f5: SharedString = Key::F5.into();
    let escape: SharedString = Key::Escape.into();
    for (held, text) in [
        (plain, SharedString::from("s")),
        (&[], f5),
        (&[], SharedString::from("3")),
        (&[], escape),
    ] {
        // A held modifier is a key of its own, so the count starts after it.
        for &key in held {
            covered.down(key);
        }
        let before = model.get_home_call();
        covered.down(text.clone());
        assert_eq!(model.get_home_call(), before + 1, "{text:?}");
        covered.up(text);
        for &key in held.iter().rev() {
            covered.up(key);
        }
    }
    let before = model.get_home_call();
    keys(&covered.ui, "Tab");
    assert_eq!(model.get_home_call(), before);
    assert!(holds_focus(&covered.ui, FIELD), "{:?}", focus_path(&covered.ui));
    assert_eq!(covered.effects(), [] as [String; 0]);
}

#[test]
fn the_windows_fallback_uses_the_ladder_on_the_design_place() {
    on_ui_thread(|| {
        let fixture = ScopeFixture::new();
        let viewport = fixture.ui.global::<ViewportModel>();
        viewport.set_view_owner(1);
        let editor = fixture.ui.global::<EditorModel>();
        let dismissed = Calls::<()>::default();
        let sink = dismissed.sink();
        fixture
            .ui
            .global::<MessageModel>()
            .on_dismiss_newest(move || sink(()));
        // Place, popover and tier before; popover, tier and dismissals after one Escape.
        for (tab, open, tier, open_after, tier_after, dismissals) in [
            (0, true, 2, false, 2, 0),
            (0, false, 2, false, -1, 1),
            (0, false, -1, false, -1, 1),
            (1, true, 2, true, 2, 1),
            (2, false, 2, false, 2, 1),
        ] {
            fixture.ui.set_active_tab(tab);
            viewport.set_figures_help_open(open);
            editor.set_selected_tier_index(tier);
            pump(0);
            fixture.press(&[], Key::Escape);
            let row = format!("tab {tab}, popover {open}, tier {tier}");
            assert_eq!(viewport.get_figures_help_open(), open_after, "{row}");
            assert_eq!(editor.get_selected_tier_index(), tier_after, "{row}");
            assert_eq!(dismissed.take().len(), dismissals, "{row}");
        }
    });
}

#[test]
fn the_windows_fallback_keeps_a_selection_that_is_not_on_screen() {
    on_ui_thread(|| {
        let fixture = ScopeFixture::new();
        let viewport = fixture.ui.global::<ViewportModel>();
        let editor = fixture.ui.global::<EditorModel>();
        let dismissed = Calls::<()>::default();
        let sink = dismissed.sink();
        fixture
            .ui
            .global::<MessageModel>()
            .on_dismiss_newest(move || sink(()));
        viewport.set_view_owner(2);
        editor.set_selected_tier_index(2);
        pump(0);
        fixture.press(&[], Key::Escape);
        assert_eq!(editor.get_selected_tier_index(), 2);
        assert_eq!(dismissed.take().len(), 1);
        viewport.set_view_owner(1);
        pump(0);
        fixture.press(&[], Key::Escape);
        assert_eq!(editor.get_selected_tier_index(), -1);
    });
}

const BASE: &str = "KeyboardWatchUnit::base";
const SPARE: &str = "KeyboardWatchUnit::spare";

struct WatchFixture {
    ui: KeyboardWatchUnit,
    questions: Rc<Cell<usize>>,
    homes: Calls<()>,
}

impl WatchFixture {
    fn new() -> Self {
        let ui = KeyboardWatchUnit::new().expect("the unit is built");
        let homes = Calls::default();
        let came_home = homes.sink();
        ui.on_came(move || came_home(()));
        let questions = Rc::new(Cell::new(0));
        let count = Rc::clone(&questions);
        let weak = ui.as_weak();
        ui.global::<KeyboardModel>().on_holder(move || {
            count.set(count.get() + 1);
            if weak.upgrade().as_ref().is_none_or(keyboard_is_held) {
                KeyboardHolder::Control
            } else {
                KeyboardHolder::Nothing
            }
        });
        Self { ui, questions, homes }
    }

    fn assert_focus(&self, id: &str) {
        assert!(holds_focus(&self.ui, id), "{:?}", focus_path(&self.ui));
    }

    fn focus_spare(&self) {
        for _ in 0..3 {
            if holds_focus(&self.ui, SPARE) {
                break;
            }
            keys(&self.ui, "Tab");
        }
        self.assert_focus(SPARE);
        pump(100);
        assert_eq!(self.homes.take(), [] as [(); 0]);
        self.questions.set(0);
    }

    fn assert_returned(&self) {
        self.assert_focus(BASE);
        assert_eq!(self.homes.take(), [()]);
    }

    fn assert_lost(&self) {
        assert!(!keyboard_is_held(&self.ui));
        assert_eq!(self.homes.take(), [] as [(); 0]);
    }
}

#[test]
fn an_unfocused_window_gives_the_keyboard_to_its_surface() {
    on_ui_thread(|| {
        let fixture = WatchFixture::new();
        pump(0);
        pump(100);
        pump(100);
        fixture.assert_returned();
    });
}

#[test]
fn a_lost_keyboard_comes_home() {
    on_ui_thread(|| {
        for hide in [false, true] {
            let fixture = WatchFixture::new();
            fixture.focus_spare();
            if hide {
                fixture.ui.set_button_shown(false);
            } else {
                fixture.ui.set_button_there(false);
            }
            pump(0);
            fixture.assert_lost();
            pump(100);
            fixture.assert_returned();
            // Two questions: the watch's one, and the library's as the call goes out (an open
            // prompt there ends unless a text field has the keyboard).
            assert_eq!(fixture.questions.get(), 2);
        }
    });
}

#[test]
fn a_held_keyboard_stays() {
    on_ui_thread(|| {
        let fixture = WatchFixture::new();
        fixture.focus_spare();
        for _ in 0..3 {
            pump(100);
        }
        fixture.assert_focus(SPARE);
        assert_eq!(fixture.questions.get(), 3);
        assert_eq!(fixture.homes.take(), [] as [(); 0]);
    });
}

#[test]
fn nothing_is_asked_at_rest() {
    on_ui_thread(|| {
        let fixture = WatchFixture::new();
        keys(&fixture.ui, "Tab");
        fixture.assert_focus(BASE);
        pump(100);
        fixture.questions.set(0);
        for _ in 0..3 {
            pump(100);
        }
        fixture.assert_focus(BASE);
        assert_eq!(fixture.questions.get(), 0);
        assert_eq!(fixture.homes.take(), [] as [(); 0]);
    });
}

#[test]
fn a_hidden_window_stops_asking_until_it_is_shown() {
    on_ui_thread(|| {
        let fixture = WatchFixture::new();
        fixture.focus_spare();
        let model = fixture.ui.global::<KeyboardModel>();
        model.set_shown(false);
        pump(0);
        fixture.ui.set_button_there(false);
        pump(300);
        fixture.assert_lost();
        assert_eq!(fixture.questions.get(), 0);

        model.set_shown(true);
        pump(0);
        pump(100);
        fixture.assert_returned();
        // The watch's one question and the library's as the call goes out.
        assert_eq!(fixture.questions.get(), 2);
    });
}

#[test]
fn the_topmost_surface_answers_the_call() {
    on_ui_thread(|| {
        let ui = SurfacesUnit::new().expect("the unit is built");
        let homes = Calls::default();
        let high = homes.sink();
        ui.on_high_came(move || high("high"));
        let base = homes.sink();
        ui.on_base_came(move || base("base"));
        let middle = homes.sink();
        ui.on_middle_came(move || middle("middle"));
        let model = ui.global::<KeyboardModel>();
        let assert_home = |surface: &str| {
            assert_eq!(homes.take().last().copied(), Some(surface));
            assert!(holds_focus(&ui, &format!("SurfacesUnit::{surface}")), "{:?}", focus_path(&ui));
        };

        model.invoke_call_home();
        pump(0);
        assert_home("high");
        ui.set_high_there(false);
        pump(0);
        model.invoke_call_home();
        pump(0);
        assert_home("middle");
        ui.set_middle_takes(false);
        pump(0);
        for _ in 0..2 {
            model.invoke_call_home();
            pump(0);
            assert_home("base");
        }

        ui.set_high_there(true);
        ui.set_middle_takes(true);
        pump(0);
        model.invoke_call_home_from(11);
        pump(0);
        assert_home("high");
        ui.set_high_there(false);
        pump(0);
        ui.invoke_focus_middle();
        model.invoke_call_home_from(11);
        pump(0);
        assert_eq!(homes.take(), [] as [&str; 0]);
        assert!(holds_focus(&ui, "SurfacesUnit::middle"), "{:?}", focus_path(&ui));
    });
}
